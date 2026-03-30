//! Training status signal for dictionary training background task.

use dioxus::prelude::*;

#[derive(Debug, Clone, Default)]
pub struct TrainingStatus {
    pub is_training: bool,
    pub last_trained_epoch_ms: Option<u64>,
}

pub static TRAINING_STATUS: GlobalSignal<TrainingStatus> = Signal::global(TrainingStatus::default);
