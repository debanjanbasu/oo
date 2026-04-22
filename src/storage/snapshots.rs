//! Snapshot archive and CRDT compaction for [`CrdtModel`] types.
//!
//! **Compaction**: When an automerge doc exceeds a size threshold, a timestamped
//! Cap'n Proto snapshot is archived and the working doc is replaced with a fresh
//! one (no history). Cross-device merge still works because `reconcile_write`
//! produces the correct current state regardless of history depth.
//!
//! **Time-travel**: Users can browse archived snapshots and restore individual
//! items that were deleted. Restore merges items back into the current state
//! (additive, never destructive).
//!
//! **Retention**: Users control how long snapshots are kept (30d / 90d / forever).

use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};

use crate::{
    helpers::{async_utils::now_epoch_millis, store_lock::lock_store},
    veilid::table_store::{self, Table},
};

use super::{
    background_errors::report_nonfatal,
    store_trait::{
        COL_AUTOMERGE, COL_SNAPSHOT, CrdtModel, DUAL_FORMAT_TABLE_COLS,
        load_automerge_current_marker,
    },
};

#[path = "snapshots_index.rs"]
mod snapshots_index;
#[path = "snapshots_prune.rs"]
mod snapshots_prune;

/// Table storing archived snapshots for all `CrdtModel` types.
pub(super) const SNAPSHOTS_TABLE: &str = "oo_snapshots";

/// Columns: 0 = snapshot index (list of timestamps), 1 = snapshot data blobs.
pub(super) const SNAPSHOTS_COLS: u32 = 2;
const COL_INDEX: u32 = 0;
pub(super) const COL_DATA: u32 = 1;

/// Default compaction threshold in bytes. When the automerge doc exceeds this,
/// a snapshot is taken and the doc is compacted to a fresh document.
pub use crate::config::storage::COMPACTION_THRESHOLD as DEFAULT_COMPACTION_THRESHOLD;

/// User-configurable retention policy for CRDT snapshots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Reconcile, Hydrate)]
pub enum RetentionPolicy {
    /// Keep snapshots for 30 days.
    #[default]
    Days30,
    /// Keep snapshots for 90 days.
    Days90,
    /// Keep all snapshots indefinitely.
    Forever,
}

impl RetentionPolicy {
    pub(super) const fn retention_ms(self) -> Option<u64> {
        match self {
            Self::Days30 => Some(30 * 24 * 60 * 60 * 1000),
            Self::Days90 => Some(90 * 24 * 60 * 60 * 1000),
            Self::Forever => None,
        }
    }

    /// Encode as a `u8` for Cap'n Proto serialization.
    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Days30 => 0,
            Self::Days90 => 1,
            Self::Forever => 2,
        }
    }

    /// Decode from a `u8` produced by [`to_u8`], defaulting to `Days30`.
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Days90,
            2 => Self::Forever,
            _ => Self::Days30,
        }
    }
}

/// A single archived snapshot with metadata.
#[derive(Debug, Clone)]
pub struct SnapshotEntry {
    /// Milliseconds since epoch when the snapshot was taken.
    pub timestamp: u64,
    /// Size of the Cap'n Proto snapshot in bytes.
    pub size: u32,
}

/// Check if the automerge doc needs compaction and perform it if so.
///
/// Called after every `save_local`. If the doc exceeds the threshold:
/// 1. Archive current Cap'n Proto snapshot with timestamp
/// 2. Replace automerge doc with a fresh one (no history)
/// 3. Apply retention policy to prune old snapshots
///
/// Returns `true` if compaction occurred.
pub async fn maybe_compact<T: CrdtModel>(
    account_key: &[u8],
    doc_bytes: &[u8],
    snapshot_bytes: &[u8],
    fresh_doc: &[u8],
    expected_marker: &[u8],
    threshold: usize,
    policy: RetentionPolicy,
) -> Result<bool> {
    if doc_bytes.len() <= threshold {
        return Ok(false);
    }

    let model_table = format!("oo_{}", T::ID);
    let ik = snapshots_index::index_key(T::ID, account_key);
    let _account_guard = lock_store(account_key).await;

    let Some(current_snapshot) = table_store::load_opt(
        &model_table,
        DUAL_FORMAT_TABLE_COLS,
        COL_SNAPSHOT,
        account_key,
    )
    .await?
    else {
        return Ok(false);
    };
    if current_snapshot != snapshot_bytes {
        return Ok(false);
    }

    let Some(current_doc) = table_store::load_opt(
        &model_table,
        DUAL_FORMAT_TABLE_COLS,
        COL_AUTOMERGE,
        account_key,
    )
    .await?
    else {
        return Ok(false);
    };
    if current_doc != doc_bytes {
        return Ok(false);
    }

    if load_automerge_current_marker(&model_table, account_key)
        .await?
        .as_deref()
        != Some(expected_marker)
    {
        return Ok(false);
    }

    {
        let _guard = lock_store(&snapshots_index::snapshot_index_lock_key(
            T::ID,
            account_key,
        ))
        .await;
        let mut entries = snapshots_index::load_index(&ik).await?;
        let timestamp = snapshots_index::next_snapshot_timestamp(&entries, now_epoch_millis());
        let dk = snapshots_index::data_key(T::ID, account_key, timestamp);

        table_store::store(
            SNAPSHOTS_TABLE,
            SNAPSHOTS_COLS,
            COL_DATA,
            &dk,
            &current_snapshot,
        )
        .await?;

        #[allow(clippy::cast_possible_truncation)]
        entries.push(SnapshotEntry {
            timestamp,
            size: current_snapshot.len() as u32,
        });

        snapshots_prune::prune_entries::<T>(account_key, &mut entries, policy).await;
        table_store::store(
            SNAPSHOTS_TABLE,
            SNAPSHOTS_COLS,
            COL_INDEX,
            &ik,
            &snapshots_index::serialize_index(&entries),
        )
        .await?;
    }

    table_store::store(
        &model_table,
        DUAL_FORMAT_TABLE_COLS,
        COL_AUTOMERGE,
        account_key,
        fresh_doc,
    )
    .await?;

    Ok(true)
}

