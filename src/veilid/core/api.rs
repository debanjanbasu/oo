//! Veilid API singleton initialisation, platform-branched config, and shutdown.

use std::sync::{Arc, OnceLock};
use tokio::sync::{mpsc, OnceCell};
use veilid_core::{
    api_startup, VeilidAPI, VeilidAPIError::NotInitialized, VeilidAPIResult, VeilidConfig,
    VeilidConfigBlockStore, VeilidConfigProtectedStore, VeilidConfigTableStore, VeilidUpdate,
};

use crate::{
    helpers::spawn,
    sync::queue as sync_queue,
    veilid::{change_dispatcher, config},
};

use super::updates::{process_updates, update_callback};

pub(crate) static VEILID_API: OnceCell<VeilidAPI> = OnceCell::const_new();
pub(super) static UPDATE_SENDER: OnceLock<mpsc::Sender<VeilidUpdate>> = OnceLock::new();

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
