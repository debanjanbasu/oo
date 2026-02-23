#[cfg(debug_assertions)]
use dioxus::logger::tracing::info;
use std::sync::{Arc, OnceLock};
use tokio::sync::mpsc;
use veilid_core::{
    VeilidAPI,
    VeilidAPIError::NotInitialized,
    VeilidAPIResult, VeilidConfig, VeilidConfigBlockStore, VeilidConfigProtectedStore,
    VeilidConfigTableStore,
    VeilidUpdate::{self, AppMessage, Network},
    api_startup,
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
            std::env::var("HOME")
                .map(|h| format!("{}/Documents/.veilid", h))
                .unwrap_or_else(|_| "./.veilid".to_string())
        }
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        {
            let project_name = "com.oo";
            std::env::var("APPDATA").map_or_else(
                |_| {
                    std::env::var("HOME")
                            .map_or_else(
                                |_| "./.veilid".to_string(),
                                |home| {
                                    format!(
                                        "{home}/Library/Application Support/{project_name}/.veilid",
                                    )
                                },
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
        #[cfg(debug_assertions)]
        match update {
            AppMessage(msg) => info!("Veilid message: {:?}", msg.message()),
            Network(msg) => {
                info!(
                    "Veilid network: peers {}, bytes/sec [{} up] [{} down]",
                    msg.peers.len(),
                    msg.bps_up,
                    msg.bps_down
                )
            }
            _ => {}
        }
        #[cfg(not(debug_assertions))]
        drop(update);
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