/// List all archived snapshots for a model.
pub async fn list_snapshots<T: CrdtModel>(account_key: &[u8]) -> Result<Vec<SnapshotEntry>> {
    let ik = snapshots_index::index_key(T::ID, account_key);
    snapshots_index::load_index(&ik).await
}

/// Create a manual snapshot (user-initiated "save backup point").
pub async fn create_manual_snapshot<T: CrdtModel>(account_key: &[u8], value: &T) -> Result<u64> {
    let snapshot_bytes = value.pack()?;
    let ik = snapshots_index::index_key(T::ID, account_key);
    let timestamp = {
        let _guard = lock_store(&snapshots_index::snapshot_index_lock_key(
            T::ID,
            account_key,
        ))
        .await;
        let mut entries = snapshots_index::load_index(&ik).await?;
        let timestamp = snapshots_index::next_snapshot_timestamp(&entries, now_epoch_millis());
        let dk = snapshots_index::data_key(T::ID, account_key, timestamp);

        table_store::store(
            SNAPSHOTS_TABLE,
            SNAPSHOTS_COLS,
            COL_DATA,
            &dk,
            &snapshot_bytes,
        )
        .await?;

        #[allow(clippy::cast_possible_truncation)]
        entries.push(SnapshotEntry {
            timestamp,
            size: snapshot_bytes.len() as u32,
        });

        snapshots_prune::enforce_hard_cap::<T>(
            account_key,
            &mut entries,
            "Failed to delete archived snapshot during manual hard-cap cleanup",
        )
        .await;

        table_store::store(
            SNAPSHOTS_TABLE,
            SNAPSHOTS_COLS,
            COL_INDEX,
            &ik,
            &snapshots_index::serialize_index(&entries),
        )
        .await?;
        timestamp
    };
    Ok(timestamp)
}

/// Immediately applies a retention policy to a model's snapshots.
///
/// Called when the user changes the retention setting so old snapshots
/// are pruned right away — not deferred until the next compaction event.
pub async fn apply_retention<T: CrdtModel>(account_key: &[u8], policy: RetentionPolicy) {
    let ik = snapshots_index::index_key(T::ID, account_key);
    let _guard = lock_store(&snapshots_index::snapshot_index_lock_key(
        T::ID,
        account_key,
    ))
    .await;
    let mut entries = match snapshots_index::load_index(&ik).await {
        Ok(e) => e,
        Err(e) => {
            report_nonfatal(
                "sync.snapshots",
                "Failed to load snapshot index for retention",
                format!("model={} error={e}", T::DISPLAY_NAME),
            );
            return;
        }
    };
    if entries.is_empty() {
        return;
    }
    let before = entries.len();
    snapshots_prune::prune_entries::<T>(account_key, &mut entries, policy).await;
    if entries.len() == before {
        return;
    }
    if let Err(e) = table_store::store(
        SNAPSHOTS_TABLE,
        SNAPSHOTS_COLS,
        COL_INDEX,
        &ik,
        &snapshots_index::serialize_index(&entries),
    )
    .await
    {
        report_nonfatal(
            "sync.snapshots",
            "Failed to save index after retention prune",
            format!("model={} error={e}", T::DISPLAY_NAME),
        );
    }
}

pub async fn delete_all_for_account(account_key: &[u8]) -> Result<()> {
    let table = Table::open(SNAPSHOTS_TABLE, SNAPSHOTS_COLS).await?;
    let raw = table.raw();
    let data_keys: Vec<Vec<u8>> = raw
        .get_keys(COL_DATA)
        .await?
        .into_iter()
        .filter(|key| snapshots_index::snapshot_data_key_matches_account(key, account_key))
        .collect();
    let index_keys: Vec<Vec<u8>> = raw
        .get_keys(COL_INDEX)
        .await?
        .into_iter()
        .filter(|key| snapshots_index::snapshot_index_key_matches_account(key, account_key))
        .collect();

    for key in data_keys {
        table.delete(COL_DATA, &key).await?;
    }
    for key in index_keys {
        table.delete(COL_INDEX, &key).await?;
    }
    Ok(())
}
