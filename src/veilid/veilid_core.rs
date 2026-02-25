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
    VeilidAPI,
    VeilidAPIError::NotInitialized,
    VeilidAPIResult, VeilidConfig, VeilidConfigBlockStore, VeilidConfigProtectedStore,
    VeilidConfigTableStore,
    VeilidUpdate::{self},
    api_startup,
};

/// Lazily-initialised singleton Veilid API handle.
static VEILID_API: tokio::sync::OnceCell<VeilidAPI> = tokio::sync::OnceCell::const_new();
/// Channel sender for Veilid update callbacks.
static UPDATE_SENDER: OnceLock<mpsc::Sender<VeilidUpdate>> = OnceLock::new();

/// Builds platform-specific Veilid config with appropriate storage directories.
///
/// - **WASM**: uses a relative `.veilid` path (browser storage).
/// - **iOS/Android**: `$HOME/Documents/.veilid`.
/// - **Desktop**: platform-conventional app-data path (e.g. `~/Library/Application Support/`).
fn create_config() -> VeilidConfig {
    // WASM: all paths are relative; Veilid's WASM layer handles them.
    #[cfg(target_arch = "wasm32")]
    let base_dir = ".veilid".to_string();
    // Native: resolve a platform-appropriate base directory.
    #[cfg(not(target_arch = "wasm32"))]
    let base_dir = {
        // Mobile: store under Documents for sandbox compatibility.
        #[cfg(any(target_os = "ios", target_os = "android"))]
        {
            env::var("HOME")
                .map(|h| format!("{}/Documents/.veilid", h))
                .unwrap_or_else(|_| "./.veilid".to_string())
        }
        // Desktop: prefer APPDATA (Windows) → XDG_DATA_HOME (Linux) → HOME/Library (macOS) → fallback.
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        {
            let project_name = "com.oo";
            env::var("APPDATA").map_or_else(
                |_| {
                    // Linux: use XDG_DATA_HOME or ~/.local/share
                    env::var("XDG_DATA_HOME").map_or_else(
                        |_| {
                            env::var("HOME").map_or_else(
                                |_| "./.veilid".to_string(),
                                |home| {
                                    #[cfg(target_os = "macos")]
                                    {
                                        format!(
                                            "{home}/Library/Application Support/{project_name}/.veilid",
                                        )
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

/// Forwards Veilid updates to the processing task via the mpsc channel.
fn update_callback(update: VeilidUpdate) {
    if let Some(sender) = UPDATE_SENDER.get() {
        let _ = sender.try_send(update);
    }
}

/// Drains the update channel, processing DHT value changes and logging in debug.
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
            VeilidUpdate::ValueChange(change) => {
                // DHT value changed on a watched record — trigger re-sync
                #[cfg(debug_assertions)]
                info!("DHT value changed: key={}, subkeys={:?}", change.key, change.subkeys);
                let _ = change; // consumed by sync layer when wired
            }
            _ => {}
        }
    }
}

/// Returns the lazily-initialized Veilid API, starting the node on first call.
///
/// On native targets the startup runs in a `tokio::spawn` to avoid blocking
/// the Dioxus event loop; on WASM it runs inline via `dioxus::prelude::spawn`.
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

/// Gracefully shuts down the Veilid node if it was started.
pub async fn veilid_shutdown() -> VeilidAPIResult<()> {
    if let Some(api) = VEILID_API.get() {
        api.clone().shutdown().await;
        Ok(())
    } else {
        Err(NotInitialized)
    }
}
