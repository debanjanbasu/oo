use std::{
    cmp::Reverse,
    collections::HashMap,
    sync::{Arc, OnceLock},
    time::Duration,
};

use anyhow::{Context, Result};
use dioxus::logger::tracing::{info, warn};
use dioxus::prelude::ReadableExt;
use tokio::sync::RwLock;
use veilid_core::{RecordKey, RouteBlob, RouteId, Target};

use crate::{
    USER,
    components::report_overlay_error,
    config,
    helpers::async_utils::{now_epoch_millis, timeout},
    platform::device_id::device_id,
    storage::background_errors::report_nonfatal,
    user::ctx::UserCtx,
    veilid::core::parse_record_key,
    veilid::{core::get_veilid_api, store, sync_manager},
};

use super::wire::PeerSignal;

// ── Local route ──────────────────────────────────────────────────────

struct LocalRoute {
    route_id: RouteId,
}

static LOCAL_ROUTE: OnceLock<RwLock<Option<LocalRoute>>> = OnceLock::new();

fn local_route() -> &'static RwLock<Option<LocalRoute>> {
    LOCAL_ROUTE.get_or_init(|| RwLock::new(None))
}

/// Creates a new private route and caches it. Called on attach/reconnect.
/// Returns the route blob for publishing to DHT.
async fn create_local_route() -> Result<Vec<u8>> {
    let api = get_veilid_api().await?;
    let mut guard = local_route().write().await;
    if let Some(old) = guard.take() {
        let _ = api.release_private_route(old.route_id);
    }
    let RouteBlob { route_id, blob } = api.new_private_route().await?;
    *guard = Some(LocalRoute { route_id });
    drop(guard);
    Ok(blob)
}

/// Releases the current private route (on shutdown/logout).
pub async fn release_local_route() {
    let old = local_route().write().await.take();
    if let Some(route) = old
        && let Ok(api) = get_veilid_api().await
    {
        let _ = api.release_private_route(route.route_id);
    }
}

// ── Multi-entry binary format ────────────────────────────────────────
//
// Subkey 8 stores a list of per-device route entries:
//   [entry_count: u32 LE]
//   for each entry:
//     [device_id_len: u16 LE][device_id bytes]
//     [timestamp: u64 LE]
//     [blob_len: u32 LE][blob bytes]

#[derive(Clone)]
struct RouteEntry {
    device_id: Arc<str>,
    timestamp: u64,
    blob: Vec<u8>,
}

fn encode_route_entries(entries: &[RouteEntry]) -> Vec<u8> {
    let count = entries.len();
    let cap: usize = 4 + entries
        .iter()
        .map(|e| 2 + e.device_id.len() + 8 + 4 + e.blob.len())
        .sum::<usize>();
    let mut buf = Vec::with_capacity(cap);
    #[expect(clippy::cast_possible_truncation)]
    buf.extend_from_slice(&(count as u32).to_le_bytes());
    for entry in entries {
        #[expect(clippy::cast_possible_truncation)]
        buf.extend_from_slice(&(entry.device_id.len() as u16).to_le_bytes());
        buf.extend_from_slice(entry.device_id.as_bytes());
        buf.extend_from_slice(&entry.timestamp.to_le_bytes());
        #[expect(clippy::cast_possible_truncation)]
        buf.extend_from_slice(&(entry.blob.len() as u32).to_le_bytes());
        buf.extend_from_slice(&entry.blob);
    }
    buf
}

fn decode_route_entries(data: &[u8], source: &str) -> Vec<RouteEntry> {
    let mut entries = Vec::new();
    if data.len() < 4 {
        return try_decode_legacy(data);
    }
    let count = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
    // Heuristic: if count is unreasonably large or the data seems like a
    // legacy single-entry blob, fall back to legacy decode.
    if count > config::route::MAX_ENTRIES || count == 0 {
        return try_decode_legacy(data);
    }
    let mut pos = 4;
    for _ in 0..count {
        if pos + 2 > data.len() {
            break;
        }
        let id_len = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
        pos += 2;
        if pos + id_len > data.len() {
            break;
        }
        let device_id = String::from_utf8_lossy(&data[pos..pos + id_len]);
        pos += id_len;
        if pos + 8 > data.len() {
            break;
        }
        let ts_bytes: [u8; 8] = data[pos..pos + 8].try_into().unwrap_or_default();
        let timestamp = u64::from_le_bytes(ts_bytes);
        pos += 8;
        if pos + 4 > data.len() {
            break;
        }
        let blob_len =
            u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        pos += 4;
        if pos + blob_len > data.len() {
            break;
        }
        entries.push(RouteEntry {
            device_id: Arc::from(device_id.as_ref()),
            timestamp,
            blob: data[pos..pos + blob_len].to_vec(),
        });
        pos += blob_len;
    }
    if entries.len() < count {
        report_nonfatal(
            "chat.signal",
            "Route entries truncated",
            format!(
                "source={source}: declared {count} but only decoded {} (blob {} bytes)",
                entries.len(),
                data.len()
            ),
        );
    }
    entries
}

