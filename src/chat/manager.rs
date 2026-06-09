//! Conversation manager — tracks active (watched) conversations and
//! DHT watch lifecycle: watch, unwatch, renew, reestablish, cancel.

use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex, PoisonError, RwLockReadGuard, RwLockWriteGuard},
};

use anyhow::{Context, Result};
use dioxus::logger::tracing::debug;
use veilid_core::{DHTReportScope, RecordKey, RoutingContext, ValueSubkeyRangeSet};

use crate::{
    chat::{local_store, record, watcher},
    config,
    helpers::{async_utils::now_epoch_millis, bounded_concurrency::map_bounded, spawn},
    session::epoch as session,
    storage::background_errors::report_nonfatal,
    user::ctx::UserCtx,
    veilid::{
        core::{get_veilid_api, parse_record_key},
        store,
    },
};

/// Per-key watch lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WatchState {
    Opening,
    Open,
    Closing,
}

/// Dedup map: tracks last renewal initiation timestamp per record key.
/// Prevents renewal storms when multiple `count==0` events arrive in a burst.
static RENEWAL_DEDUP: LazyLock<Mutex<HashMap<Arc<str>, u64>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Minimum interval (ms) between renewal attempts for the same key.
const RENEWAL_DEDUP_INTERVAL_MS: u64 = 5000;

/// Acquires a read guard on `CONV_MANAGER`, recovering from poison.
fn read_manager() -> RwLockReadGuard<'static, ConversationManager> {
    crate::CONV_MANAGER
        .read()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Acquires a write guard on `CONV_MANAGER`, recovering from poison.
fn write_manager() -> RwLockWriteGuard<'static, ConversationManager> {
    crate::CONV_MANAGER
        .write()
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

