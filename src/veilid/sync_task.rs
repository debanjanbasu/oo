//! Sync task implementation for the task orchestrator.

use crate::{
    models::pending_operation::{OpType, PendingOperation},
    veilid::{sync_queue::SyncQueue, task_orchestrator::{Priority, ResourceCost}},
};

/// A sync task that can be executed by the task orchestrator
#[derive(Debug)]
pub struct SyncTask {
    operation: PendingOperation,
    sync_queue: SyncQueue,
}

impl SyncTask {
    pub fn new(operation: PendingOperation, sync_queue: SyncQueue) -> Self {
        Self {
            operation,
            sync_queue,
        }
    }
    
    pub async fn execute(&self) -> Result<(), anyhow::Error> {
        self.sync_queue.execute_operation(&self.operation).await
    }

    pub fn resource_cost(&self) -> ResourceCost {
        ResourceCost::Medium
    }

    pub fn priority(&self) -> Priority {
        match self.operation.op_type {
            OpType::Profile | OpType::Security => Priority::High,
            OpType::AppState | OpType::Totp => Priority::Normal,
            OpType::Directory => Priority::Low,
        }
    }
}