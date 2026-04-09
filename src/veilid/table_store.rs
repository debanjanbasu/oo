//! Thin wrappers around Veilid's `TableDB` for key-value persistence.
//! All values are zstd-compressed transparently on write and decompressed on read.

use std::sync::Arc;

use anyhow::{Context, Result};
use dashmap::DashMap;
use tokio::sync::{Mutex, OnceCell};
use veilid_core::TableDB;

use crate::{
    compression::{
        codec::{self as compression, CompressionDomain},
        recompression,
    },
    veilid::core::get_veilid_api,
};

static TABLE_CACHE: OnceCell<DashMap<String, Arc<TableDB>>> = OnceCell::const_new();

/// Table name for dictionary storage.
const DICTS_TABLE: &str = "oo_dicts";

/// Column count for the dictionaries table.
const DICTS_COLS: u32 = 1;

/// Tiny dictionary payloads are stored raw to avoid async compression overhead.
const DICT_TINY_BYPASS_BYTES: usize = 64;

/// Envelope prefix for dictionary-table payload encoding.
const DICT_PAYLOAD_MAGIC: &[u8; 4] = b"OOD1";
const DICT_MODE_RAW: u8 = 0;
const DICT_MODE_COMPRESSED: u8 = 1;

/// A typed handle to a `TableDB` table that captures table name and column count,
/// eliminating the need to repeat these parameters on every operation.
#[derive(Clone)]
pub struct Table {
    name: String,
    columns: u32,
    db: Arc<TableDB>,
}

impl Table {
    /// Open a table and cache the handle.
    pub async fn open(table_name: &str, column_count: u32) -> Result<Self> {
        let db = open_table(table_name, column_count).await?;
        Ok(Self {
            name: table_name.to_string(),
            columns: column_count,
            db,
        })
    }

    /// Write a compressed value under `key` in the specified column.
    pub async fn store(&self, column: u32, key: &[u8], value: &[u8]) -> Result<()> {
        let compressed = compression::compress(value.to_vec(), CompressionDomain::Structured).await?;
        self.db.store(column, key, &compressed).await.context("failed to store value")
    }

    /// Load a compressed value by key. Returns `None` if the key does not exist.
    pub async fn load_opt(&self, column: u32, key: &[u8]) -> Result<Option<Vec<u8>>> {
        let Some(compressed) = self.db.load(column, key).await.context("failed to load value")?
        else { return Ok(None); };
        recompression::track_version(&compressed);
        let decompressed = compression::decompress(compressed, CompressionDomain::Structured).await?;
        Ok(Some(decompressed.to_vec()))
    }

    /// Delete a value in the specified column.
    pub async fn delete(&self, column: u32, key: &[u8]) -> Result<()> {
        self.db
            .delete(column, key)
            .await
            .context("failed to delete value")?;
        Ok(())
    }

    /// Open a table and return the raw `TableDB` handle (for recompression).
    /// Callers handle compression/decompression themselves.
    #[must_use]
    pub fn raw(&self) -> Arc<TableDB> {
        self.db.clone()
    }

    /// Table name this handle was opened with.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Column count this handle was opened with.
    #[must_use]
    pub const fn columns(&self) -> u32 {
        self.columns
    }
}

/// Mutex serialising the slow path of `open_table` to prevent two concurrent
/// cache-miss openers from both opening the same underlying Veilid table.
static TABLE_OPEN_LOCK: OnceCell<Mutex<()>> = OnceCell::const_new();

pub async fn open_table(table_name: &str, column_count: u32) -> Result<Arc<TableDB>> {
    let cache = TABLE_CACHE.get_or_init(|| async { DashMap::new() }).await;
    // Fast path (lock-free)
    if let Some(db) = cache.get(table_name) {
        return Ok(db.clone());
    }
    // Slow path — serialise opens to prevent duplicate table opens
    let lock = TABLE_OPEN_LOCK
        .get_or_init(|| async { Mutex::new(()) })
        .await;
    let _guard = lock.lock().await;
    // Re-check after acquiring lock (another task may have opened it)
    if let Some(db) = cache.get(table_name) {
        return Ok(db.clone());
    }
    let api = get_veilid_api().await?;
    let db = api
        .table_store()?
        .open(table_name, column_count)
        .await
        .context("failed to open table")?;
    let db = Arc::new(db);
    cache.insert(table_name.to_string(), db.clone());
    Ok(db)
}

/// Deletes the value stored under `key` in the specified table and column.
pub async fn delete(
    table_name: &str,
    column_count: u32,
    column: u32,
    key: &[u8],
) -> Result<()> {
    let table = Table::open(table_name, column_count).await?;
    debug_assert_eq!(table.name(), table_name);
    debug_assert_eq!(table.columns(), column_count);
    table.delete(column, key).await
}

