//! Conversation manager — tracks active (watched) conversations and
//! DHT watch lifecycle: watch, unwatch, renew, reestablish, cancel.

use std::{collections::HashSet, str::FromStr, sync::{Arc, MutexGuard, PoisonError}};

use dioxus::logger::tracing::warn;
use veilid_core::RecordKey;

use crate::veilid::core::get_veilid_api;

/// Acquires the `CONV_MANAGER` mutex, recovering from poison.
fn lock_manager() -> MutexGuard<'static, ConversationManager> {
    crate::CONV_MANAGER
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Tracks the set of active (watched) conversation keys.
///
/// All mutation goes through `&mut self`; callers acquire the `Mutex` lock
/// from the global `CONV_MANAGER` static.
#[derive(Debug, Default)]
pub struct ConversationManager {
    active: HashSet<Arc<str>>,
}

impl ConversationManager {
    /// Register a conversation as active.
    pub fn open(&mut self, key: &str) {
        self.active.insert(Arc::from(key));
    }

    /// Unregister a conversation.
    pub fn close(&mut self, key: &str) {
        self.active.remove(key);
    }

    /// Check if a conversation is active.
    pub fn is_active(&self, key: &str) -> bool {
        self.active.contains(key)
    }

    /// Returns all active conversation keys (for reestablish/cancel).
    pub fn active_keys(&self) -> Vec<Arc<str>> {
        self.active.iter().cloned().collect()
    }

    /// Drain all active conversations, returning their keys.
    pub fn drain_keys(&mut self) -> Vec<Arc<str>> {
        self.active.drain().collect()
    }
}

// ── Watch lifecycle ─────────────────────────────────────────────────

/// Watch a conversation SMPL record for `ValueChange` notifications.
pub async fn watch_conversation(key: &str) {
    {
        let mut mgr = lock_manager();
        if mgr.is_active(key) {
            return; // Already watching
        }
        mgr.open(key);
    }

    let Ok(api) = get_veilid_api().await else {
        lock_manager().close(key);
        return;
    };
    let Ok(ctx) = api.routing_context() else {
        lock_manager().close(key);
        return;
    };
    let Ok(record_key) = RecordKey::from_str(key) else {
        lock_manager().close(key);
        return;
    };

    if let Err(e) = ctx.open_dht_record(record_key.clone(), None).await {
        warn!("Failed to open DHT record for watching: {e}");
        lock_manager().close(key);
        return;
    }
    // Watch all subkeys — SMPL record contains everything
    if let Err(e) = ctx.watch_dht_values(record_key.clone(), None, None, None).await {
        warn!("Failed to watch DHT values: {e}");
        lock_manager().close(key);
        if let Err(e) = ctx.close_dht_record(record_key).await {
            warn!("Failed to close DHT record after watch failure: {e}");
        }
    }
}

/// Check if a record key string is an active watched conversation.
pub fn is_watched_conversation(key: &str) -> bool {
    lock_manager().is_active(key)
}

/// Stop watching a conversation record.
pub async fn unwatch_conversation(key: &str) {
    lock_manager().close(key);

    if let Ok(api) = get_veilid_api().await
        && let Ok(ctx) = api.routing_context()
        && let Ok(record_key) = RecordKey::from_str(key)
    {
        if let Err(e) = ctx.cancel_dht_watch(record_key.clone(), None).await {
            warn!("Failed to cancel DHT watch: {e}");
        }
        if let Err(e) = ctx.close_dht_record(record_key).await {
            warn!("Failed to close DHT record: {e}");
        }
    }
}

/// Re-establish DHT watches for all tracked conversations after network reattach.
pub async fn reestablish_watches() {
    let keys = lock_manager().active_keys();

    if keys.is_empty() {
        return;
    }

    let Ok(api) = get_veilid_api().await else {
        return;
    };
    let Ok(ctx) = api.routing_context() else {
        return;
    };

    for key_str in &keys {
        if let Ok(record_key) = RecordKey::from_str(key_str) {
            if let Err(e) = ctx.open_dht_record(record_key.clone(), None).await {
                warn!("Failed to re-open DHT record {key_str}: {e}");
                continue;
            }
            if let Err(e) = ctx.watch_dht_values(record_key.clone(), None, None, None).await {
                warn!("Failed to re-watch DHT values {key_str}: {e}");
                if let Err(e) = ctx.close_dht_record(record_key).await {
                    warn!("Failed to close DHT record after re-watch failure: {e}");
                }
            }
        }
    }

}

/// Renews an expired watch for a conversation record.
pub async fn renew_watch(key: &str) {
    let Ok(api) = get_veilid_api().await else {
        return;
    };
    let Ok(ctx) = api.routing_context() else { return };
    let Ok(record_key) = RecordKey::from_str(key) else {
        return;
    };
    if let Err(e) = ctx
        .watch_dht_values(record_key, None, None, None)
        .await
    {
        warn!("Failed to renew watch for {key}: {e}");
    }
}

/// Cancel all active DHT watches and clear the tracked set.
pub async fn cancel_all_watches() {
    let keys = lock_manager().drain_keys();

    if keys.is_empty() {
        return;
    }

    if let Ok(api) = get_veilid_api().await
        && let Ok(ctx) = api.routing_context()
    {
        for key_str in &keys {
            if let Ok(record_key) = RecordKey::from_str(key_str) {
                let _ = ctx.cancel_dht_watch(record_key.clone(), None).await;
                let _ = ctx.close_dht_record(record_key).await;
            }
        }
    }

}
