//! Unified task orchestrator for managing system state.
//!
//! Provides centralized system state tracking used by background operations.

use std::sync::Arc;
use tokio::sync::watch;

/// System state that affects task execution
#[derive(Debug, Clone)]
pub struct SystemState {
    pub network_status: NetworkStatus,
    pub battery_level: BatteryLevel,
    pub system_load: SystemLoad,
    pub app_visibility: AppVisibility,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkStatus {
    Excellent,
    Good,
    Poor,
    Offline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatteryLevel {
    Charging,
    High,     // > 50%
    Medium,   // 20-50%
    Low,      // < 20%
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemLoad {
    Low,    // System is idle
    Medium, // Normal usage
    High,   // System is busy
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppVisibility {
    Foreground,
    Background,
    Suspended,
}

/// Task orchestrator that manages system state for background operations
pub struct TaskOrchestrator {
    state_tx: watch::Sender<SystemState>,
    state_rx: watch::Receiver<SystemState>,
}

impl TaskOrchestrator {
    pub fn new() -> Self {
        let (state_tx, state_rx) = watch::channel(SystemState {
            network_status: NetworkStatus::Good,
            battery_level: BatteryLevel::High,
            system_load: SystemLoad::Low,
            app_visibility: AppVisibility::Foreground,
        });
        Self { state_tx, state_rx }
    }

    /// Get the current system state
    pub fn get_system_state(&self) -> SystemState {
        self.state_rx.borrow().clone()
    }

    /// Update the system state
    pub fn update_system_state(&self, state: SystemState) {
        let _ = self.state_tx.send(state);
    }

    /// Subscribe to system state changes
    pub fn subscribe(&self) -> watch::Receiver<SystemState> {
        self.state_rx.clone()
    }
}

impl Default for TaskOrchestrator {
    fn default() -> Self {
        Self::new()
    }
}

// Static instance of the task orchestrator
static TASK_ORCHESTRATOR: tokio::sync::OnceCell<Arc<TaskOrchestrator>> = tokio::sync::OnceCell::const_new();

/// Get the global task orchestrator instance
pub async fn get_task_orchestrator() -> Arc<TaskOrchestrator> {
    TASK_ORCHESTRATOR.get_or_init(|| async {
        Arc::new(TaskOrchestrator::new())
    }).await.clone()
}