/// Writes `value` under `key`, zstd + dictionary compressed, in the specified table and column.
pub async fn store(
    table_name: &str,
    column_count: u32,
    column: u32,
    key: &[u8],
    value: &[u8],
) -> Result<()> {
    let table = Table::open(table_name, column_count).await?;
    debug_assert_eq!(table.name(), table_name);
    debug_assert_eq!(table.columns(), column_count);
    table.store(column, key, value).await
}

/// Loads a value by key, decompressing with structured dictionary. Returns `None` if the key does not exist.
pub async fn load_opt(
    table_name: &str,
    column_count: u32,
    column: u32,
    key: &[u8],
) -> Result<Option<Vec<u8>>> {
    let table = Table::open(table_name, column_count).await?;
    debug_assert_eq!(table.name(), table_name);
    debug_assert_eq!(table.columns(), column_count);
    table.load_opt(column, key).await
}

// ── Dictionary blob storage (plain zstd, no dictionary) ──────────────────────

/// Open the dictionaries table.
async fn open_dicts() -> Result<Arc<TableDB>> {
    Ok(Table::open(DICTS_TABLE, DICTS_COLS).await?.raw())
}

fn wrap_dict_payload(mode: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(DICT_PAYLOAD_MAGIC.len() + 1 + payload.len());
    out.extend_from_slice(DICT_PAYLOAD_MAGIC);
    out.push(mode);
    out.extend_from_slice(payload);
    out
}

fn parse_dict_payload(bytes: &[u8]) -> Option<(u8, &[u8])> {
    (bytes.len() > DICT_PAYLOAD_MAGIC.len()
        && bytes.starts_with(DICT_PAYLOAD_MAGIC))
        .then_some((bytes[DICT_PAYLOAD_MAGIC.len()], &bytes[DICT_PAYLOAD_MAGIC.len() + 1..]))
}

async fn decode_dict_payload(stored: Vec<u8>) -> Result<Vec<u8>> {
    let Some((mode, payload)) = parse_dict_payload(&stored) else {
        return Err(anyhow::anyhow!(
            "missing dict payload envelope: expected OOD1 + mode byte"
        ));
    };

    match mode {
        DICT_MODE_RAW => Ok(payload.to_vec()),
        DICT_MODE_COMPRESSED => Ok(
            compression::decompress(payload.to_vec(), CompressionDomain::Plain)
                .await?
                .to_vec(),
        ),
        _ => Err(anyhow::anyhow!("unknown dict payload mode: {mode}")),
    }
}

/// Store a dictionary blob compressed with plain zstd (no trained dictionary).
/// This avoids circular dependency — dict blobs don't need themselves to decompress.
pub async fn store_dict(key: &[u8], value: &[u8]) -> Result<()> {
    let encoded = if value.len() <= DICT_TINY_BYPASS_BYTES {
        wrap_dict_payload(DICT_MODE_RAW, value)
    } else {
        let compressed = compression::compress(value.to_vec(), CompressionDomain::Plain).await?;
        wrap_dict_payload(DICT_MODE_COMPRESSED, &compressed)
    };
    open_dicts()
        .await?
        .store(0, key, &encoded)
        .await
        .context("failed to store dict")
}

/// Load a dictionary blob, decompressed with plain zstd.
pub async fn load_dict_opt(key: &[u8]) -> Result<Option<Vec<u8>>> {
    let Some(stored) = open_dicts()
        .await?
        .load(0, key)
        .await
        .context("failed to load dict")?
    else {
        return Ok(None);
    };

    Ok(Some(decode_dict_payload(stored).await?))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn decode_dict_payload_rejects_legacy_compressed_without_envelope() {
        let payload = b"legacy dictionary payload";
        let legacy = compression::compress(payload.to_vec(), CompressionDomain::Plain)
            .await
            .expect("legacy payload should compress");

        let err = decode_dict_payload(legacy.to_vec())
            .await
            .expect_err("legacy payload should be rejected without dict envelope");

        assert!(err.to_string().contains("missing dict payload envelope"));
    }

    #[tokio::test]
    async fn decode_dict_payload_accepts_raw_envelope() {
        let payload = b"raw dictionary payload";
        let decoded = decode_dict_payload(wrap_dict_payload(DICT_MODE_RAW, payload))
            .await
            .expect("raw dict envelope should decode");
        assert_eq!(decoded, payload);
    }

    #[tokio::test]
    async fn decode_dict_payload_accepts_compressed_envelope() {
        let payload = b"compressed dictionary payload";
        let compressed = compression::compress(payload.to_vec(), CompressionDomain::Plain)
            .await
            .expect("dict payload should compress");

        let decoded = decode_dict_payload(wrap_dict_payload(DICT_MODE_COMPRESSED, &compressed))
            .await
            .expect("compressed dict envelope should decode");
        assert_eq!(decoded, payload);
    }
}
