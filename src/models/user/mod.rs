//! User model, credential management, and keypair encryption/decryption.
//!
//! Passwords are hashed via Veilid's crypto API with an app-level pepper. The
//! hash is then used to derive a shared secret that encrypts/decrypts the
//! user's Veilid `KeyPair` using AEAD.

use std::sync::Arc;

use crate::{
    helpers::{
        capnp::{pack, unpack},
        migration::{enqueue_stale_rewrite, migrate_and_unpack},
    },
    models::generated::user_capnp::User as UserCapnp,
    identity::models::SyncPointers,
};

use anyhow::{Context, Result};
use veilid_core::KeyPair;

/// Current schema version for the `User` Cap'n Proto struct.
const USER_SCHEMA_VERSION: u32 = 2;
/// Type name for migration registry lookups.
const USER_TYPE_NAME: &str = "User";

/// Obtains the cached sync crypto system guard.
macro_rules! crypto {
    ($binding:ident) => {
        let $binding = crate::helpers::encryption::get_cached_crypto_system().await?;
    };
}

mod auth;
mod onboarding;
mod pairing;
pub mod password;
mod session_crypto;
pub mod store;
mod sync;

// Re-export public API
pub use auth::{check_credentials, delete_account, hydrate_remembered_user, logout, signup, verify_password, AuthOutcome};
pub use onboarding::{update_biometrics, update_dob, update_onboarding, update_security};
pub use pairing::new_device_login;
pub use password::{verify_pin, verify_pin_hash};
pub use session_crypto::get_session_crypto;
pub use sync::dht_secret_for_username;

use bytes::Bytes;

/// Immutable identity fields set at signup.
#[derive(Clone, Debug, Default)]
pub struct UserIdentity {
    pub(super) username: Arc<str>,
    pub(super) dht_key: Arc<str>,
    pub(super) account_id: Arc<str>,
}

/// Encrypted keypair blob (password-AEAD-encrypted).
#[derive(Clone, Debug, Default)]
pub struct EncryptedKeypair {
    pub(super) ciphertext: Bytes,
    pub(super) nonce: Bytes,
}

/// Profile fields synced to DHT subkey 0.
#[derive(Clone, Debug, Default)]
pub struct UserProfile {
    pub(super) dob: i32,
    pub(super) terms_accepted: bool,
}

/// Security fields synced to DHT subkey 1.
#[derive(Clone, Debug, Default)]
pub struct UserSecurity {
    pub(super) pin_hash: String,
    pub(super) biometrics_enabled: bool,
}

/// Runtime-only fields (never serialized to Cap'n Proto).
#[derive(Clone, Debug, Default)]
pub struct UserRuntime {
    /// Decrypted Veilid keypair; `None` until the user logs in.
    pub keypair: Option<KeyPair>,
    /// Cached pointers to child DHT records; `None` until fetched.
    pub sync_pointers: Option<SyncPointers>,
}

/// Local user profile, stored as packed Cap'n Proto in Veilid's table store.
///
/// Composed of domain sub-structs: identity, encrypted keypair, profile,
/// security, and runtime state.
#[derive(Clone, Debug, Default)]
pub struct User {
    pub identity: UserIdentity,
    pub encrypted_keypair: EncryptedKeypair,
    pub profile: UserProfile,
    pub security: UserSecurity,
    pub runtime: UserRuntime,
}

impl User {
    #[must_use]
    pub fn username(&self) -> &str {
        &self.identity.username
    }

    #[must_use]
    pub fn username_arc(&self) -> Arc<str> {
        Arc::clone(&self.identity.username)
    }

    #[must_use]
    pub fn dht_key(&self) -> &str {
        &self.identity.dht_key
    }
    #[must_use]
    pub fn dht_key_arc(&self) -> Arc<str> {
        Arc::clone(&self.identity.dht_key)
    }
    #[must_use]
    pub fn account_id(&self) -> &str {
        &self.identity.account_id
    }
    #[must_use]
    pub fn account_id_arc(&self) -> Arc<str> {
        Arc::clone(&self.identity.account_id)
    }
    #[must_use]
    pub const fn terms_accepted(&self) -> bool {
        self.profile.terms_accepted
    }
    #[must_use]
    pub const fn dob_yyyymmdd(&self) -> i32 {
        self.profile.dob
    }
    #[must_use]
    pub fn pin_hash(&self) -> &str {
        &self.security.pin_hash
    }
    #[must_use]
    pub const fn has_pin(&self) -> bool {
        !self.security.pin_hash.is_empty()
    }
    #[must_use]
    pub const fn biometrics_enabled(&self) -> bool {
        self.security.biometrics_enabled
    }
    #[must_use]
    pub fn nonce(&self) -> &[u8] {
        &self.encrypted_keypair.nonce
    }
    #[must_use]
    pub fn keypair_encrypted(&self) -> &[u8] {
        &self.encrypted_keypair.ciphertext
    }
    pub const fn set_dob(&mut self, dob_yyyymmdd: i32) {
        self.profile.dob = dob_yyyymmdd;
    }
    pub fn set_pin_hash(&mut self, pin_hash: impl Into<String>) {
        self.security.pin_hash = pin_hash.into();
    }
    pub const fn set_biometrics_enabled(&mut self, enabled: bool) {
        self.security.biometrics_enabled = enabled;
    }
    pub fn set_dht_key(&mut self, key: &str) {
        self.identity.dht_key = key.into();
    }
    pub const fn set_terms_accepted(&mut self, accepted: bool) {
        self.profile.terms_accepted = accepted;
    }
    pub fn set_sync_pointers(&mut self, pointers: SyncPointers) {
        self.runtime.sync_pointers = Some(pointers);
    }
    /// Returns `true` if the user still needs to complete post-registration steps.
    #[must_use]
    pub const fn needs_onboarding(&self) -> bool {
        !self.profile.terms_accepted || self.security.pin_hash.is_empty() || self.profile.dob == 0
    }

