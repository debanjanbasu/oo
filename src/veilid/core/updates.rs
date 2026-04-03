//! Veilid update callback and event processing loop.

use std::mem;
use tokio::sync::mpsc;
use veilid_core::VeilidUpdate;

use dioxus::logger::tracing::{debug, trace, warn};

use crate::{
    helpers::{network::NetworkStatus as AppNetworkStatus, spawn},
    queue::{
        orchestrator::{self, NetworkStatus as OrchestratorNetworkStatus},
        sync_queue,
    },
    veilid::change_dispatcher,
    NETWORK_STATUS,
};

use super::{
    app_message::handle_app_message,
    invite::publish_local_route,
    watches::{is_watched_conversation, is_watched_feed, reestablish_watches, renew_watch},
};

pub(super) fn update_callback(update: VeilidUpdate) {
    if let Some(sender) = super::api::UPDATE_SENDER.get()
        && let Err(mpsc::error::TrySendError::Full(dropped)) = sender.try_send(update)
    {
        warn!(
            "Veilid update channel full (capacity 100) — dropped {:?}",
            mem::discriminant(&dropped)
        );
    }
}

pub(super) async fn process_updates(mut receiver: mpsc::Receiver<VeilidUpdate>) {
    while let Some(update) = receiver.recv().await {
        match update {
            VeilidUpdate::AppMessage(msg) => {
                handle_app_message(msg.message());
            }
            VeilidUpdate::Network(msg) => {
                trace!(
                    "Veilid network: peers {}, bytes/sec [{} up] [{} down]",
                    msg.peers.len(),
                    msg.bps_up,
                    msg.bps_down
                );
            }
            VeilidUpdate::Attachment(attachment) => handle_attachment(*attachment).await,
            VeilidUpdate::ValueChange(change) => {
                trace!("DHT value changed: key={}, subkeys={:?}, count={}", change.key, change.subkeys, change.count);
                let key_str = change.key.to_string();
                let needs_renewal = change.count == 0
                    && (is_watched_conversation(&key_str) || is_watched_feed(&key_str));
                let renew_key = if needs_renewal { Some(key_str) } else { None };
                change_dispatcher::enqueue(*change);
                if let Some(key) = renew_key {
                    spawn(async move {
                        renew_watch(&key).await;
                    });
                }
            }
            _ => {}
        }
    }
}

async fn handle_attachment(attachment: veilid_core::VeilidStateAttachment) {
    *NETWORK_STATUS.write() = AppNetworkStatus::from_attachment(&attachment);

    // Update task orchestrator system state
    let net_status = if attachment.state.is_attached() && attachment.public_internet_ready {
        OrchestratorNetworkStatus::Excellent
    } else if attachment.state.is_attached() {
        OrchestratorNetworkStatus::LocalOnly
    } else {
        OrchestratorNetworkStatus::Offline
    };

    let orchestrator = orchestrator::get_task_orchestrator().await;
    let mut state = orchestrator.get_system_state();
    state.network_status = net_status;
    orchestrator.update_system_state(state);

    if attachment.state.is_attached() && attachment.public_internet_ready {
        sync_queue::get_sync_queue().await.notify_enqueue();
        reestablish_watches().await;
        publish_local_route().await;
    }

    debug!(
        "Veilid attachment: state={:?}, public_ready={}, local_ready={}",
        attachment.state, attachment.public_internet_ready, attachment.local_network_ready
    );
}
