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
use dioxus::logger::tracing::warn;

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

/// Table storing archived snapshots for all `CrdtModel` types.
const SNAPSHOTS_TABLE: &str = "oo_snapshots";

/// Columns: 0 = snapshot index (list of timestamps), 1 = snapshot data blobs.
const SNAPSHOTS_COLS: u32 = 2;
const COL_INDEX: u32 = 0;
const COL_DATA: u32 = 1;

/// Default compaction threshold in bytes. When the automerge doc exceeds this,
/// a snapshot is taken and the doc is compacted to a fresh document.
pub use crate::config::storage::COMPACTION_THRESHOLD as DEFAULT_COMPACTION_THRESHOLD;

use crate::config;

// ── Retention policy ────────────────────────────────────────────────────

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
    /// Returns the retention window in milliseconds, or `None` for `Forever`.
    const fn retention_ms(self) -> Option<u64> {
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

// ── Snapshot entry ──────────────────────────────────────────────────────

/// A single archived snapshot with metadata.
#[derive(Debug, Clone)]
pub struct SnapshotEntry {
    /// Milliseconds since epoch when the snapshot was taken.
    pub timestamp: u64,
    /// Size of the Cap'n Proto snapshot in bytes.
    pub size: u32,
}

// ── Storage keys ────────────────────────────────────────────────────────

/// Builds the index key for a model's snapshot list.
fn index_key(model_id: &str, account_key: &[u8]) -> Vec<u8> {
    let mut key = Vec::with_capacity(model_id.len() + 1 + account_key.len());
    key.extend_from_slice(model_id.as_bytes());
    key.push(0);
    key.extend_from_slice(account_key);
    key
}

/// Builds the data key for a specific snapshot blob.
fn data_key(model_id: &str, account_key: &[u8], timestamp: u64) -> Vec<u8> {
    let mut key = index_key(model_id, account_key);
    key.push(0);
    key.extend_from_slice(&timestamp.to_le_bytes());
    key
}

const SNAPSHOT_INDEX_LOCK_PREFIX: &[u8] = b"\0oo.snapshot-index\0";

fn snapshot_index_lock_key(model_id: &str, account_key: &[u8]) -> Vec<u8> {
    let mut key = Vec::with_capacity(
        SNAPSHOT_INDEX_LOCK_PREFIX.len() + model_id.len() + 1 + account_key.len(),
    );
    key.extend_from_slice(SNAPSHOT_INDEX_LOCK_PREFIX);
    key.extend_from_slice(model_id.as_bytes());
    key.push(0);
    key.extend_from_slice(account_key);
    key
}

fn next_snapshot_timestamp(entries: &[SnapshotEntry], requested: u64) -> u64 {
    entries.iter().fold(requested, |next, entry| {
        next.max(entry.timestamp.saturating_add(1))
    })
}

// ── Index serialization (simple binary: count + [timestamp, size] pairs) ─

fn serialize_index(entries: &[SnapshotEntry]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(4 + entries.len() * 12);
    // SAFETY: Snapshot count is bounded by MAX_SNAPSHOTS config; well under u32::MAX.
    #[allow(clippy::cast_possible_truncation)]
    let count = entries.len() as u32;
    buf.extend_from_slice(&count.to_le_bytes());
    for entry in entries {
        buf.extend_from_slice(&entry.timestamp.to_le_bytes());
        buf.extend_from_slice(&entry.size.to_le_bytes());
    }
    buf
}

fn deserialize_index(bytes: &[u8]) -> Vec<SnapshotEntry> {
    if bytes.len() < 4 {
        return Vec::new();
    }
    let declared_count = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    // Clamp to guard against a corrupt/crafted index triggering huge allocation.
    let count = declared_count.min(config::storage::MAX_SNAPSHOTS);
    let mut entries = Vec::with_capacity(count);
    let mut offset = 4;
    for _ in 0..count {
        if offset + 12 > bytes.len() {
            break;
        }
        let timestamp =
            u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap_or_default());
        let size = u32::from_le_bytes(
            bytes[offset + 8..offset + 12]
                .try_into()
                .unwrap_or_default(),
        );
        entries.push(SnapshotEntry { timestamp, size });
        offset += 12;
    }
    if declared_count > config::storage::MAX_SNAPSHOTS {
        warn!(
            "Snapshot index declared {declared_count} entries, clamped to MAX_SNAPSHOTS={}. {} entries loaded.",
            config::storage::MAX_SNAPSHOTS,
            entries.len()
        );
    } else if entries.len() < declared_count {
        warn!(
            "Snapshot index truncated: read {} of {declared_count} declared entries (partial write or corruption).",
            entries.len()
        );
    }
    entries
}

