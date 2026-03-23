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
    pub dead_letter_count: u32,
}

pub static SYNC_STATUS: GlobalSignal<SyncStatus> = Signal::global(SyncStatus::default);

pub async fn refresh_sync_status() {
    let pending = pending_ops::count_pending().await.unwrap_or(0);
    let dead = pending_ops::count_dead_letter().await.unwrap_or(0);
    let mut status = SYNC_STATUS.write();
    status.pending_count = pending;
    status.dead_letter_count = dead;
}

pub fn set_sync_in_progress(in_progress: bool) {
    SYNC_STATUS.write().in_progress = in_progress;
}
