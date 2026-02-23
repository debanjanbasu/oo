//! Thin wrappers around Veilid's `TableDB` for key-value persistence.

use crate::veilid::veilid_core::get_veilid_api;
use anyhow::Result;
use veilid_core::TableDB;

async fn open_table(table_name: &str, column_count: u32) -> Result<TableDB> {
    let api = get_veilid_api().await?;
    Ok(api.table_store()?.open(table_name, column_count).await?)
}

/// Writes `value` under `key` in the specified table and column.
pub async fn store(
    table_name: &str,
    column_count: u32,
    column: u32,
    key: &[u8],
    value: &[u8],
) -> Result<()> {
    open_table(table_name, column_count)
        .await?
        .store(column, key, value)
        .await?;
    Ok(())
}

/// Loads a value by key, returning `None` if the key does not exist.
pub async fn load_opt(
    table_name: &str,
    column_count: u32,
    column: u32,
    key: &[u8],
) -> Result<Option<Vec<u8>>> {
    Ok(open_table(table_name, column_count)
        .await?
        .load(column, key)
        .await?)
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

/// Returns all keys stored in the given table column.
pub async fn keys(table_name: &str, column_count: u32, column: u32) -> Result<Vec<Vec<u8>>> {
    Ok(open_table(table_name, column_count)
        .await?
        .get_keys(column)
        .await?)
}