// ── Public API ──────────────────────────────────────────────────────────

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
    let ik = index_key(T::ID, account_key);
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
        let _guard = lock_store(&snapshot_index_lock_key(T::ID, account_key)).await;
        let mut entries = load_index(&ik).await?;
        let timestamp = next_snapshot_timestamp(&entries, now_epoch_millis());
        let dk = data_key(T::ID, account_key, timestamp);

        table_store::store(
            SNAPSHOTS_TABLE,
            SNAPSHOTS_COLS,
            COL_DATA,
            &dk,
            &current_snapshot,
        )
        .await?;

        // SAFETY: Individual snapshot sizes are bounded by DHT record limits (~32 KB); well under u32::MAX.
        #[allow(clippy::cast_possible_truncation)]
        entries.push(SnapshotEntry {
            timestamp,
            size: current_snapshot.len() as u32,
        });

        prune_entries::<T>(account_key, &mut entries, policy).await;
        table_store::store(
            SNAPSHOTS_TABLE,
            SNAPSHOTS_COLS,
            COL_INDEX,
            &ik,
            &serialize_index(&entries),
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
    let ik = index_key(T::ID, account_key);
    load_index(&ik).await
}

/// Create a manual snapshot (user-initiated "save backup point").
pub async fn create_manual_snapshot<T: CrdtModel>(account_key: &[u8], value: &T) -> Result<u64> {
    let snapshot_bytes = value.pack()?;
    let ik = index_key(T::ID, account_key);
    let timestamp = {
        let _guard = lock_store(&snapshot_index_lock_key(T::ID, account_key)).await;
        let mut entries = load_index(&ik).await?;
        let timestamp = next_snapshot_timestamp(&entries, now_epoch_millis());
        let dk = data_key(T::ID, account_key, timestamp);

        table_store::store(
            SNAPSHOTS_TABLE,
            SNAPSHOTS_COLS,
            COL_DATA,
            &dk,
            &snapshot_bytes,
        )
        .await?;

        // SAFETY: Individual snapshot sizes are bounded by DHT record limits (~32 KB); well under u32::MAX.
        #[allow(clippy::cast_possible_truncation)]
        entries.push(SnapshotEntry {
            timestamp,
            size: snapshot_bytes.len() as u32,
        });

        enforce_hard_cap::<T>(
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
            &serialize_index(&entries),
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
    let ik = index_key(T::ID, account_key);
    let _guard = lock_store(&snapshot_index_lock_key(T::ID, account_key)).await;
    let mut entries = match load_index(&ik).await {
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
    prune_entries::<T>(account_key, &mut entries, policy).await;
    if entries.len() == before {
        return;
    }
    if let Err(e) = table_store::store(
        SNAPSHOTS_TABLE,
        SNAPSHOTS_COLS,
        COL_INDEX,
        &ik,
        &serialize_index(&entries),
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

fn snapshot_index_key_matches_account(key: &[u8], account_key: &[u8]) -> bool {
    key.iter()
        .position(|byte| *byte == 0)
        .is_some_and(|sep| key.get(sep + 1..) == Some(account_key))
}

fn snapshot_data_key_matches_account(key: &[u8], account_key: &[u8]) -> bool {
    key.iter().position(|byte| *byte == 0).is_some_and(|sep| {
        let Some(rest) = key.get(sep + 1..) else {
            return false;
        };
        rest.len() == account_key.len() + 1 + 8
            && rest.starts_with(account_key)
            && rest.get(account_key.len()) == Some(&0)
    })
}

pub async fn delete_all_for_account(account_key: &[u8]) -> Result<()> {
    let table = Table::open(SNAPSHOTS_TABLE, SNAPSHOTS_COLS).await?;
    let raw = table.raw();
    let data_keys: Vec<Vec<u8>> = raw
        .get_keys(COL_DATA)
        .await?
        .into_iter()
        .filter(|key| snapshot_data_key_matches_account(key, account_key))
        .collect();
    let index_keys: Vec<Vec<u8>> = raw
        .get_keys(COL_INDEX)
        .await?
        .into_iter()
        .filter(|key| snapshot_index_key_matches_account(key, account_key))
        .collect();

    for key in data_keys {
        table.delete(COL_DATA, &key).await?;
    }
    for key in index_keys {
        table.delete(COL_INDEX, &key).await?;
    }
    Ok(())
}

// ── Internal helpers ────────────────────────────────────────────────────

async fn load_index(ik: &[u8]) -> Result<Vec<SnapshotEntry>> {
    let entries = table_store::load_opt(SNAPSHOTS_TABLE, SNAPSHOTS_COLS, COL_INDEX, ik)
        .await?
        .map_or_else(Vec::new, |b| deserialize_index(&b));
    Ok(entries)
}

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
async fn enforce_hard_cap<T: CrdtModel>(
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

async fn prune_entries<T: CrdtModel>(
    account_key: &[u8],
    entries: &mut Vec<SnapshotEntry>,
    policy: RetentionPolicy,
) {
    let now = now_epoch_millis();

    // Time-based retention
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

    // Hard cap
    enforce_hard_cap::<T>(
        account_key,
        entries,
        "Failed to delete archived snapshot during hard-cap prune",
    )
    .await;
}
