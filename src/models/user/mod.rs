//! User model, credential management, and keypair encryption/decryption.
//!
//! Passwords are hashed via Veilid's crypto API with an app-level pepper. The
//! hash is then used to derive a shared secret that encrypts/decrypts the
//! user's Veilid `KeyPair` using AEAD.

use std::sync::Arc;

use crate::{
    helpers::{capnp::{pack, unpack}, migration::MIGRATION_REGISTRY},
    models::{generated::user_capnp, sync::SyncPointers},
};
use anyhow::Result;
use veilid_core::KeyPair;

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
pub use auth::{check_credentials, hydrate_remembered_user, logout, signup, verify_password, CredentialCheck};
pub use onboarding::{update_biometrics, update_dob, update_onboarding, update_security};
pub use pairing::new_device_login;
pub use password::{verify_pin, verify_pin_hash};
pub use session_crypto::get_session_crypto;
pub use sync::dht_secret_for_username;

use bytes::Bytes;

/// Local user profile, stored as packed Cap'n Proto in Veilid's table store.
///
/// The `keypair` field is only populated after a successful login (decryption).
/// `username` uses `Arc<str>` for cheap cloning across async boundaries.
#[derive(Clone, Debug, Default)]
pub struct User {
    username: Arc<str>,
    keypair_encrypted: Bytes,
    nonce: Bytes,
    dht_key: String,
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

    /// Clone username cheaply (Arc increment, ~1ns vs ~50ns for String clone).
    #[must_use]
    #[allow(dead_code)]
    pub fn username_arc(&self) -> Arc<str> {
        Arc::clone(&self.username)
    }

    #[must_use]
    pub fn dht_key(&self) -> &str {
        &self.dht_key
    }
    #[must_use]
    pub const fn terms_accepted(&self) -> bool {
        self.terms_accepted
    }
    #[must_use]
    pub const fn dob_yyyymmdd(&self) -> i32 {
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
        self.dht_key = key.to_string();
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
        let security_satisfied = self.biometrics_enabled || !self.pin_hash.is_empty();
        !self.terms_accepted || !security_satisfied || self.dob == 0
    }

    pub fn to_packed_capnp(&self) -> Result<Vec<u8>> {
        let payload = pack::<user_capnp::User>(|mut root| {
            root.username().set_str(&self.username);
            let mut key_pair = root.key_pair().init();
            key_pair.ciphertext().set_slice(&self.keypair_encrypted);
            key_pair.nonce().set_slice(&self.nonce);
            root.dht_key().set_str(&self.dht_key);
            root.dob().set(self.dob);
            root.pin_hash().set_str(&self.pin_hash);
            root.terms_accepted().set(self.terms_accepted);
            root.biometrics_enabled().set(self.biometrics_enabled);
        })?;
        let mut result = 1u32.to_le_bytes().to_vec();
        result.extend(payload);
        Ok(result)
    }

    fn from_packed_capnp(bytes: &[u8]) -> Result<Self> {
        let (migrated, _) = MIGRATION_REGISTRY.migrate_to_current("User", bytes)?;
        let payload = &migrated[4..];
        unpack::<user_capnp::User, _>(payload, |root| {
            let key_pair = root.key_pair().get();
            Ok(Self {
                username: root.username().get().as_str()?.into(),
                keypair_encrypted: Bytes::copy_from_slice(key_pair.ciphertext().get().as_slice()),
                nonce: Bytes::copy_from_slice(key_pair.nonce().get().as_slice()),
                dht_key: root.dht_key().get().as_str()?.to_string(),
                dob: root.dob(),
                pin_hash: root.pin_hash().get().as_str()?.to_string(),
                terms_accepted: root.terms_accepted(),
                biometrics_enabled: root.biometrics_enabled(),
                keypair: None,
                sync_pointers: None,
            })
        })
    }
}

/// Loads a user from local storage by username.
pub async fn load_user(username: &str) -> Result<Option<User>> {
    let Some(bytes) = store::load_user_bytes_opt(username).await? else {
        return Ok(None);
    };
    Ok(Some(User::from_packed_capnp(&bytes)?))
}

async fn store_user(user: &User) -> Result<()> {
    store::store_user_bytes(user.username(), &user.to_packed_capnp()?).await
}

// Re-export change_password at the module level
pub use password::change_password;
