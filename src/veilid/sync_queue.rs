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
use dioxus::prelude::spawn as dioxus_spawn;
use tokio::sync::{Notify, OnceCell};
use veilid_core::RecordKey;

use crate::{
    helpers::{
        automerge::from_automerge,
        sync::store_trait::DhtSyncableChild,
        sync_status::{refresh_sync_status, set_sync_in_progress},
    },
    models::{
        chat::{contact::ContactList, conversation::ConversationIndex},
        pending_operation::{OpType, PendingOperation},
        sync::SyncPointers,
        totp::TotpTokenList,
    },
    veilid::{dht_context::DhtContext, dht_sync, pending_ops},
};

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

        let now = crate::helpers::async_utils::now_epoch_millis();

        while let Ok(Some(mut op)) = pending_ops::next_op().await {
            if op.scheduled_at > now {
                break;
            }

            if let Err(e) = self.execute_operation(&op).await {
                warn!("Sync operation failed for {}: {e}", op.username);
                let _ = pending_ops::mark_failed(op.id, &e.to_string()).await;
                
                op.attempts += 1;
                let delay = (2u64.pow(op.attempts.min(10)) * 1000).min(3_600_000);
                op.scheduled_at = now + delay;
                op.last_error = e.to_string();
                let _ = pending_ops::update_op(op).await;
                break;
            }

            let _ = pending_ops::remove(op.id).await;
            info!("Sync operation completed: {:?} for {}", op.op_type, op.username);
        }

        self.is_processing.store(false, Ordering::SeqCst);
        set_sync_in_progress(false);
        refresh_sync_status().await;
    }

    pub fn notify_enqueue(&self) {
        self.notify.notify_one();
    }

    pub fn start_background_processor(&self) {
        static STARTED: AtomicBool = AtomicBool::new(false);
        if STARTED.swap(true, Ordering::SeqCst) {
            return;
        }
        let queue = self.clone();
        dioxus_spawn(async move {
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
            OpType::AppState => Ok(()),
            OpType::Directory => self.sync_directory(op).await,
            OpType::Pointers => self.sync_pointers(op).await,
            OpType::Totp => self.sync_child::<TotpTokenList>(op).await,
            OpType::Chat => self.sync_child::<ConversationIndex>(op).await,
            OpType::ChatContacts => self.sync_child::<ContactList>(op).await,
        }
    }

    async fn sync_profile(&self, op: &PendingOperation) -> anyhow::Result<()> {
        let mut ctx = DhtContext::for_user(&op.username).await?;
        ctx.user.keypair = Some(ctx.keypair.clone());
        dht_sync::sync_profile(ctx.key, &ctx.user, &ctx.secret).await
    }

    async fn sync_security(&self, op: &PendingOperation) -> anyhow::Result<()> {
        let mut ctx = DhtContext::for_user(&op.username).await?;
        ctx.user.keypair = Some(ctx.keypair.clone());
        dht_sync::sync_security(ctx.key, &ctx.user, &ctx.secret).await
    }

    async fn sync_directory(&self, op: &PendingOperation) -> anyhow::Result<()> {
        let identity_key = RecordKey::from_str(
            &String::from_utf8(op.payload.to_vec()).context("Invalid directory payload")?
        ).map_err(|e| anyhow!("Invalid identity key: {e}"))?;
        dht_sync::create_directory_entry(&op.username, &identity_key).await
    }

    async fn sync_pointers(&self, op: &PendingOperation) -> anyhow::Result<()> {
        let ctx = DhtContext::for_user(&op.username).await?;
        let existing = ctx.fetch_bytes(4, Some(crate::veilid::compression::CompressionDomain::Structured)).await?;
        let pointers = from_automerge::<SyncPointers>(&op.payload)?;
        let bytes = crate::helpers::automerge::reconcile_to_automerge(existing.as_deref(), &pointers)?;
        ctx.store_bytes(4, &bytes, Some(crate::veilid::compression::CompressionDomain::Structured)).await
    }

    async fn sync_child<T: DhtSyncableChild>(
        &self,
        op: &PendingOperation,
    ) -> anyhow::Result<()> {
        let ctx = DhtContext::for_user(&op.username).await?;
        let child_key = dht_sync::resolve_child_key_for::<T>(
            ctx.key, &ctx.secret, &ctx.keypair,
        ).await?;
        T::load_local(op.username.as_bytes()).await?
            .sync_to_dht(child_key, ctx.keypair, &ctx.secret).await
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

pub fn notify_sync() {
    dioxus_spawn(async move {
        if let Some(queue) = SYNC_QUEUE.get() {
            queue.notify_enqueue();
        }
    });
}
