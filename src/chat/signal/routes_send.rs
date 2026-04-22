use std::{sync::Arc, time::Duration};

use anyhow::{Result, bail};
use dioxus::logger::tracing::warn;
use veilid_core::{KeyPair, RecordKey, Target};

use crate::{
    config,
    helpers::{async_utils::timeout, bounded_concurrency::map_bounded},
    storage::background_errors::report_nonfatal,
    user::ctx::UserCtx,
    veilid::core::{get_veilid_api, parse_record_key},
};

use super::routes_remote::{evict_routes_for_identity, resolve_peer_routes};
use crate::chat::signal::wire::PeerSignal;

async fn prepare_outbound_signal_for_sender(
    signal: &PeerSignal,
    sender_identity: &RecordKey,
    keypair: &KeyPair,
) -> Result<Vec<u8>> {
    if !signal.requires_sender_proof() || signal.has_sender_proof() {
        return Ok(signal.to_bytes());
    }
    if signal.sender_identity() != sender_identity {
        bail!("mismatched sender identity");
    }
    Ok(signal.with_sender_proof(keypair).await?.to_bytes())
}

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
    match prepare_outbound_signal_for_sender(signal, &sender_identity, keypair).await {
        Ok(message) => Some(message),
        Err(e) => {
            warn!(
                "Cannot send {} signal without a valid sender proof: {e}",
                signal.kind_name(),
            );
            None
        }
    }
}

pub async fn prepare_signal_bytes(signal: &PeerSignal) -> Option<Arc<Vec<u8>>> {
    prepare_outbound_signal(signal).await.map(Arc::new)
}

pub async fn send_signal_as(
    identity_key: &str,
    signal: &PeerSignal,
    sender_identity: &RecordKey,
    keypair: &KeyPair,
) -> bool {
    let message = match prepare_outbound_signal_for_sender(signal, sender_identity, keypair).await {
        Ok(message) => message,
        Err(e) => {
            warn!(
                "Cannot send {} signal with the requested sender identity: {e}",
                signal.kind_name(),
            );
            return false;
        }
    };
    send_prepared_signal(identity_key, Arc::new(message)).await
}

/// Sends a prepared signal directly to a peer via their private routes.
/// Fans out to all known device routes with bounded concurrency and a per-route timeout.
/// Returns `true` if delivered to at least one device.
pub async fn send_prepared_signal(identity_key: &str, message: Arc<Vec<u8>>) -> bool {
    let routes = resolve_peer_routes(identity_key).await;
    if routes.is_empty() {
        evict_routes_for_identity(identity_key).await;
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

    let identity_key: Arc<str> = Arc::from(identity_key);
    let rc = Arc::new(rc);
    let send_timeout = Duration::from_millis(config::route::SEND_TIMEOUT_MS);
    let (results, dropped) = map_bounded(routes, config::chat::MAX_SIGNAL_FANOUT, {
        let identity_key = Arc::clone(&identity_key);
        let message = Arc::clone(&message);
        let rc = Arc::clone(&rc);
        move |route_id| {
            let identity_key = Arc::clone(&identity_key);
            let message = Arc::clone(&message);
            let rc = Arc::clone(&rc);
            async move {
                let target = Target::RouteId(route_id);
                match timeout(
                    send_timeout,
                    rc.app_message(target, message.as_ref().clone()),
                )
                .await
                {
                    Ok(Ok(())) => true,
                    Ok(Err(e)) => {
                        warn!("Route send failed for {identity_key}: {e}");
                        false
                    }
                    Err(_) => {
                        warn!("Route send timed out for {identity_key}");
                        false
                    }
                }
            }
        }
    })
    .await;
    let any_ok = results.into_iter().any(|delivered| delivered);
    if dropped > 0 {
        report_nonfatal(
            "chat.signal",
            "Route send worker dropped before completion",
            format!("identity={identity_key}, dropped={dropped}"),
        );
    }

    if !any_ok {
        // All routes failed — evict cache so next attempt re-resolves from DHT.
        evict_routes_for_identity(identity_key.as_ref()).await;
    }
    any_ok
}

/// Sends a signal directly to a peer via their private routes.
/// Returns `true` if delivered to at least one device.
pub async fn send_signal(identity_key: &str, signal: &PeerSignal) -> bool {
    let Some(message) = prepare_signal_bytes(signal).await else {
        return false;
    };
    send_prepared_signal(identity_key, message).await
}
