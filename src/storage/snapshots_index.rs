use anyhow::Result;
use dioxus::logger::tracing::warn;

use crate::{config, veilid::table_store};

use super::{COL_INDEX, SNAPSHOTS_COLS, SNAPSHOTS_TABLE, SnapshotEntry};

/// Builds the index key for a model's snapshot list.
pub(super) fn index_key(model_id: &str, account_key: &[u8]) -> Vec<u8> {
    let mut key = Vec::with_capacity(model_id.len() + 1 + account_key.len());
    key.extend_from_slice(model_id.as_bytes());
    key.push(0);
    key.extend_from_slice(account_key);
    key
}

/// Builds the data key for a specific snapshot blob.
pub(super) fn data_key(model_id: &str, account_key: &[u8], timestamp: u64) -> Vec<u8> {
    let mut key = index_key(model_id, account_key);
    key.push(0);
    key.extend_from_slice(&timestamp.to_le_bytes());
    key
}

const SNAPSHOT_INDEX_LOCK_PREFIX: &[u8] = b"\0oo.snapshot-index\0";

pub(super) fn snapshot_index_lock_key(model_id: &str, account_key: &[u8]) -> Vec<u8> {
    let mut key = Vec::with_capacity(
        SNAPSHOT_INDEX_LOCK_PREFIX.len() + model_id.len() + 1 + account_key.len(),
    );
    key.extend_from_slice(SNAPSHOT_INDEX_LOCK_PREFIX);
    key.extend_from_slice(model_id.as_bytes());
    key.push(0);
    key.extend_from_slice(account_key);
    key
}

pub(super) fn next_snapshot_timestamp(entries: &[SnapshotEntry], requested: u64) -> u64 {
    entries.iter().fold(requested, |next, entry| {
        next.max(entry.timestamp.saturating_add(1))
    })
}

// simple binary: count + [timestamp, size] pairs
pub(super) fn serialize_index(entries: &[SnapshotEntry]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(4 + entries.len() * 12);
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

pub(super) async fn load_index(ik: &[u8]) -> Result<Vec<SnapshotEntry>> {
    let entries = table_store::load_opt(SNAPSHOTS_TABLE, SNAPSHOTS_COLS, COL_INDEX, ik)
        .await?
        .map_or_else(Vec::new, |b| deserialize_index(&b));
    Ok(entries)
}

pub(super) fn snapshot_index_key_matches_account(key: &[u8], account_key: &[u8]) -> bool {
    key.iter()
        .position(|byte| *byte == 0)
        .is_some_and(|sep| key.get(sep + 1..) == Some(account_key))
}

pub(super) fn snapshot_data_key_matches_account(key: &[u8], account_key: &[u8]) -> bool {
    key.iter().position(|byte| *byte == 0).is_some_and(|sep| {
        let Some(rest) = key.get(sep + 1..) else {
            return false;
        };
        rest.len() == account_key.len() + 1 + 8
            && rest.starts_with(account_key)
            && rest.get(account_key.len()) == Some(&0)
    })
}
