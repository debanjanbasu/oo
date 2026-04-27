use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, atomic::Ordering},
};

use anyhow::Result;
use veilid_core::TableDB;

use crate::{
    models::pending_operation::{PendingOperation, seed_next_id},
    storage::{background_errors::report_nonfatal, sync_status::refresh_sync_status},
    veilid::table_store,
};

use super::indexes::{DedupKey, Indexes, dedup_key_for, should_squash};
use super::storage::{open_table, queue_stale_pending_rewrite};
use super::{
    COL_DEAD_LETTER, COL_PENDING, PENDING_OPS_COLS, PENDING_OPS_TABLE, SEQ_COUNTER,
    SEQ_RESTART_GAP, id_to_key, indexes, is_completion_marker, is_row_cleanup_marker, key_to_id,
    persist_row_cleanup_marker,
};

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

const fn row_rank(row: &QueuedRow) -> (u64, u8, u64) {
    (
        row.op.sequence_number,
        if row.column == COL_DEAD_LETTER { 1 } else { 0 },
        row.op.id,
    )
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

fn build_rebuilt_indexes(state: &RebuildState) -> Indexes {
    let mut rebuilt = Indexes::default();

    for op in state.pending.values() {
        rebuilt.upsert_pending(op, None);
        if should_squash(op.op_type) {
            rebuilt.set_dedup(op);
        }
    }
    for op in state.dead_letter.values() {
        rebuilt.insert_dead_letter(op);
    }

    rebuilt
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

    *indexes().write().await = rebuilt;
    seed_next_id(state.max_id.saturating_add(1));
    SEQ_COUNTER.store(
        state.max_seq.saturating_add(SEQ_RESTART_GAP),
        Ordering::Release,
    );
    refresh_sync_status().await;
    Ok(())
}
