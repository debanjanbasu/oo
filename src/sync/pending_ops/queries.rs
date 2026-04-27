use anyhow::Result;

use crate::models::pending_operation::PendingOperation;

use super::{COL_DEAD_LETTER, COL_PENDING, indexes, is_current_locked, load_ops_by_ids};

// SAFETY: Queue lengths are bounded by practical operation volume; well under u32::MAX.
#[allow(clippy::cast_possible_truncation)]
pub async fn queue_counts() -> (u32, u32) {
    let indexes = indexes().read().await;
    (
        indexes.pending.entries.len() as u32,
        indexes.dead_letter.entries.len() as u32,
    )
}

pub async fn list_dead_letter() -> Result<Vec<PendingOperation>> {
    let ids: Vec<u64> = indexes().read().await.dead_letter.entries.iter().copied().collect();
    load_ops_by_ids(&ids, COL_DEAD_LETTER).await
}

pub async fn list_pending() -> Result<Vec<PendingOperation>> {
    let ids: Vec<u64> = indexes()
        .read()
        .await
        .pending
        .entries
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
        for (scheduled_at, _, id) in &idx.pending.entries {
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
