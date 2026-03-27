//! User model, credential management, and keypair encryption/decryption.
//!
//! Passwords are hashed via Veilid's crypto API with an app-level pepper. The
//! hash is then used to derive a shared secret that encrypts/decrypts the
//! user's Veilid `KeyPair` using AEAD.

use std::sync::Arc;

use crate::{
    helpers::{
        capnp::{pack, unpack},
        migration::MIGRATION_REGISTRY,
        spawn,
    },
    models::generated::user_capnp::{User as UserCapnp},
    models::sync::SyncPointers,
};

use anyhow::Result;
use veilid_core::KeyPair;

/// Current schema version for the `User` Cap'n Proto struct.
const USER_SCHEMA_VERSION: u32 = 1;
/// Type name for migration registry lookups.
const USER_TYPE_NAME: &str = "User";

/// Obtains the cached async crypto system guard.
macro_rules! crypto {
    ($binding:ident) => {
        let $binding = crate::helpers::encryption::get_cached_async_crypto_system().await?;
    };
}

mod auth;
mod onboarding;
mod pairing;
mod password;
mod session_crypto;
pub mod store;
mod sync;

// Re-export public API
pub use auth::{check_credentials, delete_account, hydrate_remembered_user, logout, signup, verify_password, CredentialCheck};
pub use onboarding::{update_biometrics, update_dob, update_onboarding, update_security};
pub use pairing::new_device_login;
pub use password::{verify_pin, verify_pin_hash};
pub use session_crypto::get_session_crypto;
pub use sync::dht_secret_for_username;

use bytes::Bytes;

/// Local user profile, stored as packed Cap'n Proto in Veilid's table store.
///
/// The `keypair` field is only populated after a successful login (decryption).
/// `username` and `dht_key` use `Arc<str>` for cheap cloning across async boundaries.
#[derive(Clone, Debug, Default)]
pub struct User {
    username: Arc<str>,
    keypair_encrypted: Bytes,
    nonce: Bytes,
    dht_key: Arc<str>,
    dob: i32,
    pin_hash: String,
    terms_accepted: bool,
    biometrics_enabled: bool,
    /// Decrypted Veilid keypair; `None` until the user logs in.
    pub keypair: Option<KeyPair>,
    /// Cached pointers to child DHT records; `None` until fetched.
    pub sync_pointers: Option<SyncPointers>,
}

impl User {
    #[must_use]
    pub fn username(&self) -> &str {
        &self.username
    }

    #[must_use]
    pub fn dht_key(&self) -> &str {
        &self.dht_key
    }
    #[must_use]
    pub fn dht_key_arc(&self) -> Arc<str> {
        Arc::clone(&self.dht_key)
    }
    #[must_use]
    pub const fn terms_accepted(&self) -> bool {
        self.terms_accepted
    }
    #[must_use]
    pub fn dob_yyyymmdd(&self) -> i32 {
        self.dob
    }
    #[must_use]
    pub fn pin_hash(&self) -> &str {
        &self.pin_hash
    }
    #[must_use]
    pub const fn has_pin(&self) -> bool {
        !self.pin_hash.is_empty()
    }
    #[must_use]
    pub const fn biometrics_enabled(&self) -> bool {
        self.biometrics_enabled
    }
    #[must_use]
    pub fn nonce(&self) -> &[u8] {
        &self.nonce
    }
    #[must_use]
    pub fn keypair_encrypted(&self) -> &[u8] {
        &self.keypair_encrypted
    }
    pub const fn set_dob(&mut self, dob_yyyymmdd: i32) {
        self.dob = dob_yyyymmdd;
    }
    pub fn set_pin_hash(&mut self, pin_hash: &str) {
        self.pin_hash = pin_hash.to_string();
    }
    pub const fn set_biometrics_enabled(&mut self, enabled: bool) {
        self.biometrics_enabled = enabled;
    }
    pub fn set_dht_key(&mut self, key: &str) {
        self.dht_key = key.into();
    }
    pub const fn set_terms_accepted(&mut self, accepted: bool) {
        self.terms_accepted = accepted;
    }
    pub fn set_sync_pointers(&mut self, pointers: SyncPointers) {
        self.sync_pointers = Some(pointers);
    }
    /// Returns `true` if the user still needs to complete post-registration steps.
    #[must_use]
    pub const fn needs_onboarding(&self) -> bool {
        // PIN is always required as the security fallback; biometrics are optional.
        !self.terms_accepted || self.pin_hash.is_empty() || self.dob == 0
    }

    pub fn to_packed_capnp(&self) -> Result<Vec<u8>> {
        pack::<user_capnp::User>(|mut root| {
            root.schema_version().set(USER_SCHEMA_VERSION);
            root.username().set_str(&self.username);
            let mut key_pair = root.key_pair().init();
            key_pair.ciphertext().set_slice(&self.keypair_encrypted);
            key_pair.nonce().set_slice(&self.nonce);
            root.dht_key().set_str(&self.dht_key);
            root.dob().set(self.dob);
            root.pin_hash().set_str(&self.pin_hash);
            root.terms_accepted().set(self.terms_accepted);
            root.biometrics_enabled().set(self.biometrics_enabled);
            // Enhanced fields for automerge 0.8.0 batch creation support
            root.batch_version().set(1); // Current batch schema version
            root.reserved_batch().set_slice(&[]); // Reserved for future batch metadata
        })
    }

    fn from_packed_capnp(bytes: &[u8]) -> Result<(Self, u32)> {
        unpack::<user_capnp::User, _>(bytes, |root| {
            let key_pair = root.key_pair().get();
            Ok((
                Self {
                    username: root.username().get().as_str()?.into(),
                    keypair_encrypted: Bytes::copy_from_slice(key_pair.ciphertext().get().as_slice()),
                    nonce: Bytes::copy_from_slice(key_pair.nonce().get().as_slice()),
                    dht_key: Arc::from(root.dht_key().get().as_str()?),
                    dob: root.dob(),
                    pin_hash: root.pin_hash().get().as_str()?.to_string(),
                    terms_accepted: root.terms_accepted(),
                    biometrics_enabled: root.biometrics_enabled(),
                    keypair: None,
                    sync_pointers: None,
                },
                root.schema_version(),
            ))
        })
    }
}

/// Loads a user from local storage by username.
///
/// On stale data (`version < USER_SCHEMA_VERSION`):
/// - Breaking migrations run synchronously before returning.
/// - Non-breaking staleness spawns a background re-write to clean deprecated bytes.
pub async fn load_user(username: &str) -> Result<Option<User>> {
    let Some(bytes) = store::load_user_bytes_opt(username).await? else {
        return Ok(None);
    };

    // Apply breaking migrations (if any registered) before deserialization.
    let data_bytes = MIGRATION_REGISTRY.maybe_migrate(
        USER_TYPE_NAME,
        USER_SCHEMA_VERSION,
        bytes,
        |b| Ok(User::from_packed_capnp(b)?.1),
    )?;

    let (user, version) = User::from_packed_capnp(&data_bytes)?;

    // Stale but non-breaking: re-pack in background to drop deprecated field bytes.
    if version < USER_SCHEMA_VERSION {
        let cleaned = user.to_packed_capnp()?;
        let name = username.to_string();
        spawn(async move {
            let _ = store::store_user_bytes(&name, &cleaned).await;
        });
    }

    Ok(Some(user))
}

async fn store_user(user: &User) -> Result<()> {
    store::store_user_bytes(user.username(), &user.to_packed_capnp()?).await
}

// Re-export change_password at the module level
pub use password::change_password;