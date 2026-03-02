//! Sync queue for managing offline-first synchronization operations.
//!
//! Processes pending operations from TableDB with retry logic and exponential backoff.
//! Failed operations after max retries move to dead-letter queue.

use std::{
    str::FromStr,
    sync::atomic::{AtomicBool, Ordering},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::anyhow;
use dioxus::logger::tracing::{info, warn};
#[cfg(target_arch = "wasm32")]
use gloo_timers::future::TimeoutFuture;
use tokio::sync::OnceCell;
use veilid_core::RecordKey;

use crate::{
    helpers::{
        automerge::from_automerge,
        sync_status::{refresh_sync_status, set_last_sync, set_sync_in_progress},
    },
    models::{
        pending_operation::{OpType, PendingOperation},
        sync::{SyncAppState, SyncProfile, SyncSecurity},
        totp::TotpTokenList,
        user,
    },
    veilid::{dht_sync, pending_ops::{self, max_retries}, task_orchestrator::{get_task_orchestrator}, sync_task::SyncTask},
};

const BATCH_SIZE: usize = 10;

fn backoff_duration(retry_count: u8) -> Duration {
    Duration::from_secs(2u64.pow(retry_count as u32).min(300))
}

#[derive(Debug, Clone)]
pub struct SyncQueue {
    is_processing: Arc<AtomicBool>,
}

impl SyncQueue {
    pub fn new() -> Self {
        Self {
            is_processing: Arc::new(AtomicBool::new(false)),
        }
    }

    pub async fn process_queue(&self) {
        if self.is_processing.swap(true, Ordering::SeqCst) {
            return;
        }

        set_sync_in_progress(true);
        refresh_sync_status().await;

        // Schedule all pending operations as individual tasks
        let ops = match pending_ops::peek_batch(BATCH_SIZE).await {
            Ok(o) => o,
            Err(e) => {
                warn!("Failed to peek pending operations: {e}");
                self.is_processing.store(false, Ordering::SeqCst);
                set_sync_in_progress(false);
                refresh_sync_status().await;
                return;
            }
        };

        if ops.is_empty() {
            self.is_processing.store(false, Ordering::SeqCst);
            set_sync_in_progress(false);
            refresh_sync_status().await;
            return;
        }

        let orchestrator = get_task_orchestrator().await;
        
        for op in ops {
            let sync_task = SyncTask::new(op.clone(), self.clone());
            let _task_id = orchestrator.schedule_task(sync_task).await;
        }

        self.is_processing.store(false, Ordering::SeqCst);
        set_sync_in_progress(false);
        refresh_sync_status().await;
    }

    pub async fn execute_operation(&self, op: &PendingOperation) -> anyhow::Result<()> {
        match op.op_type {
            OpType::Profile => self.sync_profile(op).await,
            OpType::Security => self.sync_security(op).await,
            OpType::AppState => self.sync_app_state(op).await,
            OpType::Directory => self.sync_directory(op).await,
            OpType::Totp => self.sync_totp(op).await,
        }
    }

    async fn sync_profile(&self, op: &PendingOperation) -> anyhow::Result<()> {
        let _profile: SyncProfile = from_automerge(&op.payload)?;

        let user = user::load_user(&op.username).await?
            .ok_or_else(|| anyhow!("User not found: {}", op.username))?;

        if user.dht_key().is_empty() {
            return Err(anyhow!("User has no DHT key"));
        }

        let key = RecordKey::from_str(user.dht_key())
            .map_err(|e| anyhow!("Invalid DHT key: {e}"))?;

        let secret = user::dht_secret_for_username(&op.username).await
            .ok_or_else(|| anyhow!("No DHT secret available"))?;

        let session = user::get_session_crypto(&op.username);
        let keypair = session
            .as_ref()
            .map(|ctx| ctx.keypair.clone())
            .or_else(|| user.keypair.clone())
            .ok_or_else(|| anyhow!("No keypair available"))?;

        let mut sync_user = user.clone();
        sync_user.keypair = Some(keypair);

        dht_sync::sync_profile(key, &sync_user, &secret).await
    }

    async fn sync_security(&self, op: &PendingOperation) -> anyhow::Result<()> {
        let _security: SyncSecurity = from_automerge(&op.payload)?;

        let user = user::load_user(&op.username).await?
            .ok_or_else(|| anyhow!("User not found: {}", op.username))?;

        if user.dht_key().is_empty() {
            return Err(anyhow!("User has no DHT key"));
        }

        let key = RecordKey::from_str(user.dht_key())
            .map_err(|e| anyhow!("Invalid DHT key: {e}"))?;

        let secret = user::dht_secret_for_username(&op.username).await
            .ok_or_else(|| anyhow!("No DHT secret available"))?;

        let session = user::get_session_crypto(&op.username);
        let keypair = session
            .as_ref()
            .map(|ctx| ctx.keypair.clone())
            .or_else(|| user.keypair.clone())
            .ok_or_else(|| anyhow!("No keypair available"))?;

        let mut sync_user = user.clone();
        sync_user.keypair = Some(keypair);

        dht_sync::sync_security(key, &sync_user, &secret).await
    }

    #[allow(clippy::unused_async)]
    async fn sync_app_state(&self, op: &PendingOperation) -> anyhow::Result<()> {
        let _app_state: SyncAppState = from_automerge(&op.payload)?;

        #[cfg(debug_assertions)]
        info!("App state sync not yet implemented for user {}", op.username);

        Ok(())
    }

    async fn sync_directory(&self, op: &PendingOperation) -> anyhow::Result<()> {
        let dht_key_str = String::from_utf8(op.payload.clone())
            .map_err(|e| anyhow!("Invalid directory payload: {e}"))?;
        let identity_key = RecordKey::from_str(&dht_key_str)
            .map_err(|e| anyhow!("Invalid identity key: {e}"))?;

        dht_sync::create_directory_entry(&op.username, &identity_key).await
    }

    async fn sync_totp(&self, op: &PendingOperation) -> anyhow::Result<()> {
        let _tokens: TotpTokenList = from_automerge(&op.payload)?;

        let user = user::load_user(&op.username).await?
            .ok_or_else(|| anyhow!("User not found: {}", op.username))?;

        if user.dht_key().is_empty() {
            return Err(anyhow!("User has no DHT key"));
        }

        let key = RecordKey::from_str(user.dht_key())
            .map_err(|e| anyhow!("Invalid DHT key: {e}"))?;

        let secret = user::dht_secret_for_username(&op.username).await
            .ok_or_else(|| anyhow!("No DHT secret available"))?;

        let session = user::get_session_crypto(&op.username);
        let keypair = session
            .as_ref()
            .map(|ctx| ctx.keypair.clone())
            .or_else(|| user.keypair.clone())
            .ok_or_else(|| anyhow!("No keypair available"))?;

        let token_list = TotpTokenList::load(&op.username).await?;
        token_list.sync_to_dht(key, keypair, &secret).await
    }
}

impl Default for SyncQueue {
    fn default() -> Self {
        Self::new()
    }
}

static SYNC_QUEUE: OnceCell<SyncQueue> = OnceCell::const_new();

pub async fn get_sync_queue() -> &'static SyncQueue {
    SYNC_QUEUE.get_or_init(|| async { SyncQueue::new() }).await
}
