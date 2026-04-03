//! Per-key async mutex for serializing local record mutations.
//!
//! Prevents read/modify/write races on `MessagePage`, `ConversationIndex`,
//! `ContactList`, and other locally stored models. Each unique key (typically
//! username or conversation key bytes) gets its own lock.
//!
//! Stale entries (where the `Arc` has no other holders) are pruned on every
//! `get` call to prevent unbounded growth.

use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
};

use tokio::sync::{Mutex, OwnedMutexGuard};

/// Global registry of per-key async mutexes.
struct LockRegistry {
    inner: Mutex<HashMap<Vec<u8>, Arc<Mutex<()>>>>,
}

impl LockRegistry {
    fn new() -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
        }
    }

    async fn get(&self, key: &[u8]) -> Arc<Mutex<()>> {
        let mut map = self.inner.lock().await;

        // Prune entries where we hold the only reference (no active lock holders)
        map.retain(|_, v| Arc::strong_count(v) > 1);

        Arc::clone(map.entry(key.to_vec()).or_insert_with(|| Arc::new(Mutex::new(()))))
    }
}

static REGISTRY: OnceLock<LockRegistry> = OnceLock::new();

fn registry() -> &'static LockRegistry {
    REGISTRY.get_or_init(LockRegistry::new)
}

/// Acquires the per-key lock for the given store key.
///
/// Hold this guard across load → modify → save sequences to prevent
/// concurrent mutations from clobbering each other.
pub async fn lock_store(key: &[u8]) -> OwnedMutexGuard<()> {
    let mutex = registry().get(key).await;
    mutex.lock_owned().await
}
