//! Pending operations queue for offline-first sync.
//!
//! Operations are persisted to `TableDB` when offline and processed when network
//! becomes available. Failed operations after max retries move to dead-letter queue.

mod cleanup;
mod dead_letter;
mod flow;
mod indexes;
mod queries;
mod rebuild;
mod storage;

use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Result, anyhow};
use tokio::sync::OwnedMutexGuard;

use crate::{
    helpers::store_lock::lock_store, models::pending_operation::PendingOperation,
    storage::background_errors::report_nonfatal,
};
use indexes::{DedupKey, Indexes, dedup_key_for, indexes, should_squash, with_indexes_mut};
use storage::{
    delete_dead_letter, delete_pending, load_dead_letter_opt, load_ops_by_ids, load_pending_opt,
    run_transition, store_dead_letter, store_pending,
};

pub use cleanup::delete_all_for_user;
pub use dead_letter::{
    dismiss_all_dead_letters, dismiss_from_dead_letter, retry_all_dead_letters,
    retry_from_dead_letter,
};
pub use queries::{is_current, list_dead_letter, list_pending, list_ready_pending, queue_counts};
pub use rebuild::init_indexes;

pub const PENDING_OPS_TABLE: &str = "oo_pending_ops";
pub const PENDING_OPS_COLS: u32 = 2;
pub const COL_PENDING: u32 = 0;
pub const COL_DEAD_LETTER: u32 = 1;

const COMPLETION_MARKER_PREFIX: &str = "[completed-op]";
const COMPLETION_MARKER_MESSAGE: &str =
    "[completed-op] Completed successfully before queue-row cleanup finished";
const ROW_CLEANUP_MARKER_PREFIX: &str = "[cleanup-row]";
const ROW_CLEANUP_MARKER_MESSAGE: &str =
    "[cleanup-row] Removing stale queue residue after partial cleanup failure";

// ---------------------------------------------------------------------------
// Key helpers
// ---------------------------------------------------------------------------

pub const fn id_to_key(id: u64) -> [u8; 8] {
    id.to_le_bytes()
}

pub fn key_to_id(key: &[u8]) -> Option<u64> {
    <[u8; 8]>::try_from(key).map_or_else(
        |_| {
            report_nonfatal(
                "sync.pending_ops",
                "Malformed op key (expected 8 bytes)",
                format!("len={}", key.len()),
            );
            None
        },
        |arr| Some(u64::from_le_bytes(arr)),
    )
}

fn dedup_lock_key(dedup_key: &DedupKey) -> Vec<u8> {
    let mut key = Vec::from(&b"sync.pending_ops.dedup\0"[..]);
    key.extend_from_slice(dedup_key.0.as_ref().as_bytes());
    key.push(0);
    key.extend_from_slice(format!("{:?}", dedup_key.1).as_bytes());
    key.push(0);
    if let Some(target_key) = dedup_key.2.as_deref() {
        key.extend_from_slice(target_key.as_bytes());
    }
    key
}

async fn lock_dedup_keys(keys: Vec<DedupKey>) -> Vec<OwnedMutexGuard<()>> {
    let mut serialized: Vec<Vec<u8>> = keys.iter().map(dedup_lock_key).collect();
    serialized.sort();
    serialized.dedup();

    let mut guards = Vec::with_capacity(serialized.len());
    for key in serialized {
        guards.push(lock_store(&key).await);
    }
    guards
}

async fn lock_related_dedup_keys(
    op: &PendingOperation,
    old_op: Option<&PendingOperation>,
) -> Vec<OwnedMutexGuard<()>> {
    let mut keys = Vec::new();
    if should_squash(op.op_type) {
        keys.push(dedup_key_for(op));
    }
    if let Some(old) = old_op.filter(|old| should_squash(old.op_type)) {
        keys.push(dedup_key_for(old));
    }
    lock_dedup_keys(keys).await
}

fn is_current_locked(idx: &Indexes, op: &PendingOperation) -> bool {
    let current_version = idx
        .pending
        .by_id
        .get(&op.id)
        .is_some_and(|(_, seq, _)| *seq == op.sequence_number);
    if !current_version {
        return false;
    }
    if should_squash(op.op_type) {
        idx.dedup.get(&dedup_key_for(op)).copied() == Some(op.id)
    } else {
        true
    }
}

