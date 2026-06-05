//! Hydration status signal for post-pairing conversation sync visibility.

use dioxus::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HydrationProgress {
    pub total: u32,
    pub completed: u32,
    pub failed: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HydrationState {
    #[default]
    Idle,
    InProgress(HydrationProgress),
    TimedOut {
        completed: u32,
        total: u32,
    },
}

impl HydrationState {
    pub const fn is_active(&self) -> bool {
        matches!(self, Self::InProgress(_))
    }

    pub const fn progress(&self) -> Option<HydrationProgress> {
        match self {
            Self::InProgress(p) => Some(*p),
            Self::Idle | Self::TimedOut { .. } => None,
        }
    }
}

pub static HYDRATION_STATUS: GlobalSignal<HydrationState> = Signal::global(HydrationState::default);

pub fn set_hydration_started(total: u32) {
    *HYDRATION_STATUS.write() = HydrationState::InProgress(HydrationProgress {
        total,
        completed: 0,
        failed: 0,
    });
}

pub fn increment_hydration_completed() {
    HYDRATION_STATUS.with_mut(|s| {
        if let HydrationState::InProgress(p) = s {
            p.completed += 1;
        }
    });
}

pub fn increment_hydration_failed() {
    HYDRATION_STATUS.with_mut(|s| {
        if let HydrationState::InProgress(p) = s {
            p.failed += 1;
        }
    });
}

pub fn set_hydration_timed_out(completed: u32, total: u32) {
    *HYDRATION_STATUS.write() = HydrationState::TimedOut { completed, total };
}

pub fn clear_hydration_status() {
    *HYDRATION_STATUS.write() = HydrationState::Idle;
}
