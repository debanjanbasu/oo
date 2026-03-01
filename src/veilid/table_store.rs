//! Thin wrappers around Veilid's `TableDB` for key-value persistence.
//! All values are zstd-compressed transparently on write and decompressed on read.

use crate::veilid::{compression::compress_force, compression::decompress};
use crate::veilid::veilid_core::get_veilid_api;
use anyhow::{Context, Result};
use veilid_core::TableDB;

async fn open_table(table_name: &str, column_count: u32) -> Result<TableDB> {
    let api = get_veilid_api().await?;
    api.table_store()?
        .open(table_name, column_count)
        .await
        .context("failed to open table")
}

/// Writes `value` under `key`, zstd-compressed, in the specified table and column.
pub async fn store(
    table_name: &str,
    column_count: u32,
    column: u32,
    key: &[u8],
    value: &[u8],
) -> Result<()> {
    let compressed = compress_force(value)?;
    open_table(table_name, column_count)
        .await?
        .store(column, key, &compressed)
        .await
        .context("failed to store value")
}

/// Loads a value by key, decompressing it. Returns `None` if the key does not exist.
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
    Ok(Some(decompress(&compressed)?))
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
