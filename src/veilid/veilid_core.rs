//! Veilid API lifecycle: singleton initialisation, platform-branched config,
//! and update callback processing.

#[cfg(debug_assertions)]
use dioxus::logger::tracing::info;
use std::{
    env,
    sync::{Arc, OnceLock},
};
use tokio::sync::mpsc;
use veilid_core::{
    VeilidAPI, VeilidAPIError::NotInitialized, VeilidAPIResult, VeilidConfig, VeilidConfigBlockStore,
    VeilidConfigProtectedStore, VeilidConfigTableStore, VeilidUpdate, api_startup,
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

static VEILID_API: tokio::sync::OnceCell<VeilidAPI> = tokio::sync::OnceCell::const_new();
static UPDATE_SENDER: OnceLock<mpsc::Sender<VeilidUpdate>> = OnceLock::new();

fn create_config() -> VeilidConfig {
    #[cfg(target_arch = "wasm32")]
    let base_dir = ".veilid".to_string();
    #[cfg(not(target_arch = "wasm32"))]
    let base_dir = {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        {
            env::var("HOME")
                .map(|h| format!("{}/Documents/.veilid", h))
                .unwrap_or_else(|_| "./.veilid".to_string())
        }
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        {
            let project_name = "com.oo";
            env::var("APPDATA").map_or_else(
                |_| {
                    env::var("XDG_DATA_HOME").map_or_else(
                        |_| {
                            env::var("HOME").map_or_else(
                                |_| "./.veilid".to_string(),
                                |home| {
                                    #[cfg(target_os = "macos")]
                                    {
                                        format!("{home}/Library/Application Support/{project_name}/.veilid")
                                    }
                                    #[cfg(not(target_os = "macos"))]
                                    {
                                        format!("{home}/.local/share/{project_name}/.veilid")
                                    }
                                },
                            )
                        },
                        |xdg| format!("{xdg}/{project_name}/.veilid"),
                    )
                },
                |appdata| format!("{appdata}/{project_name}/.veilid"),
            )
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
            dioxus::prelude::spawn(async {
                Box::pin(dht_watcher::handle_dht_change(change)).await;
            });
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
            
            #[cfg(target_arch = "wasm32")]
            dioxus::prelude::spawn(process_updates(receiver));
            #[cfg(not(target_arch = "wasm32"))]
            tokio::spawn(process_updates(receiver));
            
            #[cfg(not(target_arch = "wasm32"))]
            let api = tokio::task::spawn(async move {
                let api = api_startup(Arc::new(update_callback), create_config()).await?;
                api.attach().await?;
                Ok::<VeilidAPI, veilid_core::VeilidAPIError>(api)
            })
            .await
            .map_err(|_| NotInitialized)??;
            #[cfg(target_arch = "wasm32")]
            let api = {
                let api = api_startup(Arc::new(update_callback), create_config()).await?;
                api.attach().await?;
                api
            };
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
