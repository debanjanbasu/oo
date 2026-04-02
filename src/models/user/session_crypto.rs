use crate::helpers::async_utils::now_epoch_millis;
use dioxus::logger::tracing::warn;
use std::{
    collections::HashMap,
    hint::black_box,
    sync::{OnceLock, RwLock},
};
use veilid_core::{BareKeyPair, BareSharedSecret, KeyPair, SharedSecret};

/// In-memory crypto context for the active user session.
///
/// `Clone` is intentionally **not** derived — the single
/// canonical copy lives in `SESSION_CRYPTO` and callers receive snapshots
/// via [`SessionSnapshot`].
///
/// Implements `Drop` to overwrite key material with zeros before deallocation.
/// Uses `black_box` to inhibit dead-store elimination by the compiler.
pub struct SessionCrypto {
    pub keypair: KeyPair,
    pub dht_secret: SharedSecret,
    created_at: u64,
}

impl Drop for SessionCrypto {
    fn drop(&mut self) {
        let kind = self.keypair.kind();
        self.keypair = KeyPair::new(kind, BareKeyPair::default());
        self.dht_secret = SharedSecret::new(kind, BareSharedSecret::default());
        black_box(&self.keypair);
        black_box(&self.dht_secret);
    }
}

/// Read-only snapshot of session crypto for callers.
pub struct SessionSnapshot {
    pub keypair: KeyPair,
    pub dht_secret: SharedSecret,
}

impl Drop for SessionSnapshot {
    fn drop(&mut self) {
        let kind = self.keypair.kind();
        self.keypair = KeyPair::new(kind, BareKeyPair::default());
        self.dht_secret = SharedSecret::new(kind, BareSharedSecret::default());
        black_box(&self.keypair);
        black_box(&self.dht_secret);
    }
}

/// Session expiry duration (24 hours in milliseconds)
pub(super) const SESSION_TTL_MS: u64 = 24 * 60 * 60 * 1000;

static SESSION_CRYPTO: OnceLock<RwLock<HashMap<String, SessionCrypto>>> = OnceLock::new();

fn session_crypto_map() -> &'static RwLock<HashMap<String, SessionCrypto>> {
    SESSION_CRYPTO.get_or_init(|| RwLock::new(HashMap::new()))
}

pub(super) fn set_session_crypto(username: &str, keypair: KeyPair, dht_secret: SharedSecret) {
    if let Ok(mut map) = session_crypto_map().write() {
        // Old entry (if any) is dropped here
        map.insert(
            username.to_string(),
            SessionCrypto {
                keypair,
                dht_secret,
                created_at: now_epoch_millis(),
            },
        );
    } else {
        warn!("Session crypto lock poisoned");
    }
}

/// Get session crypto snapshot for a username. Refreshes TTL on each access.
pub fn get_session_crypto(username: &str) -> Option<SessionSnapshot> {
    let mut map = session_crypto_map().write().ok()?;
    let session = map.get_mut(username)?;

    if now_epoch_millis().saturating_sub(session.created_at) > SESSION_TTL_MS {
        // Drop triggers cleanup
        map.remove(username);
        return None;
    }

    // Refresh TTL on activity
    session.created_at = now_epoch_millis();
    let snapshot = SessionSnapshot {
        keypair: session.keypair.clone(),
        dht_secret: session.dht_secret.clone(),
    };
    drop(map);
    Some(snapshot)
}

pub(super) fn clear_session_crypto(username: &str) {
    if let Ok(mut map) = session_crypto_map().write() {
        // Drop triggers cleanup
        map.remove(username);
    } else {
        warn!("Session crypto lock poisoned");
    }
}

/// Clear all session crypto entries. Used during account deletion.
pub(super) fn clear_all_sessions() {
    if let Ok(mut map) = session_crypto_map().write() {
        // Each entry is dropped as HashMap clears
        map.clear();
    }
}
