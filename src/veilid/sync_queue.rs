//! Sync queue for offline-first synchronization operations.
//!
//! Maintains a drain-loop that batches pending operations from `TableDB`,
//! executes them against the DHT, and handles retry/failed-state transitions.
//! A background processor wakes on `Notify` to drain the queue whenever
//! new operations are enqueued or the network comes back online.

use std::{
    str::FromStr,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use anyhow::{anyhow, Context};
use dioxus::logger::tracing::{info, warn};
use tokio::sync::{Notify, OnceCell};
use veilid_core::{KeyPair, RecordKey, SharedSecret};

use crate::{
helpers::{
automerge::from_automerge,
sync_status::{refresh_sync_status, set_sync_in_progress},
},
models::{
chat::conversation::ConversationIndex,
pending_operation::{OpType, PendingOperation},
sync::SyncPointers,
totp::TotpTokenList,
user,
},
veilid::{dht_sync, pending_ops},
};

const BATCH_SIZE: usize = 10;

/// Resolves the DHT context needed for sync operations.
async fn resolve_dht_context(username: &str) -> anyhow::Result<(user::User, RecordKey, SharedSecret, KeyPair)> {
    let loaded_user = user::load_user(username).await?
        .ok_or_else(|| anyhow!("User not found: {username}"))?;

    if loaded_user.dht_key().is_empty() {
        return Err(anyhow!("User has no DHT key"));
    }

    let key = RecordKey::from_str(loaded_user.dht_key())
        .map_err(|e| anyhow!("Invalid DHT key: {e}"))?;

    let secret = user::dht_secret_for_username(username).await
        .context("No DHT secret available")?;

    let session = user::get_session_crypto(username);
    let keypair = session
        .as_ref()
        .map(|ctx| ctx.keypair.clone())
        .or_else(|| loaded_user.keypair.clone())
        .context("No keypair available")?;

    Ok((loaded_user, key, secret, keypair))
}

#[derive(Debug, Clone)]
pub struct SyncQueue {
    is_processing: Arc<AtomicBool>,
    notify: Arc<Notify>,
}

impl SyncQueue {
    pub fn new() -> Self {
        Self {
            is_processing: Arc::new(AtomicBool::new(false)),
            notify: Arc::new(Notify::new()),
        }
    }

    pub async fn process_queue(&self) {
        if self.is_processing.swap(true, Ordering::SeqCst) {
            return;
        }

        set_sync_in_progress(true);
        refresh_sync_status().await;

        'batch: loop {
            let ops = match pending_ops::peek_batch(BATCH_SIZE).await {
                Ok(o) if o.is_empty() => break,
                Ok(o) => o,
                Err(e) => {
                    warn!("Failed to peek pending operations: {e}");
                    break;
                }
            };

            for op in ops {
                match self.execute_operation(&op).await {
                    Ok(()) => {
                        let _ = pending_ops::remove(op.id).await;
                        info!("Sync operation completed: {:?} for {}", op.op_type, op.username);
                        continue 'batch;
                    }
                    Err(e) => {
                        warn!("Sync operation failed: {e}");
                        let _ = pending_ops::mark_failed(op.id, &e.to_string()).await;
                    }
                }
            }
            // Entire batch failed — stop to avoid tight retry loop
            break;
        }

        self.is_processing.store(false, Ordering::SeqCst);
        set_sync_in_progress(false);
        refresh_sync_status().await;
    }

    /// Wake the background processor to drain pending operations.
    pub fn notify_enqueue(&self) {
        self.notify.notify_one();
    }

    /// Spawn a background task that waits for notifications and processes the queue.
    pub fn start_background_processor(&self) {
        static STARTED: AtomicBool = AtomicBool::new(false);
        if STARTED.swap(true, Ordering::SeqCst) {
            return;
        }
        let queue = self.clone();
        dioxus::prelude::spawn(async move {
            loop {
                queue.notify.notified().await;
                queue.process_queue().await;
            }
        });
    }

    pub async fn execute_operation(&self, op: &PendingOperation) -> anyhow::Result<()> {
        match op.op_type {
            OpType::Profile => self.sync_profile(op).await,
            OpType::Security => self.sync_security(op).await,
            OpType::AppState => self.sync_app_state(op).await,
            OpType::Directory => self.sync_directory(op).await,
            OpType::Totp => self.sync_totp(op).await,
            OpType::Pointers => self.sync_pointers(op).await,
            OpType::Chat => self.sync_chat(op).await,
        }
    }

    async fn sync_profile(&self, op: &PendingOperation) -> anyhow::Result<()> {
        let (mut user, key, secret, keypair) = resolve_dht_context(&op.username).await?;
        user.keypair = Some(keypair);
        dht_sync::sync_profile(key, &user, &secret).await
    }

    async fn sync_security(&self, op: &PendingOperation) -> anyhow::Result<()> {
        let (mut user, key, secret, keypair) = resolve_dht_context(&op.username).await?;
        user.keypair = Some(keypair);
        dht_sync::sync_security(key, &user, &secret).await
    }

    #[allow(clippy::unused_async)]
    async fn sync_app_state(&self, op: &PendingOperation) -> anyhow::Result<()> {
        #[cfg(debug_assertions)]
        info!("App state sync not yet implemented for user {}", op.username);
        Ok(())
    }

    async fn sync_directory(&self, op: &PendingOperation) -> anyhow::Result<()> {
        let identity_key = RecordKey::from_str(
            &String::from_utf8(op.payload.clone()).context("Invalid directory payload")?
        ).map_err(|e| anyhow!("Invalid identity key: {e}"))?;
        dht_sync::create_directory_entry(&op.username, &identity_key).await
    }

    async fn sync_totp(&self, op: &PendingOperation) -> anyhow::Result<()> {
        let (_user, key, secret, keypair) = resolve_dht_context(&op.username).await?;
        let totp_key = dht_sync::resolve_totp_child_key(key, &secret, &keypair).await?;
        TotpTokenList::load(&op.username).await?.sync_to_dht(totp_key, keypair, &secret).await
    }

    async fn sync_pointers(&self, op: &PendingOperation) -> anyhow::Result<()> {
        let (_user, key, secret, keypair) = resolve_dht_context(&op.username).await?;
        dht_sync::sync_pointers_to_dht(
            key, &from_automerge::<SyncPointers>(&op.payload)?, Some(keypair), &secret,
        ).await
    }

    async fn sync_chat(&self, op: &PendingOperation) -> anyhow::Result<()> {
        let (_user, key, secret, keypair) = resolve_dht_context(&op.username).await?;

        // Resolve conversation child record key
        let conv_key = dht_sync::resolve_conversations_child_key(key, &secret, &keypair).await?;

        // Load conversation index from local and sync to DHT
let conv_index = ConversationIndex::load(&op.username).await?;
ConversationIndex::default().merge(&conv_index);
        conv_index
            .sync_to_dht(conv_key, keypair, &secret)
            .await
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