const fn column_name(column: u32) -> &'static str {
    if column == COL_PENDING {
        "pending"
    } else {
        "dead-letter"
    }
}

fn completion_marker(op: &PendingOperation) -> PendingOperation {
    let mut marker = op.clone();
    marker.last_error = COMPLETION_MARKER_MESSAGE.to_string();
    marker.scheduled_at = u64::MAX;
    marker
}

fn row_cleanup_marker(op: &PendingOperation, column: u32) -> PendingOperation {
    let mut marker = op.clone();
    marker.last_error = format!("{ROW_CLEANUP_MARKER_MESSAGE} ({})", column_name(column));
    marker.scheduled_at = u64::MAX;
    marker
}

fn is_completion_marker(op: &PendingOperation) -> bool {
    op.scheduled_at == u64::MAX && op.last_error.starts_with(COMPLETION_MARKER_PREFIX)
}

fn is_row_cleanup_marker(op: &PendingOperation) -> bool {
    op.scheduled_at == u64::MAX && op.last_error.starts_with(ROW_CLEANUP_MARKER_PREFIX)
}

async fn store_row(column: u32, op: &PendingOperation) -> Result<()> {
    if column == COL_PENDING {
        store_pending(op).await
    } else {
        store_dead_letter(op).await
    }
}

async fn delete_row(column: u32, id: u64) -> Result<()> {
    if column == COL_PENDING {
        delete_pending(id).await
    } else {
        delete_dead_letter(id).await
    }
}

async fn persist_completion_marker(op: &PendingOperation) -> Result<()> {
    let marker = completion_marker(op);
    match store_pending(&marker).await {
        Ok(()) => Ok(()),
        Err(pending_error) => store_dead_letter(&marker).await.map_err(|dead_letter_error| {
            anyhow!(
                "failed to persist completion marker: pending={pending_error:#}; dead_letter={dead_letter_error:#}"
            )
        }),
    }
}

async fn persist_row_cleanup_marker(column: u32, op: &PendingOperation) -> Result<()> {
    store_row(column, &row_cleanup_marker(op, column)).await
}

async fn delete_row_or_mark_cleanup(
    column: u32,
    op: &PendingOperation,
    marked_context: &'static str,
    failure_context: &'static str,
) -> bool {
    match delete_row(column, op.id).await {
        Ok(()) => true,
        Err(delete_error) => match persist_row_cleanup_marker(column, op).await {
            Ok(()) => {
                report_nonfatal(
                    "sync.pending_ops",
                    marked_context,
                    format!("id={}: {delete_error:#}", op.id),
                );
                true
            }
            Err(marker_error) => {
                report_nonfatal(
                    "sync.pending_ops",
                    failure_context,
                    format!(
                        "id={}: delete={delete_error:#}; marker={marker_error:#}",
                        op.id
                    ),
                );
                false
            }
        },
    }
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Safety gap added to the persisted max sequence number on restart.
/// Prevents duplicate sequence numbers if ops were enqueued but not
/// fully persisted before a crash.
///
/// Combined with the `+1` offset in `next_sequence_number`, the first
/// sequence number issued after restart is at least `max_persisted + 101`,
/// providing ≥101 slots of crash safety.
const SEQ_RESTART_GAP: u64 = 100;

/// Monotonic sequence counter — seeded from `init_indexes` scan, no `TableDB` I/O.
static SEQ_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn next_sequence_number() -> u64 {
    SEQ_COUNTER.fetch_add(1, Ordering::Acquire) + 1
}

pub async fn enqueue(op: PendingOperation) -> Result<()> {
    flow::enqueue(op).await
}

pub async fn update_op(op: PendingOperation) -> Result<()> {
    flow::update_op(op).await
}

pub async fn complete(op: &PendingOperation) -> Result<()> {
    flow::complete(op).await
}

pub async fn move_to_dead_letter(op: PendingOperation) -> Result<()> {
    flow::move_to_dead_letter(op).await
}
