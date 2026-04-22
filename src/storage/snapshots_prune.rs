use crate::{
    config,
    helpers::async_utils::now_epoch_millis,
    storage::{background_errors::report_nonfatal, store_trait::CrdtModel},
    veilid::table_store,
};

use super::snapshots_index::data_key;
use super::{COL_DATA, RetentionPolicy, SNAPSHOTS_COLS, SNAPSHOTS_TABLE, SnapshotEntry};

async fn delete_snapshot_blob<T: CrdtModel>(
    account_key: &[u8],
    timestamp: u64,
    context: &'static str,
) -> bool {
    let dk = data_key(T::ID, account_key, timestamp);
    match table_store::delete(SNAPSHOTS_TABLE, SNAPSHOTS_COLS, COL_DATA, &dk).await {
        Ok(()) => true,
        Err(e) => {
            report_nonfatal(
                "sync.snapshots",
                context,
                format!(
                    "model={} timestamp={} error={e}",
                    T::DISPLAY_NAME,
                    timestamp
                ),
            );
            false
        }
    }
}

/// Remove the oldest entries beyond `MAX_SNAPSHOTS`, deleting their blobs.
pub(super) async fn enforce_hard_cap<T: CrdtModel>(
    account_key: &[u8],
    entries: &mut Vec<SnapshotEntry>,
    context: &'static str,
) {
    let mut i = 0;
    while entries.len() > config::storage::MAX_SNAPSHOTS && i < entries.len() {
        if delete_snapshot_blob::<T>(account_key, entries[i].timestamp, context).await {
            entries.remove(i);
        } else {
            i += 1;
        }
    }
}

pub(super) async fn prune_entries<T: CrdtModel>(
    account_key: &[u8],
    entries: &mut Vec<SnapshotEntry>,
    policy: RetentionPolicy,
) {
    let now = now_epoch_millis();

    if let Some(window) = policy.retention_ms() {
        let cutoff = now.saturating_sub(window);
        let mut i = 0;
        while i < entries.len() {
            if entries[i].timestamp < cutoff {
                if delete_snapshot_blob::<T>(
                    account_key,
                    entries[i].timestamp,
                    "Failed to delete archived snapshot during retention prune",
                )
                .await
                {
                    entries.remove(i);
                } else {
                    i += 1;
                }
            } else {
                i += 1;
            }
        }
    }

    enforce_hard_cap::<T>(
        account_key,
        entries,
        "Failed to delete archived snapshot during hard-cap prune",
    )
    .await;
}
