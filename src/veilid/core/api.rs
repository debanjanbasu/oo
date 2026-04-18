//! Veilid API singleton initialisation, platform-branched config, and shutdown.

use std::sync::Arc;
use tokio::sync::{Mutex, mpsc};
use veilid_core::{
    VeilidAPI, VeilidAPIError::NotInitialized, VeilidAPIResult, VeilidConfig,
    VeilidConfigBlockStore, VeilidConfigProtectedStore, VeilidConfigTableStore, api_startup,
};

use crate::{
    config::app::APP_ID,
    helpers::spawn,
    sync::queue as sync_queue,
    veilid::{change_dispatcher, config},
};

use super::updates::{process_updates, update_callback};

/// Clearable API singleton — reset on shutdown so Veilid can restart.
static VEILID_API: Mutex<Option<VeilidAPI>> = Mutex::const_new(None);

fn create_config() -> VeilidConfig {
    let base_dir = config::get_base_dir();
    VeilidConfig {
        program_name: "oo".to_string(),
        namespace: APP_ID.to_string(),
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

pub async fn get_veilid_api() -> VeilidAPIResult<VeilidAPI> {
    let mut guard = VEILID_API.lock().await;
    if let Some(ref api) = *guard {
        return Ok(api.clone());
    }

    let (sender, receiver) = mpsc::channel(1024);

    change_dispatcher::init();
    spawn(process_updates(receiver, sender.clone()));

    let api = api_startup(Arc::new(update_callback), create_config()).await?;
    api.attach().await?;
    sync_queue::get_sync_queue();
    sync_queue::start_background_processor();

    *guard = Some(api.clone());
    drop(guard);
    Ok(api)
}

pub async fn veilid_shutdown() -> VeilidAPIResult<()> {
    let api = {
        let mut guard = VEILID_API.lock().await;
        guard.take()
    };
    if let Some(api) = api {
        crate::veilid::store::clear_routing_context().await;
        api.shutdown().await;
        Ok(())
    } else {
        Err(NotInitialized)
    }
}
