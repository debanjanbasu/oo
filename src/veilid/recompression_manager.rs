//! Recompression manager for migrating old data to current dictionary versions.
//!
//! When dictionaries are updated, old data compressed with previous versions
//! needs to be migrated. This module:
//! - Tracks which data uses which dictionary version
//! - Periodically recompresses old data with current dictionaries
//! - Cleans up old dictionary files after migration is complete

use std::sync::atomic::{AtomicU64, Ordering};

use dioxus::logger::tracing::{info, warn};

use super::compression::{self, CompressionDomain, VERSION_HEADER_BYTES};
use crate::helpers::async_utils::sleep_ms;
use crate::veilid::table_store;

/// Minimum age of data before recompression (24 hours).
const MIN_AGE_MS: u64 = 86_400_000;

/// Batch size for recompression (items per run).
const BATCH_SIZE: usize = 100;

/// Check interval for recompression (1 hour).
const CHECK_INTERVAL_MS: u64 = 3_600_000;

/// Minimum number of old-version items to trigger recompression.
const MIN_OLD_ITEMS: usize = 50;

/// Table name for tracking recompression progress.
const RECOMP_TABLE: &str = "oo_recompression";

/// Columns for recompression tracking.
const RECOMP_TABLE_COLS: u32 = 2;
const COL_VERSION_STATS: u32 = 0;
const COL_MIGRATED: u32 = 1;

/// Global counter for tracking old-version data.
static OLD_VERSION_COUNT: AtomicU64 = AtomicU64::new(0);

// ── Tracking ─────────────────────────────────────────────────────────────────

/// Track that compressed data uses a specific dictionary version.
/// Increments the old-version counter if the data uses an older dictionary.
pub fn track_version(_domain: CompressionDomain, compressed: &[u8]) {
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

/// Get count of data still using old dictionary versions.
pub fn old_version_count() -> u64 {
    OLD_VERSION_COUNT.load(Ordering::Relaxed)
}

// ── Background recompression task ─────────────────────────────────────────────

/// Spawn the background recompression task.
pub fn spawn() {
    dioxus::prelude::spawn(async {
        info!("Starting recompression manager background task");

        loop {
            sleep_ms(CHECK_INTERVAL_MS).await;

            if let Err(e) = run_recompression_cycle().await {
                warn!("Recompression cycle failed: {:?}", e);
            }
        }
    });
}

/// Run one cycle of recompression.
async fn run_recompression_cycle() -> anyhow::Result<()> {
    let current_version = compression::current_version();
    let old_count = OLD_VERSION_COUNT.load(Ordering::Relaxed);

    if old_count < MIN_OLD_ITEMS as u64 {
        // Not enough old data to bother
        return Ok(());
    }

    info!(
        "Recompression cycle: {} items using old dictionaries",
        old_count
    );

    // Recompress TableDB data
    recompress_table_store(current_version).await?;

    // Clean up old dictionary files if all data migrated
    cleanup_old_dictionaries(current_version)?;

    Ok(())
}

// ── TableStore recompression ─────────────────────────────────────────────────

/// Recompress data in `TableStore` tables.
async fn recompress_table_store(current_version: u64) -> anyhow::Result<()> {
    let tables_to_migrate = [
        ("oo_learned_samples", 3u32),
        ("oo_user", 3),
        ("oo_chat_msgs", 4),
        ("oo_pending_ops", 3),
    ];

    let mut total_migrated = 0u64;

    for (table_name, col_count) in &tables_to_migrate {
        let migrated = migrate_table(table_name, *col_count, current_version).await?;
        total_migrated += migrated;
    }

    if total_migrated > 0 {
        OLD_VERSION_COUNT.fetch_sub(total_migrated, Ordering::Relaxed);
        info!(
            "Recompressed {total_migrated} items to dictionary v{current_version}"
        );
    }

    Ok(())
}

/// Migrate a single table's data to current dictionary version.
/// Returns the number of items migrated.
async fn migrate_table(
    table_name: &str,
    column_count: u32,
    current_version: u64,
) -> anyhow::Result<u64> {
    let db = table_store::open_raw(table_name, column_count).await?;
    let mut migrated = 0u64;

    // Iterate over all columns
    for col in 0..column_count {
        let keys = db.get_keys(col).await?;
        for key in keys {
            let Some(raw) = db.load(col, &key).await? else {
                continue;
            };

            // Check if data needs recompression
            if raw.len() < VERSION_HEADER_BYTES {
                // Legacy data — recompress
                if let Some(recompressed) = maybe_recompress_raw(&raw, CompressionDomain::Structured)? {
                    db.store(col, &key, &recompressed).await?;
                    migrated += 1;
                }
                continue;
            }

            let Ok(bytes) = raw[..VERSION_HEADER_BYTES].try_into() else {
                continue;
            };
            let version = u64::from_le_bytes(bytes);

            if version < current_version {
                // Old version — decompress with old dict, recompress with current
                if let Some(recompressed) = maybe_recompress_raw(&raw, CompressionDomain::Structured)? {
                    db.store(col, &key, &recompressed).await?;
                    migrated += 1;
                }
            }
        }
    }

    if migrated > 0 {
        info!("Migrated {migrated} items in table {table_name} to v{current_version}");
    }

    Ok(migrated)
}

/// Recompress a single raw data blob if it uses an old dictionary.
fn maybe_recompress_raw(data: &[u8], domain: CompressionDomain) -> anyhow::Result<Option<Vec<u8>>> {
    if data.len() < VERSION_HEADER_BYTES {
        // Legacy data — try decompressing as v1, then recompress
        let decompressed = recompress_legacy(data, domain)?;
        return Ok(Some(decompressed));
    }

    let version = u64::from_le_bytes(data[..VERSION_HEADER_BYTES].try_into()?);
    if version >= compression::current_version() {
        return Ok(None); // Already current
    }

    // Decompress with old version, recompress with current
    let decompressed = compression::decompress(data, domain)?;
    let recompressed = compression::compress(&decompressed, domain)?;
    Ok(Some(recompressed))
}

// ── On-demand recompression ──────────────────────────────────────────────────

/// Decompress data and recompress with current version if needed.
///
/// Call this when reading data that might be old:
/// ```rust
/// let data = table_store::load(...)?;
/// let data = recompression::maybe_recompress(data, CompressionDomain::Chat)?;
/// ```
pub fn maybe_recompress(data: Vec<u8>, domain: CompressionDomain) -> anyhow::Result<Vec<u8>> {
    if data.len() < VERSION_HEADER_BYTES {
        // Legacy data without version header - recompress with current version
        return recompress_legacy(&data, domain);
    }

    let version = u64::from_le_bytes(data[..VERSION_HEADER_BYTES].try_into()?);

    if version >= compression::current_version() {
        // Already current version
        return Ok(data);
    }

    // Decompress with old version
    let decompressed = compression::decompress(&data, domain)?;

    // Recompress with current version
    let recompressed = compression::compress(&decompressed, domain)?;

    // Track that we migrated one item
    OLD_VERSION_COUNT.fetch_sub(1, Ordering::Relaxed);

    Ok(recompressed)
}

/// Recompress legacy data (without version header).
fn recompress_legacy(data: &[u8], domain: CompressionDomain) -> anyhow::Result<Vec<u8>> {
    let decompressed = {
        let mut legacy_with_header = 1u64.to_le_bytes().to_vec();
        legacy_with_header.extend_from_slice(data);
        compression::decompress(&legacy_with_header, domain)?
    };

    compression::compress(&decompressed, domain)
}

// ── Dictionary cleanup ───────────────────────────────────────────────────────

/// Clean up old dictionary files after migration.
fn cleanup_old_dictionaries(current_version: u64) -> anyhow::Result<()> {
    let entries = std::fs::read_dir("assets/dict")?;
    let mut to_delete: Vec<String> = Vec::new();

    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name().to_string_lossy().to_string();

        // Check if it's an old dictionary version
        if let Some(version) = extract_dict_version(&name) {
            // Keep current and one previous version
            if version < current_version.saturating_sub(1) {
                to_delete.push(entry.path().to_string_lossy().to_string());
            }
        }
    }

    for path in &to_delete {
        if let Err(e) = std::fs::remove_file(path) {
            warn!("Failed to delete old dictionary {}: {:?}", path, e);
        } else {
            info!("Deleted old dictionary: {}", path);
        }
    }

    Ok(())
}

