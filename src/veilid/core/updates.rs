//! Veilid update callback and event processing loop.

use std::mem;
use tokio::sync::mpsc;
use veilid_core::VeilidUpdate;

use dioxus::logger::tracing::{debug, trace, warn};

use crate::{
    helpers::{network::NetworkStatus as AppNetworkStatus, spawn},
    sync::{orchestrator, queue as sync_queue},
    veilid::change_dispatcher,
    NETWORK_STATUS,
};

use crate::chat::{
    manager::{is_watched_conversation, reestablish_watches, renew_watch},
    signal::{handle_app_message, publish_local_route},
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
                    && is_watched_conversation(&key_str);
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

    // Wake background tasks that react to network changes (e.g. trainer)
    orchestrator::NETWORK_CHANGED.notify_waiters();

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
