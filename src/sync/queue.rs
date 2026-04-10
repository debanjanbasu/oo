//! Sync queue for offline-first synchronization operations.
//!
//! Maintains a drain-loop that batches pending operations from `TableDB`,
//! executes them against the DHT, and handles retry/failed-state transitions.
//! A background processor wakes on `Notify` to drain the queue whenever
//! new operations are enqueued or the network comes back online.

use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    OnceLock,
};

use dioxus::prelude::ReadableExt;
use tokio::sync::Notify;

use crate::{
    helpers::{
        async_utils::{now_epoch_millis, sleep_ms},
        spawn,
        sync::{
            background_errors::report_nonfatal,
            sync_status::{
                mark_sync_processing_finished,
                mark_sync_processing_started,
                refresh_sync_status,
            },
        },
    },
    models::pending_operation::PendingOperation,
    sync::{
        handler, pending_ops,
        queue_policy::{self, RetryDecision},
    },
    NETWORK_STATUS, USER,
};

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

    fn notify(&self) -> &Notify {
        self.notify.get_or_init(Notify::new)
    }

    fn wake_notify(&self) -> &Notify {
        self.wake_notify.get_or_init(Notify::new)
    }

    fn ensure_wake_worker(&self) {
        if self.wake_worker_started.swap(true, Ordering::SeqCst) {
            return;
        }
        spawn(async move {
            loop {
                let Some(queue) = SYNC_QUEUE.get() else {
                    return;
                };

                let scheduled_at = queue.next_wake_ms.load(Ordering::SeqCst);
                if scheduled_at == 0 {
                    queue.wake_notify().notified().await;
                    continue;
                }

                let delay = scheduled_at.saturating_sub(now_epoch_millis());
                tokio::select! {
                    () = sleep_ms(delay) => {
                        if queue
                            .next_wake_ms
                            .compare_exchange(scheduled_at, 0, Ordering::SeqCst, Ordering::SeqCst)
                            .is_ok()
                        {
                            queue.notify().notify_one();
                        }
                    }
                    () = queue.wake_notify().notified() => {}
                }
            }
        });
    }

    fn schedule_wake_if_earlier(&self, scheduled_at: u64) {
        let mut current = self.next_wake_ms.load(Ordering::SeqCst);
        loop {
            if current != 0 && current <= scheduled_at {
                return;
            }
            match self.next_wake_ms.compare_exchange(
                current,
                scheduled_at,
                Ordering::SeqCst,
                Ordering::SeqCst,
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

    async fn check_network_gate(&self) -> bool {
        let (is_attached, public_internet_ready) = {
            let status = NETWORK_STATUS.read();
            (status.is_attached, status.public_internet_ready)
        };
        if should_process_queue(is_attached, public_internet_ready) {
            return true;
        }
        refresh_sync_status().await;
        false
    }

    async fn load_prioritized_ready_ops(&self) -> Vec<PendingOperation> {
        let now = now_epoch_millis();
        let (mut ready, next_wake_at) =
            pending_ops::list_ready_pending(now).await.unwrap_or_default();
        if let Some(next_wake_at) = next_wake_at {
            self.schedule_wake_if_earlier(next_wake_at);
        }

        let active_username = USER.with(|u| u.as_ref().map(crate::user::User::username_arc));
        queue_policy::prioritize_ready_ops(&mut ready, active_username.as_deref());
        ready
    }

    async fn process_ready_ops(&self, ready: Vec<PendingOperation>) {
        for op in ready {
            if let Err(e) = self.execute_operation(&op).await {
                self.handle_failure(op, e).await;
                continue;
            }

            self.handle_success(op.id).await;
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
        report_nonfatal(
            "sync.queue",
            "Sync operation failed",
            format!("{} ({:?}): {error:#}", op.username, op.op_type),
        );

        // If this op was squashed while executing, don't persist stale error state
        if !pending_ops::is_current(&op).await {
            return;
        }

        op.attempts += 1;
        op.last_error = error.to_string();

        match queue_policy::retry_decision(
            op.attempts,
            now_epoch_millis(),
            pending_ops::MAX_RETRIES,
            pending_ops::BACKOFF_BASE_MS,
            pending_ops::MAX_BACKOFF_MS,
        ) {
            RetryDecision::MoveToDeadLetter => {
                if let Err(error) = pending_ops::move_to_dead_letter(op).await {
                    report_nonfatal("sync.queue", "Failed to move op to dead letter", error);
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

    async fn handle_success(&self, op_id: u64) {
        if let Err(error) = pending_ops::remove(op_id).await {
            report_nonfatal("sync.queue", "Failed to remove completed op", error);
        }
    }

    pub fn notify_enqueue(&self) {
        self.recheck.store(true, Ordering::SeqCst);
        self.notify().notify_one();
    }

    pub async fn execute_operation(&self, op: &PendingOperation) -> anyhow::Result<()> {
        handler::dispatch(op).await
    }
}

pub fn start_background_processor() {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    spawn(async move {
        let queue = get_sync_queue();
        queue.ensure_wake_worker();
        loop {
            queue.notify().notified().await;
            // Drain loop: keep processing while new work arrived during the last run.
            // The `recheck` flag is set by `notify_enqueue` when we're mid-drain.
            loop {
                queue.recheck.store(false, Ordering::SeqCst);
                queue.process_queue().await;
                if !queue.recheck.load(Ordering::SeqCst) {
                    break;
                }
            }
        }
    });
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

const fn should_process_queue(is_attached: bool, public_internet_ready: bool) -> bool {
    is_attached && public_internet_ready
}
