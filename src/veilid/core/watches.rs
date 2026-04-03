//! DHT watch lifecycle: watch, unwatch, renew, reestablish, and cancel.

use std::str::FromStr;
use dioxus::{logger::tracing::{debug, warn}, prelude::ReadableExt};
use veilid_core::{RecordKey, ValueSubkeyRangeSet};

use super::api::get_veilid_api;

/// Watch a conversation record's subkeys 0 (meta) and 1 (messages) for
/// `ValueChange` notifications.
pub async fn watch_conversation(key: &str) {
    {
        let mut watched = crate::WATCHED_CONVERSATIONS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !watched.insert(key.to_string()) {
            return; // Already watching
        }
    }

    if let Ok(api) = get_veilid_api().await
        && let Ok(ctx) = api.routing_context()
        && let Ok(record_key) = RecordKey::from_str(key)
    {
        if let Err(e) = ctx.open_dht_record(record_key.clone(), None).await {
            warn!("Failed to open DHT record for watching: {e}");
            crate::WATCHED_CONVERSATIONS
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(key);
            return;
        }
        let subkeys = ValueSubkeyRangeSet::single_range(0, 1);
        if let Err(e) = ctx.watch_dht_values(record_key.clone(), Some(subkeys), None, None).await {
            warn!("Failed to watch DHT values: {e}");
            crate::WATCHED_CONVERSATIONS
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(key);
            if let Err(close_err) = ctx.close_dht_record(record_key).await {
                warn!("Failed to close DHT record after watch failure: {close_err}");
            }
            return;
        }

        // Watch other members' feed records for the active conversation
        let my_dht_key = crate::USER
            .read()
            .as_ref()
            .map(|u| u.dht_key().to_string())
            .unwrap_or_default();
        if let Ok(roster) = crate::models::chat::manifest::ConversationRoster::load_local_roster(key.as_bytes()).await {
            for member in roster.active_members().filter(|m| !m.feed_key.is_empty() && m.identity_key != my_dht_key) {
                watch_feed(&ctx, &member.feed_key, key).await;
            }
        }
    }
}

/// Watch a single feed record and register it in `ACTIVE_FEED_WATCHES`.
pub async fn watch_feed(ctx: &veilid_core::RoutingContext, feed_key_str: &str, manifest_key: &str) {
    let Ok(feed_record_key) = RecordKey::from_str(feed_key_str) else {
        return;
    };
    if let Err(e) = ctx.open_dht_record(feed_record_key.clone(), None).await {
        warn!("Failed to open feed record for watching: {e}");
        return;
    }
    let feed_subkeys = ValueSubkeyRangeSet::single(0);
    if let Err(e) = ctx
        .watch_dht_values(feed_record_key.clone(), Some(feed_subkeys), None, None)
        .await
    {
        warn!("Failed to watch feed values: {e}");
        if let Err(close_err) = ctx.close_dht_record(feed_record_key).await {
            warn!("Failed to close feed record after watch failure: {close_err}");
        }
        return;
    }
    crate::ACTIVE_FEED_WATCHES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(feed_key_str.to_string(), manifest_key.to_string());
}

/// Check if a record key string is in the watched conversations set.
pub fn is_watched_conversation(key: &str) -> bool {
    crate::WATCHED_CONVERSATIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains(key)
}

/// Check if a record key is an actively watched feed.
pub fn is_watched_feed(key: &str) -> bool {
    crate::ACTIVE_FEED_WATCHES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains_key(key)
}

/// Stop watching a conversation manifest record and its associated feed records.
pub async fn unwatch_conversation(key: &str) {
    crate::WATCHED_CONVERSATIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(key);

    // Collect feed keys belonging to this manifest
    let feed_keys: Vec<String> = {
        let mut map = crate::ACTIVE_FEED_WATCHES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let keys: Vec<String> = map
            .iter()
            .filter(|(_, v)| v.as_str() == key)
            .map(|(k, _)| k.clone())
            .collect();
        for k in &keys {
            map.remove(k);
        }
        keys
    };

    if let Ok(api) = get_veilid_api().await
        && let Ok(ctx) = api.routing_context()
    {
        if let Ok(record_key) = RecordKey::from_str(key) {
            let subkeys = ValueSubkeyRangeSet::single_range(0, 1);
            if let Err(e) = ctx.cancel_dht_watch(record_key.clone(), Some(subkeys)).await {
                warn!("Failed to cancel DHT watch for {key}: {e}");
            }
            if let Err(e) = ctx.close_dht_record(record_key).await {
                warn!("Failed to close DHT record for {key}: {e}");
            }
        }

        let feed_subkeys = ValueSubkeyRangeSet::single(0);
        for feed_key_str in &feed_keys {
            if let Ok(feed_key) = RecordKey::from_str(feed_key_str) {
                if let Err(e) = ctx.cancel_dht_watch(feed_key.clone(), Some(feed_subkeys.clone())).await {
                    warn!("Failed to cancel feed watch for {feed_key_str}: {e}");
                }
                if let Err(e) = ctx.close_dht_record(feed_key).await {
                    warn!("Failed to close feed record for {feed_key_str}: {e}");
                }
            }
        }
    }
}

