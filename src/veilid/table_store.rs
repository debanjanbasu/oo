//! Thin wrappers around Veilid's `TableDB` for key-value persistence.
//! All values are zstd-compressed transparently on write and decompressed on read.

use crate::veilid::veilid_core::get_veilid_api;
use anyhow::Result;
use veilid_core::TableDB;

/// Maximum zstd compression level.
const ZSTD_LEVEL: i32 = 22;

async fn open_table(table_name: &str, column_count: u32) -> Result<TableDB> {
    let api = get_veilid_api().await?;
    Ok(api.table_store()?.open(table_name, column_count).await?)
}

/// Writes `value` under `key`, zstd-compressed, in the specified table and column.
pub async fn store(
    table_name: &str,
    column_count: u32,
    column: u32,
    key: &[u8],
    value: &[u8],
) -> Result<()> {
    let compressed = zstd::encode_all(value, ZSTD_LEVEL)?;
    open_table(table_name, column_count)
        .await?
        .store(column, key, &compressed)
        .await?;
    Ok(())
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
        .await?
    else {
        return Ok(None);
    };
    Ok(Some(
        zstd::decode_all(compressed.as_slice())?,
    ))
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
        .await?;
    Ok(())
}
