//! Unified task orchestrator for managing system state.
//!
//! Provides centralized system state tracking used by background operations.

use std::sync::Arc;
use tokio::sync::watch;

/// System state that affects task execution
#[derive(Debug, Clone)]
pub struct SystemState {
    pub network_status: NetworkStatus,
    #[allow(dead_code)]
    pub battery_level: BatteryLevel,
    #[allow(dead_code)]
    pub system_load: SystemLoad,
    /// App visibility state - used on mobile platforms for lifecycle management
    #[allow(dead_code)]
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
    #[allow(dead_code)]
    Charging,
    High, // > 50%
    #[allow(dead_code)]
    Medium, // 20-50%
    #[allow(dead_code)]
    Low, // < 20%
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemLoad {
    Low, // System is idle
    #[allow(dead_code)]
    Medium, // Normal usage
    #[allow(dead_code)]
    High, // System is busy
}

/// App visibility state for lifecycle management (iOS, Android, macOS, Windows).
/// Background/Suspended variants used when app enters background or is minimized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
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

    /// Subscribe to system state changes.
    /// Used by components that need to react to lifecycle/visibility changes.
    #[allow(dead_code)]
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