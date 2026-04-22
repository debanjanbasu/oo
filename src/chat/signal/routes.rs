use std::sync::OnceLock;

use anyhow::Result;
use dioxus::logger::tracing::info;
use dioxus::prelude::ReadableExt;
use tokio::sync::RwLock;
use veilid_core::{RouteBlob, RouteId};

use crate::{
    USER,
    components::report_overlay_error,
    storage::background_errors::report_nonfatal,
    veilid::core::{get_veilid_api, parse_record_key},
};

#[path = "routes_dht.rs"]
mod routes_dht;
#[path = "routes_remote.rs"]
mod routes_remote;
#[path = "routes_send.rs"]
mod routes_send;

pub use routes_remote::clear_route_cache;
pub use routes_send::{prepare_signal_bytes, send_prepared_signal, send_signal, send_signal_as};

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

/// Handle dead local and remote routes reported by Veilid.
///
/// * Dead local routes: if our `LOCAL_ROUTE` died, republish a fresh one.
/// * Dead remote routes: evict matching cached device routes.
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

    routes_remote::handle_dead_remote_routes(dead_remote).await;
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

    if let Err(e) = routes_dht::publish_route_to_dht(dht_key, keypair, &blob).await {
        report_nonfatal("chat.signal", "Failed to publish route to DHT", e);
        report_overlay_error(
            "chat.signal",
            "Could not publish peer route. Realtime signals may be delayed.",
        );
    }
}
