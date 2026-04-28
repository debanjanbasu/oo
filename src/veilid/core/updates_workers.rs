use std::{future::Future, sync::atomic::{AtomicU64, Ordering::Relaxed}};

use dioxus::logger::tracing::{debug, info};
use tokio::sync::{
    mpsc,
    watch::{self, Receiver},
};
use veilid_core::{
    VeilidAppMessage, VeilidRouteChange, VeilidStateAttachment, VeilidStateConfig,
    VeilidStateNetwork,
};

use crate::{
    NETWORK_STATUS,
    chat::{
        manager::reestablish_watches,
        signal::{handle_app_message, handle_dead_routes, publish_local_route},
    },
    helpers::{network::NetworkStatus as AppNetworkStatus, spawn},
    sync::{orchestrator, queue as sync_queue},
};

fn shutdown_requested(
    shutdown_rx: &mut Receiver<bool>,
    changed: &Result<(), watch::error::RecvError>,
) -> bool {
    changed.is_err() || *shutdown_rx.borrow_and_update()
}

fn spawn_mpsc_worker<T, F, Fut>(
    mut receiver: mpsc::Receiver<T>,
    mut shutdown_rx: Receiver<bool>,
    mut on_item: F,
) where
    T: Send + 'static,
    F: FnMut(T) -> Fut + 'static,
    Fut: Future<Output = ()> + 'static,
{
    spawn(async move {
        loop {
            tokio::select! {
                changed = shutdown_rx.changed() => {
                    if shutdown_requested(&mut shutdown_rx, &changed) {
                        break;
                    }
                }
                maybe_item = receiver.recv() => {
                    let Some(item) = maybe_item else {
                        break;
                    };
                    on_item(item).await;
                }
            }
        }
    });
}

fn spawn_watch_worker<T, F, Fut>(
    mut receiver: watch::Receiver<Option<T>>,
    mut shutdown_rx: Receiver<bool>,
    mut on_update: F,
) where
    T: Clone + Send + 'static,
    F: FnMut(Option<T>) -> Fut + 'static,
    Fut: Future<Output = ()> + 'static,
{
    spawn(async move {
        loop {
            tokio::select! {
                changed = shutdown_rx.changed() => {
                    if shutdown_requested(&mut shutdown_rx, &changed) {
                        break;
                    }
                }
                changed = receiver.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    on_update(receiver.borrow_and_update().clone()).await;
                }
            }
        }
    });
}

pub(super) fn spawn_app_message_worker(
    receiver: mpsc::Receiver<VeilidAppMessage>,
    shutdown_rx: Receiver<bool>,
) {
    spawn_mpsc_worker(receiver, shutdown_rx, |message| async move {
        handle_app_message(message.message(), message.sender());
    });
}

pub(super) fn spawn_route_change_worker(
    receiver: mpsc::Receiver<VeilidRouteChange>,
    shutdown_rx: Receiver<bool>,
) {
    spawn_mpsc_worker(receiver, shutdown_rx, |change| async move {
        let dead = &change.dead_routes;
        let dead_remote = &change.dead_remote_routes;
        if !dead.is_empty() || !dead_remote.is_empty() {
            handle_dead_routes(dead, dead_remote).await;
        }
    });
}

pub(super) fn spawn_attachment_worker(
    receiver: watch::Receiver<Option<VeilidStateAttachment>>,
    shutdown_rx: Receiver<bool>,
) {
    spawn_watch_worker(receiver, shutdown_rx, |latest| async move {
        if let Some(attachment) = latest {
            handle_attachment(attachment).await;
        }
    });
}

pub(super) fn spawn_network_worker(
    receiver: watch::Receiver<Option<VeilidStateNetwork>>,
    shutdown_rx: Receiver<bool>,
) {
    spawn_watch_worker(receiver, shutdown_rx, |latest| async move {
        if let Some(network) = latest {
            handle_network(&network);
        }
    });
}

pub(super) fn spawn_config_worker(
    receiver: watch::Receiver<Option<VeilidStateConfig>>,
    shutdown_rx: Receiver<bool>,
) {
    spawn_watch_worker(receiver, shutdown_rx, |latest| async move {
        drop(latest);
    });
}

/// Last network snapshot for dedup (started + peer count).
static LAST_NETWORK_SNAPSHOT: AtomicU64 = AtomicU64::new(u64::MAX);

fn handle_network(network: &VeilidStateNetwork) {
    // Cheap change detection: only log when started or peer count changes.
    let peers = network.peers.len();
    let snapshot = (u64::from(network.started) << 32) | (peers as u64);

    let prev = LAST_NETWORK_SNAPSHOT.swap(snapshot, Relaxed);
    if prev == snapshot {
        return; // No meaningful change — skip log entirely.
    }

    if prev == u64::MAX {
        info!(
            "Network state: started={}, bps_down={}, bps_up={}, peers={peers}",
            network.started,
            network.bps_down.as_u64(),
            network.bps_up.as_u64(),
        );
    } else {
        debug!(
            "Network state: started={}, bps_down={}, bps_up={}, peers={peers}",
            network.started,
            network.bps_down.as_u64(),
            network.bps_up.as_u64(),
        );
    }
}

async fn handle_attachment(attachment: VeilidStateAttachment) {
    *NETWORK_STATUS.write() = AppNetworkStatus::from_attachment(&attachment);

    // Wake background tasks and startup retry waits that react to network changes.
    orchestrator::NETWORK_CHANGED.notify_waiters();

    if attachment.state.is_attached() && attachment.public_internet_ready {
        // Auto-retry dead-lettered ops on network reconnect (D6 fix).
        crate::nonfatal!("veilid.core.updates", "Failed to retry dead-lettered ops on reconnect", crate::sync::pending_ops::retry_all_dead_letters().await);
        // Retry conversations that failed to hydrate during pairing (D5 fix).
        crate::chat::record::retry_failed_hydrations().await;
        sync_queue::get_sync_queue().notify_enqueue();
        reestablish_watches().await;
        publish_local_route().await;
    }
}