/// Parse legacy format: `[timestamp: u64 LE][blob]` (pre-P1-37).
fn try_decode_legacy(data: &[u8]) -> Vec<RouteEntry> {
    if data.len() <= 8 {
        return Vec::new();
    }
    let ts_bytes: [u8; 8] = data[..8].try_into().unwrap_or_default();
    let timestamp = u64::from_le_bytes(ts_bytes);
    // Sanity: timestamp should be a plausible epoch-ms (> year 2020).
    if timestamp < 1_577_836_800_000 {
        return Vec::new();
    }
    vec![RouteEntry {
        device_id: Arc::from("legacy"),
        timestamp,
        blob: data[8..].to_vec(),
    }]
}

// ── Remote route cache (per-device) ──────────────────────────────────

struct CachedRoute {
    route_id: RouteId,
    fetched_at: u64,
}

/// Cache key: `"{identity_key}:{device_id}"` — one entry per remote device.
static ROUTE_CACHE: OnceLock<RwLock<HashMap<Arc<str>, CachedRoute>>> = OnceLock::new();

fn route_cache() -> &'static RwLock<HashMap<Arc<str>, CachedRoute>> {
    ROUTE_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

fn cache_key(identity_key: &str, device_id: &str) -> Arc<str> {
    let mut key = String::with_capacity(identity_key.len() + 1 + device_id.len());
    key.push_str(identity_key);
    key.push(':');
    key.push_str(device_id);
    Arc::from(key)
}

/// Handle dead local and remote routes reported by Veilid.
///
/// * Dead local routes: if our `LOCAL_ROUTE` died, republish a fresh one.
/// * Dead remote routes: scan `ROUTE_CACHE` and evict any entries whose
///   `route_id` matches a dead remote route.
pub async fn handle_dead_routes(dead: &[RouteId], dead_remote: &[RouteId]) {
    if !dead.is_empty() {
        let local_died = {
            let guard = local_route().read().await;
            guard.as_ref().is_some_and(|lr| dead.contains(&lr.route_id))
        };
        if local_died {
            info!("Local private route died, republishing");
            publish_local_route().await;
        }
    }

    if !dead_remote.is_empty() {
        let mut cache = route_cache().write().await;
        let mut evicted_count = 0usize;
        cache.retain(|_, v| {
            if dead_remote.contains(&v.route_id) {
                evicted_count += 1;
                false
            } else {
                true
            }
        });
        drop(cache);

        if let Ok(api) = get_veilid_api().await {
            for route_id in dead_remote {
                let _ = api.release_private_route(route_id.clone());
            }
        }

        if evicted_count > 0 {
            info!("Evicted {evicted_count} dead remote route(s) from cache");
        }
    }
}

/// Evict all cached routes for a given identity (all devices).
async fn evict_routes_for_identity(identity_key: &str) {
    let mut cache = route_cache().write().await;
    let prefix = {
        let mut p = String::with_capacity(identity_key.len() + 1);
        p.push_str(identity_key);
        p.push(':');
        p
    };
    let evicted = cache.drain_filter_compat(&prefix);
    drop(cache);

    if let Ok(api) = get_veilid_api().await {
        for (_, route) in &evicted {
            let _ = api.release_private_route(route.route_id.clone());
        }
    }
}

/// Clear all cached peer routes (on logout).
pub async fn clear_route_cache() {
    let drained: Vec<_> = route_cache().write().await.drain().collect();
    if let Ok(api) = get_veilid_api().await {
        for (_, route) in drained {
            let _ = api.release_private_route(route.route_id);
        }
    }
}

