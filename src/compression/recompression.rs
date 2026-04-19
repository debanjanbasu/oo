//! Recompression manager for migrating old data to current dictionary versions.
//!
//! When dictionaries are updated, old data compressed with previous versions
//! needs to be migrated. This module:
//! - Tracks when older structured rows are observed
//! - Recounts remaining old-version rows from local `TableDB`
//! - Recompresses structured rows reactively when dictionaries are swapped
//! - Retains historical dictionary blobs locally until end-to-end cleanup is safe

use std::sync::atomic::{AtomicU64, Ordering};

use tokio::sync::Notify;

use super::codec::{self, CompressionDomain, VERSION_HEADER_BYTES};
use crate::{
    compression::training_queue,
    config,
    session::epoch::spawn_session_scoped,
    storage::{
        background_errors::report_nonfatal,
        store_trait::DUAL_FORMAT_TABLE_COLS,
        upgrade_status::{
            UpgradeDomain, clear_upgrade_status, increment_upgrade_progress, set_upgrade_status,
        },
    },
    sync::pending_ops::{PENDING_OPS_COLS, PENDING_OPS_TABLE},
    user::store::{USER_TABLE, USER_TABLE_COLS},
    veilid::table_store::{self, Table},
};

/// Global counter for tracking remaining old-version local rows.
static OLD_VERSION_COUNT: AtomicU64 = AtomicU64::new(0);

/// Notify to wake recompression when dictionaries are swapped.
pub static RECOMPRESS_NOTIFY: Notify = Notify::const_new();
static RECOMPRESSOR_EPOCH_STARTED: AtomicU64 = AtomicU64::new(u64::MAX);

const SESSION_TABLE: &str = "oo_session";
const DEVICE_TABLE: &str = "oo_device";
const SNAPSHOTS_TABLE: &str = "oo_snapshots";
const PENDING_ARCHIVE_TABLE: &str = "oo_pending_archives";
const PENDING_INVITE_TABLE: &str = "oo_pending_invites";
const FAILED_HYDRATION_TABLE: &str = "oo_failed_hydrations";
const APP_STATE_TABLE: &str = "oo_app_state";
const TOTP_TABLE: &str = "oo_totp";
const CONTACTS_TABLE: &str = "oo_contacts";
const CONVERSATIONS_TABLE: &str = "oo_conversations";

#[derive(Clone, Copy)]
struct TableSpec {
    name: &'static str,
    columns: u32,
}

const STRUCTURED_TABLES: [TableSpec; 13] = [
    TableSpec {
        name: training_queue::SAMPLES_TABLE,
        columns: training_queue::SAMPLES_TABLE_COLS,
    },
    TableSpec {
        name: USER_TABLE,
        columns: USER_TABLE_COLS,
    },
    TableSpec {
        name: SESSION_TABLE,
        columns: 1,
    },
    TableSpec {
        name: DEVICE_TABLE,
        columns: 1,
    },
    TableSpec {
        name: PENDING_OPS_TABLE,
        columns: PENDING_OPS_COLS,
    },
    TableSpec {
        name: SNAPSHOTS_TABLE,
        columns: 2,
    },
    TableSpec {
        name: PENDING_ARCHIVE_TABLE,
        columns: 1,
    },
    TableSpec {
        name: PENDING_INVITE_TABLE,
        columns: 1,
    },
    TableSpec {
        name: FAILED_HYDRATION_TABLE,
        columns: 1,
    },
    TableSpec {
        name: APP_STATE_TABLE,
        columns: DUAL_FORMAT_TABLE_COLS,
    },
    TableSpec {
        name: TOTP_TABLE,
        columns: DUAL_FORMAT_TABLE_COLS,
    },
    TableSpec {
        name: CONTACTS_TABLE,
        columns: DUAL_FORMAT_TABLE_COLS,
    },
    TableSpec {
        name: CONVERSATIONS_TABLE,
        columns: DUAL_FORMAT_TABLE_COLS,
    },
];

// ── Tracking ─────────────────────────────────────────────────────────────────

