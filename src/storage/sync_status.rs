//! Sync status tracking for offline-first UI feedback.

use dioxus::prelude::*;

use crate::helpers::sync::signal_mutation::{mutate_signal_state, set_signal_state};
use crate::sync::pending_ops;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SyncPhase {
    #[default]
    Idle,
    Processing {
        pending: u32,
        dead_letter: u32,
    },
    Drained {
        dead_letter: u32,
    },
}

impl SyncPhase {
    pub const fn pending_count(&self) -> u32 {
        match self {
            Self::Processing { pending, .. } => *pending,
            Self::Idle | Self::Drained { .. } => 0,
        }
    }

    pub const fn dead_letter_count(&self) -> u32 {
        match self {
            Self::Idle => 0,
            Self::Processing { dead_letter, .. } | Self::Drained { dead_letter } => *dead_letter,
        }
    }

    pub const fn is_processing(&self) -> bool {
        matches!(self, Self::Processing { .. })
    }
}

pub static SYNC_STATUS: GlobalSignal<SyncPhase> = Signal::global(SyncPhase::default);

pub async fn refresh_sync_status() {
    let pending = pending_ops::count_pending().await.unwrap_or(0);
    let dead = pending_ops::count_dead_letter().await.unwrap_or(0);
    set_signal_state!(
        SYNC_STATUS,
        match (pending, dead) {
            (0, 0) => SyncPhase::Idle,
            (0, d) => SyncPhase::Drained { dead_letter: d },
            (p, d) => SyncPhase::Processing {
                pending: p,
                dead_letter: d
            },
        }
    );
}

pub fn mark_sync_processing_started() {
    mutate_signal_state!(SYNC_STATUS, phase => {
        let pending = phase.pending_count().max(1);
        let dead = phase.dead_letter_count();
        *phase = SyncPhase::Processing { pending, dead_letter: dead };
    });
}

pub fn mark_sync_processing_finished() {
    mutate_signal_state!(SYNC_STATUS, phase => {
        let pending = phase.pending_count();
        let dead = phase.dead_letter_count();
        *phase = if pending > 0 {
            SyncPhase::Processing { pending, dead_letter: dead }
        } else if dead > 0 {
            SyncPhase::Drained { dead_letter: dead }
        } else {
            SyncPhase::Idle
        };
    });
}
