//! Sync queue for offline-first synchronization operations.
//!
//! Maintains a drain-loop that batches pending operations from `TableDB`,
//! executes them against the DHT, and handles retry/failed-state transitions.
//! A background processor wakes on `Notify` to drain the queue whenever
//! new operations are enqueued or the network comes back online.
//! Explicit account deletion installs a per-account tombstone so already-loaded
//! operations cannot keep dispatching DHT side effects after local wipe.

use std::{
    collections::{HashMap, hash_map::Entry},
    sync::{
        OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use dioxus::prelude::ReadableExt;
use tokio::sync::Notify;

use crate::{
    NETWORK_STATUS, USER,
    helpers::{async_utils::now_epoch_millis, bounded_concurrency::map_bounded, spawn},
    models::pending_operation::PendingOperation,
    storage::{
        background_errors::{ErrorSeverity, report_nonfatal, report_nonfatal_with_severity},
        sync_status::{
            mark_sync_processing_finished, mark_sync_processing_started, refresh_sync_status,
        },
    },
    sync::{
        handler, pending_ops,
        queue_policy::{self, RetryDecision},
    },
};

#[path = "queue_tombstones.rs"]
mod tombstones;
#[path = "queue_wake.rs"]
mod wake;

use tombstones::is_account_deleted;
pub use tombstones::{clear_account_deleted, mark_account_deleted};
pub use wake::start_background_processor;

/// Guard that resets `IS_PROCESSING` flag on drop (panic-safe).
struct ProcessingGuard;

impl Drop for ProcessingGuard {
    fn drop(&mut self) {
        IS_PROCESSING.store(false, Ordering::SeqCst);
        mark_sync_processing_finished();
        spawn(async {
            refresh_sync_status().await;
        });
    }
}

enum ExecuteOutcome {
    Dispatched,
    DeletedAccount,
    Stale,
}

pub struct SyncQueue {
    recheck: AtomicBool,
    notify: OnceLock<Notify>,
    wake_notify: OnceLock<Notify>,
    wake_worker_started: AtomicBool,
    next_wake_ms: AtomicU64,
}

impl SyncQueue {
    pub const fn new() -> Self {
        Self {
            recheck: AtomicBool::new(false),
            notify: OnceLock::new(),
            wake_notify: OnceLock::new(),
            wake_worker_started: AtomicBool::new(false),
            next_wake_ms: AtomicU64::new(0),
        }
    }

    async fn check_network_gate(&self) -> bool {
        let (is_attached, public_internet_ready) = {
            let status = NETWORK_STATUS.read();
            (status.is_attached, status.public_internet_ready)
        };
        if is_attached && public_internet_ready {
            return true;
        }
        refresh_sync_status().await;
        false
    }

    async fn load_prioritized_ready_ops(&self) -> Vec<PendingOperation> {
        let now = now_epoch_millis();
        let (mut ready, next_wake_at) = match pending_ops::list_ready_pending(now).await {
            Ok(result) => result,
            Err(e) => {
                report_nonfatal("sync.queue", "Failed to load ready ops from DB", e);
                return Vec::new();
            }
        };
        if let Some(next_wake_at) = next_wake_at {
            self.schedule_wake_if_earlier(next_wake_at);
        }

        let active_username = USER.peek().as_ref().map(crate::user::User::username_arc);
        queue_policy::prioritize_ready_ops(&mut ready, active_username.as_deref());
        ready
    }

    async fn process_ready_ops(&self, ready: Vec<PendingOperation>) {
        if ready.is_empty() {
            return;
        }

        // Preserve lane-dispatch order from prioritized `ready` list so active-user
        // lanes are not randomized by `HashMap` iteration when lanes exceed semaphore slots.
        let mut lane_order = Vec::new();
        let mut lanes: HashMap<queue_policy::LaneKey, Vec<PendingOperation>> = HashMap::new();
        for op in ready {
            let lane = queue_policy::lane_key(&op);
            match lanes.entry(lane.clone()) {
                Entry::Occupied(mut occ) => occ.get_mut().push(op),
                Entry::Vacant(vac) => {
                    lane_order.push(lane);
                    vac.insert(vec![op]);
                }
            }
        }

        let ordered_lanes: Vec<Vec<PendingOperation>> = lane_order
            .into_iter()
            .filter_map(|lane| lanes.remove(&lane))
            .collect();
        let (_, dropped) = map_bounded(
            ordered_lanes,
            queue_policy::MAX_CONCURRENT_LANES,
            |ops| async move {
                execute_lane(ops).await;
            },
        )
        .await;
        if dropped > 0 {
            report_nonfatal(
                "sync.queue",
                "Lane worker dropped before completion",
                format!("dropped={dropped}"),
            );
        }
    }

    pub async fn process_queue(&self) {
        if !self.check_network_gate().await {
            return;
        }

        if IS_PROCESSING.swap(true, Ordering::SeqCst) {
            return;
        }

        let _guard = ProcessingGuard;
        mark_sync_processing_started();
        refresh_sync_status().await;

        let ready = self.load_prioritized_ready_ops().await;
        self.process_ready_ops(ready).await;
        // Guard drops here, auto-resets is_processing
    }

    async fn handle_failure(&self, mut op: PendingOperation, error: anyhow::Error) {
        if is_account_deleted(op.identity_key.as_ref()) {
            self.handle_deleted_account_drop(op).await;
            return;
        }

        // If this op was squashed while executing, don't persist stale error state.
        if !pending_ops::is_current(&op).await {
            return;
        }
        if is_account_deleted(op.identity_key.as_ref()) {
            self.handle_deleted_account_drop(op).await;
            return;
        }

        let suppress_failure_report = error
            .downcast_ref::<queue_policy::RetryableOpError>()
            .is_some();
        if !suppress_failure_report {
            report_nonfatal_with_severity(
                "sync.queue",
                ErrorSeverity::ActionRequired,
                "Sync operation failed",
                format!("{} ({:?}): {error:#}", op.username, op.op_type),
            );
        }

        op.attempts += 1;
        op.last_error = error.to_string();

        let (max_retries, backoff_base, max_backoff) = queue_policy::retry_params(op.op_type);
        match queue_policy::retry_decision(
            op.attempts,
            now_epoch_millis(),
            max_retries,
            backoff_base,
            max_backoff,
        ) {
            RetryDecision::MoveToDeadLetter => {
                if let Err(error) = pending_ops::move_to_dead_letter(op).await {
                    report_nonfatal_with_severity(
                        "sync.queue",
                        ErrorSeverity::Critical,
                        "Failed to move op to dead letter",
                        error,
                    );
                }
            }
            RetryDecision::RetryAt(scheduled_at) => {
                op.scheduled_at = scheduled_at;
                if let Err(error) = pending_ops::update_op(op).await {
                    report_nonfatal("sync.queue", "Failed to update op backoff", error);
                }
                self.schedule_wake_if_earlier(scheduled_at);
            }
        }
    }

    async fn handle_success(&self, op: PendingOperation) {
        let context = if pending_ops::is_current(&op).await {
            "Failed to finalize completed op"
        } else {
            "Failed to clean stale completed op"
        };
        if let Err(error) = pending_ops::complete(&op).await {
            report_nonfatal_with_severity("sync.queue", ErrorSeverity::Silent, context, error);
        }
    }

    async fn handle_deleted_account_drop(&self, op: PendingOperation) {
        if let Err(error) = pending_ops::complete(&op).await {
            report_nonfatal_with_severity(
                "sync.queue",
                ErrorSeverity::Silent,
                "Failed to clean deleted-account op",
                error,
            );
        }
    }

    pub fn notify_enqueue(&self) {
        self.recheck.store(true, Ordering::SeqCst);
        self.notify().notify_one();
    }

    async fn execute_operation(&self, op: &PendingOperation) -> anyhow::Result<ExecuteOutcome> {
        if !pending_ops::is_current(op).await {
            return Ok(ExecuteOutcome::Stale);
        }
        if is_account_deleted(op.identity_key.as_ref()) {
            return Ok(ExecuteOutcome::DeletedAccount);
        }
        handler::dispatch(op).await?;
        Ok(ExecuteOutcome::Dispatched)
    }
}

async fn execute_lane(ops: Vec<PendingOperation>) {
    let queue = get_sync_queue();
    for op in ops {
        if !pending_ops::is_current(&op).await {
            continue;
        }
        match queue.execute_operation(&op).await {
            Ok(ExecuteOutcome::Stale) => {}
            Ok(ExecuteOutcome::DeletedAccount) => queue.handle_deleted_account_drop(op).await,
            Ok(ExecuteOutcome::Dispatched) => queue.handle_success(op).await,
            Err(error) => queue.handle_failure(op, error).await,
        }
    }
}

impl Default for SyncQueue {
    fn default() -> Self {
        Self::new()
    }
}

static SYNC_QUEUE: OnceLock<SyncQueue> = OnceLock::new();
static IS_PROCESSING: AtomicBool = AtomicBool::new(false);

pub fn get_sync_queue() -> &'static SyncQueue {
    SYNC_QUEUE.get_or_init(SyncQueue::new)
}

/// Notifies the background sync processor that new work is available.
pub fn notify_sync() {
    if let Some(queue) = SYNC_QUEUE.get() {
        queue.notify_enqueue();
    }
}
