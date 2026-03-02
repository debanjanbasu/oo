use crate::helpers::async_utils::now_epoch_millis;
use dioxus::logger::tracing::warn;
use std::{
    collections::HashMap,
    sync::{OnceLock, RwLock},
};
use veilid_core::{KeyPair, SharedSecret};

/// In-memory crypto context for the active user session.
#[derive(Clone)]
pub struct SessionCrypto {
    pub keypair: KeyPair,
    pub dht_secret: SharedSecret,
    created_at: u64,
}

/// Session expiry duration (24 hours in milliseconds)
pub(super) const SESSION_TTL_MS: u64 = 24 * 60 * 60 * 1000;

static SESSION_CRYPTO: OnceLock<RwLock<HashMap<String, SessionCrypto>>> = OnceLock::new();

fn session_crypto_map() -> &'static RwLock<HashMap<String, SessionCrypto>> {
    SESSION_CRYPTO.get_or_init(|| RwLock::new(HashMap::new()))
}

pub(super) fn set_session_crypto(username: &str, keypair: KeyPair, dht_secret: SharedSecret) {
    match session_crypto_map().write() {
        Ok(mut map) => {
            map.insert(
                username.to_string(),
                SessionCrypto {
                    keypair,
                    dht_secret,
                    created_at: now_epoch_millis(),
                },
            );
        }
        Err(e) => warn!("Session crypto lock poisoned: {e}"),
    }
}

/// Get session crypto for a username.
pub fn get_session_crypto(username: &str) -> Option<SessionCrypto> {
    let map = session_crypto_map().read().ok()?;
    let session = map.get(username)?;

    if now_epoch_millis().saturating_sub(session.created_at) > SESSION_TTL_MS {
        drop(map);
        clear_session_crypto(username);
        return None;
    }

    Some(session.clone())
}

pub(super) fn clear_session_crypto(username: &str) {
    match session_crypto_map().write() {
        Ok(mut map) => {
            map.remove(username);
        }
        Err(e) => warn!("Session crypto lock poisoned: {e}"),
    }
}