/// Re-establish DHT watches for all tracked conversations after network reattach.
///
/// Veilid drops active watches when the network detaches. This function
/// iterates `WATCHED_CONVERSATIONS` and re-issues `watch_dht_values` for each.
pub(super) async fn reestablish_watches() {
    let keys: Vec<String> = crate::WATCHED_CONVERSATIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .cloned()
        .collect();

    if keys.is_empty() {
        return;
    }

    let Ok(api) = get_veilid_api().await else {
        return;
    };
    let Ok(ctx) = api.routing_context() else {
        return;
    };

    let subkeys = ValueSubkeyRangeSet::single_range(0, 1);
    for key_str in &keys {
        if let Ok(record_key) = RecordKey::from_str(key_str) {
            if let Err(e) = ctx.open_dht_record(record_key.clone(), None).await {
                warn!("Failed to re-open DHT record {key_str}: {e}");
                continue;
            }
            if let Err(e) = ctx.watch_dht_values(record_key.clone(), Some(subkeys.clone()), None, None).await {
                warn!("Failed to re-watch DHT values {key_str}: {e}");
                if let Err(close_err) = ctx.close_dht_record(record_key).await {
                    warn!("Failed to close DHT record after re-watch failure: {close_err}");
                }
            }
        }
    }

    // Re-watch active feed records
    let feed_entries: Vec<(String, String)> = crate::ACTIVE_FEED_WATCHES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let feed_subkeys = ValueSubkeyRangeSet::single(0);
    for (feed_key_str, _) in &feed_entries {
        if let Ok(feed_key) = RecordKey::from_str(feed_key_str) {
            if let Err(e) = ctx.open_dht_record(feed_key.clone(), None).await {
                warn!("Failed to re-open feed record {feed_key_str}: {e}");
                continue;
            }
            if let Err(e) = ctx.watch_dht_values(feed_key.clone(), Some(feed_subkeys.clone()), None, None).await {
                warn!("Failed to re-watch feed {feed_key_str}: {e}");
                if let Err(close_err) = ctx.close_dht_record(feed_key).await {
                    warn!("Failed to close feed after re-watch failure: {close_err}");
                }
            }
        }
    }

    debug!("Re-established {} manifest + {} feed watches after reattach", keys.len(), feed_entries.len());
}

/// Renews an expired watch for a conversation record.
///
/// Called when `VeilidValueChange.count` reaches 0, indicating the watch has
/// expired. The record should already be open from the initial `watch_conversation`.
pub(super) async fn renew_watch(key: &str) {
    let Ok(api) = get_veilid_api().await else {
        return;
    };
    let Ok(ctx) = api.routing_context() else { return };
    let Ok(record_key) = RecordKey::from_str(key) else {
        return;
    };
    let subkeys = if is_watched_feed(key) {
        ValueSubkeyRangeSet::single(0)
    } else {
        ValueSubkeyRangeSet::single_range(0, 1)
    };
    match ctx
        .watch_dht_values(record_key, Some(subkeys), None, None)
        .await
    {
        Ok(_ts) => debug!("Renewed DHT watch for {key}"),
        Err(e) => warn!("Failed to renew watch for {key}: {e}"),
    }
}

/// Cancel all active DHT watches and clear the tracked set.
/// Called on logout to stop receiving updates for the previous user's conversations.
pub async fn cancel_all_watches() {
    let keys: Vec<String> = crate::WATCHED_CONVERSATIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .drain()
        .collect();

    let feed_keys: Vec<String> = crate::ACTIVE_FEED_WATCHES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .drain()
        .map(|(k, _)| k)
        .collect();

    if keys.is_empty() && feed_keys.is_empty() {
        return;
    }

    if let Ok(api) = get_veilid_api().await
        && let Ok(ctx) = api.routing_context()
    {
        let subkeys = ValueSubkeyRangeSet::single_range(0, 1);
        for key_str in &keys {
            if let Ok(record_key) = RecordKey::from_str(key_str) {
                if let Err(e) = ctx.cancel_dht_watch(record_key.clone(), Some(subkeys.clone())).await {
                    warn!("Failed to cancel DHT watch: {e}");
                }
                if let Err(e) = ctx.close_dht_record(record_key).await {
                    warn!("Failed to close DHT record: {e}");
                }
            }
        }

        let feed_subkeys = ValueSubkeyRangeSet::single(0);
        for feed_key_str in &feed_keys {
            if let Ok(feed_key) = RecordKey::from_str(feed_key_str) {
                if let Err(e) = ctx.cancel_dht_watch(feed_key.clone(), Some(feed_subkeys.clone())).await {
                    warn!("Failed to cancel feed watch: {e}");
                }
                if let Err(e) = ctx.close_dht_record(feed_key).await {
                    warn!("Failed to close feed record: {e}");
                }
            }
        }
    }

    debug!("Cancelled {} manifest + {} feed watches on logout", keys.len(), feed_keys.len());
}
