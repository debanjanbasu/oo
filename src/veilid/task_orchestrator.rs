//! Unified task orchestrator for managing all background operations.
//!
//! Provides centralized scheduling, prioritization, and resource management
//! for all background tasks across the application.

use crate::helpers::async_utils::sleep_ms;
use crate::veilid::sync_task::SyncTask;
use std::{
    cmp::Ordering,
    collections::BinaryHeap,
    sync::{
        atomic::{AtomicU64, Ordering as AtomicOrdering},
        Arc,
    },
    time::Instant,
};
use tokio::sync::Mutex;

/// Unique identifier for tasks
static NEXT_TASK_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskId(u64);

impl TaskId {
    pub fn new() -> Self {
        Self(NEXT_TASK_ID.fetch_add(1, AtomicOrdering::Relaxed))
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

impl Priority {
    fn as_u8(&self) -> u8 {
        match self {
            Priority::Critical => 4,
            Priority::High => 3,
            Priority::Normal => 2,
            Priority::Low => 1,
        }
    }
}

/// Resource cost estimation for tasks
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceCost {
    Low,    // Minimal CPU/memory usage
    Medium, // Moderate resource usage
    High,   // Significant resource usage
}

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

/// A task with scheduling information
#[derive(Debug)]
pub struct ScheduledTask {
    pub id: TaskId,
    pub task: SyncTask,
    pub priority: Priority,
    pub resource_cost: ResourceCost,
    pub deadline: Option<Instant>,
    pub created_at: Instant,
}

impl PartialEq for ScheduledTask {
    fn eq(&self, other: &Self) -> bool {
        self.priority == other.priority && self.created_at == other.created_at
    }
}

impl Eq for ScheduledTask {}

impl PartialOrd for ScheduledTask {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ScheduledTask {
    fn cmp(&self, other: &Self) -> Ordering {
        // Higher priority tasks come first
        // For same priority, earlier created tasks come first (FIFO)
        other.priority.as_u8().cmp(&self.priority.as_u8())
            .then_with(|| self.created_at.cmp(&other.created_at))
    }
}

/// Task orchestrator that manages all background operations
pub struct TaskOrchestrator {
    task_queue: Arc<Mutex<BinaryHeap<ScheduledTask>>>,
    system_state: Arc<Mutex<SystemState>>,
    is_running: Arc<std::sync::atomic::AtomicBool>,
}

impl TaskOrchestrator {
    pub fn new() -> Self {
        Self {
            task_queue: Arc::new(Mutex::new(BinaryHeap::new())),
            system_state: Arc::new(Mutex::new(SystemState {
                network_status: NetworkStatus::Good,
                battery_level: BatteryLevel::High,
                system_load: SystemLoad::Low,
                app_visibility: AppVisibility::Foreground,
            })),
            is_running: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }

    /// Update the system state
    pub async fn update_system_state(&self, state: SystemState) {
        *self.system_state.lock().await = state;
    }

    /// Schedule a task for execution
    pub async fn schedule_task(&self, task: SyncTask) -> TaskId {
        let id = TaskId::new();
        let scheduled_task = ScheduledTask {
            id,
            priority: task.priority(),
            resource_cost: task.resource_cost(),
            deadline: None,
            created_at: Instant::now(),
            task,
        };

        self.task_queue.lock().await.push(scheduled_task);
        id
    }

    /// Schedule a task with a deadline
    pub async fn schedule_task_with_deadline(
        &self,
        task: SyncTask,
        deadline: Instant,
    ) -> TaskId {
        let id = TaskId::new();
        let scheduled_task = ScheduledTask {
            id,
            priority: task.priority(),
            resource_cost: task.resource_cost(),
            deadline: Some(deadline),
            created_at: Instant::now(),
            task,
        };

        self.task_queue.lock().await.push(scheduled_task);
        id
    }

    /// Start the task orchestrator
    pub async fn start(&self) {
        if self.is_running.swap(true, AtomicOrdering::Relaxed) {
            return;
        }

        let task_queue = self.task_queue.clone();
        let system_state = self.system_state.clone();
        let is_running = self.is_running.clone();

        tokio::spawn(async move {
            while is_running.load(AtomicOrdering::Relaxed) {
                let task = {
                    let mut queue = task_queue.lock().await;
                    queue.pop()
                };

                match task {
                    Some(scheduled_task) => {
                        // Check if we should execute this task based on system state
                        let should_execute = {
                            let state = system_state.lock().await;
                            Self::should_execute_task(&scheduled_task, &state)
                        };

                        if should_execute {
                            // Execute the task
                            if let Err(e) = scheduled_task.task.execute().await {
                                dioxus::logger::tracing::warn!("Task execution failed: {}", e);
                            }
                        } else {
                            // Re-queue the task for later
                            task_queue.lock().await.push(scheduled_task);
                            // Sleep briefly to avoid busy looping
                            sleep_ms(1000).await;
                        }
                    }
                    None => {
                        // No tasks available, sleep briefly
                        sleep_ms(1000).await;
                    }
                }
            }
        });
    }

    /// Stop the task orchestrator
    pub fn stop(&self) {
        self.is_running.store(false, AtomicOrdering::Relaxed);
    }

    /// Determine if a task should be executed based on system state
    fn should_execute_task(task: &ScheduledTask, state: &SystemState) -> bool {
        match task.priority {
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
        let orchestrator = Arc::new(TaskOrchestrator::new());
        orchestrator.start().await;
        orchestrator
    }).await.clone()
}