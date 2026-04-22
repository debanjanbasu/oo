use std::collections::BTreeSet;

use anyhow::Result;

use crate::storage::sync_status::refresh_sync_status;

use super::storage::open_table;
use super::{
    COL_DEAD_LETTER, COL_PENDING, delete_row_or_mark_cleanup, indexes, key_to_id, load_ops_by_ids,
    lock_related_dedup_keys, with_indexes_mut,
};

pub async fn delete_all_for_user(username: &str) -> Result<()> {
    let (mut pending_ids, mut dead_letter_ids) = {
        let idx = indexes().read().await;
        (
            idx.pending_ids_for_user(username)
                .into_iter()
                .collect::<BTreeSet<_>>(),
            idx.dead_letter_ids_for_user(username)
                .into_iter()
                .collect::<BTreeSet<_>>(),
        )
    };
    let table = open_table().await?;
    for key in table.get_keys(COL_PENDING).await? {
        if let Some(id) = key_to_id(&key) {
            pending_ids.insert(id);
        }
    }
    for key in table.get_keys(COL_DEAD_LETTER).await? {
        if let Some(id) = key_to_id(&key) {
            dead_letter_ids.insert(id);
        }
    }

    let pending_rows = load_ops_by_ids(&pending_ids.into_iter().collect::<Vec<_>>(), COL_PENDING)
        .await?
        .into_iter()
        .filter(|op| op.username.as_ref() == username)
        .collect::<Vec<_>>();
    let dead_letter_rows = load_ops_by_ids(
        &dead_letter_ids.into_iter().collect::<Vec<_>>(),
        COL_DEAD_LETTER,
    )
    .await?
    .into_iter()
    .filter(|op| op.username.as_ref() == username)
    .collect::<Vec<_>>();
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
            with_indexes_mut(|idx| idx.remove_dead_letter(op.id, Some(&op))).await;
            removed_any = true;
        }
    }

    if removed_any {
        refresh_sync_status().await;
    }
    Ok(())
}
