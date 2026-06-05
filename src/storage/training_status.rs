//! Training status signal for dictionary training background task.

use dioxus::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrainingState {
    Idle { last_trained_epoch_ms: Option<u64> },
    InProgress,
}

impl Default for TrainingState {
    fn default() -> Self {
        Self::Idle {
            last_trained_epoch_ms: None,
        }
    }
}

impl TrainingState {
    pub const fn is_training(&self) -> bool {
        matches!(self, Self::InProgress)
    }

    pub const fn last_trained(&self) -> Option<u64> {
        match self {
            Self::Idle {
                last_trained_epoch_ms,
            } => *last_trained_epoch_ms,
            Self::InProgress => None,
        }
    }
}

pub static TRAINING_STATUS: GlobalSignal<TrainingState> = Signal::global(TrainingState::default);

pub fn set_training_idle(last_trained_epoch_ms: Option<u64>) {
    *TRAINING_STATUS.write() = TrainingState::Idle {
        last_trained_epoch_ms,
    };
}

pub fn set_training_in_progress() {
    *TRAINING_STATUS.write() = TrainingState::InProgress;
}
