//! Sync queue for offline-first synchronization operations.
//!
//! Maintains a drain-loop that batches pending operations from `TableDB`,
//! executes them against the DHT, and handles retry/failed-state transitions.
//! A background processor wakes on `Notify` to drain the queue whenever
//! new operations are enqueued or the network comes back online.
//! Explicit account deletion installs a per-account tombstone so already-loaded
//! operations cannot keep dispatching DHT side effects after local wipe.

use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    sync::{
        Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use dioxus::prelude::ReadableExt;
use tokio::sync::Notify;

use crate::{
    NETWORK_STATUS, USER,
    helpers::{async_utils::{now_epoch_millis, sleep_ms}, bounded_concurrency::map_bounded, spawn},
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
    user::identity_context::IdentityContext,
};

static DELETED_ACCOUNT_TOMBSTONES: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn deleted_account_tombstones() -> &'static Mutex<HashSet<String>> {
    DELETED_ACCOUNT_TOMBSTONES.get_or_init(|| Mutex::new(HashSet::new()))
}

pub(super) fn is_account_deleted(account_id: &str) -> bool {
    !account_id.is_empty()
        && deleted_account_tombstones()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(account_id)
}

/// Mark a local account as deleted so already-loaded queue ops are dropped
/// before they can dispatch any further DHT side effects.
pub fn mark_account_deleted(account_id: &str) {
    if account_id.is_empty() {
        return;
    }
    deleted_account_tombstones()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(account_id.to_string());
}

/// Clear a deleted-account tombstone when that exact account snapshot is
/// intentionally reintroduced to the local device.
pub fn clear_account_deleted(account_id: &str) {
    if account_id.is_empty() {
        return;
    }
    deleted_account_tombstones()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(account_id);
}

/// Guard that resets `IS_PROCESSING` flag on drop (panic-safe).
struct ProcessingGuard;

impl Drop for ProcessingGuard {
    fn drop(&mut self) {
        IS_PROCESSING.store(false, Ordering::Release);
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
            self.schedule_wake_if_earlier_inner(next_wake_at);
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

        if IS_PROCESSING.swap(true, Ordering::AcqRel) {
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
                crate::nonfatal!(
                    "sync.queue",
                    "Failed to update op backoff",
                    pending_ops::update_op(op).await
                );
                self.schedule_wake_if_earlier_inner(scheduled_at);
            }
        }
    }

    async fn handle_success(&self, op: PendingOperation) {
        // `complete()` internally handles both current and stale ops correctly
        // (removes from pending + dead-letter indexes by id). No pre-check needed.
        if let Err(error) = pending_ops::complete(&op).await {
            report_nonfatal_with_severity(
                "sync.queue",
                ErrorSeverity::Silent,
                "Failed to finalize completed op",
                error,
            );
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
        self.recheck.store(true, Ordering::Release);
        self.notify_inner().notify_one();
    }

    async fn execute_operation(
        &self,
        op: &PendingOperation,
        lane_identity: Option<&IdentityContext>,
    ) -> anyhow::Result<ExecuteOutcome> {
        if !pending_ops::is_current(op).await {
            return Ok(ExecuteOutcome::Stale);
        }
        if is_account_deleted(op.identity_key.as_ref()) {
            return Ok(ExecuteOutcome::DeletedAccount);
        }
        handler::dispatch(op, lane_identity).await?;
        Ok(ExecuteOutcome::Dispatched)
    }
}

async fn execute_lane(ops: Vec<PendingOperation>) {
    let queue = get_sync_queue();

    // All ops in a lane share the same username (by lane_key definition).
    // Resolve IdentityContext once for the entire lane instead of per-op.
    let lane_identity = if let Some(first) = ops.first() {
        IdentityContext::for_user(&first.username).await.ok()
    } else {
        return;
    };

    for op in ops {
        match queue
            .execute_operation(&op, lane_identity.as_ref())
            .await
        {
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

// ── Background processor + wake worker ───────────────────────────────────

impl SyncQueue {
    fn notify_inner(&self) -> &tokio::sync::Notify {
        self.notify.get_or_init(tokio::sync::Notify::new)
    }

    fn wake_notify(&self) -> &tokio::sync::Notify {
        self.wake_notify.get_or_init(tokio::sync::Notify::new)
    }

    fn ensure_wake_worker(&self) {
        if self.wake_worker_started.swap(true, Ordering::AcqRel) {
            return;
        }
        spawn(async move {
            loop {
                let Some(queue) = SYNC_QUEUE.get() else {
                    return;
                };

                let scheduled_at = queue.next_wake_ms.load(Ordering::Acquire);
                if scheduled_at == 0 {
                    queue.wake_notify().notified().await;
                    continue;
                }

                let delay = scheduled_at.saturating_sub(now_epoch_millis());
                tokio::select! {
                    () = sleep_ms(delay) => {
                        if queue
                            .next_wake_ms
                            .compare_exchange(scheduled_at, 0, Ordering::AcqRel, Ordering::Acquire)
                            .is_ok()
                        {
                            queue.notify_inner().notify_one();
                        }
                    }
                    () = queue.wake_notify().notified() => {}
                }
            }
        });
    }

    fn schedule_wake_if_earlier_inner(&self, scheduled_at: u64) {
        let mut current = self.next_wake_ms.load(Ordering::Acquire);
        loop {
            if current != 0 && current <= scheduled_at {
                return;
            }
            match self.next_wake_ms.compare_exchange(
                current,
                scheduled_at,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    self.ensure_wake_worker();
                    self.wake_notify().notify_one();
                    return;
                }
                Err(observed) => current = observed,
            }
        }
    }
}

pub fn start_background_processor() {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    spawn(async move {
        let queue = get_sync_queue();
        queue.ensure_wake_worker();
        loop {
            queue.notify_inner().notified().await;
            // Drain loop: keep processing while new work arrived during the last run.
            // The `recheck` flag is set by `notify_enqueue` when we're mid-drain.
            loop {
                // Relaxed: only this thread reads `recheck`; the reset does not
                // publish data to other threads. Correctness relies on the
                // Acquire load below pairing with the producer's Release store.
                queue.recheck.store(false, Ordering::Relaxed);
                queue.process_queue().await;
                if !queue.recheck.load(Ordering::Acquire) {
                    break;
                }
            }
        }
    });
}
