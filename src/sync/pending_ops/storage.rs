//! Table store persistence for pending operations and dead-letter queue.

use std::{future::Future, sync::Arc};

use anyhow::Result;
use veilid_core::TableDB;

use crate::{
    models::pending_operation::{PENDING_OP_SCHEMA_VERSION, PendingOperation},
    storage::background_errors::report_nonfatal,
    storage::migration::enqueue_stale_rewrite,
    veilid::table_store,
};

use super::{
    COL_DEAD_LETTER, COL_PENDING, PENDING_OPS_COLS, PENDING_OPS_TABLE,
    indexes::{Indexes, with_indexes_mut},
};

const PENDING_OP_TYPE_NAME: &str = "PendingOperation";

pub(super) fn queue_stale_pending_rewrite(
    column: u32,
    key: &[u8],
    op: &PendingOperation,
    version: u32,
) {
    if version >= PENDING_OP_SCHEMA_VERSION {
        return;
    }
    match op.to_bytes() {
        Ok(cleaned) => {
            enqueue_stale_rewrite(
                PENDING_OPS_TABLE,
                PENDING_OPS_COLS,
                column,
                key.to_vec(),
                cleaned,
                PENDING_OP_TYPE_NAME,
            );
        }
        Err(e) => report_nonfatal("sync.pending_ops", "Failed to serialize pending op for stale rewrite (schema corruption)", e),
    }
}

pub(super) async fn open_table() -> Result<Arc<TableDB>> {
    table_store::open_table(PENDING_OPS_TABLE, PENDING_OPS_COLS).await
}

pub(super) async fn load_pending_opt(id: u64) -> Result<Option<PendingOperation>> {
    let key = super::id_to_key(id);
    let Some(bytes) =
        table_store::load_opt(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &key).await?
    else {
        return Ok(None);
    };
    match PendingOperation::from_bytes_with_version(&bytes) {
        Ok((op, version)) => {
            queue_stale_pending_rewrite(COL_PENDING, &key, &op, version);
            Ok(Some(op))
        }
        Err(e) => {
            report_nonfatal(
                "sync.pending_ops",
                "Deleting corrupt pending op",
                format!("id={id}: {e}"),
            );
            delete_pending(id).await?;
            Ok(None)
        }
    }
}

pub(super) async fn load_dead_letter_opt(id: u64) -> Result<Option<PendingOperation>> {
    let key = super::id_to_key(id);
    let Some(bytes) =
        table_store::load_opt(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_DEAD_LETTER, &key).await?
    else {
        return Ok(None);
    };
    match PendingOperation::from_bytes_with_version(&bytes) {
        Ok((op, version)) => {
            queue_stale_pending_rewrite(COL_DEAD_LETTER, &key, &op, version);
            Ok(Some(op))
        }
        Err(e) => {
            report_nonfatal(
                "sync.pending_ops",
                "Deleting corrupt dead-letter op",
                format!("id={id}: {e}"),
            );
            delete_dead_letter(id).await?;
            Ok(None)
        }
    }
}

pub(super) async fn store_pending(op: &PendingOperation) -> Result<()> {
    table_store::store(
        PENDING_OPS_TABLE,
        PENDING_OPS_COLS,
        COL_PENDING,
        &super::id_to_key(op.id),
        &op.to_bytes()?,
    )
    .await
}

pub(super) async fn store_dead_letter(op: &PendingOperation) -> Result<()> {
    table_store::store(
        PENDING_OPS_TABLE,
        PENDING_OPS_COLS,
        COL_DEAD_LETTER,
        &super::id_to_key(op.id),
        &op.to_bytes()?,
    )
    .await
}

pub(super) async fn delete_pending(id: u64) -> Result<()> {
    table_store::delete(
        PENDING_OPS_TABLE,
        PENDING_OPS_COLS,
        COL_PENDING,
        &super::id_to_key(id),
    )
    .await
}

pub(super) async fn delete_dead_letter(id: u64) -> Result<()> {
    table_store::delete(
        PENDING_OPS_TABLE,
        PENDING_OPS_COLS,
        COL_DEAD_LETTER,
        &super::id_to_key(id),
    )
    .await
}

pub(super) async fn load_ops_by_ids(ids: &[u64], col: u32) -> Result<Vec<PendingOperation>> {
    let table = table_store::Table::open(PENDING_OPS_TABLE, PENDING_OPS_COLS).await?;

    // Parallel fetch phase: issue all DB reads concurrently via join_all.
    // Table is Arc-backed, so cloning is a pointer bump.
    let read_results = futures_util::future::join_all(ids.iter().map(|&id| {
        let table = table.clone();
        async move { (id, table.load_opt(col, &id.to_le_bytes()).await) }
    }))
    .await;

    // Sequential processing phase: deserialize results and handle errors
    // (error handling has side effects: delete + index mutation).
    let mut ops = Vec::with_capacity(ids.len());
    for (id, read_result) in read_results {
        let Some(bytes) = read_result? else {
            continue;
        };

        match PendingOperation::from_bytes_with_version(&bytes) {
            Ok((op, version)) => {
                queue_stale_pending_rewrite(col, &id.to_le_bytes(), &op, version);
                ops.push(op);
            }
            Err(e) => {
                let domain = "sync.pending_ops";
                let context = if col == COL_PENDING {
                    "Deleting corrupt pending op during batch load"
                } else {
                    "Deleting corrupt dead-letter op during batch load"
                };
                report_nonfatal(domain, context, format!("id={id}: {e}"));

                if col == COL_PENDING {
                    delete_pending(id).await?;
                } else {
                    delete_dead_letter(id).await?;
                }

                with_indexes_mut(|idx| {
                    if col == COL_PENDING {
                        idx.remove_pending_and_dedup(id, None);
                    } else {
                        idx.dismiss_dead_letter(id);
                    }
                })
                .await;
            }
        }
    }
    Ok(ops)
}

pub(super) async fn run_transition<F, U>(persist: F, update_indexes: U) -> Result<()>
where
    F: Future<Output = Result<()>>,
    U: FnOnce(&mut Indexes),
{
    persist.await?;
    with_indexes_mut(update_indexes).await;
    Ok(())
}
