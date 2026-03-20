//! Sync status tracking for offline-first UI feedback.
//!
//! Provides a `GlobalSignal` that tracks pending sync operations,
//! sync-in-progress state, and dead-letter queue status.

use std::future::Future;

use dioxus::{logger::tracing::warn, prelude::*};

use crate::{veilid::pending_ops, NETWORK_STATUS};

#[derive(Debug, Clone, Default)]
pub struct SyncStatus {
    pub pending_count: u32,
    pub in_progress: bool,
    #[allow(dead_code)]
    pub last_sync_at: Option<i64>,
    #[allow(dead_code)]
    pub last_error: Option<String>,
    pub dead_letter_count: u32,
}

pub static SYNC_STATUS: GlobalSignal<SyncStatus> = Signal::global(SyncStatus::default);

pub async fn refresh_sync_status() {
    if let Ok(pending) = pending_ops::count_pending().await {
        SYNC_STATUS.write().pending_count = pending;
    }
    if let Ok(dead) = pending_ops::count_dead_letter().await {
        SYNC_STATUS.write().dead_letter_count = dead;
    }
}

pub fn set_sync_in_progress(in_progress: bool) {
    SYNC_STATUS.write().in_progress = in_progress;
}

/// Attempts direct sync if network is ready, falls back to enqueueing the operation.
#[allow(clippy::future_not_send)]
pub async fn queue_or_sync<S, SF, E, EF>(direct_sync: S, enqueue: E)
where
    S: FnOnce() -> SF,
    SF: Future<Output = anyhow::Result<()>>,
    E: FnOnce() -> EF,
    EF: Future<Output = ()>,
{
    let should_sync = {
        let status = NETWORK_STATUS.read();
        status.is_attached && status.public_internet_ready
    };
    if should_sync {
        if let Err(e) = direct_sync().await {
            warn!("Direct sync failed, enqueueing: {e}");
            enqueue().await;
        }
    } else {
        enqueue().await;
    }
}
