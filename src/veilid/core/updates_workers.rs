use dioxus::logger::tracing::info;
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
    storage::background_errors::report_nonfatal,
    sync::{orchestrator, queue as sync_queue},
};

pub(super) fn spawn_app_message_worker(
    mut receiver: mpsc::Receiver<VeilidAppMessage>,
    mut shutdown_rx: Receiver<bool>,
) {
    spawn(async move {
        loop {
            tokio::select! {
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow_and_update() {
                        break;
                    }
                }
                maybe_message = receiver.recv() => {
                    let Some(message) = maybe_message else {
                        break;
                    };
                    handle_app_message(message.message(), message.sender());
                }
            }
        }
    });
}

pub(super) fn spawn_route_change_worker(
    mut receiver: mpsc::Receiver<VeilidRouteChange>,
    mut shutdown_rx: Receiver<bool>,
) {
    spawn(async move {
        loop {
            tokio::select! {
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow_and_update() {
                        break;
                    }
                }
                maybe_change = receiver.recv() => {
                    let Some(change) = maybe_change else {
                        break;
                    };
                    let dead = &change.dead_routes;
                    let dead_remote = &change.dead_remote_routes;
                    if !dead.is_empty() || !dead_remote.is_empty() {
                        handle_dead_routes(dead, dead_remote).await;
                    }
                }
            }
        }
    });
}

pub(super) fn spawn_attachment_worker(
    mut receiver: watch::Receiver<Option<VeilidStateAttachment>>,
    mut shutdown_rx: Receiver<bool>,
) {
    spawn(async move {
        loop {
            tokio::select! {
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow_and_update() {
                        break;
                    }
                }
                changed = receiver.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    let latest = receiver.borrow_and_update().clone();
                    if let Some(attachment) = latest {
                        handle_attachment(attachment).await;
                    }
                }
            }
        }
    });
}

pub(super) fn spawn_network_worker(
    mut receiver: watch::Receiver<Option<VeilidStateNetwork>>,
    mut shutdown_rx: Receiver<bool>,
) {
    spawn(async move {
        loop {
            tokio::select! {
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow_and_update() {
                        break;
                    }
                }
                changed = receiver.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    let latest = receiver.borrow_and_update().clone();
                    if let Some(network) = latest {
                        handle_network(&network);
                    }
                }
            }
        }
    });
}

pub(super) fn spawn_config_worker(
    mut receiver: watch::Receiver<Option<VeilidStateConfig>>,
    mut shutdown_rx: Receiver<bool>,
) {
    spawn(async move {
        loop {
            tokio::select! {
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow_and_update() {
                        break;
                    }
                }
                changed = receiver.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    drop(receiver.borrow_and_update().clone());
                }
            }
        }
    });
}

fn handle_network(network: &VeilidStateNetwork) {
    info!(
        "Network state update: started={}, bps_down={}, bps_up={}, peers={}",
        network.started,
        network.bps_down.as_u64(),
        network.bps_up.as_u64(),
        network.peers.len(),
    );
}

async fn handle_attachment(attachment: VeilidStateAttachment) {
    *NETWORK_STATUS.write() = AppNetworkStatus::from_attachment(&attachment);

    // Wake background tasks and startup retry waits that react to network changes.
    orchestrator::NETWORK_CHANGED.notify_waiters();

    if attachment.state.is_attached() && attachment.public_internet_ready {
        // Auto-retry dead-lettered ops on network reconnect (D6 fix).
        if let Err(e) = crate::sync::pending_ops::retry_all_dead_letters().await {
            report_nonfatal(
                "veilid.core.updates",
                "Failed to retry dead-lettered ops on reconnect",
                e,
            );
        }
        // Retry conversations that failed to hydrate during pairing (D5 fix).
        crate::chat::record::retry_failed_hydrations().await;
        sync_queue::get_sync_queue().notify_enqueue();
        reestablish_watches().await;
        publish_local_route().await;
    }
}
