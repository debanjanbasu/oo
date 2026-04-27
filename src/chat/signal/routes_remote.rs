use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, OnceLock},
};

use dioxus::logger::tracing::info;
use tokio::sync::RwLock;
use veilid_core::RouteId;

use crate::{
    config, helpers::async_utils::now_epoch_millis,
    storage::background_errors::report_nonfatal, veilid::core::get_veilid_api,
};

use super::routes_dht::load_routes_from_dht;

struct CachedRoute {
    route_id: RouteId,
    fetched_at: u64,
}

type IdentityRouteCache = HashMap<Arc<str>, CachedRoute>;
type RouteCache = HashMap<Arc<str>, IdentityRouteCache>;

static ROUTE_CACHE: OnceLock<RwLock<RouteCache>> = OnceLock::new();

fn route_cache() -> &'static RwLock<RouteCache> {
    ROUTE_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

async fn release_route_ids(route_ids: Vec<RouteId>) {
    if route_ids.is_empty() {
        return;
    }
    match get_veilid_api().await {
        Ok(api) => {
            for route_id in route_ids {
                let _ = api.release_private_route(route_id);
            }
        }
        Err(e) => report_nonfatal(
            "chat.signal.routes",
            "Failed to get Veilid API for route release (routes may leak)",
            e,
        ),
    }
}

pub(super) async fn handle_dead_remote_routes(dead_remote: &[RouteId]) {
    if dead_remote.is_empty() {
        return;
    }

    let dead_remote: HashSet<_> = dead_remote.iter().cloned().collect();
    let mut evicted_route_ids = Vec::new();
    let mut evicted_count = 0usize;
    {
        let mut cache = route_cache().write().await;
        for device_cache in cache.values_mut() {
            let stale_devices: Vec<Arc<str>> = device_cache
                .iter()
                .filter(|(_, route)| dead_remote.contains(&route.route_id))
                .map(|(device_id, _)| Arc::clone(device_id))
                .collect();
            evicted_count += stale_devices.len();
            for device_id in stale_devices {
                if let Some(route) = device_cache.remove(device_id.as_ref()) {
                    evicted_route_ids.push(route.route_id);
                }
            }
        }
        cache.retain(|_, device_cache| !device_cache.is_empty());
    }

    release_route_ids(evicted_route_ids).await;

    if evicted_count > 0 {
        info!("Evicted {evicted_count} dead remote route(s) from cache");
    }
}

pub(super) async fn evict_routes_for_identity(identity_key: &str) {
    let route_ids = route_cache()
        .write()
        .await
        .remove(identity_key)
        .unwrap_or_default()
        .into_values()
        .map(|route| route.route_id)
        .collect();
    release_route_ids(route_ids).await;
}

pub async fn clear_route_cache() {
    let route_ids = route_cache()
        .write()
        .await
        .drain()
        .flat_map(|(_, routes)| routes.into_values().map(|route| route.route_id))
        .collect();
    release_route_ids(route_ids).await;
}

/// Resolve all non-stale routes for a peer identity from DHT subkey 8.
/// Returns imported `RouteId`s for each reachable device.
pub(super) async fn resolve_peer_routes(identity_key: &str) -> Vec<RouteId> {
    let now = now_epoch_millis();
    let entries = load_routes_from_dht(identity_key).await;
    if entries.is_empty() {
        return Vec::new();
    }

    let Ok(api) = get_veilid_api().await else {
        return Vec::new();
    };

    let mut routes = Vec::with_capacity(entries.len());
    let mut evicted_route_ids = Vec::new();
    {
        let mut cache = route_cache().write().await;
        let remove_identity = {
            let identity_routes = cache.entry(Arc::from(identity_key)).or_default();
            let mut live_devices = HashSet::with_capacity(entries.len());

            for entry in entries {
                live_devices.insert(Arc::clone(&entry.device_id));

                if let Some(cached) = identity_routes.get(entry.device_id.as_ref()) {
                    if now.saturating_sub(cached.fetched_at) < config::route::CACHE_TTL_MS {
                        routes.push(cached.route_id.clone());
                        continue;
                    }
                    if let Some(stale) = identity_routes.remove(entry.device_id.as_ref()) {
                        evicted_route_ids.push(stale.route_id);
                    }
                }

                match api.import_remote_private_route(entry.blob.clone()) {
                    Ok(route_id) => {
                        let replaced = identity_routes.insert(
                            Arc::clone(&entry.device_id),
                            CachedRoute {
                                route_id: route_id.clone(),
                                fetched_at: now,
                            },
                        );
                        if let Some(old) = replaced
                            && old.route_id != route_id
                        {
                            evicted_route_ids.push(old.route_id);
                        }
                        routes.push(route_id);
                    }
                    Err(e) => report_nonfatal(
                        "chat.signal.routes",
                        "Failed to import remote private route (stale or corrupt blob)",
                        e,
                    ),
                }
            }

            let stale_devices: Vec<Arc<str>> = identity_routes
                .iter()
                .filter(|(device_id, route)| {
                    !live_devices.contains(*device_id)
                        || now.saturating_sub(route.fetched_at) >= config::route::CACHE_TTL_MS
                })
                .map(|(device_id, _)| Arc::clone(device_id))
                .collect();
            for device_id in stale_devices {
                if let Some(stale) = identity_routes.remove(device_id.as_ref()) {
                    evicted_route_ids.push(stale.route_id);
                }
            }
            identity_routes.is_empty()
        };
        if remove_identity {
            cache.remove(identity_key);
        }
    }

    release_route_ids(evicted_route_ids).await;

    routes
}
