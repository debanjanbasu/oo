//! Conversation manager — tracks active (watched) conversations and
//! DHT watch lifecycle: watch, unwatch, renew, reestablish, cancel.

use std::{
    collections::HashMap,
    sync::{Arc, MutexGuard, PoisonError},
};

use anyhow::{Context, Result};
use veilid_core::{RecordKey, RoutingContext};

use crate::{
    session::epoch as session,
    storage::background_errors::report_nonfatal,
    veilid::core::{get_veilid_api, parse_record_key},
};

/// Per-key watch lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WatchState {
    Opening,
    Open,
    Closing,
}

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
    active: HashMap<Arc<str>, WatchState>,
}

impl ConversationManager {
    /// Returns the current state for a key, if tracked.
    fn state(&self, key: &str) -> Option<WatchState> {
        self.active.get(key).copied()
    }

    /// Sets the state for a key.
    fn set_state(&mut self, key: &str, state: WatchState) {
        self.active
            .entry(Arc::from(key))
            .and_modify(|s| *s = state)
            .or_insert(state);
    }

    /// Removes a key from tracking.
    fn remove(&mut self, key: &str) {
        self.active.remove(key);
    }

    /// Check if a conversation is active (`Opening` or `Open`).
    pub fn is_active(&self, key: &str) -> bool {
        matches!(
            self.state(key),
            Some(WatchState::Opening | WatchState::Open)
        )
    }

    /// Returns all active conversation keys (for reestablish/cancel).
    pub fn active_keys(&self) -> Vec<Arc<str>> {
        self.active
            .iter()
            .filter(|(_, s)| matches!(s, WatchState::Opening | WatchState::Open))
            .map(|(k, _)| Arc::clone(k))
            .collect()
    }
}

async fn open_and_watch(ctx: &RoutingContext, record_key: RecordKey) -> Result<()> {
    drop(ctx.open_dht_record(record_key.clone(), None).await?);
    if let Err(e) = ctx
        .watch_dht_values(record_key.clone(), None, None, None, None)
        .await
    {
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
    crate::nonfatal!("chat.manager", "Failed to cancel DHT watch", ctx.cancel_dht_watch(record_key.clone(), None).await);
    crate::nonfatal!("chat.manager", "Failed to close DHT record", ctx.close_dht_record(record_key).await);
}

async fn routing_context() -> Result<RoutingContext> {
    get_veilid_api()
        .await
        .context("Veilid API not available")?
        .routing_context()
        .context("Failed to create routing context")
}

// ── Watch lifecycle ─────────────────────────────────────────────────

async fn watch_conversation_inner(key: &str, guard: Option<&session::SessionGuard>) {
    if guard.is_some_and(|guard| !guard.is_current()) {
        return;
    }

    {
        let mut mgr = lock_manager();
        if mgr.state(key).is_some() {
            return; // already opening/open/closing
        }
        mgr.set_state(key, WatchState::Opening);
    }

    let ctx = match routing_context().await {
        Ok(ctx) => ctx,
        Err(e) => {
            report_nonfatal("chat.manager", "Failed to get routing context for watch", e);
            lock_manager().remove(key);
            return;
        }
    };
    if guard.is_some_and(|guard| !guard.is_current()) {
        lock_manager().remove(key);
        return;
    }

    let Ok(record_key) = parse_record_key(key) else {
        lock_manager().remove(key);
        return;
    };

    if let Err(e) = open_and_watch(&ctx, record_key).await {
        report_nonfatal("chat.manager", "Failed to open/watch DHT values", e);
        lock_manager().remove(key);
        return;
    }

    if guard.is_some_and(|guard| !guard.is_current()) {
        lock_manager().remove(key);
        match parse_record_key(key) {
            Ok(record_key) => cancel_and_close(&ctx, record_key).await,
            Err(e) => report_nonfatal("chat.manager", "Failed to parse own record key during cleanup", e),
        }
        return;
    }

    // Promote to Open, but if it became Closing during our await, cancel
    let should_cancel = {
        let mut mgr = lock_manager();
        if mgr.state(key) == Some(WatchState::Opening) {
            mgr.set_state(key, WatchState::Open);
            false
        } else {
            // Was closed/closing while we were opening
            mgr.remove(key);
            true
        }
    };
    if should_cancel && let Ok(rk) = parse_record_key(key) {
        cancel_and_close(&ctx, rk).await;
    }
}

/// Watch a conversation only if the caller's captured session is still current.
pub async fn watch_conversation_if_current(key: &str, guard: &session::SessionGuard) {
    watch_conversation_inner(key, Some(guard)).await;
}

/// Check if a record key string is an active watched conversation.
pub fn is_watched_conversation(key: &str) -> bool {
    lock_manager().is_active(key)
}

async fn unwatch_conversation_inner(key: &str, guard: Option<&session::SessionGuard>) {
    if guard.is_some_and(|guard| !guard.is_current()) {
        return;
    }

    let should_cancel = {
        let mut mgr = lock_manager();
        match mgr.state(key) {
            Some(WatchState::Open) => {
                mgr.remove(key);
                true
            }
            Some(WatchState::Opening) => {
                mgr.set_state(key, WatchState::Closing);
                false // the opening task will handle cancel
            }
            _ => {
                mgr.remove(key);
                false
            }
        }
    };

    if should_cancel
        && let Ok(ctx) = routing_context().await
        && let Ok(record_key) = parse_record_key(key)
    {
        if guard.is_some_and(|guard| !guard.is_current()) {
            return;
        }
        cancel_and_close(&ctx, record_key).await;
    }
}

/// Stop watching a conversation only if the caller's captured session is still current.
pub async fn unwatch_conversation_if_current(key: &str, guard: &session::SessionGuard) {
    unwatch_conversation_inner(key, Some(guard)).await;
}

/// Re-establish DHT watches for all tracked conversations after network reattach.
pub async fn reestablish_watches() {
    let guard = session::SessionGuard::capture();
    let keys = lock_manager().active_keys();

    if keys.is_empty() || !guard.is_current() {
        return;
    }

    let ctx = match routing_context().await {
        Ok(ctx) => ctx,
        Err(e) => {
            report_nonfatal("chat.manager", "Failed to get routing context for re-watch", e);
            return;
        }
    };
    if !guard.is_current() {
        return;
    }

    for key_str in &keys {
        if !guard.is_current() {
            return;
        }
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
    let guard = session::SessionGuard::capture();
    let ctx = match routing_context().await {
        Ok(ctx) => ctx,
        Err(e) => {
            report_nonfatal("chat.manager", "Failed to get routing context for renew", e);
            return;
        }
    };
    if !guard.is_current() {
        return;
    }
    let Ok(record_key) = parse_record_key(key) else {
        return;
    };
    if let Err(e) = ctx.watch_dht_values(record_key, None, None, None, None).await {
        report_nonfatal(
            "chat.manager",
            "Failed to renew DHT watch",
            format!("{key}: {e}"),
        );
    }
}

/// Cancel all active DHT watches and clear the tracked set.
pub async fn cancel_all_watches() {
    let keys = {
        let mut manager = lock_manager();
        manager.active.drain().map(|(k, _)| k).collect::<Vec<_>>()
    };

    if keys.is_empty() {
        return;
    }

    if let Ok(ctx) = routing_context().await {
        for key_str in &keys {
            match parse_record_key(key_str) {
                Ok(record_key) => cancel_and_close(&ctx, record_key).await,
                Err(e) => report_nonfatal("chat.manager", "Failed to parse own record key during cancel", e),
            }
        }
    }
}
