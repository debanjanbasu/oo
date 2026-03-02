//! Execution context manager for resource-aware task scheduling.
//!
//! Tracks system state and determines if tasks should execute based on
//! available resources and system conditions.

use crate::{NETWORK_STATUS, USER};
use dioxus::prelude::ReadableExt;
use std::sync::Arc;
use tokio::sync::RwLock;

/// System state that affects task execution
#[derive(Debug, Clone)]
pub struct SystemState {
    pub network_status: NetworkStatus,
    pub battery_level: BatteryLevel,
    pub system_load: SystemLoad,
    pub app_visibility: AppVisibility,
}

/// Network connectivity status
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkStatus {
    Excellent,
    Good,
    Poor,
    Offline,
}

/// Battery level status
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatteryLevel {
    Charging,
    High,     // > 50%
    Medium,   // 20-50%
    Low,      // < 20%
}

/// System load status
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemLoad {
    Low,    // System is idle
    Medium, // Normal usage
    High,   // System is busy
}

/// Application visibility status
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppVisibility {
    Foreground,
    Background,
    Suspended,
}

impl SystemState {
    /// Create a new system state with default values
    pub fn new() -> Self {
        Self {
            network_status: NetworkStatus::Good,
            battery_level: BatteryLevel::High,
            system_load: SystemLoad::Low,
            app_visibility: AppVisibility::Foreground,
        }
    }

    /// Update network status based on the global NETWORK_STATUS signal
    pub fn update_network_status(&mut self) {
        let status = NETWORK_STATUS.read();
        self.network_status = if status.is_attached && status.public_internet_ready {
            use crate::helpers::network::AttachmentQuality;
            match status.attachment_quality {
                AttachmentQuality::OverAttached | AttachmentQuality::FullyAttached | AttachmentQuality::Strong => {
                    NetworkStatus::Excellent
                }
                AttachmentQuality::Good => NetworkStatus::Good,
                _ => NetworkStatus::Poor,
            }
        } else {
            NetworkStatus::Offline
        };
    }

    /// Check if the app is currently active (user logged in and app in foreground)
    pub fn is_app_active(&self) -> bool {
        let user_logged_in = USER.read().is_some();
        let is_foreground = matches!(self.app_visibility, AppVisibility::Foreground);
        user_logged_in && is_foreground
    }
}

impl Default for SystemState {
    fn default() -> Self {
        Self::new()
    }
}

/// Execution context manager that tracks system state and makes execution decisions
pub struct ExecutionContext {
    state: Arc<RwLock<SystemState>>,
}

impl ExecutionContext {
    pub fn new() -> Self {
        Self {
            state: Arc::new(RwLock::new(SystemState::new())),
        }
    }

    /// Update the system state
    pub async fn update_state(&self, new_state: SystemState) {
        *self.state.write().await = new_state;
    }

    /// Update only the network status portion of the state
    pub async fn update_network_status(&self) {
        let mut state = self.state.write().await;
        state.update_network_status();
    }

    /// Get the current system state
    pub async fn get_state(&self) -> SystemState {
        self.state.read().await.clone()
    }

    /// Determine if a task should be executed based on its priority and current system state
    pub async fn should_execute_task(&self, priority: Priority) -> bool {
        let state = self.state.read().await;
        
        // If app is not active, only critical tasks should run
        if !state.is_app_active() {
            return matches!(priority, Priority::Critical);
        }

        match priority {
            Priority::Critical => true, // Always execute critical tasks
            Priority::High => matches!(state.network_status, NetworkStatus::Good | NetworkStatus::Excellent),
            Priority::Normal => {
                matches!(state.network_status, NetworkStatus::Good | NetworkStatus::Excellent)
                    && matches!(state.battery_level, BatteryLevel::Charging | BatteryLevel::High | BatteryLevel::Medium)
            },
            Priority::Low => {
                matches!(state.network_status, NetworkStatus::Excellent)
                    && matches!(state.battery_level, BatteryLevel::Charging)
                    && matches!(state.app_visibility, AppVisibility::Foreground)
            }
        }
    }

    /// Get a recommendation for batch size based on system resources
    pub async fn recommended_batch_size(&self) -> usize {
        let state = self.state.read().await;
        
        match (state.system_load, state.battery_level) {
            (SystemLoad::High, _) | (_, BatteryLevel::Low) => 1, // Small batches to conserve resources
            (SystemLoad::Medium, BatteryLevel::Medium) => 5,     // Medium batches
            _ => 10, // Large batches when resources are abundant
        }
    }
}

/// Priority levels for tasks
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    Critical,    // Network attachment, security events
    High,        // User-initiated sync, TOTP display updates
    Normal,      // Routine sync operations
    Low,         // Cleanup, analytics
}

// Static instance of the execution context
static EXECUTION_CONTEXT: tokio::sync::OnceCell<Arc<ExecutionContext>> = tokio::sync::OnceCell::const_new();

/// Get the global execution context instance
pub async fn get_execution_context() -> Arc<ExecutionContext> {
    EXECUTION_CONTEXT
        .get_or_init(|| async { Arc::new(ExecutionContext::new()) })
        .await
        .clone()
}

/// Quick helper to check if a task should execute
pub async fn should_execute_task(priority: Priority) -> bool {
    get_execution_context().await.should_execute_task(priority).await
}