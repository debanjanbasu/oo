//! Conversation manager — tracks active (watched) conversations and
//! DHT watch lifecycle: watch, unwatch, renew, reestablish, cancel.

use std::{collections::HashSet, sync::{Arc, MutexGuard, PoisonError}};

use anyhow::Result;
use veilid_core::{RecordKey, RoutingContext};

use crate::{
    helpers::sync::background_errors::report_nonfatal,
    veilid::core::{get_veilid_api, parse_record_key},
};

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

async fn open_and_watch(ctx: &RoutingContext, record_key: RecordKey) -> Result<()> {
    drop(ctx.open_dht_record(record_key.clone(), None).await?);
    if let Err(e) = ctx.watch_dht_values(record_key.clone(), None, None, None).await {
        if let Err(close_err) = ctx.close_dht_record(record_key).await {
            report_nonfatal(
                "chat.manager",
                "Failed to close DHT record after watch failure",
                close_err,
            );
        }
        return Err(e.into());
    }
    Ok(())
}

async fn cancel_and_close(ctx: &RoutingContext, record_key: RecordKey) {
    if let Err(e) = ctx.cancel_dht_watch(record_key.clone(), None).await {
        report_nonfatal("chat.manager", "Failed to cancel DHT watch", e);
    }
    if let Err(e) = ctx.close_dht_record(record_key).await {
        report_nonfatal("chat.manager", "Failed to close DHT record", e);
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
    let Ok(record_key) = parse_record_key(key) else {
        lock_manager().close(key);
        return;
    };

    if let Err(e) = open_and_watch(&ctx, record_key).await {
        report_nonfatal("chat.manager", "Failed to open/watch DHT values", e);
        lock_manager().close(key);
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
        && let Ok(record_key) = parse_record_key(key)
    {
        cancel_and_close(&ctx, record_key).await;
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
        if let Ok(record_key) = parse_record_key(key_str)
            && let Err(e) = open_and_watch(&ctx, record_key).await
        {
            report_nonfatal(
                "chat.manager",
                "Failed to re-open/re-watch DHT values",
                format!("{key_str}: {e}"),
            );
        }
    }

}

/// Renews an expired watch for a conversation record.
pub async fn renew_watch(key: &str) {
    let Ok(api) = get_veilid_api().await else {
        return;
    };
    let Ok(ctx) = api.routing_context() else { return };
    let Ok(record_key) = parse_record_key(key) else {
        return;
    };
    if let Err(e) = ctx
        .watch_dht_values(record_key, None, None, None)
        .await
    {
        report_nonfatal(
            "chat.manager",
            "Failed to renew DHT watch",
            format!("{key}: {e}"),
        );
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
            if let Ok(record_key) = parse_record_key(key_str) {
                cancel_and_close(&ctx, record_key).await;
            }
        }
    }

}
