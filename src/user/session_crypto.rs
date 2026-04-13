use std::{
    collections::HashMap,
    hint::black_box,
    sync::{Arc, OnceLock, RwLock},
};
use dioxus::logger::tracing::warn;
use veilid_core::{BareKeyPair, BareSharedSecret, KeyPair, SharedSecret, VALID_CRYPTO_KINDS};

/// In-memory crypto context for a user session.
///
/// `Clone` is intentionally **not** derived — the canonical copy lives in
/// `SESSION_CRYPTO` and callers receive owned snapshots from [`get_session_crypto`].
///
/// Implements `Drop` to overwrite key material with zeros before deallocation.
/// Uses `black_box` to inhibit dead-store elimination by the compiler.
pub struct SessionCrypto {
    pub keypair: KeyPair,
    pub dht_secret: SharedSecret,
}

impl SessionCrypto {
    /// Creates an owned copy of this session's crypto material.
    /// Private — callers use [`get_session_crypto`] instead.
    fn snapshot(&self) -> Self {
        Self {
            keypair: self.keypair.clone(),
            dht_secret: self.dht_secret.clone(),
        }
    }
}

impl Drop for SessionCrypto {
    fn drop(&mut self) {
        let kind = VALID_CRYPTO_KINDS[0];
        self.keypair = black_box(KeyPair::new(kind, BareKeyPair::default()));
        self.dht_secret = black_box(SharedSecret::new(kind, BareSharedSecret::default()));
    }
}

static SESSION_CRYPTO: OnceLock<RwLock<HashMap<Arc<str>, SessionCrypto>>> = OnceLock::new();

fn session_crypto_map() -> &'static RwLock<HashMap<Arc<str>, SessionCrypto>> {
    SESSION_CRYPTO.get_or_init(|| RwLock::new(HashMap::new()))
}

pub fn set_session_crypto(username: &str, keypair: KeyPair, dht_secret: SharedSecret) {
    let mut map = match session_crypto_map().write() {
        Ok(m) => m,
        Err(e) => {
            warn!("session_crypto write lock poisoned, recovering");
            e.into_inner()
        }
    };
    map.insert(
        Arc::from(username),
        SessionCrypto {
            keypair,
            dht_secret,
        },
    );
}

/// Get an owned snapshot of session crypto for a username.
pub fn get_session_crypto(username: &str) -> Option<SessionCrypto> {
    let map = match session_crypto_map().read() {
        Ok(m) => m,
        Err(e) => {
            warn!("session_crypto read lock poisoned, recovering");
            e.into_inner()
        }
    };
    let snapshot = map.get(username)?.snapshot();
    drop(map);
    Some(snapshot)
}

/// Get only the DHT secret for a username, without cloning the keypair.
pub fn get_session_dht_secret(username: &str) -> Option<SharedSecret> {
    let secret = {
        let map = match session_crypto_map().read() {
            Ok(m) => m,
            Err(e) => {
                warn!("session_crypto read lock poisoned, recovering");
                e.into_inner()
            }
        };
        map.get(username)?.dht_secret.clone()
    };
    Some(secret)
}

pub(super) fn clear_session_crypto(username: &str) {
    // Recover from poison: even if a thread panicked holding this lock,
    // we must still clear key material to prevent leaking it past logout.
    let mut map = match session_crypto_map().write() {
        Ok(m) => m,
        Err(e) => {
            warn!("session_crypto write lock poisoned, recovering");
            e.into_inner()
        }
    };
    map.remove(username);
}

/// Clear all session crypto entries. Used during account deletion.
pub(super) fn clear_all_sessions() {
    // Recover from poison: even if a thread panicked holding this lock,
    // we must still clear key material to prevent leaking it past logout.
    let mut map = match session_crypto_map().write() {
        Ok(m) => m,
        Err(e) => {
            warn!("session_crypto write lock poisoned, recovering");
            e.into_inner()
        }
    };
    // Each entry is dropped as HashMap clears
    map.clear();
}
