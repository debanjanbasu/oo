//! Recompression manager for migrating old data to current dictionary versions.
//!
//! When dictionaries are updated, old data compressed with previous versions
//! needs to be migrated. This module:
//! - Tracks which data uses which dictionary version
//! - Recompresses old data reactively when dictionaries are swapped
//! - Cleans up old dictionary blobs from `TableDB` after migration

use std::sync::atomic::{AtomicU64, Ordering};

use tokio::sync::Notify;

use super::codec::{self, CompressionDomain, VERSION_HEADER_BYTES};
use crate::helpers::async_utils::sleep_ms;
use crate::storage::{
    background_errors::report_nonfatal,
    upgrade_status::{
        UpgradeDomain, clear_upgrade_status, increment_upgrade_progress, set_upgrade_status,
    },
};
use crate::session::epoch::spawn_session_scoped;
use crate::user::store::{USER_TABLE, USER_TABLE_COLS};
use crate::{compression::training_queue, config, veilid::table_store};

/// Global counter for tracking old-version data.
static OLD_VERSION_COUNT: AtomicU64 = AtomicU64::new(0);

/// Notify to wake recompression when dictionaries are swapped.
pub static RECOMPRESS_NOTIFY: Notify = Notify::const_new();
static RECOMPRESSOR_EPOCH_STARTED: AtomicU64 = AtomicU64::new(u64::MAX);

// ── Tracking ─────────────────────────────────────────────────────────────────

/// Track that compressed data uses a specific dictionary version.
/// Increments the old-version counter if the data uses an older dictionary.
pub fn track_version(compressed: &[u8]) {
    queue_version_track(extract_version(compressed));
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

/// Queue version tracking from extracted metadata.
///
/// Tracks only version metadata (u64) and increments old-version counter when needed.
pub fn queue_version_track(version: u64) {
    if version < codec::current_version() {
        OLD_VERSION_COUNT.fetch_add(1, Ordering::Relaxed);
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
    let epoch = crate::session::epoch::current_epoch();
    if RECOMPRESSOR_EPOCH_STARTED.swap(epoch, Ordering::SeqCst) == epoch {
        return;
    }
    spawn_session_scoped(async move {
        loop {
            tokio::select! {
                () = RECOMPRESS_NOTIFY.notified() => {}
                () = sleep_ms(config::compression::RECOMPRESSION_INTERVAL_MS) => {}
            }
            if let Err(e) = run_recompression_cycle().await {
                report_nonfatal("compression.recompression", "Recompression cycle failed", e);
            }
        }
    });
}

/// Run one cycle of recompression.
async fn run_recompression_cycle() -> anyhow::Result<()> {
    let current_version = codec::current_version();
    let old_count = OLD_VERSION_COUNT.load(Ordering::Relaxed);

    if old_count < config::compression::MIN_OLD_ITEMS_FOR_RECOMPRESSION as u64 {
        return Ok(());
    }

    set_upgrade_status(UpgradeDomain::Structured, old_count);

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
    // Note: pending_ops table is excluded — recompressing in-flight operations
    // could corrupt them (they are read-modify-write cycled by the sync queue).
    let tables_to_migrate: [(&str, u32, CompressionDomain); 2] = [
        (
            training_queue::SAMPLES_TABLE,
            training_queue::SAMPLES_TABLE_COLS,
            CompressionDomain::Structured,
        ),
        (USER_TABLE, USER_TABLE_COLS, CompressionDomain::Structured),
    ];

    let mut total_migrated = 0u64;

    for (table_name, col_count, domain) in &tables_to_migrate {
        let migrated = migrate_table(table_name, *col_count, current_version, *domain).await?;
        total_migrated += migrated;
    }

    if total_migrated > 0 {
        let _ = OLD_VERSION_COUNT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |count| {
            Some(count.saturating_sub(total_migrated))
        });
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
    let db = table_store::Table::open(table_name, column_count)
        .await?
        .raw();
    let mut migrated = 0u64;

    for col in 0..column_count {
        let keys = db.get_keys(col).await?;
        for key in keys {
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

    Ok(migrated)
}

/// Recompress a single raw data blob if it uses an old dictionary.
async fn maybe_recompress_raw(
    data: &[u8],
    domain: CompressionDomain,
) -> anyhow::Result<Option<Vec<u8>>> {
    let version = extract_version(data);
    let current = codec::current_version();
    if version >= current {
        return Ok(None);
    }
    let decompressed = codec::decompress(data.to_vec(), domain).await?;
    let recompressed = codec::compress(decompressed, domain).await?;
    Ok(Some(recompressed.to_vec()))
}

// ── Dictionary cleanup ───────────────────────────────────────────────────────

/// Clean up old dictionary blobs from `TableDB` after migration.
/// Keeps current and one previous version.
async fn cleanup_old_dictionaries(current_version: u64) -> anyhow::Result<()> {
    for v in 1..current_version.saturating_sub(1) {
        let key = format!("structured.v{v}");
        if let Err(e) = table_store::delete_dict(key.as_bytes()).await {
            report_nonfatal(
                "compression.recompression",
                "Failed to delete old dictionary blob",
                format!("{key}: {e}"),
            );
        }
    }
    Ok(())
}
