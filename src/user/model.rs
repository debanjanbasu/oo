use std::sync::Arc;

use anyhow::Result;
use bytes::Bytes;
use veilid_core::{KeyPair, SharedSecret};

use crate::{
    helpers::capnp::{pack, unpack},
    models::generated::user_capnp::User as UserCapnp,
};

use super::sync_models::SyncPointers;

/// Veilid VLD0 nonce length (XChaCha20-Poly1305).
pub(super) const NONCE_LEN: usize = 24;

/// Current schema version for the `User` Cap'n Proto struct.
pub(super) const USER_SCHEMA_VERSION: u32 = 1;
pub(super) const USER_TYPE_NAME: &str = "User";

/// Immutable identity fields set at signup.
#[derive(Clone, Debug, Default)]
pub struct UserIdentity {
    pub(crate) username: Arc<str>,
    pub(crate) dht_key: Arc<str>,
    pub(crate) account_id: Arc<str>,
}

/// Encrypted keypair blob (password-AEAD-encrypted).
#[derive(Clone, Debug)]
pub struct EncryptedKeypair {
    pub(crate) ciphertext: Bytes,
    /// AEAD nonce — always 24 bytes (XChaCha20-Poly1305).
    pub(crate) nonce: [u8; NONCE_LEN],
}

impl Default for EncryptedKeypair {
    fn default() -> Self {
        Self {
            ciphertext: Bytes::new(),
            nonce: [0u8; NONCE_LEN],
        }
    }
}

/// Profile fields synced to DHT subkey 0.
#[derive(Clone, Debug, Default)]
pub struct UserProfile {
    pub(crate) dob: i32,
    pub(crate) terms_accepted: bool,
}

/// Security fields synced to DHT subkey 1.
#[derive(Clone, Debug, Default)]
pub struct UserSecurity {
    pub(crate) pin_hash: String,
    pub(crate) biometrics_enabled: bool,
}

/// Runtime-only fields (never serialized to Cap'n Proto).
#[derive(Clone, Debug, Default)]
pub struct UserRuntime {
    /// Decrypted Veilid keypair; `None` until the user logs in.
    pub keypair: Option<KeyPair>,
    /// Cached pointers to child DHT records; `None` until fetched.
    pub sync_pointers: Option<SyncPointers>,
    /// Transient DHT secret — set during login, consumed during full admission.
    /// Never serialized to Cap'n Proto.
    pub dht_secret: Option<SharedSecret>,
    /// Runtime-only token tying staged post-admission side effects to the
    /// credential or pairing attempt that produced this user snapshot.
    pub admission_id: Option<u64>,
    /// Persistent per-install device identifier for routing/trust.
    pub device_id: Option<Arc<str>>,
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
    pub const fn nonce(&self) -> &[u8] {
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

    /// Enqueue a sync op if the user has a DHT identity. No-op for pre-onboarding users.
    pub async fn enqueue_if_identity(
        &self,
        op_type: crate::models::pending_operation::OpType,
        payload: impl Into<veilid_core::bytes::Bytes>,
    ) -> Result<()> {
        super::ctx::UserCtx::from_user(self)
            .enqueue_if_identity(op_type, payload)
            .await
    }

    /// Creates a new user with default profile/security and the given identity + keypair.
    pub(crate) fn new(
        username: impl Into<Arc<str>>,
        dht_key: impl Into<Arc<str>>,
        account_id: impl Into<Arc<str>>,
        encrypted_keypair: EncryptedKeypair,
        keypair: KeyPair,
    ) -> Self {
        Self {
            identity: UserIdentity {
                username: username.into(),
                dht_key: dht_key.into(),
                account_id: account_id.into(),
            },
            encrypted_keypair,
            profile: UserProfile::default(),
            security: UserSecurity::default(),
            runtime: UserRuntime {
                keypair: Some(keypair),
                sync_pointers: None,
                dht_secret: None,
                admission_id: None,
                device_id: None,
            },
        }
    }

    /// Returns `true` if the user still needs to complete post-registration steps.
    #[must_use]
    pub const fn needs_onboarding(&self) -> bool {
        !self.profile.terms_accepted || !self.has_pin() || self.profile.dob == 0
    }

    pub fn to_packed_capnp(&self) -> Result<Vec<u8>> {
        pack_user(self)
    }

    pub(super) fn from_packed_capnp(bytes: &[u8]) -> Result<(Self, u32)> {
        unpack_user(bytes)
    }
}

// ── Cap'n Proto codec ──────────────────────────────────────────────────

pub(super) fn pack_user(user: &User) -> Result<Vec<u8>> {
    pack::<UserCapnp>(|mut root| {
        root.schema_version().set(USER_SCHEMA_VERSION);
        root.username().set_str(&user.identity.username);
        let mut key_pair = root.key_pair().init();
        key_pair
            .ciphertext()
            .set_slice(&user.encrypted_keypair.ciphertext);
        key_pair.nonce().set_slice(&user.encrypted_keypair.nonce);
        root.dht_key().set_str(&user.identity.dht_key);
        root.dob().set(user.profile.dob);
        root.pin_hash().set_str(&user.security.pin_hash);
        root.terms_accepted().set(user.profile.terms_accepted);
        root.biometrics_enabled()
            .set(user.security.biometrics_enabled);
        root.account_id().set_str(&user.identity.account_id);
    })
}

pub(super) fn unpack_user(bytes: &[u8]) -> Result<(User, u32)> {
    unpack::<UserCapnp, _>(bytes, |root| {
        let key_pair = root.key_pair().get();
        let nonce_slice = key_pair.nonce().get().as_slice();
        if nonce_slice.len() != NONCE_LEN {
            anyhow::bail!("nonce length mismatch");
        }
        let account_id = root.account_id().get().as_str()?;
        if account_id.is_empty() {
            anyhow::bail!("account_id missing");
        }
        let mut nonce = [0u8; NONCE_LEN];
        nonce.copy_from_slice(nonce_slice);
        Ok((
            User {
                identity: UserIdentity {
                    username: root.username().get().as_str()?.into(),
                    dht_key: Arc::from(root.dht_key().get().as_str()?),
                    account_id: Arc::from(account_id),
                },
                encrypted_keypair: EncryptedKeypair {
                    ciphertext: Bytes::copy_from_slice(key_pair.ciphertext().get().as_slice()),
                    nonce,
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