async fn open_and_watch(
    ctx: &RoutingContext,
    record_key: RecordKey,
    subkeys: Option<ValueSubkeyRangeSet>,
) -> Result<()> {
    drop(ctx.open_dht_record(record_key.clone(), None).await?);
    if let Err(e) = ctx
        .watch_dht_values(record_key.clone(), subkeys, None, None, None)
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

/// Attempts to compute the remote-only subkey range for a conversation,
/// filtering out our own feed+page subkeys so Veilid does not echo our writes.
///
/// Returns `None` (watch all) if the local conversation hasn't been hydrated
/// yet or if the current user is not found in the roster.
async fn compute_remote_subkeys(key: &str) -> Option<ValueSubkeyRangeSet> {
    let ctx = UserCtx::try_current()?;
    let conv = local_store::load(key).await.ok()?;
    let member_index = conv
        .roster
        .members
        .iter()
        .position(|m| m.identity_key == *ctx.dht_key)?;
    Some(record::remote_member_subkeys(
        conv.roster.members.len(),
        member_index,
    ))
}

// ── Watch lifecycle ─────────────────────────────────────────────────

async fn watch_conversation_inner(key: &str, guard: Option<&session::SessionGuard>) {
    if guard.is_some_and(|guard| !guard.is_current()) {
        return;
    }

    {
        let mut mgr = write_manager();
        if mgr.state(key).is_some() {
            return; // already opening/open/closing
        }
        mgr.set_state(key, WatchState::Opening);
    }

    let ctx = match routing_context().await {
        Ok(ctx) => ctx,
        Err(e) => {
            report_nonfatal("chat.manager", "Failed to get routing context for watch", e);
            write_manager().remove(key);
            return;
        }
    };
    if guard.is_some_and(|guard| !guard.is_current()) {
        write_manager().remove(key);
        return;
    }

    let Ok(record_key) = parse_record_key(key) else {
        write_manager().remove(key);
        return;
    };

    if let Err(e) = open_and_watch(&ctx, record_key, compute_remote_subkeys(key).await).await {
        report_nonfatal("chat.manager", "Failed to open/watch DHT values", e);
        write_manager().remove(key);
        return;
    }

    if guard.is_some_and(|guard| !guard.is_current()) {
        write_manager().remove(key);
        match parse_record_key(key) {
            Ok(record_key) => cancel_and_close(&ctx, record_key).await,
            Err(e) => report_nonfatal("chat.manager", "Failed to parse own record key during cleanup", e),
        }
        return;
    }

    // Promote to Open, but if it became Closing during our await, cancel
    let should_cancel = {
        let mut mgr = write_manager();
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
    read_manager().is_active(key)
}

async fn unwatch_conversation_inner(key: &str, guard: Option<&session::SessionGuard>) {
    if guard.is_some_and(|guard| !guard.is_current()) {
        return;
    }

    let should_cancel = {
        let mut mgr = write_manager();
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
///
/// After re-registering each watch, inspects the DHT record to identify
/// subkeys where the network has newer data than our local copy, then
/// dispatches a targeted resync for only those subkeys (instead of
/// re-reading everything via force-resync).
pub async fn reestablish_watches() {
    let guard = session::SessionGuard::capture();
    let keys = read_manager().active_keys();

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

    let guard_clone = guard.clone();
    let (results, dropped) =
        map_bounded(keys, config::chat::MAX_REWATCH_CONCURRENCY, move |key_str| {
            let ctx = ctx.clone();
            let guard = guard_clone.clone();
            async move {
                if !guard.is_current() {
                    return None;
                }
                let Ok(record_key) = parse_record_key(&key_str) else {
                    return None;
                };
                let subkeys = compute_remote_subkeys(&key_str).await;
                if let Err(e) =
                    open_and_watch(&ctx, record_key.clone(), subkeys.clone()).await
                {
                    return Some(format!("{key_str}: {e}"));
                }

                // Selective resync: inspect the record to find which subkeys
                // have newer data on the network, then resync only those.
                selective_inspect_after_rewatch(record_key, subkeys, &key_str, &guard).await;

                None
            }
        })
        .await;

    for err_msg in results.into_iter().flatten() {
        report_nonfatal("chat.manager", "Failed to re-open/re-watch DHT values", err_msg);
    }
    if dropped > 0 {
        report_nonfatal(
            "chat.manager",
            "Watch re-registration workers dropped",
            format!("dropped={dropped}"),
        );
    }
}

/// After re-registering a watch, inspect the DHT record to discover which
/// subkeys have newer data on the network than our local copy, and dispatch
/// a targeted conversation change for only those subkeys.
///
/// This avoids the full-resync path that reads *every* subkey, which can be
/// expensive for conversations with many members.
async fn selective_inspect_after_rewatch(
    record_key: RecordKey,
    subkeys: Option<ValueSubkeyRangeSet>,
    key_str: &Arc<str>,
    guard: &session::SessionGuard,
) {
    if !guard.is_current() {
        return;
    }

    // SyncGet: lightweight read-only comparison of local vs network seq numbers.
    // Does not accept newer values — the handler pipeline will fetch them.
    let report = match store::inspect_record(record_key, subkeys, DHTReportScope::SyncGet).await {
        Ok(report) => report,
        Err(e) => {
            // Non-fatal: force-resync will eventually catch up if inspect fails.
            debug!("Inspect failed for {key_str}, relying on force-resync: {e}");
            return;
        }
    };

    let stale = report.newer_online_subkeys();
    if stale.is_empty() {
        debug!("No stale subkeys for {key_str} after rewatch");
        return;
    }

    debug!(
        "Selective resync for {key_str}: {} stale subkey(s) in {:?}",
        stale.len(),
        stale
    );

    let key = Arc::clone(key_str);
    let epoch = session::current_epoch();
    spawn(async move {
        watcher::handle_conversation_change(key, stale, epoch).await;
    });
}

/// Returns `true` if a renewal should proceed for the given key,
/// updating the last-renewal timestamp. Returns `false` if a renewal
/// was already initiated within `RENEWAL_DEDUP_INTERVAL_MS`.
pub fn should_renew(key: &Arc<str>) -> bool {
    let now = now_epoch_millis();
    let mut dedup = RENEWAL_DEDUP.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(&last) = dedup.get(key.as_ref())
        && now.saturating_sub(last) < RENEWAL_DEDUP_INTERVAL_MS
    {
        debug!("Skipping duplicate watch renewal for {key} (last {last}ms ago)");
        return false;
    }
    dedup.insert(Arc::clone(key), now);
    true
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
    let subkeys = compute_remote_subkeys(key).await;
    if let Err(e) = ctx.watch_dht_values(record_key, subkeys, None, None, None).await {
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
        let mut manager = write_manager();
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
