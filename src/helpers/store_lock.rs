//! Per-key async mutex for serializing local record mutations.
//!
//! Prevents read/modify/write races on `MessagePage`, `ConversationIndex`,
//! `ContactList`, and other locally stored models. Each unique key (typically
//! username or conversation key bytes) gets its own lock.
//!
//! Stale entries (where the `Arc` has no other holders) are pruned periodically
//! during `get` calls to prevent unbounded growth without O(n) scans each time.

use std::{
    collections::HashMap,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
};

use tokio::sync::{Mutex, OwnedMutexGuard};

/// Global registry of per-key async mutexes.
struct LockRegistry {
    inner: Mutex<HashMap<Vec<u8>, Arc<Mutex<()>>>>,
    accesses: AtomicUsize,
}

impl LockRegistry {
    fn new() -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
            accesses: AtomicUsize::new(0),
        }
    }

    async fn get(&self, key: &[u8]) -> Arc<Mutex<()>> {
        let mut map = self.inner.lock().await;

        // Prune periodically to avoid O(n) scans on every lock acquisition.
        if self
            .accesses
            .fetch_add(1, Ordering::Relaxed)
            .is_multiple_of(64)
        {
            map.retain(|_, v| Arc::strong_count(v) > 1);
        }

        Arc::clone(
            map.entry(key.to_vec())
                .or_insert_with(|| Arc::new(Mutex::new(()))),
        )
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
