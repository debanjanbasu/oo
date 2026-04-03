//! Unified task orchestrator for managing system state.
//!
//! Provides centralized network-status tracking that background operations
//! (sync queue, DHT watcher) subscribe to via a `watch` channel.

use std::sync::Arc;

use dioxus::logger::tracing::warn;
use tokio::sync::{watch, OnceCell};

/// System state that affects task execution
#[derive(Debug, Clone)]
pub struct SystemState {
    pub network_status: NetworkStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkStatus {
    /// Full connectivity: attached + public internet ready.
    Excellent,
    /// Attached but public internet not ready (local network only).
    LocalOnly,
    /// Not attached to the Veilid network.
    Offline,
}

/// Task orchestrator that manages system state for background operations
pub struct TaskOrchestrator {
    state_tx: watch::Sender<SystemState>,
    state_rx: watch::Receiver<SystemState>,
}

impl TaskOrchestrator {
    pub fn new() -> Self {
        let (state_tx, state_rx) = watch::channel(SystemState {
            network_status: NetworkStatus::Offline,
        });
        Self { state_tx, state_rx }
    }

    /// Get the current system state
    pub fn get_system_state(&self) -> SystemState {
        self.state_rx.borrow().clone()
    }

    /// Subscribe to system state changes. Returns a `watch::Receiver` that
    /// can be used with `.changed().await` in `tokio::select!` blocks.
    pub fn subscribe(&self) -> watch::Receiver<SystemState> {
        self.state_rx.clone()
    }

    /// Update the system state
    pub fn update_system_state(&self, state: SystemState) {
        if let Err(e) = self.state_tx.send(state) {
            warn!("Failed to broadcast system state update: {e}");
        }
    }
}

impl Default for TaskOrchestrator {
    fn default() -> Self {
        Self::new()
    }
}

// Static instance of the task orchestrator
static TASK_ORCHESTRATOR: OnceCell<Arc<TaskOrchestrator>> = OnceCell::const_new();

/// Get the global task orchestrator instance
pub async fn get_task_orchestrator() -> &'static Arc<TaskOrchestrator> {
    TASK_ORCHESTRATOR.get_or_init(|| async {
        Arc::new(TaskOrchestrator::new())
    }).await
}