/// Compat shim: drain entries whose key starts with `prefix`.
trait DrainFilterCompat<V> {
    fn drain_filter_compat(&mut self, prefix: &str) -> Vec<(Arc<str>, V)>;
}

impl<V> DrainFilterCompat<V> for HashMap<Arc<str>, V> {
    fn drain_filter_compat(&mut self, prefix: &str) -> Vec<(Arc<str>, V)> {
        let keys: Vec<Arc<str>> = self
            .keys()
            .filter(|k| k.starts_with(prefix))
            .cloned()
            .collect();
        keys.into_iter()
            .filter_map(|k| self.remove_entry(k.as_ref()))
            .collect()
    }
}

// ── Resolve peer routes (multi-device) ───────────────────────────────

/// Resolve all non-stale routes for a peer identity from DHT subkey 8.
/// Returns imported `RouteId`s for each reachable device.
async fn resolve_peer_routes(identity_key: &str) -> Vec<RouteId> {
    let now = now_epoch_millis();
    let entries = load_routes_from_dht(identity_key).await;
    if entries.is_empty() {
        return Vec::new();
    }

    let Ok(api) = get_veilid_api().await else {
        return Vec::new();
    };

    let mut routes = Vec::with_capacity(entries.len());
    let mut cache = route_cache().write().await;
    let mut evicted_route_ids = Vec::new();
    cache.retain(|_, v| {
        if now.saturating_sub(v.fetched_at) < config::route::CACHE_TTL_MS {
            true
        } else {
            evicted_route_ids.push(v.route_id.clone());
            false
        }
    });

    for entry in &entries {
        let ck = cache_key(identity_key, &entry.device_id);

        // Use cached route if fresh enough.
        if let Some(cached) = cache.get(ck.as_ref())
            && now.saturating_sub(cached.fetched_at) < config::route::CACHE_TTL_MS
        {
            routes.push(cached.route_id.clone());
            continue;
        }

        // Import and cache.
        if let Ok(route_id) = api.import_remote_private_route(entry.blob.clone()) {
            let replaced = cache.insert(
                Arc::clone(&ck),
                CachedRoute {
                    route_id: route_id.clone(),
                    fetched_at: now,
                },
            );
            if let Some(old) = replaced
                && old.route_id != route_id
            {
                let _ = api.release_private_route(old.route_id);
            }
            routes.push(route_id);
        }
    }
    drop(cache);

    for route_id in evicted_route_ids {
        let _ = api.release_private_route(route_id);
    }

    routes
}

// ── DHT subkey 8 read/write ──────────────────────────────────────────

const SUBKEY_ROUTE: u32 = 8;

/// Read-modify-write: publish our device's route blob into the multi-entry
/// list stored in subkey 8. Prunes stale entries from other devices.
async fn publish_route_to_dht(
    dht_key: RecordKey,
    keypair: Option<veilid_core::KeyPair>,
    blob: &[u8],
) -> Result<()> {
    let now = now_epoch_millis();
    let dev_id = device_id().await?;

    sync_manager::with_record(dht_key, keypair, |key| async move {
        // Read existing entries.
        let existing = store::load_unencrypted(&key, SUBKEY_ROUTE, true)
            .await?
            .map_or_else(Vec::new, |data| decode_route_entries(&data, "self-publish"));

        // Build new list: keep fresh entries from other devices, replace ours.
        let mut entries: Vec<RouteEntry> = existing
            .into_iter()
            .filter(|e| {
                e.device_id.as_ref() != dev_id.as_ref()
                    && now.saturating_sub(e.timestamp) <= config::route::FRESHNESS_MS
            })
            .collect();

        // Enforce max entries (keep newest).
        if entries.len() >= config::route::MAX_ENTRIES - 1 {
            entries.sort_by_key(|e| Reverse(e.timestamp));
            entries.truncate(config::route::MAX_ENTRIES - 1);
        }

        entries.push(RouteEntry {
            device_id: dev_id,
            timestamp: now,
            blob: blob.to_vec(),
        });

        let payload = encode_route_entries(&entries);
        store::store_unencrypted(&key, SUBKEY_ROUTE, payload).await
    })
    .await
}

