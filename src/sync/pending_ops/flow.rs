use anyhow::{Result, anyhow};

use crate::{
    models::pending_operation::PendingOperation,
    storage::{background_errors::report_nonfatal, sync_status::refresh_sync_status},
    sync::queue as sync_queue,
};

use super::{
    dedup_key_for, delete_dead_letter, delete_pending, indexes, is_current_locked,
    load_pending_opt, lock_related_dedup_keys, persist_completion_marker, should_squash,
    store_dead_letter, store_pending, with_indexes_mut,
};

pub(super) async fn enqueue(op: PendingOperation) -> Result<()> {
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

pub(super) async fn update_op(op: PendingOperation) -> Result<()> {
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

pub(super) async fn complete(op: &PendingOperation) -> Result<()> {
    let _guards = lock_related_dedup_keys(op, None).await;

    let mut cleanup_failures = Vec::new();
    if let Err(error) = delete_pending(op.id).await {
        cleanup_failures.push(format!("pending delete failed: {error:#}"));
    }
    if let Err(error) = delete_dead_letter(op.id).await {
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
        idx.remove_dead_letter(op.id, Some(op));
    })
    .await;

    Ok(())
}

pub(super) async fn move_to_dead_letter(op: PendingOperation) -> Result<()> {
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
        idx.insert_dead_letter(&op);
    })
    .await;

    Ok(())
}
