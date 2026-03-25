use crate::helpers::async_utils::now_epoch_millis;
use dioxus::logger::tracing::warn;
use std::{
    collections::HashMap,
    sync::{OnceLock, RwLock},
};
use veilid_core::{KeyPair, SharedSecret};

/// Zeroizes the memory backing a value by writing zeros to every byte
/// using volatile writes that cannot be optimized away by the compiler.
///
/// # Safety
/// Overwrites the value's memory with zeros before deallocation.
/// The value must not be used after this call.
#[allow(unsafe_code)]
#[allow(clippy::missing_const_for_fn)]
unsafe fn zeroize_value<T>(val: &mut T) {
    let ptr: *mut u8 = std::ptr::from_mut(val).cast();
    let len = size_of::<T>();
    // SAFETY: caller guarantees val is valid and not aliased.
    // Volatile writes prevent dead-store elimination.
    unsafe {
        for i in 0..len {
            std::ptr::write_volatile(ptr.add(i), 0u8);
        }
    }
}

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
        // SAFETY: zeroizing our own fields before deallocation.
        #[allow(unsafe_code)]
        unsafe {
            zeroize_value(&mut self.keypair);
            zeroize_value(&mut self.dht_secret);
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
        #[allow(unsafe_code)]
        unsafe {
            zeroize_value(&mut self.keypair);
            zeroize_value(&mut self.dht_secret);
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
