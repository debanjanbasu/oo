//! Thin wrappers around Veilid's `TableDB` for key-value persistence.
//! All values are zstd-compressed transparently on write and decompressed on read.

use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    sync::{Arc, LazyLock, Mutex as StdMutex},
};

use anyhow::{Context, Result};
use bytes::Bytes;
use dioxus::logger::tracing::debug;
use tokio::sync::{Mutex, OnceCell, OwnedMutexGuard, RwLock};
use veilid_core::TableDB;

use crate::{
    compression::{codec as compression, recompression},
    config::compression::INLINE_COMPRESS_THRESHOLD,
    helpers::{spawn_blocking, store_lock::lock_store},
    veilid::core::ensure_local_api,
};

type TableCacheKey = (&'static str, u32);
type TableCacheMap = HashMap<TableCacheKey, Arc<TableDB>>;
type TableOpenLockMap = HashMap<TableCacheKey, Arc<Mutex<()>>>;

static TABLE_CACHE: OnceCell<RwLock<TableCacheMap>> = OnceCell::const_new();
static TABLE_OPEN_LOCKS: OnceCell<RwLock<TableOpenLockMap>> = OnceCell::const_new();

/// Table name for dictionary storage.
const DICTS_TABLE: &str = "oo_dicts";

/// Column count for the dictionaries table.
const DICTS_COLS: u32 = 1;

const TABLE_ROW_LOCK_PREFIX: &[u8] = b"\0oo.table-row\0";

/// Tiny dictionary payloads are stored raw to avoid async compression overhead.
const DICT_TINY_BYPASS_BYTES: usize = 64;

/// Envelope prefix for dictionary-table payload encoding.
const DICT_PAYLOAD_MAGIC: &[u8; 4] = b"OOD1";
const DICT_MODE_RAW: u8 = 0;
const DICT_MODE_COMPRESSED: u8 = 1;

// ── Write-skip hash cache ────────────────────────────────────────────────────

/// Process-local cache mapping composite (table, col, key) hash → last-written value hash.
/// Allows `Table::store` to skip redundant zstd compression + DB writes when the
/// value hasn't changed since the last write in this process lifetime.
static WRITE_HASH_CACHE: LazyLock<StdMutex<HashMap<u64, u64>>> =
    LazyLock::new(|| StdMutex::new(HashMap::new()));

fn cache_key_hash(table_name: &str, column: u32, key: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    table_name.hash(&mut h);
    column.hash(&mut h);
    key.hash(&mut h);
    h.finish()
}

fn value_hash(value: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

/// Returns `true` if the value hash matches the cached hash for this (table, col, key).
fn is_cached_unchanged(table_name: &str, column: u32, key: &[u8], val_hash: u64) -> bool {
    let ck = cache_key_hash(table_name, column, key);
    let Ok(guard) = WRITE_HASH_CACHE.lock() else {
        return false;
    };
    guard.get(&ck).copied() == Some(val_hash)
}

/// Update the cached hash after a successful write.
fn update_write_cache(table_name: &str, column: u32, key: &[u8], val_hash: u64) {
    let ck = cache_key_hash(table_name, column, key);
    if let Ok(mut guard) = WRITE_HASH_CACHE.lock() {
        guard.insert(ck, val_hash);
    }
}

/// Invalidate the cached hash (e.g., after delete).
fn invalidate_write_cache(table_name: &str, column: u32, key: &[u8]) {
    let ck = cache_key_hash(table_name, column, key);
    if let Ok(mut guard) = WRITE_HASH_CACHE.lock() {
        guard.remove(&ck);
    }
}

// ── Table ────────────────────────────────────────────────────────────────────

/// A typed handle to a `TableDB` table that captures table name and column count,
/// eliminating the need to repeat these parameters on every operation.
#[derive(Clone)]
pub struct Table {
    name: &'static str,
    db: Arc<TableDB>,
}

fn table_row_lock_key(table_name: &str, column: u32, key: &[u8]) -> Vec<u8> {
    let mut lock_key =
        Vec::with_capacity(TABLE_ROW_LOCK_PREFIX.len() + table_name.len() + 1 + 4 + key.len());
    lock_key.extend_from_slice(TABLE_ROW_LOCK_PREFIX);
    lock_key.extend_from_slice(table_name.as_bytes());
    lock_key.push(0);
    lock_key.extend_from_slice(&column.to_le_bytes());
    lock_key.extend_from_slice(key);
    lock_key
}

pub async fn lock_row(table_name: &str, column: u32, key: &[u8]) -> OwnedMutexGuard<()> {
    lock_store(&table_row_lock_key(table_name, column, key)).await
}

impl Table {
    /// Open a table and cache the handle.
    pub async fn open(table_name: &'static str, column_count: u32) -> Result<Self> {
        let db = open_table(table_name, column_count).await?;
        Ok(Self {
            name: table_name,
            db,
        })
    }

    /// Write a compressed value under `key` in the specified column.
    /// Skips the write entirely if the value hasn't changed since the last write
    /// in this process lifetime (avoids redundant zstd compression + fsync).
    pub async fn store(&self, column: u32, key: &[u8], value: &[u8]) -> Result<()> {
        let vh = value_hash(value);
        if is_cached_unchanged(self.name, column, key, vh) {
            debug!(
                table = self.name,
                "store skipped: value unchanged (hash cache hit)"
            );
            return Ok(());
        }
        let compressed = if value.len() < INLINE_COMPRESS_THRESHOLD {
            Bytes::from(compression::compress_blocking(
                value,
                compression::CompressionDomain::Structured,
            )?)
        } else {
            compression::compress_structured(Bytes::copy_from_slice(value)).await?
        };
        let _guard = lock_row(self.name, column, key).await;
        self.db
            .store(column, key, &compressed)
            .await
            .context("failed to store value")?;
        update_write_cache(self.name, column, key, vh);
        Ok(())
    }

    /// Load a compressed value by key. Returns `None` if the key does not exist.
    pub async fn load_opt(&self, column: u32, key: &[u8]) -> Result<Option<Bytes>> {
        let Some(compressed) = self
            .db
            .load(column, key)
            .await
            .context("failed to load value")?
        else {
            return Ok(None);
        };
        recompression::track_version(&compressed);
        let decompressed = if compressed.len() < INLINE_COMPRESS_THRESHOLD {
            Bytes::from(compression::decompress_blocking(
                &compressed,
                compression::CompressionDomain::Structured,
            )?)
        } else {
            compression::decompress_structured(compressed).await?
        };
        Ok(Some(decompressed))
    }

    /// Delete a value in the specified column.
    pub async fn delete(&self, column: u32, key: &[u8]) -> Result<()> {
        let _guard = lock_row(self.name, column, key).await;
        self.db
            .delete(column, key)
            .await
            .context("failed to delete value")?;
        invalidate_write_cache(self.name, column, key);
        Ok(())
    }

    /// Atomically write multiple compressed key-value pairs in a single transaction.
    /// Each entry is `(column, key, value)`. All writes commit together or not at all.
    /// The write-skip hash cache is checked per entry; unchanged entries are still
    /// included in the transaction for atomicity but skip compression.
    pub async fn store_batch(&self, entries: &[(u32, &[u8], &[u8])]) -> Result<()> {
        if entries.is_empty() {
            return Ok(());
        }

        // Pre-compress all values, checking hash cache to skip compression where possible.
        let mut compressed_entries: Vec<(u32, &[u8], Bytes, u64)> =
            Vec::with_capacity(entries.len());
        for &(col, key, value) in entries {
            let vh = value_hash(value);
            let compressed = if value.len() < INLINE_COMPRESS_THRESHOLD {
                Bytes::from(compression::compress_blocking(
                    value,
                    compression::CompressionDomain::Structured,
                )?)
            } else {
                compression::compress_structured(Bytes::copy_from_slice(value)).await?
            };
            compressed_entries.push((col, key, compressed, vh));
        }

        // Acquire row locks in deterministic order to prevent deadlocks.
        let mut lock_keys: Vec<Vec<u8>> = entries
            .iter()
            .map(|&(col, key, _)| table_row_lock_key(self.name, col, key))
            .collect();
        lock_keys.sort();
        lock_keys.dedup();
        let mut guards: Vec<OwnedMutexGuard<()>> = Vec::with_capacity(lock_keys.len());
        for lk in &lock_keys {
            guards.push(lock_store(lk).await);
        }

        // Execute as a single atomic transaction.
        let txn = self.db.transact();
        for (col, key, compressed, _) in &compressed_entries {
            txn.store(*col, key, compressed)
                .await
                .context("batch store op failed")?;
        }
        txn.commit()
            .await
            .context("batch commit failed")?;
        drop(guards); // Release row locks after atomic commit.

        // Update hash cache on success.
        for (&(col, key, _), (_, _, _, vh)) in entries.iter().zip(&compressed_entries) {
            update_write_cache(self.name, col, key, *vh);
        }
        Ok(())
    }

    /// Open a table and return the raw `TableDB` handle (for recompression).
    /// Callers handle compression/decompression themselves.
    #[must_use]
    pub fn raw(&self) -> Arc<TableDB> {
        self.db.clone()
    }
}

async fn table_open_lock(cache_key: &TableCacheKey) -> Arc<Mutex<()>> {
    let locks = TABLE_OPEN_LOCKS
        .get_or_init(|| async { RwLock::new(HashMap::new()) })
        .await;
    {
        let read = locks.read().await;
        if let Some(lock) = read.get(cache_key).cloned() {
            return lock;
        }
    }

    let mut write = locks.write().await;
    write
        .entry(*cache_key)
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

pub async fn open_table(table_name: &'static str, column_count: u32) -> Result<Arc<TableDB>> {
    let cache = TABLE_CACHE
        .get_or_init(|| async { RwLock::new(HashMap::new()) })
        .await;
    let cache_key = (table_name, column_count);

    {
        let cache_read = cache.read().await;
        if let Some(db) = cache_read.get(&cache_key).cloned() {
            return Ok(db);
        }
    }

    let lock = table_open_lock(&cache_key).await;
    let _guard = lock.lock().await;

    {
        let cache_read = cache.read().await;
        if let Some(db) = cache_read.get(&cache_key).cloned() {
            return Ok(db);
        }
    }

    let api = ensure_local_api().await?;
    let db = api
        .table_store()?
        .open(table_name, column_count)
        .await
        .context("failed to open table")?;
    let db = Arc::new(db);
    cache.write().await.insert(cache_key, db.clone());
    Ok(db)
}

/// Deletes the value stored under `key` in the specified table and column.
pub async fn delete(table_name: &'static str, column_count: u32, column: u32, key: &[u8]) -> Result<()> {
    Table::open(table_name, column_count)
        .await?
        .delete(column, key)
        .await
}

/// Writes `value` under `key`, zstd + dictionary compressed, in the specified table and column.
pub async fn store(
    table_name: &'static str,
    column_count: u32,
    column: u32,
    key: &[u8],
    value: &[u8],
) -> Result<()> {
    Table::open(table_name, column_count)
        .await?
        .store(column, key, value)
        .await
}

/// Loads a value by key, decompressing with structured dictionary. Returns `None` if the key does not exist.
pub async fn load_opt(
    table_name: &'static str,
    column_count: u32,
    column: u32,
    key: &[u8],
) -> Result<Option<Bytes>> {
    Table::open(table_name, column_count)
        .await?
        .load_opt(column, key)
        .await
}

// ── Dictionary blob storage (plain zstd, no dictionary) ──────────────────────

/// Open the dictionaries table.
async fn open_dicts() -> Result<Arc<TableDB>> {
    open_table(DICTS_TABLE, DICTS_COLS).await
}

fn wrap_dict_payload(mode: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(DICT_PAYLOAD_MAGIC.len() + 1 + payload.len());
    out.extend_from_slice(DICT_PAYLOAD_MAGIC);
    out.push(mode);
    out.extend_from_slice(payload);
    out
}

fn parse_dict_payload(bytes: &[u8]) -> Option<(u8, &[u8])> {
    (bytes.len() > DICT_PAYLOAD_MAGIC.len() && bytes.starts_with(DICT_PAYLOAD_MAGIC)).then_some((
        bytes[DICT_PAYLOAD_MAGIC.len()],
        &bytes[DICT_PAYLOAD_MAGIC.len() + 1..],
    ))
}

fn decode_dict_payload_blocking(stored: &[u8]) -> Result<Vec<u8>> {
    let Some((mode, payload)) = parse_dict_payload(stored) else {
        return Err(anyhow::anyhow!(
            "missing dict payload envelope: expected OOD1 + mode byte"
        ));
    };

    match mode {
        DICT_MODE_RAW => Ok(payload.to_vec()),
        DICT_MODE_COMPRESSED => {
            compression::decompress_blocking(payload, compression::CompressionDomain::Plain)
        }
        _ => Err(anyhow::anyhow!("unknown dict payload mode: {mode}")),
    }
}

/// Store a dictionary blob compressed with plain zstd (no trained dictionary).
/// This avoids circular dependency — dict blobs don't need themselves to decompress.
pub async fn store_dict(key: &[u8], value: &[u8]) -> Result<()> {
    let encoded = if value.len() <= DICT_TINY_BYPASS_BYTES {
        wrap_dict_payload(DICT_MODE_RAW, value)
    } else {
        let compressed = compression::compress_plain(Bytes::copy_from_slice(value)).await?;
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

    let decoded = spawn_blocking(move || decode_dict_payload_blocking(&stored)).await??;
    Ok(Some(decoded))
}
