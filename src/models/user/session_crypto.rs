use crate::helpers::async_utils::now_epoch_millis;
use dioxus::logger::tracing::warn;
use std::{
    collections::HashMap,
    sync::{OnceLock, RwLock},
};
use veilid_core::{KeyPair, SharedSecret};

/// In-memory crypto context for the active user session.
///
/// Sensitive key material is zeroized on `Drop` to prevent leaking secrets
/// in freed memory. `Clone` is intentionally **not** derived — the single
/// canonical copy lives in `SESSION_CRYPTO` and callers receive snapshots
/// via [`SessionSnapshot`].
pub struct SessionCrypto {
    pub keypair: KeyPair,
    pub dht_secret: SharedSecret,
    created_at: u64,
}

impl Drop for SessionCrypto {
    fn drop(&mut self) {
        // KeyPair and SharedSecret are fixed-size byte wrappers.
        // Zeroize their backing storage via raw pointer write.
        let kp_ptr: *mut u8 = std::ptr::from_mut(&mut self.keypair).cast();
        let kp_len = size_of::<KeyPair>();
        // SAFETY: we are overwriting our own struct field bytes with zeros
        // before deallocation. No unsafe trait impls, just raw byte zeroing.
        #[allow(unsafe_code)]
        unsafe {
            std::ptr::write_bytes(kp_ptr, 0, kp_len);
        }

        let secret_ptr: *mut u8 = std::ptr::from_mut(&mut self.dht_secret).cast();
        let secret_len = size_of::<SharedSecret>();
        #[allow(unsafe_code)]
        unsafe {
            std::ptr::write_bytes(secret_ptr, 0, secret_len);
        }
    }
}

/// Read-only snapshot of session crypto for callers.
/// Also zeroizes on drop.
pub struct SessionSnapshot {
    pub keypair: KeyPair,
    pub dht_secret: SharedSecret,
}

impl Drop for SessionSnapshot {
    fn drop(&mut self) {
        let kp_ptr: *mut u8 = std::ptr::from_mut(&mut self.keypair).cast();
        let kp_len = size_of::<KeyPair>();
        #[allow(unsafe_code)]
        unsafe {
            std::ptr::write_bytes(kp_ptr, 0, kp_len);
        }

        let secret_ptr: *mut u8 = std::ptr::from_mut(&mut self.dht_secret).cast();
        let secret_len = size_of::<SharedSecret>();
        #[allow(unsafe_code)]
        unsafe {
            std::ptr::write_bytes(secret_ptr, 0, secret_len);
        }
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
        // Old entry (if any) is dropped here, triggering zeroization via Drop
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
        // Drop triggers zeroization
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
        // Drop triggers zeroization
        map.remove(username);
    } else {
        warn!("Session crypto lock poisoned");
    }
}

/// Zeroize all session crypto entries. Used during account deletion.
pub(super) fn clear_all_sessions() {
    if let Ok(mut map) = session_crypto_map().write() {
        // Each entry is zeroized via Drop as HashMap clears
        map.clear();
    }
}
