//! Pending operations queue for offline-first sync.
//!
//! Operations are persisted to `TableDB` when offline and processed when network
//! becomes available. Failed operations after max retries move to dead-letter queue.

mod indexes;
mod storage;

use std::{
    collections::{BTreeSet, HashMap},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use anyhow::{Result, anyhow};
use tokio::sync::OwnedMutexGuard;
use veilid_core::TableDB;

use crate::{
    config,
    helpers::{bounded_concurrency::map_bounded, store_lock::lock_store},
    models::pending_operation::{PendingOperation, seed_next_id},
    storage::{background_errors::report_nonfatal, sync_status::refresh_sync_status},
    sync::queue as sync_queue,
    veilid::table_store,
};

use indexes::{
    DedupKey, Indexes, dedup_key_for, indexes, pending_entry, should_squash, with_indexes_mut,
};
use storage::{
    delete_dead_letter, delete_pending, load_dead_letter_opt, load_ops_by_ids, load_pending_opt,
    open_table, queue_stale_pending_rewrite, run_transition, store_dead_letter, store_pending,
};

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

#[derive(Clone)]
struct QueuedRow {
    column: u32,
    op: PendingOperation,
}

struct RebuildState {
    pending: HashMap<u64, PendingOperation>,
    dead_letter: HashMap<u64, PendingOperation>,
    stale_rows: HashMap<(u32, u64), StaleRow>,
    completion_marker_ids: BTreeSet<u64>,
    max_id: u64,
    max_seq: u64,
}

struct StaleRow {
    op: PendingOperation,
    context: &'static str,
}

impl RebuildState {
    fn new() -> Self {
        Self {
            pending: HashMap::new(),
            dead_letter: HashMap::new(),
            stale_rows: HashMap::new(),
            completion_marker_ids: BTreeSet::new(),
            max_id: 0,
            max_seq: 0,
        }
    }

    fn record(&mut self, id: u64, op: &PendingOperation) {
        self.max_id = self.max_id.max(id);
        self.max_seq = self.max_seq.max(op.sequence_number);
    }

    fn mark_stale(&mut self, column: u32, op: PendingOperation, reason: &'static str) {
        self.stale_rows.insert(
            (column, op.id),
            StaleRow {
                op,
                context: reason,
            },
        );
    }
}

struct RebuiltIndexes {
    pending: BTreeSet<(u64, u64, u64)>,
    pending_by_id: HashMap<u64, (u64, u64, u64)>,
    dead_letter: BTreeSet<u64>,
    dedup: HashMap<DedupKey, u64>,
    dedup_by_id: HashMap<u64, DedupKey>,
}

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
        .pending_by_id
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

const fn row_rank(row: &QueuedRow) -> (u64, u8, u64) {
    (
        row.op.sequence_number,
        if row.column == COL_DEAD_LETTER { 1 } else { 0 },
        row.op.id,
    )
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

async fn scan_pending_rows(table: &Arc<TableDB>, state: &mut RebuildState) -> Result<()> {
    for key in table.get_keys(COL_PENDING).await? {
        let Some(id) = key_to_id(&key) else {
            table.delete(COL_PENDING, &key).await?;
            continue;
        };
        let Some(bytes) =
            table_store::load_opt(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &key).await?
        else {
            continue;
        };
        match PendingOperation::from_bytes_with_version(&bytes) {
            Ok((op, version)) => {
                queue_stale_pending_rewrite(COL_PENDING, &key, &op, version);
                state.record(id, &op);
                if is_completion_marker(&op) {
                    state.completion_marker_ids.insert(id);
                    state.mark_stale(
                        COL_PENDING,
                        op,
                        "Removing completed-op marker from pending column during rebuild",
                    );
                } else if is_row_cleanup_marker(&op) {
                    state.mark_stale(
                        COL_PENDING,
                        op,
                        "Removing row-cleanup marker from pending column during rebuild",
                    );
                } else {
                    state.pending.insert(id, op);
                }
            }
            Err(error) => {
                report_nonfatal(
                    "sync.pending_ops",
                    "Deleting corrupt pending op at init",
                    format!("id={id}: {error}"),
                );
                table.delete(COL_PENDING, &key).await?;
            }
        }
    }
    Ok(())
}

async fn scan_dead_letter_rows(table: &Arc<TableDB>, state: &mut RebuildState) -> Result<()> {
    for key in table.get_keys(COL_DEAD_LETTER).await? {
        let Some(id) = key_to_id(&key) else {
            table.delete(COL_DEAD_LETTER, &key).await?;
            continue;
        };
        let Some(bytes) =
            table_store::load_opt(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_DEAD_LETTER, &key)
                .await?
        else {
            continue;
        };
        match PendingOperation::from_bytes_with_version(&bytes) {
            Ok((op, version)) => {
                queue_stale_pending_rewrite(COL_DEAD_LETTER, &key, &op, version);
                state.record(id, &op);
                if is_completion_marker(&op) {
                    state.completion_marker_ids.insert(id);
                    state.mark_stale(
                        COL_DEAD_LETTER,
                        op,
                        "Removing completed-op marker from dead-letter column during rebuild",
                    );
                } else if is_row_cleanup_marker(&op) {
                    state.mark_stale(
                        COL_DEAD_LETTER,
                        op,
                        "Removing row-cleanup marker from dead-letter column during rebuild",
                    );
                } else {
                    state.dead_letter.insert(id, op);
                }
            }
            Err(error) => {
                report_nonfatal(
                    "sync.pending_ops",
                    "Deleting corrupt dead-letter op at init",
                    format!("id={id}: {error}"),
                );
                table.delete(COL_DEAD_LETTER, &key).await?;
            }
        }
    }
    Ok(())
}

fn prune_shadowed_rebuild_rows(state: &mut RebuildState) {
    for id in state.completion_marker_ids.clone() {
        if let Some(op) = state.pending.remove(&id) {
            state.mark_stale(
                COL_PENDING,
                op,
                "Removing pending row shadowed by completed-op marker during rebuild",
            );
        }
        if let Some(op) = state.dead_letter.remove(&id) {
            state.mark_stale(
                COL_DEAD_LETTER,
                op,
                "Removing dead-letter row shadowed by completed-op marker during rebuild",
            );
        }
    }

    for id in state.dead_letter.clone().into_keys() {
        if let Some(op) = state.pending.remove(&id) {
            state.mark_stale(
                COL_PENDING,
                op,
                "Removing pending row shadowed by dead-letter row during rebuild",
            );
        }
    }
}

fn prune_dedup_rebuild_rows(state: &mut RebuildState) {
    let mut dedup_groups = HashMap::<DedupKey, Vec<QueuedRow>>::new();
    for op in state.pending.values() {
        if should_squash(op.op_type) {
            dedup_groups
                .entry(dedup_key_for(op))
                .or_default()
                .push(QueuedRow {
                    column: COL_PENDING,
                    op: op.clone(),
                });
        }
    }
    for op in state.dead_letter.values() {
        if should_squash(op.op_type) {
            dedup_groups
                .entry(dedup_key_for(op))
                .or_default()
                .push(QueuedRow {
                    column: COL_DEAD_LETTER,
                    op: op.clone(),
                });
        }
    }

    for rows in dedup_groups.into_values() {
        if rows.len() < 2 {
            continue;
        }
        let winner = rows
            .iter()
            .max_by_key(|row| row_rank(row))
            .map(|row| (row.column, row.op.id));
        for row in rows {
            if Some((row.column, row.op.id)) == winner {
                continue;
            }
            if row.column == COL_PENDING {
                state.pending.remove(&row.op.id);
            } else {
                state.dead_letter.remove(&row.op.id);
            }
            state.mark_stale(
                row.column,
                row.op,
                "Removing stale dedup duplicate during rebuild",
            );
        }
    }
}

fn build_rebuilt_indexes(state: &RebuildState) -> RebuiltIndexes {
    let mut pending = BTreeSet::new();
    let mut pending_by_id = HashMap::new();
    let mut dead_letter = BTreeSet::new();
    let mut dedup = HashMap::new();
    let mut dedup_by_id = HashMap::new();

    for (id, op) in &state.pending {
        let entry = pending_entry(op);
        pending.insert(entry);
        pending_by_id.insert(*id, entry);
        if should_squash(op.op_type) {
            let dedup_key = dedup_key_for(op);
            dedup.insert(dedup_key.clone(), *id);
            dedup_by_id.insert(*id, dedup_key);
        }
    }
    for id in state.dead_letter.keys().copied() {
        dead_letter.insert(id);
    }

    RebuiltIndexes {
        pending,
        pending_by_id,
        dead_letter,
        dedup,
        dedup_by_id,
    }
}

async fn cleanup_rebuild_rows(table: &Arc<TableDB>, stale_rows: HashMap<(u32, u64), StaleRow>) {
    for ((column, id), stale) in stale_rows {
        let key = id_to_key(id);
        if let Err(delete_error) = table.delete(column, &key).await {
            match persist_row_cleanup_marker(column, &stale.op).await {
                Ok(()) => report_nonfatal(
                    "sync.pending_ops",
                    "Stored durable cleanup marker after rebuild stale-row delete failed",
                    format!(
                        "id={id}: original={}, delete={delete_error:#}",
                        stale.context
                    ),
                ),
                Err(marker_error) => report_nonfatal(
                    "sync.pending_ops",
                    stale.context,
                    format!("id={id}: delete={delete_error:#}; marker={marker_error:#}"),
                ),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Init
// ---------------------------------------------------------------------------

/// Rebuild the in-memory indexes by scanning the table store once.
pub async fn init_indexes() -> Result<()> {
    let table = open_table().await?;
    let mut state = RebuildState::new();

    scan_pending_rows(&table, &mut state).await?;
    scan_dead_letter_rows(&table, &mut state).await?;
    prune_shadowed_rebuild_rows(&mut state);
    prune_dedup_rebuild_rows(&mut state);

    let rebuilt = build_rebuilt_indexes(&state);
    cleanup_rebuild_rows(&table, state.stale_rows).await;
    drop(table);

    {
        let mut idx = indexes().write().await;
        idx.pending = rebuilt.pending;
        idx.pending_by_id = rebuilt.pending_by_id;
        idx.dead_letter = rebuilt.dead_letter;
        idx.dedup = rebuilt.dedup;
        idx.dedup_by_id = rebuilt.dedup_by_id;
    }
    seed_next_id(state.max_id.saturating_add(1));
    SEQ_COUNTER.store(
        state.max_seq.saturating_add(SEQ_RESTART_GAP),
        Ordering::Release,
    );
    refresh_sync_status().await;
    Ok(())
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
    let _guards = lock_related_dedup_keys(&op, None).await;
    let existing = if should_squash(op.op_type) {
        let idx = indexes().read().await;
        idx.dedup.get(&dedup_key_for(&op)).copied()
    } else {
        None
    };
    let existing_op = if let Some(id) = existing {
        load_pending_opt(id).await?
    } else {
        None
    };

    store_pending(&op).await?;

    if let Some(old_id) = existing.filter(|old_id| *old_id != op.id)
        && let Err(error) = delete_pending(old_id).await
    {
        report_nonfatal(
            "sync.pending_ops",
            "Failed to delete displaced dedup row after enqueue",
            format!("old_id={old_id}, new_id={}: {error:#}", op.id),
        );
    }

    with_indexes_mut(|idx| {
        if let Some(old_id) = existing.filter(|old_id| *old_id != op.id) {
            idx.remove_pending_and_dedup(old_id, existing_op.as_ref());
        }
        idx.upsert_pending(&op, None);
        idx.remove_dedup(op.id);
        if should_squash(op.op_type) {
            idx.set_dedup(&op);
        }
    })
    .await;

    sync_queue::get_sync_queue().notify_enqueue();
    refresh_sync_status().await;
    Ok(())
}

pub async fn update_op(op: PendingOperation) -> Result<()> {
    let old_op = load_pending_opt(op.id).await?;
    let _guards = lock_related_dedup_keys(&op, old_op.as_ref()).await;

    {
        let idx = indexes().read().await;
        if !is_current_locked(&idx, &op) {
            return Ok(());
        }
    }

    store_pending(&op).await?;

    with_indexes_mut(|idx| {
        if !is_current_locked(idx, &op) {
            return;
        }
        idx.upsert_pending(&op, old_op.as_ref());
        idx.remove_dedup(op.id);
        if should_squash(op.op_type) {
            idx.set_dedup(&op);
        }
    })
    .await;

    Ok(())
}

pub async fn complete(op: &PendingOperation) -> Result<()> {
    let _guards = lock_related_dedup_keys(op, None).await;

    let pending_row = load_pending_opt(op.id).await?;
    let dead_letter_row = load_dead_letter_opt(op.id).await?;
    if pending_row.is_none() && dead_letter_row.is_none() {
        with_indexes_mut(|idx| {
            idx.remove_pending_and_dedup(op.id, Some(op));
            idx.dead_letter.remove(&op.id);
        })
        .await;
        return Ok(());
    }

    let mut cleanup_failures = Vec::new();
    if pending_row.is_some()
        && let Err(error) = delete_pending(op.id).await
    {
        cleanup_failures.push(format!("pending delete failed: {error:#}"));
    }
    if dead_letter_row.is_some()
        && let Err(error) = delete_dead_letter(op.id).await
    {
        cleanup_failures.push(format!("dead-letter delete failed: {error:#}"));
    }
    if !cleanup_failures.is_empty() {
        let detail = cleanup_failures.join("; ");
        persist_completion_marker(op).await.map_err(|marker_error| {
            anyhow!(
                "failed to persist completion marker for id={}: cleanup_failures={detail}; marker_error={marker_error:#}",
                op.id
            )
        })?;
        report_nonfatal(
            "sync.pending_ops",
            "Stored durable completion marker after queue-row cleanup failed",
            format!("id={}: {detail}", op.id),
        );
    }

    with_indexes_mut(|idx| {
        idx.remove_pending_and_dedup(op.id, Some(op));
        idx.dead_letter.remove(&op.id);
    })
    .await;

    Ok(())
}

pub async fn move_to_dead_letter(op: PendingOperation) -> Result<()> {
    let _guards = lock_related_dedup_keys(&op, None).await;

    {
        let idx = indexes().read().await;
        if !is_current_locked(&idx, &op) {
            return Ok(());
        }
    }

    store_dead_letter(&op).await?;

    if let Err(error) = delete_pending(op.id).await {
        report_nonfatal(
            "sync.pending_ops",
            "Pending row delete failed after dead-letter persist; rebuild will self-heal duplicate",
            format!("id={}: {error:#}", op.id),
        );
    }

    with_indexes_mut(|idx| {
        idx.remove_pending_and_dedup(op.id, Some(&op));
        idx.dead_letter.insert(op.id);
    })
    .await;

    Ok(())
}

async fn retry_from_dead_letter_inner(
    id: u64,
    refresh_status: bool,
    notify_queue: bool,
) -> Result<()> {
    if let Some(mut op) = load_dead_letter_opt(id).await? {
        let _guards = lock_related_dedup_keys(&op, None).await;
        op.attempts = 0;
        op.last_error = String::new();

        if should_squash(op.op_type) {
            let dedup_key = dedup_key_for(&op);
            let stored_pending = load_pending_opt(id).await?;
            let (owner_id, indexed_pending) = {
                let idx = indexes().read().await;
                (
                    idx.dedup.get(&dedup_key).copied(),
                    idx.pending_by_id.contains_key(&id),
                )
            };
            let displaced_pending = indexed_pending || stored_pending.is_some();
            if owner_id.is_some() {
                let dead_letter_cleared = delete_row_or_mark_cleanup(
                    COL_DEAD_LETTER,
                    &op,
                    "Stored durable dead-letter cleanup marker after stale retry rejection",
                    "Failed to durably clean stale dead-letter row rejected by newer pending owner",
                )
                .await;
                let pending_cleared = if displaced_pending && owner_id != Some(id) {
                    delete_row_or_mark_cleanup(
                        COL_PENDING,
                        &op,
                        "Stored durable pending cleanup marker after stale retry rejection",
                        "Failed to durably clean displaced pending row rejected by newer pending owner",
                    )
                    .await
                } else {
                    false
                };
                with_indexes_mut(|idx| {
                    if dead_letter_cleared {
                        idx.dead_letter.remove(&id);
                    }
                    if displaced_pending && owner_id != Some(id) && pending_cleared {
                        idx.remove_pending_and_dedup(id, stored_pending.as_ref());
                    }
                })
                .await;
                if refresh_status {
                    refresh_sync_status().await;
                }
                return Ok(());
            }
        }

        store_pending(&op).await?;

        let dead_letter_cleared = delete_row_or_mark_cleanup(
            COL_DEAD_LETTER,
            &op,
            "Stored durable dead-letter cleanup marker after retry persist",
            "Failed to durably clean dead-letter residue after retry persist",
        )
        .await;

        with_indexes_mut(|idx| {
            idx.remove_pending_and_dedup(id, Some(&op));
            if dead_letter_cleared {
                idx.dead_letter.remove(&id);
            }
            idx.upsert_pending(&op, Some(&op));
            if should_squash(op.op_type) {
                idx.set_dedup(&op);
            }
        })
        .await;
    }

    if refresh_status {
        refresh_sync_status().await;
    }
    if notify_queue {
        crate::sync::queue::notify_sync();
    }
    Ok(())
}

pub async fn retry_from_dead_letter(id: u64) -> Result<()> {
    retry_from_dead_letter_inner(id, true, true).await
}

/// Moves ALL dead-lettered ops back to the pending queue for retry.
/// Called on network reconnect so stale failures get a fresh chance.
pub async fn retry_all_dead_letters() -> Result<u32> {
    let ids: Vec<u64> = indexes().read().await.dead_letter.iter().copied().collect();
    let retried = bulk_dead_letter_op(ids.clone(), "Failed to retry dead-lettered op", |id| {
        retry_from_dead_letter_inner(id, false, false)
    })
    .await;
    if !ids.is_empty() {
        refresh_sync_status().await;
        if retried > 0 {
            crate::sync::queue::notify_sync();
        }
    }
    Ok(retried)
}

async fn dismiss_from_dead_letter_inner(id: u64, refresh_status: bool) -> Result<()> {
    run_transition(delete_dead_letter(id), |idx| idx.dismiss_dead_letter(id)).await?;
    if refresh_status {
        refresh_sync_status().await;
    }
    Ok(())
}

pub async fn dismiss_from_dead_letter(id: u64) -> Result<()> {
    dismiss_from_dead_letter_inner(id, true).await
}

pub async fn dismiss_all_dead_letters() -> Result<u32> {
    let ids: Vec<u64> = indexes().read().await.dead_letter.iter().copied().collect();
    let dismissed = bulk_dead_letter_op(ids.clone(), "Failed to dismiss dead-lettered op", |id| {
        dismiss_from_dead_letter_inner(id, false)
    })
    .await;
    if !ids.is_empty() {
        refresh_sync_status().await;
    }
    Ok(dismissed)
}

async fn load_rows_for_user(
    table: &Arc<TableDB>,
    column: u32,
    username: &str,
) -> Result<Vec<PendingOperation>> {
    let mut rows = Vec::new();
    for key in table.get_keys(column).await? {
        let Some(id) = key_to_id(&key) else {
            continue;
        };
        let row = if column == COL_PENDING {
            load_pending_opt(id).await?
        } else {
            load_dead_letter_opt(id).await?
        };
        if let Some(op) = row.filter(|op| op.username.as_ref() == username) {
            rows.push(op);
        }
    }
    Ok(rows)
}

pub async fn delete_all_for_user(username: &str) -> Result<()> {
    let table = open_table().await?;
    let pending_rows = load_rows_for_user(&table, COL_PENDING, username).await?;
    let dead_letter_rows = load_rows_for_user(&table, COL_DEAD_LETTER, username).await?;
    let mut removed_any = false;

    for op in pending_rows {
        let _guards = lock_related_dedup_keys(&op, None).await;
        let cleared = delete_row_or_mark_cleanup(
            COL_PENDING,
            &op,
            "Stored durable pending cleanup marker during account cleanup",
            "Failed to durably clean pending row during account cleanup",
        )
        .await;
        if cleared {
            with_indexes_mut(|idx| idx.remove_pending_and_dedup(op.id, Some(&op))).await;
            removed_any = true;
        }
    }

    for op in dead_letter_rows {
        let _guards = lock_related_dedup_keys(&op, None).await;
        let cleared = delete_row_or_mark_cleanup(
            COL_DEAD_LETTER,
            &op,
            "Stored durable dead-letter cleanup marker during account cleanup",
            "Failed to durably clean dead-letter row during account cleanup",
        )
        .await;
        if cleared {
            with_indexes_mut(|idx| {
                idx.dead_letter.remove(&op.id);
            })
            .await;
            removed_any = true;
        }
    }

    if removed_any {
        refresh_sync_status().await;
    }
    Ok(())
}

/// Fans out a per-id async operation over all dead-letter ids with bounded concurrency.
/// Returns the count of successful operations.
// SAFETY: ids.len() is clamped to u32::MAX before cast; practical dead-letter counts are far smaller.
#[allow(clippy::cast_possible_truncation)]
async fn bulk_dead_letter_op<F, Fut>(
    ids: Vec<u64>,
    failure_context: &'static str,
    per_id_fn: F,
) -> u32
where
    F: Fn(u64) -> Fut + Clone + 'static,
    Fut: std::future::Future<Output = Result<()>> + 'static,
{
    if ids.is_empty() {
        return 0;
    }
    let (results, dropped) = map_bounded(ids, config::sync::BULK_OP_CONCURRENCY, move |id| {
        let per_id_fn = per_id_fn.clone();
        async move { per_id_fn(id).await }
    })
    .await;
    let mut succeeded = 0u32;
    for result in results {
        if let Err(error) = result {
            report_nonfatal("sync.pending_ops", failure_context, error);
            continue;
        }
        succeeded = succeeded.saturating_add(1);
    }
    if dropped > 0 {
        report_nonfatal(
            "sync.pending_ops",
            failure_context,
            format!("dead-letter workers dropped before completion: {dropped}"),
        );
    }

    succeeded
}

// SAFETY: Pending queue length is bounded by practical operation volume; well under u32::MAX.
#[allow(clippy::cast_possible_truncation)]
pub async fn count_pending() -> u32 {
    indexes().read().await.pending.len() as u32
}

// SAFETY: Dead-letter queue length is bounded by practical operation volume; well under u32::MAX.
#[allow(clippy::cast_possible_truncation)]
pub async fn count_dead_letter() -> u32 {
    indexes().read().await.dead_letter.len() as u32
}

pub async fn list_dead_letter() -> Result<Vec<PendingOperation>> {
    let ids: Vec<u64> = indexes().read().await.dead_letter.iter().copied().collect();
    load_ops_by_ids(&ids, COL_DEAD_LETTER).await
}

pub async fn list_pending() -> Result<Vec<PendingOperation>> {
    let ids: Vec<u64> = indexes()
        .read()
        .await
        .pending
        .iter()
        .map(|(_, _, id)| *id)
        .collect();
    load_ops_by_ids(&ids, COL_PENDING).await
}

/// Returns currently ready pending ops (`scheduled_at <= now`) plus the next
/// wake timestamp for the earliest future-scheduled op, if any.
pub async fn list_ready_pending(now: u64) -> Result<(Vec<PendingOperation>, Option<u64>)> {
    let (ids, next_wake_at) = {
        let idx = indexes().read().await;
        let mut ids = Vec::new();
        let mut next_wake_at = None;
        for (scheduled_at, _, id) in &idx.pending {
            if *scheduled_at > now {
                next_wake_at = Some(*scheduled_at);
                break;
            }
            ids.push(*id);
        }
        drop(idx);
        (ids, next_wake_at)
    };
    Ok((load_ops_by_ids(&ids, COL_PENDING).await?, next_wake_at))
}

/// Returns `true` if this op is still the current owner of its queue row.
/// Squashable ops must still own both the dedup key and the stored sequence.
pub async fn is_current(op: &PendingOperation) -> bool {
    let idx = indexes().read().await;
    is_current_locked(&idx, op)
}
