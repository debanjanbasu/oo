//! Recompression manager for migrating old data to current dictionary versions.
//!
//! When dictionaries are updated, old data compressed with previous versions
//! needs to be migrated. This module:
//! - Tracks which data uses which dictionary version
//! - Recompresses old data reactively when dictionaries are swapped
//! - Cleans up old dictionary blobs from `TableDB` after migration

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};

use dioxus::logger::tracing::debug;
use tokio::sync::Notify;

use super::compression::{self, CompressionDomain, VERSION_HEADER_BYTES};
use crate::helpers::{
    async_utils::sleep_ms,
    spawn,
    sync::{
        store_trait::DhtSyncable,
        upgrade_status::{
            clear_upgrade_status, increment_upgrade_progress, set_upgrade_status, UpgradeDomain,
        },
    },
};
use crate::models::{
    chat::message::ChatMessageList,
    user::store::{USER_TABLE, USER_TABLE_COLS},
};
use crate::veilid::{pending_ops, table_store, training_queue};

/// Fallback check interval (1 hour).
const CHECK_INTERVAL_MS: u64 = 3_600_000;

/// Minimum number of old-version items to trigger recompression.
const MIN_OLD_ITEMS: usize = 50;

/// Global counter for tracking old-version data.
static OLD_VERSION_COUNT: AtomicU64 = AtomicU64::new(0);

/// Notify to wake recompression when dictionaries are swapped.
pub static RECOMPRESS_NOTIFY: Notify = Notify::const_new();

/// Batch queue for version tracking to reduce overhead.
static VERSION_QUEUE: std::sync::Mutex<VecDeque<(u64, Vec<u8>)>> =
    std::sync::Mutex::new(VecDeque::new());
const VERSION_BATCH_SIZE: usize = 100;

// ── Tracking ─────────────────────────────────────────────────────────────────

/// Track that compressed data uses a specific dictionary version.
/// Increments the old-version counter if the data uses an older dictionary.
pub fn track_version(compressed: &[u8]) {
    if compressed.len() < VERSION_HEADER_BYTES {
        return;
    }
    let Ok(bytes) = compressed[..VERSION_HEADER_BYTES].try_into() else {
        return;
    };
    let version = u64::from_le_bytes(bytes);
    if version < compression::current_version() {
        OLD_VERSION_COUNT.fetch_add(1, Ordering::Relaxed);
    }
}

/// Extract version from compressed data header.
pub fn extract_version(data: &[u8]) -> u64 {
    if data.len() < VERSION_HEADER_BYTES {
        return 1; // Legacy version
    }
    data[..VERSION_HEADER_BYTES]
        .try_into()
        .map_or(1, u64::from_le_bytes)
}

/// Queue version tracking for batch processing.
/// This reduces overhead by batching version checks instead of doing them on every read.
pub fn queue_version_track(version: u64, data: Vec<u8>) {
    let mut queue = match VERSION_QUEUE.lock() {
        Ok(q) => q,
        Err(e) => {
            dioxus::logger::tracing::warn!("VERSION_QUEUE mutex poisoned, recovering: {}", e);
            e.into_inner()
        }
    };
    queue.push_back((version, data));
    // Process batch if it reaches threshold
    if queue.len() >= VERSION_BATCH_SIZE {
        let batch: Vec<_> = queue.drain(..).collect();
        drop(queue); // Release lock before processing
        for (_ver, compressed) in batch {
            track_version(&compressed);
        }
    }
}

/// Notify the recompression manager that a dictionary swap occurred.
pub fn notify_recompress() {
    RECOMPRESS_NOTIFY.notify_one();
}

// ── Background recompression task ─────────────────────────────────────────────

/// Spawn the background recompression task.
/// Wakes reactively when dictionaries are swapped, with a 1-hour fallback timer.
pub fn spawn_recompressor() {
    spawn(async {
        debug!("Starting recompression manager background task");

        loop {
            tokio::select! {
                () = RECOMPRESS_NOTIFY.notified() => {
                    if let Err(e) = run_recompression_cycle().await {
                        debug!("Recompression cycle failed: {:?}", e);
                    }
                }
                () = sleep_ms(CHECK_INTERVAL_MS) => {
                    let _ = run_recompression_cycle().await;
                }
            }
        }
    });
}

/// Run one cycle of recompression.
async fn run_recompression_cycle() -> anyhow::Result<()> {
    let current_version = compression::current_version();
    let old_count = OLD_VERSION_COUNT.load(Ordering::Relaxed);

    if old_count < MIN_OLD_ITEMS as u64 {
        return Ok(());
    }

    set_upgrade_status(UpgradeDomain::Structured, old_count);

    debug!(
        "Recompression cycle: {} items using old dictionaries",
        old_count
    );

    let total_migrated = recompress_table_store(current_version).await?;

    if total_migrated > 0 {
        cleanup_old_dictionaries(current_version).await?;
    }

    clear_upgrade_status();

    Ok(())
}

