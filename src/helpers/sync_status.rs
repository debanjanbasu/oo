//! Sync status tracking for offline-first UI feedback.
//!
//! Provides a `GlobalSignal` that tracks pending sync operations,
//! sync-in-progress state, and dead-letter queue status.

use crate::veilid::pending_ops;
use dioxus::prelude::*;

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
    
    SYNC_STATUS.write().pending_count = pending;
    SYNC_STATUS.write().dead_letter_count = dead;
}

pub fn set_sync_in_progress(in_progress: bool) {
    SYNC_STATUS.write().in_progress = in_progress;
}

pub fn set_last_sync(timestamp: i64) {
    SYNC_STATUS.write().last_sync_at = Some(timestamp);
}

pub fn set_last_error(error: Option<String>) {
    SYNC_STATUS.write().last_error = error;
}
