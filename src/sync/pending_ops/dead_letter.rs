use anyhow::Result;

use crate::{
    config,
    helpers::bounded_concurrency::map_bounded,
    models::pending_operation::PendingOperation,
    storage::{background_errors::report_nonfatal, sync_status::refresh_sync_status},
};

use super::{
    COL_DEAD_LETTER, COL_PENDING, dedup_key_for, delete_dead_letter, delete_row_or_mark_cleanup,
    indexes, load_dead_letter_opt, load_pending_opt, lock_related_dedup_keys, run_transition,
    should_squash, store_pending, with_indexes_mut,
};

/// Handles the case where a retried DLQ op has been superseded by a newer pending
/// owner for the same dedup key. Cleans up the stale DLQ row and displaced pending
/// row, updates indexes, and optionally refreshes the sync status signal.
///
/// Returns `true` if a conflict was found and resolved (caller should return early).
async fn resolve_ownership_conflict(
    id: u64,
    op: &PendingOperation,
    owner_id: Option<u64>,
    displaced_pending: bool,
    stored_pending: Option<&PendingOperation>,
    refresh_status: bool,
) -> bool {
    let Some(owner) = owner_id else {
        return false;
    };
    // This op's dedup key already has a newer pending owner — discard the retry.
    let dead_letter_cleared = delete_row_or_mark_cleanup(
        COL_DEAD_LETTER,
        op,
        "Stored durable dead-letter cleanup marker after stale retry rejection",
        "Failed to durably clean stale dead-letter row rejected by newer pending owner",
    )
    .await;
    let pending_cleared = if displaced_pending && owner != id {
        delete_row_or_mark_cleanup(
            COL_PENDING,
            op,
            "Stored durable pending cleanup marker after stale retry rejection",
            "Failed to durably clean displaced pending row rejected by newer pending owner",
        )
        .await
    } else {
        false
    };
    with_indexes_mut(|idx| {
        if dead_letter_cleared {
            idx.remove_dead_letter(id, Some(op));
        }
        if displaced_pending && owner != id && pending_cleared {
            idx.remove_pending_and_dedup(id, stored_pending);
        }
    })
    .await;
    if refresh_status {
        refresh_sync_status().await;
    }
    true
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
                    idx.pending.by_id.contains_key(&id),
                )
            };
            let displaced_pending = indexed_pending || stored_pending.is_some();
            if resolve_ownership_conflict(
                id,
                &op,
                owner_id,
                displaced_pending,
                stored_pending.as_ref(),
                refresh_status,
            )
            .await
            {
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
                idx.remove_dead_letter(id, Some(&op));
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
    let ids: Vec<u64> = indexes().read().await.dead_letter.entries.iter().copied().collect();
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
    let ids: Vec<u64> = indexes().read().await.dead_letter.entries.iter().copied().collect();
    let dismissed = bulk_dead_letter_op(ids.clone(), "Failed to dismiss dead-lettered op", |id| {
        dismiss_from_dead_letter_inner(id, false)
    })
    .await;
    if !ids.is_empty() {
        refresh_sync_status().await;
    }
    Ok(dismissed)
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