// ── TableStore recompression ─────────────────────────────────────────────────

/// Recompress data in `TableStore` tables. Returns the number of items migrated.
async fn recompress_table_store(current_version: u64) -> anyhow::Result<u64> {
    let tables_to_migrate: [(&str, u32, CompressionDomain); 4] = [
        (training_queue::SAMPLES_TABLE, training_queue::SAMPLES_TABLE_COLS, CompressionDomain::Structured),
        (USER_TABLE, USER_TABLE_COLS, CompressionDomain::Structured),
        (ChatMessageList::TABLE, ChatMessageList::TABLE_COLS, CompressionDomain::Chat),
        (pending_ops::PENDING_OPS_TABLE, pending_ops::PENDING_OPS_COLS, CompressionDomain::Structured),
    ];

    let mut total_migrated = 0u64;

    for (table_name, col_count, domain) in &tables_to_migrate {
        let migrated = migrate_table(table_name, *col_count, current_version, *domain).await?;
        total_migrated += migrated;
    }

    if total_migrated > 0 {
        // Use fetch_update to clamp at zero instead of wrapping on underflow
        let _ = OLD_VERSION_COUNT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
            Some(current.saturating_sub(total_migrated))
        });
        debug!(
            "Recompressed {total_migrated} items to dictionary v{current_version}"
        );
    }

    Ok(total_migrated)
}

/// Migrate a single table's data to current dictionary version.
async fn migrate_table(
    table_name: &str,
    column_count: u32,
    current_version: u64,
    domain: CompressionDomain,
) -> anyhow::Result<u64> {
    let db = table_store::open_raw(table_name, column_count).await?;
    let mut migrated = 0u64;

    for col in 0..column_count {
        let keys = db.get_keys(col).await?;
        for key in keys {
            // Skip known metadata keys that are not compressed data
            if key == b"last_seq" {
                continue;
            }

            let Some(raw) = db.load(col, &key).await? else {
                continue;
            };

            if raw.len() < VERSION_HEADER_BYTES {
                continue; // Too short to be versioned compressed data — skip
            }

            let Ok(bytes) = raw[..VERSION_HEADER_BYTES].try_into() else {
                continue;
            };
            let version = u64::from_le_bytes(bytes);

            if version < current_version
            && let Some(recompressed) = maybe_recompress_raw(&raw, domain).await?
            {
                db.store(col, &key, &recompressed).await?;
                migrated += 1;
                increment_upgrade_progress(1);
            }
        }
    }

    if migrated > 0 {
        debug!("Migrated {migrated} items in table {table_name} to v{current_version}");
    }

    Ok(migrated)
}

/// Recompress a single raw data blob if it uses an old dictionary.
async fn maybe_recompress_raw(data: &[u8], domain: CompressionDomain) -> anyhow::Result<Option<Vec<u8>>> {
    if data.len() < VERSION_HEADER_BYTES {
        let decompressed = recompress_legacy(data, domain).await?;
        return Ok(Some(decompressed));
    }

    let version = u64::from_le_bytes(data[..VERSION_HEADER_BYTES].try_into()?);
    if version >= compression::current_version() {
        return Ok(None);
    }

    let decompressed = compression::decompress(data.to_vec(), Some(domain)).await?;
    let recompressed = compression::compress(decompressed, Some(domain)).await?;
    Ok(Some(recompressed.to_vec()))
}

/// Recompress legacy data (without version header).
async fn recompress_legacy(data: &[u8], domain: CompressionDomain) -> anyhow::Result<Vec<u8>> {
    let mut legacy_with_header = Vec::with_capacity(VERSION_HEADER_BYTES + data.len());
    legacy_with_header.extend_from_slice(&1u64.to_le_bytes());
    legacy_with_header.extend_from_slice(data);
    let decompressed = compression::decompress(legacy_with_header, Some(domain)).await?;
    let recompressed = compression::compress(decompressed, Some(domain)).await?;
    Ok(recompressed.to_vec())
}

// ── Dictionary cleanup ───────────────────────────────────────────────────────

/// Clean up old dictionary blobs from `TableDB` after migration.
/// Keeps current and one previous version.
async fn cleanup_old_dictionaries(current_version: u64) -> anyhow::Result<()> {
    let versions_to_keep = current_version.saturating_sub(1);

    for prefix in [CompressionDomain::Chat.prefix(), CompressionDomain::Structured.prefix()] {
        for v in 1..versions_to_keep {
            let key = format!("{prefix}.v{v}");
            if let Err(e) = table_store::delete_dict(key.as_bytes()).await {
                debug!("Failed to delete old dict {key}: {:?}", e);
            } else {
                debug!("Deleted old dict {key} from TableDB");
            }
        }
    }

    Ok(())
}
