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

async fn table_cache() -> &'static RwLock<HashMap<String, TableDB>> {
    TABLE_CACHE
        .get_or_init(|| async { RwLock::new(HashMap::new()) })
        .await
}

async fn open_table(table_name: &str, column_count: u32) -> Result<TableDB> {
    let cache = table_cache().await;
    if let Some(db) = cache.read().await.get(table_name) {
        return Ok(db.clone());
    }
    let api = get_veilid_api().await?;
    let db = api
        .table_store()?
        .open(table_name, column_count)
        .await
        .context("failed to open table")?;
    cache.write().await.insert(table_name.to_string(), db.clone());
    Ok(db)
}

/// Writes `value` under `key`, zstd + dictionary compressed, in the specified table and column.
pub async fn store(
    table_name: &str,
    column_count: u32,
    column: u32,
    key: &[u8],
    value: &[u8],
) -> Result<()> {
    let compressed = compression::compress(value, CompressionDomain::Structured)?;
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
    recompression_manager::track_version(CompressionDomain::Structured, &compressed);
    Ok(Some(compression::decompress(
        &compressed,
        CompressionDomain::Structured,
    )?))
}

/// Deletes the value stored under `key` in the specified table and column.
pub async fn delete(
    table_name: &str,
    column_count: u32,
    column: u32,
    key: &[u8],
) -> Result<()> {
    open_table(table_name, column_count)
        .await?
        .delete(column, key)
        .await
        .context("failed to delete value")?;
    Ok(())
}

/// Open a table and return the raw `TableDB` handle (for recompression).
/// Callers handle compression/decompression themselves.
pub async fn open_raw(table_name: &str, column_count: u32) -> Result<TableDB> {
    open_table(table_name, column_count).await
}
