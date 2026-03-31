//! Sync status tracking for offline-first UI feedback.

use dioxus::prelude::*;

use crate::veilid::pending_ops;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SyncPhase {
    #[default]
    Idle,
    Processing { pending: u32, dead_letter: u32 },
    Drained { dead_letter: u32 },
}

impl SyncPhase {
    pub fn pending_count(&self) -> u32 {
        match self {
            Self::Idle => 0,
            Self::Processing { pending, .. } => *pending,
            Self::Drained { .. } => 0,
        }
    }

    pub fn dead_letter_count(&self) -> u32 {
        match self {
            Self::Idle => 0,
            Self::Processing { dead_letter, .. } | Self::Drained { dead_letter } => *dead_letter,
        }
    }

    pub fn is_processing(&self) -> bool {
        matches!(self, Self::Processing { .. })
    }
}

pub static SYNC_STATUS: GlobalSignal<SyncPhase> = Signal::global(SyncPhase::default);

pub async fn refresh_sync_status() {
    let pending = pending_ops::count_pending().await.unwrap_or(0);
    let dead = pending_ops::count_dead_letter().await.unwrap_or(0);
    *SYNC_STATUS.write() = match (pending, dead) {
        (0, 0) => SyncPhase::Idle,
        (0, d) => SyncPhase::Drained { dead_letter: d },
        (p, d) => SyncPhase::Processing { pending: p, dead_letter: d },
    };
}

pub fn set_sync_in_progress(in_progress: bool) {
    let current = *SYNC_STATUS.read();
    let pending = current.pending_count();
    let dead = current.dead_letter_count();
    *SYNC_STATUS.write() = if in_progress && pending > 0 {
        SyncPhase::Processing { pending, dead_letter: dead }
    } else if pending > 0 {
        SyncPhase::Processing { pending, dead_letter: dead }
    } else if dead > 0 {
        SyncPhase::Drained { dead_letter: dead }
    } else {
        SyncPhase::Idle
    };
}
