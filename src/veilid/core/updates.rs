//! Veilid update callback and event processing loop.

use std::{
    mem,
    sync::{Mutex, PoisonError},
};
use tokio::sync::mpsc;
use veilid_core::VeilidUpdate;

use dioxus::logger::tracing::{debug, info, warn};

use crate::{
    NETWORK_STATUS,
    chat::{
        manager::reestablish_watches,
        signal::{handle_app_message, handle_dead_routes, publish_local_route},
    },
    helpers::network::NetworkStatus as AppNetworkStatus,
    storage::background_errors::report_nonfatal,
    sync::{orchestrator, queue as sync_queue},
    veilid::change_dispatcher,
};

/// Clearable update sender — replaced on each Veilid init cycle.
static UPDATE_SENDER: Mutex<Option<mpsc::Sender<VeilidUpdate>>> = Mutex::new(None);

pub(super) fn update_callback(update: VeilidUpdate) {
    let mut guard = UPDATE_SENDER.lock().unwrap_or_else(PoisonError::into_inner);
    // Compute the send result while the immutable borrow of guard is live,
    // then drop it so we can mutate guard in the Closed arm below.
    let result = guard.as_ref().map(|sender| sender.try_send(update));
    match result {
        Some(Err(mpsc::error::TrySendError::Full(dropped))) => {
            report_nonfatal(
                "veilid.core.updates",
                "Veilid update channel full and dropped event",
                format!("{:?}", mem::discriminant(&dropped)),
            );
        }
        Some(Err(mpsc::error::TrySendError::Closed(_))) => {
            warn!("Veilid update channel closed, clearing sender");
            *guard = None;
        }
        _ => {}
    }
}

pub(super) async fn process_updates(
    mut receiver: mpsc::Receiver<VeilidUpdate>,
    sender: mpsc::Sender<VeilidUpdate>,
) {
    *UPDATE_SENDER.lock().unwrap_or_else(PoisonError::into_inner) = Some(sender);
    while let Some(update) = receiver.recv().await {
        match update {
            VeilidUpdate::AppMessage(msg) => {
                handle_app_message(msg.message(), msg.sender());
            }
            VeilidUpdate::Attachment(attachment) => handle_attachment(*attachment).await,
            VeilidUpdate::ValueChange(change) => {
                change_dispatcher::enqueue(*change);
            }
            VeilidUpdate::RouteChange(change) => {
                let dead = &change.dead_routes;
                let dead_remote = &change.dead_remote_routes;
                if !dead.is_empty() || !dead_remote.is_empty() {
                    debug!(
                        "RouteChange: {} dead local, {} dead remote",
                        dead.len(),
                        dead_remote.len()
                    );
                    handle_dead_routes(dead, dead_remote).await;
                }
            }
            VeilidUpdate::Network(net) => {
                info!(
                    started = net.started,
                    bps_down = net.bps_down.as_u64(),
                    bps_up = net.bps_up.as_u64(),
                    peers = net.peers.len(),
                    "Network state update"
                );
                // TODO: update NETWORK_STATUS signal here when network metrics are available
            }
            _ => {}
        }
    }
}

async fn handle_attachment(attachment: veilid_core::VeilidStateAttachment) {
    *NETWORK_STATUS.write() = AppNetworkStatus::from_attachment(&attachment);

    // Wake background tasks that react to network changes (e.g. trainer)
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
