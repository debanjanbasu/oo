//! Sync status tracking for offline-first UI feedback.
//!
//! Provides a `GlobalSignal` that tracks pending sync operations,
//! sync-in-progress state, and dead-letter queue status.

use dioxus::prelude::*;

use crate::veilid::pending_ops;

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