/// Track that compressed data uses a specific dictionary version.
///
/// Reads can revisit the same blob many times, so the live counter is only used
/// as a cheap "some old data exists" signal. Exact remaining-row counts are
/// recomputed from `TableDB` during each recompression cycle.
pub fn track_version(compressed: &[u8]) {
    queue_version_track(extract_version(compressed));
}

/// Extract version from a structured-compression frame header.
pub fn extract_version(data: &[u8]) -> u64 {
    if data.len() < VERSION_HEADER_BYTES {
        return 0;
    }
    u64::from_le_bytes([
        data[0], data[1], data[2], data[3], data[4], data[5], data[6], data[7],
    ])
}

/// Queue version tracking from extracted metadata.
///
/// Repeated reads of the same old blob should not inflate the live counter, so
/// this only marks that at least one old row was observed since the next exact
/// recount will replace the value.
pub fn queue_version_track(version: u64) {
    if version < codec::current_version() {
        OLD_VERSION_COUNT.fetch_max(1, Ordering::Relaxed);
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
                () = crate::helpers::async_utils::sleep_ms(config::compression::RECOMPRESSION_INTERVAL_MS) => {}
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
    let old_count = count_old_version_rows(current_version).await?;
    OLD_VERSION_COUNT.store(old_count, Ordering::Relaxed);

    if old_count < config::compression::MIN_OLD_ITEMS_FOR_RECOMPRESSION as u64 {
        return Ok(());
    }

    set_upgrade_status(UpgradeDomain::Structured, old_count);

    let result = async {
        let total_migrated = recompress_table_store(current_version).await?;
        if total_migrated > 0 {
            cleanup_old_dictionaries(current_version);
        }
        let remaining = count_old_version_rows(current_version).await?;
        OLD_VERSION_COUNT.store(remaining, Ordering::Relaxed);
        Ok(())
    }
    .await;

    clear_upgrade_status();
    result
}

// ── TableStore recompression ─────────────────────────────────────────────────

async fn count_old_version_rows(current_version: u64) -> anyhow::Result<u64> {
    let mut count = 0u64;

    for table in STRUCTURED_TABLES {
        count = count.saturating_add(count_old_rows_in_table(table, current_version).await?);
    }

    Ok(count)
}

async fn count_old_rows_in_table(table: TableSpec, current_version: u64) -> anyhow::Result<u64> {
    let db = Table::open(table.name, table.columns).await?.raw();
    let mut count = 0u64;

    for col in 0..table.columns {
        for key in db.get_keys(col).await? {
            let Some(raw) = db.load(col, &key).await? else {
                continue;
            };
            if extract_version(&raw) < current_version {
                count = count.saturating_add(1);
            }
        }
    }

    Ok(count)
}

/// Recompress data in structured local `TableDB` tables. Returns the number of items migrated.
async fn recompress_table_store(current_version: u64) -> anyhow::Result<u64> {
    let mut total_migrated = 0u64;

    for table in STRUCTURED_TABLES {
        total_migrated =
            total_migrated.saturating_add(migrate_table(table, current_version).await?);
    }

    Ok(total_migrated)
}

/// Migrate a single table's rows to the current dictionary version.
async fn migrate_table(table: TableSpec, current_version: u64) -> anyhow::Result<u64> {
    let db = Table::open(table.name, table.columns).await?.raw();
    let mut migrated = 0u64;

    for col in 0..table.columns {
        for key in db.get_keys(col).await? {
            let _row_guard = table_store::lock_row(table.name, col, &key).await;
            let Some(raw) = db.load(col, &key).await? else {
                continue;
            };
            if extract_version(&raw) >= current_version {
                continue;
            }

            let Some(recompressed) =
                maybe_recompress_raw(&raw, CompressionDomain::Structured).await?
            else {
                continue;
            };

            if db.load(col, &key).await?.as_deref() != Some(raw.as_slice()) {
                continue;
            }

            db.store(col, &key, &recompressed).await?;
            migrated = migrated.saturating_add(1);
            increment_upgrade_progress(1);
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

/// Historical dictionary cleanup is intentionally deferred.
///
/// Local rows and remote DHT history can still reference older structured
/// versions, so dictionary blobs remain persisted in `oo_dicts` and are loaded
/// on demand when older payloads are encountered.
const fn cleanup_old_dictionaries(_current_version: u64) {}
