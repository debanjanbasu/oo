//! Thin wrappers around Veilid's `TableDB` for key-value persistence.
//! All values are zstd-compressed transparently on write and decompressed on read.

use std::collections::HashMap;

use anyhow::{Context, Result};
use tokio::sync::{OnceCell, RwLock};
use veilid_core::TableDB;

use crate::veilid::{
    compression::{self, CompressionDomain},
    recompression_manager,
    veilid_core::get_veilid_api,
};

static TABLE_CACHE: OnceCell<RwLock<HashMap<String, TableDB>>> = OnceCell::const_new();

/// Table name for dictionary storage.
const DICTS_TABLE: &str = "oo_dicts";

/// Column count for the dictionaries table.
const DICTS_COLS: u32 = 1;

async fn table_cache() -> &'static RwLock<HashMap<String, TableDB>> {
    TABLE_CACHE
        .get_or_init(|| async { RwLock::new(HashMap::new()) })
        .await
}

pub async fn open_table(table_name: &str, column_count: u32) -> Result<TableDB> {
    let mut cache = table_cache().await.write().await;
    if let Some(db) = cache.get(table_name) {
        return Ok(db.clone());
    }
    let api = get_veilid_api().await?;
    let db = api
        .table_store()?
        .open(table_name, column_count)
        .await
        .context("failed to open table")?;
    cache.insert(table_name.to_string(), db.clone());
    drop(cache);
    Ok(db)
}

/// Open a table and return the raw `TableDB` handle (for recompression).
/// Callers handle compression/decompression themselves.
pub async fn open_raw(table_name: &str, column_count: u32) -> Result<TableDB> {
    open_table(table_name, column_count).await
}

/// Deletes the value stored under `key` in the specified table and column.
pub async fn delete(
    table_name: &str,
    column_count: u32,
    column: u32,
    key: &[u8],
) -> Result<()> {
    let _ = open_table(table_name, column_count)
        .await?
        .delete(column, key)
        .await
        .context("failed to delete value")?;
    Ok(())
}

/// Writes `value` under `key`, zstd + dictionary compressed, in the specified table and column.
pub async fn store(
    table_name: &str,
    column_count: u32,
    column: u32,
    key: &[u8],
    value: &[u8],
) -> Result<()> {
    let compressed = compression::compress(value.to_vec(), Some(CompressionDomain::Structured)).await?;
    open_table(table_name, column_count)
        .await?
        .store(column, key, &compressed)
        .await
        .context("failed to store value")
}

/// Loads a value by key, decompressing with structured dictionary. Returns `None` if the key does not exist.
pub async fn load_opt(
    table_name: &str,
    column_count: u32,
    column: u32,
    key: &[u8],
) -> Result<Option<Vec<u8>>> {
    let Some(compressed) = open_table(table_name, column_count)
        .await?
        .load(column, key)
        .await
        .context("failed to load value")?
    else {
        return Ok(None);
    };
    recompression_manager::track_version(&compressed);
    let decompressed = compression::decompress(compressed, Some(CompressionDomain::Structured)).await?;
    Ok(Some(decompressed.to_vec()))
}

// ── Dictionary blob storage (plain zstd, no dictionary) ──────────────────────

/// Open the dictionaries table.
async fn open_dicts() -> Result<TableDB> {
    open_raw(DICTS_TABLE, DICTS_COLS).await
}

/// Store a dictionary blob compressed with plain zstd (no trained dictionary).
/// This avoids circular dependency — dict blobs don't need themselves to decompress.
pub async fn store_dict(key: &[u8], value: &[u8]) -> Result<()> {
    let compressed = compression::compress(value.to_vec(), None).await?;
    open_dicts()
        .await?
        .store(0, key, &compressed)
        .await
        .context("failed to store dict")
}

/// Load a dictionary blob, decompressed with plain zstd.
pub async fn load_dict_opt(key: &[u8]) -> Result<Option<Vec<u8>>> {
    let Some(compressed) = open_dicts()
        .await?
        .load(0, key)
        .await
        .context("failed to load dict")?
    else {
        return Ok(None);
    };
    let decompressed = compression::decompress(compressed, None).await?;
    Ok(Some(decompressed.to_vec()))
}

/// Delete a dictionary blob.
pub async fn delete_dict(key: &[u8]) -> Result<()> {
    open_dicts()
        .await?
        .delete(0, key)
        .await
        .context("failed to delete dict")?;
    Ok(())
}
