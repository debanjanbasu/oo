use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
};

use anyhow::{Context, Result};
use dioxus::prelude::ReadableExt;
use tokio::sync::RwLock;
use veilid_core::{RecordKey, RouteBlob, RouteId, Target};

use crate::{
    USER,
    components::report_overlay_error,
    helpers::async_utils::now_epoch_millis,
    storage::background_errors::report_nonfatal,
    veilid::core::parse_record_key,
    veilid::{core::get_veilid_api, store, sync_manager},
};

use super::wire::PeerSignal;

/// Our own private route for receiving direct signals.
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
    let mut guard = local_route().write().await;
    if let Some(route) = guard.take()
        && let Ok(api) = get_veilid_api().await
    {
        let _ = api.release_private_route(route.route_id);
    }
}

/// Cached remote peer route, resolved lazily from DHT.
struct CachedRoute {
    route_id: RouteId,
    fetched_at: u64,
}

static ROUTE_CACHE: OnceLock<RwLock<HashMap<Arc<str>, CachedRoute>>> = OnceLock::new();

fn route_cache() -> &'static RwLock<HashMap<Arc<str>, CachedRoute>> {
    ROUTE_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Evict a cached route (on send failure or logout).
async fn evict_route(identity_key: &str) {
    let mut cache = route_cache().write().await;
    if let Some(old) = cache.remove(identity_key)
        && let Ok(api) = get_veilid_api().await
    {
        let _ = api.release_private_route(old.route_id);
    }
}

/// Clear all cached peer routes (on logout).
pub async fn clear_route_cache() {
    let mut cache = route_cache().write().await;
    if let Ok(api) = get_veilid_api().await {
        for (_, route) in cache.drain() {
            let _ = api.release_private_route(route.route_id);
        }
    }
}

/// Resolve a peer's route from DHT identity record subkey 8, with caching.
/// Returns `None` if the peer has no published route.
async fn resolve_peer_route(identity_key: &str) -> Option<RouteId> {
    let now = now_epoch_millis();

    {
        let cache = route_cache().read().await;
        if let Some(cached) = cache.get(identity_key)
            && now.saturating_sub(cached.fetched_at) < 300_000
        {
            return Some(cached.route_id.clone());
        }
    }

    let blob = load_route_from_dht(identity_key).await?;
    let api = get_veilid_api().await.ok()?;
    let route_id = api.import_remote_private_route(blob).ok()?;

    let replaced = route_cache().write().await.insert(
        Arc::from(identity_key),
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

    Some(route_id)
}

/// Subkey index for the route blob in the identity DHT record.
const SUBKEY_ROUTE: u32 = 8;

/// Writes the local route blob to the user's identity DHT record.
/// Called on attach/reconnect after creating a new private route.
async fn publish_route_to_dht(
    dht_key: RecordKey,
    keypair: Option<veilid_core::KeyPair>,
    blob: &[u8],
) -> Result<()> {
    let ts = now_epoch_millis();
    let mut payload = Vec::with_capacity(8 + blob.len());
    payload.extend_from_slice(&ts.to_le_bytes());
    payload.extend_from_slice(blob);

    sync_manager::with_record(dht_key, keypair, |key| async move {
        store::store_unencrypted(&key, SUBKEY_ROUTE, payload).await
    })
    .await
}

/// Loads a peer's route blob from their identity DHT record subkey 8.
///
/// Uses `sync_manager::with_record` to guarantee the record is closed even
/// if the read fails or the task is cancelled.
async fn load_route_from_dht(identity_key: &str) -> Option<Vec<u8>> {
    let key = parse_record_key(identity_key).ok()?;
    let now = now_epoch_millis();

    let data = sync_manager::with_record(key, None, |k| async move {
        let api = get_veilid_api().await?;
        let rc = api.routing_context()?;
        let value = rc
            .get_dht_value(k, SUBKEY_ROUTE, true)
            .await?
            .context("route subkey empty")?;
        Ok::<_, anyhow::Error>(value.data().to_vec())
    })
    .await
    .ok()?;

    if data.len() <= 8 {
        return None;
    }

    let ts_bytes: [u8; 8] = data[..8].try_into().ok()?;
    let ts = u64::from_le_bytes(ts_bytes);
    if now.saturating_sub(ts) > 600_000 {
        return None;
    }

    Some(data[8..].to_vec())
}

/// Sends a signal directly to a peer via their private route.
/// Returns `true` if delivered, `false` if no route or send failed.
pub async fn send_signal(identity_key: &str, signal: &PeerSignal) -> bool {
    let Some(route_id) = resolve_peer_route(identity_key).await else {
        return false;
    };

    let Ok(api) = get_veilid_api().await else {
        evict_route(identity_key).await;
        return false;
    };

    let Ok(rc) = api.routing_context() else {
        evict_route(identity_key).await;
        return false;
    };

    if rc
        .app_message(Target::RouteId(route_id), signal.to_bytes())
        .await
        .is_ok()
    {
        return true;
    }
    evict_route(identity_key).await;
    false
}

/// Creates a private route and publishes it to the user's identity DHT record.
pub async fn publish_local_route() {
    let Ok(blob) = create_local_route().await else {
        return;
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
