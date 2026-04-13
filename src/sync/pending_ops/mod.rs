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
        atomic::{AtomicU32, AtomicU64, Ordering},
    },
};

use anyhow::Result;
use tokio::sync::{Notify, Semaphore};

use crate::{
    config,
    helpers,
    models::pending_operation::{PendingOperation, seed_next_id},
    storage::{background_errors::report_nonfatal, sync_status::refresh_sync_status},
    sync::queue as sync_queue,
    veilid::table_store,
};

use indexes::{
    dedup_key_for, indexes, pending_entry, should_squash, with_indexes_mut,
};
use storage::{
    delete_dead_letter, delete_pending, load_dead_letter_opt, load_ops_by_ids, load_pending_opt,
    open_table, queue_stale_pending_rewrite, run_transition, store_dead_letter, store_pending,
};

pub const PENDING_OPS_TABLE: &str = "oo_pending_ops";
pub const PENDING_OPS_COLS: u32 = 2;
pub const COL_PENDING: u32 = 0;
pub const COL_DEAD_LETTER: u32 = 1;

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

// ---------------------------------------------------------------------------
// Init
// ---------------------------------------------------------------------------

/// Rebuild the in-memory indexes by scanning the table store once.
pub async fn init_indexes() -> Result<()> {

    let table = open_table().await?;
    let mut pending = BTreeSet::new();
    let mut pending_by_id = HashMap::new();
    let mut dead_letter = BTreeSet::new();
    let mut dedup = HashMap::new();
    let mut dedup_by_id = HashMap::new();
    let mut validated_dead_letters = BTreeSet::new();
    let mut max_id = 0u64;
    let mut max_seq = 0u64;

    for k in table.get_keys(COL_PENDING).await? {
        let Some(id) = key_to_id(&k) else {
            table_store::delete(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &k).await?;
            continue;
        };
        let Some(bytes) =
            table_store::load_opt(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &k).await?
        else {
            continue;
        };
        match PendingOperation::from_bytes_with_version(&bytes) {
            Ok((op, version)) => {
                queue_stale_pending_rewrite(COL_PENDING, &k, &op, version);
                max_id = max_id.max(id);
                max_seq = max_seq.max(op.sequence_number);
                let entry = (op.scheduled_at, op.sequence_number, id);
                pending.insert(entry);
                pending_by_id.insert(id, entry);
                if should_squash(op.op_type) {
                    let dk = dedup_key_for(&op);
                    dedup.insert(dk.clone(), id);
                    dedup_by_id.insert(id, dk);
                }
            }
            Err(e) => {
                report_nonfatal("sync.pending_ops", "Deleting corrupt pending op at init", format!("id={id}: {e}"));
                table_store::delete(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &k).await?;
            }
        }
    }
    for k in table.get_keys(COL_DEAD_LETTER).await? {
        let Some(id) = key_to_id(&k) else {
            table_store::delete(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_DEAD_LETTER, &k).await?;
            continue;
        };
        max_id = max_id.max(id);
        dead_letter.insert(id);
        if let Some(bytes) =
            table_store::load_opt(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_DEAD_LETTER, &k)
                .await?
        {
            match PendingOperation::from_bytes_with_version(&bytes) {
                Ok((op, version)) => {
                    max_seq = max_seq.max(op.sequence_number);
                    queue_stale_pending_rewrite(COL_DEAD_LETTER, &k, &op, version);
                    validated_dead_letters.insert(id);
                }
                Err(e) => {
                    report_nonfatal("sync.pending_ops", "Deleting corrupt dead-letter op at init", format!("id={id}: {e}"));
                    dead_letter.remove(&id);
                    table_store::delete(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_DEAD_LETTER, &k).await?;
                }
            }
        }
    }

    // Remove phantom dead-letter IDs with no valid backing row
    dead_letter.retain(|id| {
        if validated_dead_letters.contains(id) {
            true
        } else {
            report_nonfatal("sync.pending_ops", "Ghost dead-letter ID removed during rebuild", format!("id={id}"));
            false
        }
    });

    drop(table);

    {
        let mut idx = indexes().write().await;
        idx.pending = pending;
        idx.pending_by_id = pending_by_id;
        idx.dead_letter = dead_letter;
        idx.dedup = dedup;
        idx.dedup_by_id = dedup_by_id;
    }
    seed_next_id(max_id.saturating_add(1));
    SEQ_COUNTER.store(max_seq.saturating_add(SEQ_RESTART_GAP), Ordering::Release);
    refresh_sync_status().await;
    Ok(())
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Safety gap added to the persisted max sequence number on restart.
/// Prevents duplicate sequence numbers if ops were enqueued but not
/// fully persisted before a crash.
const SEQ_RESTART_GAP: u64 = 100;

/// Monotonic sequence counter — seeded from `init_indexes` scan, no `TableDB` I/O.
static SEQ_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn next_sequence_number() -> u64 {
    SEQ_COUNTER.fetch_add(1, Ordering::AcqRel) + 1
}

pub async fn enqueue(mut op: PendingOperation) -> Result<()> {
    let dedup_key = dedup_key_for(&op);
    let should_squash = should_squash(op.op_type);
    let existing_id = if should_squash {
        let idx = indexes().read().await;
        idx.dedup.get(&dedup_key).copied()
    } else {
        None
    };

    // For squashed ops, replace the existing op in-place (same ID) so we never
    // leave a stale pending row behind.
    if let Some(old_id) = existing_id {
        op.id = old_id;
        if let Some(old_op) = load_pending_opt(old_id).await? {
            op.sequence_number = old_op.sequence_number;
        }
    }

    store_pending(&op).await?;

    with_indexes_mut(|idx| {
        idx.upsert_pending(&op, None);
        if should_squash {
            if let Some(old_id) = idx.dedup.remove(&dedup_key)
                && old_id != op.id
            {
                idx.dedup_by_id.remove(&old_id);
            }
            idx.remove_dedup(op.id);
            idx.set_dedup(&op);
        }
    })
    .await;

    sync_queue::get_sync_queue().notify_enqueue();
    refresh_sync_status().await;
    Ok(())
}

pub async fn update_op(op: PendingOperation) -> Result<()> {
    // Read old op BEFORE acquiring the write lock (avoid I/O inside lock).
    let old_op = load_pending_opt(op.id).await?;

    run_transition(store_pending(&op), |idx| {
        idx.upsert_pending_with_dedup(&op, old_op.as_ref());
    })
    .await?;

    Ok(())
}

pub async fn remove(id: u64) -> Result<()> {
    let old_op = load_pending_opt(id).await?;

    run_transition(delete_pending(id), |idx| {
        idx.remove_pending_and_dedup(id, old_op.as_ref());
    })
    .await?;

    if let Err(e) = delete_dead_letter(id).await {
        report_nonfatal(
            "sync.pending_ops",
            "Failed to clean stale dead-letter row on pending remove",
            e,
        );
    }

    refresh_sync_status().await;
    Ok(())
}

/// Remove an op from in-memory indexes only (no DB write).
/// Used when DB delete fails to prevent infinite reprocess loops.
pub async fn force_forget(id: u64) {
    with_indexes_mut(|idx| {
        idx.remove_pending_and_dedup(id, None);
    })
    .await;
}

pub async fn move_to_dead_letter(op: PendingOperation) -> Result<()> {
    let id = op.id;
    let entry = pending_entry(&op);
    run_transition(
        async {
            store_dead_letter(&op).await?;
            delete_pending(op.id).await
        },
        move |idx| {
            if let Some(stored) = idx.pending_by_id.remove(&id) {
                idx.pending.remove(&stored);
            } else {
                idx.pending.remove(&entry);
            }
            idx.dead_letter.insert(id);
            idx.remove_dedup(id);
        },
    )
    .await?;

    refresh_sync_status().await;
    Ok(())
}

pub async fn retry_from_dead_letter(id: u64) -> Result<()> {
    if let Some(mut op) = load_dead_letter_opt(id).await? {
        op.attempts = 0;
        op.last_error = String::new();
        let entry = pending_entry(&op);
        let op_type = op.op_type;
        let username = op.username.clone();
        let target_key = op.target_key.as_deref().map(Arc::from);

        run_transition(
            async {
                store_pending(&op).await?;
                delete_dead_letter(id).await
            },
            move |idx| {
                idx.dead_letter.remove(&id);
                idx.pending.insert(entry);
                idx.pending_by_id.insert(id, entry);
                if should_squash(op_type) {
                    let dk = (username, op_type, target_key);
                    if let Some(old_id) = idx.dedup.insert(dk.clone(), id)
                        && old_id != id
                    {
                        idx.dedup_by_id.remove(&old_id);
                    }
                    idx.dedup_by_id.insert(id, dk);
                }
            },
        )
        .await?;
    }

    refresh_sync_status().await;
    crate::sync::queue::notify_sync();
    Ok(())
}

/// Moves ALL dead-lettered ops back to the pending queue for retry.
/// Called on network reconnect so stale failures get a fresh chance.
// SAFETY: ids.len() is clamped to u32::MAX before cast; practical dead-letter counts are far smaller.
#[allow(clippy::cast_possible_truncation)]
pub async fn retry_all_dead_letters() -> Result<u32> {
    let ids: Vec<u64> = indexes().read().await.dead_letter.iter().copied().collect();
    if ids.is_empty() {
        return Ok(0);
    }

    let retried = Arc::new(AtomicU32::new(0));
    let remaining = Arc::new(AtomicU32::new(ids.len().min(u32::MAX as usize) as u32));
    let done = Arc::new(Notify::new());
    let semaphore = Arc::new(Semaphore::new(config::sync::BULK_OP_CONCURRENCY));

    for id in ids {
        let sem = semaphore.clone();
        let ret = retried.clone();
        let rem = remaining.clone();
        let done_n = done.clone();
        helpers::spawn(async move {
            if let Ok(_permit) = sem.acquire().await {
                if let Err(e) = retry_from_dead_letter(id).await {
                    report_nonfatal("sync.pending_ops", "Failed to retry dead-lettered op", e);
                } else {
                    ret.fetch_add(1, Ordering::Relaxed);
                }
            }
            if rem.fetch_sub(1, Ordering::SeqCst) == 1 {
                done_n.notify_one();
            }
        });
    }

    if remaining.load(Ordering::SeqCst) > 0 {
        done.notified().await;
    }

    Ok(retried.load(Ordering::Relaxed))
}

pub async fn dismiss_from_dead_letter(id: u64) -> Result<()> {
    run_transition(delete_dead_letter(id), |idx| idx.dismiss_dead_letter(id)).await?;
    refresh_sync_status().await;
    Ok(())
}

// SAFETY: ids.len() is clamped to u32::MAX before cast; practical dead-letter counts are far smaller.
#[allow(clippy::cast_possible_truncation)]
pub async fn dismiss_all_dead_letters() -> Result<u32> {
    let ids: Vec<u64> = indexes().read().await.dead_letter.iter().copied().collect();
    if ids.is_empty() {
        return Ok(0);
    }

    let dismissed = Arc::new(AtomicU32::new(0));
    let remaining = Arc::new(AtomicU32::new(ids.len().min(u32::MAX as usize) as u32));
    let done = Arc::new(Notify::new());
    let semaphore = Arc::new(Semaphore::new(config::sync::BULK_OP_CONCURRENCY));

    for id in ids {
        let sem = semaphore.clone();
        let dis = dismissed.clone();
        let rem = remaining.clone();
        let done_n = done.clone();
        helpers::spawn(async move {
            if let Ok(_permit) = sem.acquire().await {
                if let Err(e) = dismiss_from_dead_letter(id).await {
                    report_nonfatal("sync.pending_ops", "Failed to dismiss dead-lettered op", e);
                } else {
                    dis.fetch_add(1, Ordering::Relaxed);
                }
            }
            if rem.fetch_sub(1, Ordering::SeqCst) == 1 {
                done_n.notify_one();
            }
        });
    }

    if remaining.load(Ordering::SeqCst) > 0 {
        done.notified().await;
    }

    Ok(dismissed.load(Ordering::Relaxed))
}

// SAFETY: Pending queue length is bounded by practical operation volume; well under u32::MAX.
#[allow(clippy::cast_possible_truncation)]
pub async fn count_pending() -> Result<u32> {
    Ok(indexes().read().await.pending.len() as u32)
}

// SAFETY: Dead-letter queue length is bounded by practical operation volume; well under u32::MAX.
#[allow(clippy::cast_possible_truncation)]
pub async fn count_dead_letter() -> Result<u32> {
    Ok(indexes().read().await.dead_letter.len() as u32)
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

/// Returns `true` if this op is still live in the queue.
/// Squashable ops check the dedup map; non-squashable ops check `pending_by_id`.
pub async fn is_current(op: &PendingOperation) -> bool {
    let idx = indexes().read().await;
    if should_squash(op.op_type) {
        let dk = dedup_key_for(op);
        idx.dedup.get(&dk).copied() == Some(op.id)
    } else {
        idx.pending_by_id.contains_key(&op.id)
    }
}
