//! Veilid API lifecycle: singleton initialisation, platform-branched config,
//! and update callback processing.

#[cfg(debug_assertions)]
use dioxus::logger::tracing::info;
use std::{
    env,
    str::FromStr,
    sync::{Arc, OnceLock},
};
use tokio::sync::{mpsc, OnceCell};
use dioxus::prelude::spawn as dioxus_spawn;
use veilid_core::{
    api_startup, VeilidAPI, VeilidAPIError::NotInitialized, VeilidAPIResult, VeilidConfig,
    VeilidConfigBlockStore, VeilidConfigProtectedStore, VeilidConfigTableStore, VeilidUpdate,
    RecordKey, ValueSubkeyRangeSet,
};

use crate::{
    helpers::network::NetworkStatus as AppNetworkStatus,
    veilid::{
        dht_watcher,
        sync_queue,
        task_orchestrator::{self, NetworkStatus as OrchestratorNetworkStatus},
    },
    NETWORK_STATUS,
};

static VEILID_API: OnceCell<VeilidAPI> = OnceCell::const_new();
static UPDATE_SENDER: OnceLock<mpsc::Sender<VeilidUpdate>> = OnceLock::new();

fn create_config() -> VeilidConfig {
    #[cfg(target_arch = "wasm32")]
    let base_dir = ".veilid".to_string();
    #[cfg(not(target_arch = "wasm32"))]
    let base_dir = {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        {
            std::env::var("HOME")
                .map(|h| format!("{}/Documents/.veilid", h))
                .unwrap_or_else(|_| "./.veilid".to_string())
        }
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        {
            let project_name = "com.oo";
            #[cfg(target_os = "macos")]
            {
                std::env::var("APPDATA")
                    .or_else(|_| std::env::var("XDG_DATA_HOME"))
                    .or_else(|_| std::env::var("HOME"))
                    .map_or_else(
                        |_| "./.veilid".to_string(),
                        |p| format!("{p}/Library/Application Support/{project_name}/.veilid"),
                    )
            }
            #[cfg(not(target_os = "macos"))]
            {
                std::env::var("APPDATA")
                    .or_else(|_| std::env::var("XDG_DATA_HOME"))
                    .or_else(|_| std::env::var("HOME"))
                    .map_or_else(
                        |_| "./.veilid".to_string(),
                        |p| format!("{p}/.local/share/{project_name}/.veilid"),
                    )
            }
        }
    };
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
    if let Some(sender) = UPDATE_SENDER.get() {
        let _ = sender.try_send(update);
    }
}

async fn process_updates(mut receiver: mpsc::Receiver<VeilidUpdate>) {
    while let Some(update) = receiver.recv().await {
        match update {
            #[cfg(debug_assertions)]
            VeilidUpdate::AppMessage(msg) => info!("Veilid message: {:?}", msg.message()),
            #[cfg(debug_assertions)]
            VeilidUpdate::Network(msg) => {
                info!(
                    "Veilid network: peers {}, bytes/sec [{} up] [{} down]",
                    msg.peers.len(),
                    msg.bps_up,
                    msg.bps_down
                );
            }
            VeilidUpdate::Attachment(attachment) => {
                *NETWORK_STATUS.write() = AppNetworkStatus::from_attachment(&attachment);

                // Update task orchestrator system state
                {
                    let net_status = if attachment.state.is_attached() && attachment.public_internet_ready {
                        OrchestratorNetworkStatus::Excellent
                    } else if attachment.state.is_attached() {
                        OrchestratorNetworkStatus::Poor
                    } else {
                        OrchestratorNetworkStatus::Offline
                    };
                    let orchestrator = task_orchestrator::get_task_orchestrator().await;
                    let mut state = orchestrator.get_system_state();
                    state.network_status = net_status;
                    orchestrator.update_system_state(state);
                }

                if attachment.state.is_attached() && attachment.public_internet_ready {
                    sync_queue::get_sync_queue().await.notify_enqueue();
                }

                #[cfg(debug_assertions)]
                info!(
                    "Veilid attachment: state={:?}, public_ready={}, local_ready={}",
                    attachment.state, attachment.public_internet_ready, attachment.local_network_ready
                );
            }
        VeilidUpdate::ValueChange(change) => {
            #[cfg(debug_assertions)]
            info!("DHT value changed: key={}, subkeys={:?}", change.key, change.subkeys);

            let change = (*change).clone();
            dioxus_spawn(dht_watcher::handle_dht_change(change));
        }
            _ => {}
        }
    }
}

pub async fn get_veilid_api() -> VeilidAPIResult<&'static VeilidAPI> {
    VEILID_API
        .get_or_try_init(|| async {
            let (sender, receiver) = mpsc::channel(100);
            UPDATE_SENDER.set(sender).map_err(|_| NotInitialized)?;
            
            dioxus_spawn(process_updates(receiver));
            
            let api = api_startup(Arc::new(update_callback), create_config()).await?;
            api.attach().await?;
            sync_queue::get_sync_queue().await.start_background_processor();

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
    crate::WATCHED_CONVERSATIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(key.to_string());

    if let Ok(api) = get_veilid_api().await
        && let Ok(ctx) = api.routing_context()
        && let Ok(record_key) = RecordKey::from_str(key)
    {
        let subkeys = ValueSubkeyRangeSet::single(0);
        let _ = ctx.watch_dht_values(record_key, Some(subkeys), None, None).await;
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
        let _ = ctx.cancel_dht_watch(record_key, Some(subkeys)).await;
    }
}

/// Check if a record key string is in the watched conversations set.
pub fn is_watched_conversation(key: &str) -> bool {
    crate::WATCHED_CONVERSATIONS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains(&key.to_string())
}
