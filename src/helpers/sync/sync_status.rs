//! Sync status tracking for offline-first UI feedback.
//!
//! Provides a `GlobalSignal` that tracks pending sync operations,
//! sync-in-progress state, and dead-letter queue status.

use std::future::Future;

use dioxus::logger::tracing::warn;
use dioxus::prelude::*;

use crate::{veilid::pending_ops, NETWORK_STATUS};

#[derive(Debug, Clone, Default)]
pub struct SyncStatus {
    pub pending_count: u32,
    pub in_progress: bool,
    pub last_sync_at: Option<i64>,
    pub last_error: Option<String>,
    pub dead_letter_count: u32,
}

pub static SYNC_STATUS: GlobalSignal<SyncStatus> = Signal::global(SyncStatus::default);

pub async fn refresh_sync_status() {
    let pending = pending_ops::count_pending().await.unwrap_or(0);
    let dead = pending_ops::count_dead_letter().await.unwrap_or(0);
    
    let mut s = SYNC_STATUS.write();
    s.pending_count = pending;
    s.dead_letter_count = dead;
}

pub fn set_sync_in_progress(in_progress: bool) {
    SYNC_STATUS.write().in_progress = in_progress;
}

#[allow(dead_code)]
pub fn set_last_sync(timestamp: i64) {
    SYNC_STATUS.write().last_sync_at = Some(timestamp);
}

#[allow(dead_code)]
pub fn set_last_error(error: Option<String>) {
    SYNC_STATUS.write().last_error = error;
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
    let status = NETWORK_STATUS.read();
    if status.is_attached && status.public_internet_ready {
        drop(status);
        if let Err(e) = direct_sync().await {
            warn!("Direct sync failed, enqueueing: {e}");
            enqueue().await;
        }
    } else {
        drop(status);
        enqueue().await;
    }
}