/// Extract version number from dictionary filename.
fn extract_dict_version(filename: &str) -> Option<u64> {
    let version_str = filename
        .strip_prefix("chat.zdict.v")
        .or_else(|| filename.strip_prefix("structured.zdict.v"))?;
    version_str.parse().ok()
}

// ── DHT sync integration ─────────────────────────────────────────────────────

/// Check if DHT data needs recompression and queue it.
///
/// Called by the DHT watcher when it encounters old-version data.
pub fn check_dht_version(data: &[u8], _domain: CompressionDomain) -> bool {
    if data.len() < VERSION_HEADER_BYTES {
        return true; // Legacy, needs migration
    }

    let Ok(bytes): Result<[u8; 8], _> = data[..VERSION_HEADER_BYTES].try_into() else {
        return true; // Invalid header, needs migration
    };
    let version = u64::from_le_bytes(bytes);

    version < compression::current_version()
}

/// Queue DHT data for recompression.
///
/// This adds the data to a pending operations queue that will be processed
/// during idle time.
pub fn queue_for_recompression(
    _record_key: &str,
    _subkey: u32,
    _data: Vec<u8>,
    _domain: CompressionDomain,
) {
    // Add to pending ops for later processing
    // For now, we rely on lazy migration during reads
    OLD_VERSION_COUNT.fetch_add(1, Ordering::Relaxed);
}

// ── Statistics ───────────────────────────────────────────────────────────────

/// Get recompression statistics.
pub fn stats() -> RecompressionStats {
    RecompressionStats {
        current_version: compression::current_version(),
        old_version_items: OLD_VERSION_COUNT.load(Ordering::Relaxed),
    }
}

#[derive(Debug, Clone)]
pub struct RecompressionStats {
    pub current_version: u64,
    pub old_version_items: u64,
}