/// Load all non-stale route entries for a peer from DHT subkey 8.
async fn load_routes_from_dht(identity_key: &str) -> Vec<RouteEntry> {
    let Ok(key) = parse_record_key(identity_key) else {
        return Vec::new();
    };
    let now = now_epoch_millis();

    let data = sync_manager::with_record(key, None, |k| async move {
        store::load_unencrypted(&k, SUBKEY_ROUTE, true)
            .await?
            .context("route subkey empty")
    })
    .await;

    let Ok(data) = data else {
        return Vec::new();
    };

    decode_route_entries(&data, &format!("peer-load:{identity_key}"))
        .into_iter()
        .filter(|e| now.saturating_sub(e.timestamp) <= config::route::FRESHNESS_MS)
        .collect()
}

// ── Send signal (fan-out with fast-fail timeout) ─────────────────────

async fn prepare_outbound_signal(signal: &PeerSignal) -> Option<Vec<u8>> {
    if !signal.requires_sender_proof() || signal.has_sender_proof() {
        return Some(signal.to_bytes());
    }
    let Some(ctx) = UserCtx::try_current() else {
        warn!(
            "Cannot send {} signal without an active user context",
            signal.kind_name(),
        );
        return None;
    };
    let Some(keypair) = ctx.keypair.as_ref() else {
        warn!(
            "Cannot send {} signal without a local keypair",
            signal.kind_name(),
        );
        return None;
    };
    let Ok(sender_identity) = parse_record_key(ctx.dht_key.as_ref()) else {
        warn!(
            "Cannot send {} signal with an invalid local sender identity",
            signal.kind_name(),
        );
        return None;
    };
    if signal
        .sender_identity()
        .is_some_and(|candidate| candidate != &sender_identity)
    {
        warn!(
            "Cannot send {} signal with a mismatched sender identity",
            signal.kind_name(),
        );
        return None;
    }
    match signal.with_sender_proof(keypair).await {
        Ok(signal) => Some(signal.to_bytes()),
        Err(e) => {
            warn!(
                "Cannot send {} signal without a valid sender proof: {e}",
                signal.kind_name(),
            );
            None
        }
    }
}

/// Sends a signal directly to a peer via their private routes.
/// Fans out to all known device routes with a per-route timeout.
/// Returns `true` if delivered to at least one device.
pub async fn send_signal(identity_key: &str, signal: &PeerSignal) -> bool {
    let Some(message) = prepare_outbound_signal(signal).await else {
        return false;
    };
    let routes = resolve_peer_routes(identity_key).await;

    if routes.is_empty() {
        return false;
    }

    let Ok(api) = get_veilid_api().await else {
        evict_routes_for_identity(identity_key).await;
        return false;
    };

    let Ok(rc) = api.routing_context() else {
        evict_routes_for_identity(identity_key).await;
        return false;
    };

    let mut any_ok = false;
    let send_timeout = Duration::from_millis(config::route::SEND_TIMEOUT_MS);

    for route_id in routes {
        let target = Target::RouteId(route_id);
        let result = timeout(send_timeout, rc.app_message(target, message.clone())).await;
        match result {
            Ok(Ok(())) => {
                any_ok = true;
            }
            Ok(Err(e)) => {
                warn!("Route send failed for {identity_key}: {e}");
            }
            Err(_) => {
                warn!("Route send timed out for {identity_key}");
            }
        }
    }

    if !any_ok {
        // All routes failed — evict cache so next attempt re-resolves from DHT.
        evict_routes_for_identity(identity_key).await;
    }
    any_ok
}

/// Creates a private route and publishes it to the user's identity DHT record.
pub async fn publish_local_route() {
    let blob = match create_local_route().await {
        Ok(blob) => blob,
        Err(e) => {
            report_nonfatal("chat.signal", "Failed to create local private route", e);
            report_overlay_error(
                "chat.signal",
                "Could not create peer route. Realtime signals may be unavailable.",
            );
            return;
        }
    };

    let (dht_key, keypair) = {
        let guard = USER.read();
        let Some(user) = guard.as_ref() else {
            return;
        };
        if user.dht_key().is_empty() {
            return;
        }
        let Ok(key) = parse_record_key(user.dht_key()) else {
            return;
        };
        (key, user.runtime.keypair.clone())
    };

    if let Err(e) = publish_route_to_dht(dht_key, keypair, &blob).await {
        report_nonfatal("chat.signal", "Failed to publish route to DHT", e);
        report_overlay_error(
            "chat.signal",
            "Could not publish peer route. Realtime signals may be delayed.",
        );
    }
}