    pub fn to_packed_capnp(&self) -> Result<Vec<u8>> {
        pack::<UserCapnp>(|mut root| {
            root.schema_version().set(USER_SCHEMA_VERSION);
            root.username().set_str(&self.identity.username);
            let mut key_pair = root.key_pair().init();
            key_pair.ciphertext().set_slice(&self.encrypted_keypair.ciphertext);
            key_pair.nonce().set_slice(&self.encrypted_keypair.nonce);
            root.dht_key().set_str(&self.identity.dht_key);
            root.dob().set(self.profile.dob);
            root.pin_hash().set_str(&self.security.pin_hash);
            root.terms_accepted().set(self.profile.terms_accepted);
            root.biometrics_enabled().set(self.security.biometrics_enabled);
            root.account_id().set_str(&self.identity.account_id);
        })
    }

    fn from_packed_capnp(bytes: &[u8]) -> Result<(Self, u32)> {
        unpack::<UserCapnp, _>(bytes, |root| {
            let key_pair = root.key_pair().get();
            Ok((
                Self {
                    identity: UserIdentity {
                        username: root.username().get().as_str()?.into(),
                        dht_key: Arc::from(root.dht_key().get().as_str()?),
                        account_id: Arc::from(root.account_id().get().as_str().unwrap_or_default()),
                    },
                    encrypted_keypair: EncryptedKeypair {
                        ciphertext: Bytes::copy_from_slice(key_pair.ciphertext().get().as_slice()),
                        nonce: Bytes::copy_from_slice(key_pair.nonce().get().as_slice()),
                    },
                    profile: UserProfile {
                        dob: root.dob(),
                        terms_accepted: root.terms_accepted(),
                    },
                    security: UserSecurity {
                        pin_hash: root.pin_hash().get().as_str()?.to_string(),
                        biometrics_enabled: root.biometrics_enabled(),
                    },
                    runtime: UserRuntime::default(),
                },
                root.schema_version(),
            ))
        })
    }
}

/// Generic trait for Cap'n Proto pack/unpack with schema versioning.
pub trait Packable: Sized {
    /// Current schema version stamped on write.
    const SCHEMA_VERSION: u32;
    /// Type name for migration registry lookups.
    const TYPE_NAME: &'static str;

    /// Serialize to Cap'n Proto packed bytes.
    fn pack(&self) -> Result<Vec<u8>>;
    /// Deserialize from Cap'n Proto packed bytes, returning `(data, schema_version)`.
    fn unpack(bytes: &[u8]) -> Result<(Self, u32)>;
}

impl Packable for User {
    const SCHEMA_VERSION: u32 = USER_SCHEMA_VERSION;
    const TYPE_NAME: &'static str = USER_TYPE_NAME;

    fn pack(&self) -> Result<Vec<u8>> {
        self.to_packed_capnp()
    }

    fn unpack(bytes: &[u8]) -> Result<(Self, u32)> {
        Self::from_packed_capnp(bytes)
    }
}

/// Loads a user from local storage by username.
///
/// Load a user or fail with a "user not found" error.
pub async fn require_user(username: &str) -> Result<User> {
    load_user(username)
        .await?
        .context(format!("User not found: {username}"))
}

/// On stale data (`version < USER_SCHEMA_VERSION`):
/// - Breaking migrations run synchronously before returning.
/// - Non-breaking staleness spawns a background re-write to clean deprecated bytes.
pub async fn load_user(username: &str) -> Result<Option<User>> {
    let Some(bytes) = store::load_user_bytes_opt(username).await? else {
        return Ok(None);
    };

    let (user, version) = migrate_and_unpack(
        User::TYPE_NAME,
        User::SCHEMA_VERSION,
        bytes,
        User::unpack,
    )?;

    // Stale but non-breaking: re-pack in background to drop deprecated field bytes.
    if version < User::SCHEMA_VERSION {
        let cleaned = user.pack()?;
        enqueue_stale_rewrite(
            store::USER_TABLE,
            store::USER_TABLE_COLS,
            0,
            username.as_bytes().to_vec(),
            cleaned,
            User::TYPE_NAME,
        );
    }

    Ok(Some(user))
}

/// Generates a new account ID: 16 random bytes from Veilid crypto, hex-encoded (32 chars).
pub(super) fn generate_account_id(crypto: &(impl veilid_core::CryptoSystem + ?Sized)) -> String {
    let nonce = crypto.random_nonce();
    let bytes = nonce.bytes();
    let mut hex = String::with_capacity(32);
    for &b in &bytes[..16] {
        use std::fmt::Write;
        let _ = write!(hex, "{b:02x}");
    }
    hex
}

async fn store_user(user: &User) -> Result<()> {
    store::store_user_bytes(user.username(), &user.to_packed_capnp()?).await
}

// Re-export change_password at the module level
pub use password::change_password;
