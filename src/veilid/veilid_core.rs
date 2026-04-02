//! Veilid API lifecycle: singleton initialisation, platform-branched config,
//! and update callback processing.

use dioxus::logger::tracing::{debug, trace, warn};
use std::{
    mem,
    str::FromStr,
    sync::{Arc, OnceLock},
};
use tokio::sync::{mpsc, OnceCell};
use veilid_core::{
    api_startup, VeilidAPI, VeilidAPIError::NotInitialized, VeilidAPIResult, VeilidConfig,
    VeilidConfigBlockStore, VeilidConfigProtectedStore, VeilidConfigTableStore, VeilidUpdate,
    RecordKey, ValueSubkeyRangeSet,
};

use crate::{
    helpers::{network::NetworkStatus as AppNetworkStatus, spawn},
    veilid::{
        change_dispatcher,
        config,
        sync_queue,
        task_orchestrator::{self, NetworkStatus as OrchestratorNetworkStatus},
    },
    NETWORK_STATUS,
};

static VEILID_API: OnceCell<VeilidAPI> = OnceCell::const_new();
static UPDATE_SENDER: OnceLock<mpsc::Sender<VeilidUpdate>> = OnceLock::new();

fn create_config() -> VeilidConfig {
    let base_dir = config::get_base_dir();
    VeilidConfig {
        program_name: "oo".to_string(),
        namespace: "com.oo".to_string(),
        protected_store: VeilidConfigProtectedStore {
            #[cfg(debug_assertions)]
            always_use_insecure_storage: true,
            directory: format!("{base_dir}/protected_store"),
            ..Default::default()
        },
        block_store: VeilidConfigBlockStore {
            directory: format!("{base_dir}/block_store"),
            ..Default::default()
        },
        table_store: VeilidConfigTableStore {
            directory: format!("{base_dir}/table_store"),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn update_callback(update: VeilidUpdate) {
    if let Some(sender) = UPDATE_SENDER.get()
        && let Err(mpsc::error::TrySendError::Full(dropped)) = sender.try_send(update)
    {
        warn!(
            "Veilid update channel full (capacity 100) — dropped {:?}",
            mem::discriminant(&dropped)
        );
    }
}

async fn process_updates(mut receiver: mpsc::Receiver<VeilidUpdate>) {
    while let Some(update) = receiver.recv().await {
        match update {
            VeilidUpdate::AppMessage(msg) => trace!("Veilid message: {:?}", msg.message()),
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
                trace!("DHT value changed: key={}, subkeys={:?}", change.key, change.subkeys);
                change_dispatcher::enqueue(*change);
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

    let orchestrator = task_orchestrator::get_task_orchestrator().await;
    let mut state = orchestrator.get_system_state();
    state.network_status = net_status;
    orchestrator.update_system_state(state);

    if attachment.state.is_attached() && attachment.public_internet_ready {
        sync_queue::get_sync_queue().await.notify_enqueue();
        reestablish_watches().await;
    }

    debug!(
        "Veilid attachment: state={:?}, public_ready={}, local_ready={}",
        attachment.state, attachment.public_internet_ready, attachment.local_network_ready
    );
}

pub async fn get_veilid_api() -> VeilidAPIResult<&'static VeilidAPI> {
    VEILID_API
        .get_or_try_init(|| async {
            let (sender, receiver) = mpsc::channel(100);
            UPDATE_SENDER.set(sender).map_err(|_| NotInitialized)?;

            change_dispatcher::init();
            spawn(process_updates(receiver));

            let api = api_startup(Arc::new(update_callback), create_config()).await?;
            api.attach().await?;
            sync_queue::get_sync_queue().await;
            sync_queue::start_background_processor();

            Ok(api)
        })
        .await
}

pub async fn veilid_shutdown() -> VeilidAPIResult<()> {
    if let Some(api) = VEILID_API.get() {
        api.clone().shutdown().await;
        Ok(())
    } else {
        Err(NotInitialized)
    }
}

// ── Conversation record watching ─────────────────────────────────────────────

/// Watch a conversation record's subkey 0 for `ValueChange` notifications.
pub async fn watch_conversation(key: &str) {
    {
        let mut watched = crate::WATCHED_CONVERSATIONS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if watched.iter().any(|k| k == key) {
            return; // Already watching
        }
        watched.push(key.to_string());
    }

    if let Ok(api) = get_veilid_api().await
        && let Ok(ctx) = api.routing_context()
        && let Ok(record_key) = RecordKey::from_str(key)
    {
        if let Err(e) = ctx.open_dht_record(record_key.clone(), None).await {
            warn!("Failed to open DHT record for watching: {e}");
            return;
        }
        let subkeys = ValueSubkeyRangeSet::single(0);
        if let Err(e) = ctx.watch_dht_values(record_key.clone(), Some(subkeys), None, None).await {
            warn!("Failed to watch DHT values: {e}");
            if let Err(close_err) = ctx.close_dht_record(record_key).await {
                warn!("Failed to close DHT record after watch failure: {close_err}");
            }
        }
    }
}

    /// Stop watching a conversation record.
    pub async fn unwatch_conversation(key: &str) {
        crate::WATCHED_CONVERSATIONS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|k| k != key);

        if let Ok(api) = get_veilid_api().await
            && let Ok(ctx) = api.routing_context()
            && let Ok(record_key) = RecordKey::from_str(key)
        {
            let subkeys = ValueSubkeyRangeSet::single(0);
            if let Err(e) = ctx.cancel_dht_watch(record_key.clone(), Some(subkeys)).await {
                warn!("Failed to cancel DHT watch for {key}: {e}");
            }
            if let Err(e) = ctx.close_dht_record(record_key).await {
                warn!("Failed to close DHT record for {key}: {e}");
            }
        }
    }

/// Check if a record key string is in the watched conversations set.
pub fn is_watched_conversation(key: &str) -> bool {
    crate::WATCHED_CONVERSATIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .any(|k| k == key)
}

/// Re-establish DHT watches for all tracked conversations after network reattach.
///
/// Veilid drops active watches when the network detaches. This function
/// iterates `WATCHED_CONVERSATIONS` and re-issues `watch_dht_values` for each.
async fn reestablish_watches() {
    let keys: Vec<String> = crate::WATCHED_CONVERSATIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();

    if keys.is_empty() {
        return;
    }

    let Ok(api) = get_veilid_api().await else {
        return;
    };
    let Ok(ctx) = api.routing_context() else {
        return;
    };

    let subkeys = ValueSubkeyRangeSet::single(0);
    for key_str in &keys {
        if let Ok(record_key) = RecordKey::from_str(key_str) {
            if let Err(e) = ctx.open_dht_record(record_key.clone(), None).await {
                warn!("Failed to re-open DHT record {key_str}: {e}");
                continue;
            }
            if let Err(e) = ctx.watch_dht_values(record_key.clone(), Some(subkeys.clone()), None, None).await {
                warn!("Failed to re-watch DHT values {key_str}: {e}");
                if let Err(close_err) = ctx.close_dht_record(record_key).await {
                    warn!("Failed to close DHT record after re-watch failure: {close_err}");
                }
            }
        }
    }

    debug!("Re-established {} DHT watches after network reattach", keys.len());
}

/// Cancel all active DHT watches and clear the tracked set.
/// Called on logout to stop receiving updates for the previous user's conversations.
pub async fn cancel_all_watches() {
    let keys: Vec<String> = crate::WATCHED_CONVERSATIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .drain(..)
        .collect();

    if keys.is_empty() {
        return;
    }

    if let Ok(api) = get_veilid_api().await
        && let Ok(ctx) = api.routing_context()
    {
        let subkeys = ValueSubkeyRangeSet::single(0);
        for key_str in &keys {
            if let Ok(record_key) = RecordKey::from_str(key_str) {
                if let Err(e) = ctx.cancel_dht_watch(record_key.clone(), Some(subkeys.clone())).await {
                    warn!("Failed to cancel DHT watch: {e}");
                }
                if let Err(e) = ctx.close_dht_record(record_key).await {
                    warn!("Failed to close DHT record: {e}");
                }
            }
        }
    }

    debug!("Cancelled {} DHT watches on logout", keys.len());
}
