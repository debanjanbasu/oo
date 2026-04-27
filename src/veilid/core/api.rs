//! Veilid API singleton initialisation, platform-branched config, and shutdown.
//!
//! The lifecycle is split into two stages so local-first operations (`TableDB`,
//! `Crypto`) can proceed immediately without waiting for network attachment:
//!
//! 1. **`ensure_local_api()`** — calls `api_startup()` only. Provides access to
//!    `table_store()`, `crypto()`, `protected_store()` with zero network dependency.
//! 2. **`attach_network()`** — calls `api.attach()` to connect to the Veilid
//!    network and starts the background sync queue. May fail/retry without
//!    blocking local operations.
//!
//! `get_veilid_api()` remains for call sites that genuinely need network (DHT,
//! routing context, private routes, `app_message`). It ensures both stages complete.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use tokio::sync::Mutex;
use veilid_core::{
    VeilidAPI, VeilidAPIError::NotInitialized, VeilidAPIResult, VeilidConfig,
    VeilidConfigBlockStore, VeilidConfigProtectedStore, VeilidConfigTableStore, api_startup,
};

use super::updates::{clear_update_ingress, install_update_ingress, update_callback};
use crate::{
    config::app::APP_ID,
    sync::queue as sync_queue,
    veilid::{change_dispatcher, config},
};

/// Clearable API singleton — reset on shutdown so Veilid can restart.
static VEILID_API: Mutex<Option<VeilidAPI>> = Mutex::const_new(None);

/// Whether `attach()` has been called successfully on the current API instance.
static NETWORK_ATTACHED: AtomicBool = AtomicBool::new(false);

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

/// Initializes the Veilid API locally (`api_startup` only, no network attachment).
///
/// This provides access to `table_store()`, `crypto()`, and `protected_store()`
/// without requiring any network connectivity. Idempotent — subsequent calls
/// return the cached handle.
pub async fn ensure_local_api() -> VeilidAPIResult<VeilidAPI> {
    let mut guard = VEILID_API.lock().await;
    if let Some(ref api) = *guard {
        return Ok(api.clone());
    }

    change_dispatcher::init();
    install_update_ingress();

    let api = match api_startup(Arc::new(update_callback), create_config()).await {
        Ok(api) => api,
        Err(e) => {
            clear_update_ingress();
            return Err(e);
        }
    };

    *guard = Some(api.clone());
    drop(guard);
    Ok(api)
}

/// Attaches to the Veilid network and starts the background sync queue.
///
/// Requires `ensure_local_api()` to have succeeded first. Idempotent — returns
/// immediately if already attached.
pub async fn attach_network() -> VeilidAPIResult<()> {
    if NETWORK_ATTACHED.load(Ordering::Acquire) {
        return Ok(());
    }

    let api = ensure_local_api().await?;

    api.attach().await?;

    sync_queue::get_sync_queue();
    sync_queue::start_background_processor();

    NETWORK_ATTACHED.store(true, Ordering::Release);
    Ok(())
}

/// Returns a fully-initialized Veilid API with network attached.
///
/// Use this for operations that require network connectivity (DHT, routing
/// context, private routes, `app_message`/`app_call`). For local-only operations
/// (`TableDB`, `Crypto`), prefer `ensure_local_api()`.
pub async fn get_veilid_api() -> VeilidAPIResult<VeilidAPI> {
    let api = ensure_local_api().await?;
    if !NETWORK_ATTACHED.load(Ordering::Acquire) {
        attach_network().await?;
    }
    Ok(api)
}

pub async fn veilid_shutdown() -> VeilidAPIResult<()> {
    let api = {
        let mut guard = VEILID_API.lock().await;
        guard.take()
    };

    NETWORK_ATTACHED.store(false, Ordering::Release);
    clear_update_ingress();

    if let Some(api) = api {
        crate::veilid::store::clear_routing_context().await;
        api.shutdown().await;
        Ok(())
    } else {
        Err(NotInitialized)
    }
}
