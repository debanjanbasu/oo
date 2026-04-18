//! Shared compression utilities for Veilid storage.
//!
//! All runtime data is compressed with zstd level 22 + a trained dictionary.
//! The dictionary itself is stored using plain zstd (no dictionary) to
//! avoid circular dependencies — any device can decompress a received dict
//! blob without already having that dictionary version.

use std::{
    collections::HashMap,
    mem::size_of,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

use anyhow::{Context, Result};
use bytes::Bytes;
use dioxus::logger::tracing::warn;
use zstd::bulk::{Compressor, Decompressor};

use crate::{compression::recompression, helpers::spawn_blocking, veilid::table_store};

#[cfg(not(target_arch = "wasm32"))]
mod sync_lock {
    pub(super) type Mutex<T> = parking_lot::Mutex<T>;
    pub(super) type RwLock<T> = parking_lot::RwLock<T>;
    pub(super) type RwReadGuard<'a, T> = parking_lot::RwLockReadGuard<'a, T>;
    pub(super) type RwWriteGuard<'a, T> = parking_lot::RwLockWriteGuard<'a, T>;

    pub(super) fn lock<T>(lock: &Mutex<T>) -> parking_lot::MutexGuard<'_, T> {
        lock.lock()
    }

    pub(super) fn read<T>(lock: &RwLock<T>) -> RwReadGuard<'_, T> {
        lock.read()
    }

    pub(super) fn write<T>(lock: &RwLock<T>) -> RwWriteGuard<'_, T> {
        lock.write()
    }
}

#[cfg(target_arch = "wasm32")]
mod sync_lock {
    use std::sync::{
        LockResult, Mutex as StdMutex, MutexGuard as StdMutexGuard, PoisonError,
        RwLock as StdRwLock, RwLockReadGuard as StdRwLockReadGuard,
        RwLockWriteGuard as StdRwLockWriteGuard,
    };

    pub(super) type Mutex<T> = StdMutex<T>;
    pub(super) type RwLock<T> = StdRwLock<T>;
    pub(super) type RwReadGuard<'a, T> = StdRwLockReadGuard<'a, T>;
    pub(super) type RwWriteGuard<'a, T> = StdRwLockWriteGuard<'a, T>;

    fn recover_poison<T>(result: LockResult<T>) -> T {
        result.unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn lock<T>(lock: &Mutex<T>) -> StdMutexGuard<'_, T> {
        recover_poison(lock.lock())
    }

    pub(super) fn read<T>(lock: &RwLock<T>) -> RwReadGuard<'_, T> {
        recover_poison(lock.read())
    }

    pub(super) fn write<T>(lock: &RwLock<T>) -> RwWriteGuard<'_, T> {
        recover_poison(lock.write())
    }
}

use sync_lock::{
    RwLock as SyncRwLock, RwReadGuard as SyncRwReadGuard, RwWriteGuard as SyncRwWriteGuard,
};

/// Embedded dictionary bytes — loaded at startup on all platforms.
mod embedded {
    pub const STRUCTURED_ZDICT: &[u8] = include_bytes!("../../assets/dict/structured.zdict");
}

/// Maximum zstd compression level for best size reduction.
pub use crate::config::compression::ZSTD_LEVEL;

/// Number of bytes used for dictionary version header.
pub const VERSION_HEADER_BYTES: usize = size_of::<u64>();

const ZSTD_FRAME_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];
const MAX_IDLE_CONTEXTS_PER_POOL: usize = 4;

use crate::config;

/// Domain tag for dictionary selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompressionDomain {
    /// All application data — profiles, chat records, contacts, config.
    Structured,
    /// Plain zstd — no dictionary, just raw compression.
    Plain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum PoolKey {
    Plain,
    Structured(u64),
}

#[derive(Clone)]
struct StructuredCompressionSnapshot {
    version: u64,
    dict: Arc<[u8]>,
}

struct ContextPool<T> {
    items: sync_lock::Mutex<Vec<T>>,
}

impl<T> Default for ContextPool<T> {
    fn default() -> Self {
        Self {
            items: sync_lock::Mutex::new(Vec::new()),
        }
    }
}

impl<T> ContextPool<T> {
    fn take(&self) -> Option<T> {
        sync_lock::lock(&self.items).pop()
    }

    fn put(&self, value: T) {
        let mut items = sync_lock::lock(&self.items);
        if items.len() < MAX_IDLE_CONTEXTS_PER_POOL {
            items.push(value);
        }
    }
}

struct CodecPools {
    compressors: SyncRwLock<HashMap<PoolKey, Arc<ContextPool<Compressor<'static>>>>>,
    decompressors: SyncRwLock<HashMap<PoolKey, Arc<ContextPool<Decompressor<'static>>>>>,
}

impl Default for CodecPools {
    fn default() -> Self {
        Self {
            compressors: SyncRwLock::new(HashMap::new()),
            decompressors: SyncRwLock::new(HashMap::new()),
        }
    }
}

impl CodecPools {
    fn compressor_pool(&self, key: PoolKey) -> Arc<ContextPool<Compressor<'static>>> {
        if let Some(pool) = sync_lock::read(&self.compressors).get(&key).cloned() {
            return pool;
        }

        let mut pools = sync_lock::write(&self.compressors);
        pools
            .entry(key)
            .or_insert_with(|| Arc::new(ContextPool::default()))
            .clone()
    }

    fn decompressor_pool(&self, key: PoolKey) -> Arc<ContextPool<Decompressor<'static>>> {
        if let Some(pool) = sync_lock::read(&self.decompressors).get(&key).cloned() {
            return pool;
        }

        let mut pools = sync_lock::write(&self.decompressors);
        pools
            .entry(key)
            .or_insert_with(|| Arc::new(ContextPool::default()))
            .clone()
    }

    fn clear(&self) {
        sync_lock::write(&self.compressors).clear();
        sync_lock::write(&self.decompressors).clear();
    }

    fn prune_structured_versions(&self, valid_versions: &[u64]) {
        sync_lock::write(&self.compressors).retain(|key, _| match *key {
            PoolKey::Plain => true,
            PoolKey::Structured(version) => valid_versions.contains(&version),
        });
        sync_lock::write(&self.decompressors).retain(|key, _| match *key {
            PoolKey::Plain => true,
            PoolKey::Structured(version) => valid_versions.contains(&version),
        });
    }
}

static CODEC_POOLS: OnceLock<CodecPools> = OnceLock::new();

fn codec_pools() -> &'static CodecPools {
    CODEC_POOLS.get_or_init(CodecPools::default)
}

fn prune_pool_versions_from_registry() {
    let versions = {
        let registry = read_registry();
        registry.dicts.keys().copied().collect::<Vec<_>>()
    };
    codec_pools().prune_structured_versions(&versions);
}

// ── Dictionary registry (versioned) ──────────────────────────────────────────

/// Global dictionary registry with versioning support.
static REGISTRY: OnceLock<SyncRwLock<DictionaryRegistry>> = OnceLock::new();
static CURRENT_DICT_VERSION: AtomicU64 = AtomicU64::new(1);

fn get_registry() -> &'static SyncRwLock<DictionaryRegistry> {
    REGISTRY.get_or_init(|| SyncRwLock::new(DictionaryRegistry::default()))
}

/// Acquire a read lock (native: `parking_lot`, WASM: `std::sync` with poison recovery).
pub fn read_registry() -> SyncRwReadGuard<'static, DictionaryRegistry> {
    sync_lock::read(get_registry())
}

/// Acquire a write lock (native: `parking_lot`, WASM: `std::sync` with poison recovery).
fn write_registry() -> SyncRwWriteGuard<'static, DictionaryRegistry> {
    sync_lock::write(get_registry())
}

/// Registry holding multiple dictionary versions.
#[derive(Default)]
pub struct DictionaryRegistry {
    current_version: u64,
    dicts: HashMap<u64, Arc<[u8]>>,
}

impl DictionaryRegistry {
    fn get_dict(&self, domain: CompressionDomain, version: u64) -> Option<Arc<[u8]>> {
        match domain {
            CompressionDomain::Structured => self.dicts.get(&version).cloned(),
            CompressionDomain::Plain => None,
        }
    }

    fn add_version(&mut self, version: u64, dict: Arc<[u8]>) {
        self.dicts.insert(version, dict);
        while self.dicts.len() > config::compression::MAX_DICT_VERSIONS {
            let Some(oldest) = self
                .dicts
                .keys()
                .filter(|&&candidate| candidate != version)
                .min()
                .copied()
            else {
                break;
            };
            warn!(
                "Evicting dictionary v{oldest} (max {} versions)",
                config::compression::MAX_DICT_VERSIONS
            );
            self.dicts.remove(&oldest);
        }
    }
}

fn structured_snapshot() -> Result<StructuredCompressionSnapshot> {
    let registry = read_registry();
    let version = registry.current_version;
    let dict = registry
        .get_dict(CompressionDomain::Structured, version)
        .ok_or_else(|| anyhow::anyhow!("dictionary not initialized"))?;
    drop(registry);

    Ok(StructuredCompressionSnapshot { version, dict })
}

fn structured_dict_for_version(version: u64) -> Result<Arc<[u8]>> {
    let registry = read_registry();
    let current_version = registry.current_version;

    registry.get_dict(CompressionDomain::Structured, version).ok_or_else(|| {
        anyhow::anyhow!(
            "missing dictionary for structured payload version={version} current_version={current_version}",
        )
    })
}

// ── Initialization ───────────────────────────────────────────────────────────

/// Initialize dictionaries from compile-time embedded bytes.
pub fn init() {
    let mut guard = write_registry();
    guard.current_version = 1;
    guard.add_version(1, Arc::from(embedded::STRUCTURED_ZDICT));
    CURRENT_DICT_VERSION.store(1, Ordering::Relaxed);
    drop(guard);
    codec_pools().clear();
}

pub fn retained_version_start(version: u64) -> u64 {
    version
        .saturating_sub(config::compression::MAX_DICT_VERSIONS as u64 - 1)
        .max(1)
}

pub async fn ensure_structured_version_loaded(version: u64) -> Result<bool> {
    if has_version(CompressionDomain::Structured, version) {
        return Ok(true);
    }

    let key = format!("structured.v{version}");
    let Some(dict) = table_store::load_dict_opt(key.as_bytes()).await? else {
        return Ok(false);
    };

    if !has_version(CompressionDomain::Structured, version) {
        write_registry().add_version(version, Arc::from(dict.into_boxed_slice()));
        prune_pool_versions_from_registry();
    }

    Ok(true)
}

pub async fn current_structured_dict_window() -> Result<Vec<(u64, Vec<u8>)>> {
    let current = current_version();
    let mut out = Vec::new();

    for version in retained_version_start(current)..=current {
        if !ensure_structured_version_loaded(version).await? {
            warn!(
                "Missing dictionary v{version} while building retained sync window (current v{current})"
            );
            continue;
        }
        if let Some(dict) = get_dict_arc(version) {
            out.push((version, dict.as_ref().to_vec()));
        }
    }

    Ok(out)
}

/// Reload dictionary versions from `TableDB` after Veilid is available.
pub async fn reload_from_tablestore() -> Result<()> {
    let Some(version_bytes) = table_store::load_dict_opt(b"current_version").await? else {
        return Ok(());
    };
    let version_str = String::from_utf8(version_bytes)?;
    let table_version: u64 = match version_str.trim().parse() {
        Ok(v) => v,
        Err(e) => {
            warn!("Failed to parse dictionary version '{version_str}', defaulting to 1: {e}");
            1
        }
    };

    let start = retained_version_start(table_version);

    // Load dicts outside the lock to avoid holding it across awaits.
    #[allow(clippy::cast_possible_truncation)]
    let mut loaded: Vec<(u64, Vec<u8>)> =
        Vec::with_capacity(table_version.saturating_sub(start) as usize + 1);
    for v in start..=table_version {
        let key = format!("structured.v{v}");
        if let Some(d) = table_store::load_dict_opt(key.as_bytes()).await? {
            loaded.push((v, d));
        }
    }

    let mut guard = write_registry();
    for (v, dict) in loaded {
        if guard.get_dict(CompressionDomain::Structured, v).is_none() {
            guard.add_version(v, Arc::from(dict.into_boxed_slice()));
        }
    }
    if table_version > guard.current_version {
        guard.current_version = table_version;
    }
    CURRENT_DICT_VERSION.store(guard.current_version, Ordering::Relaxed);
    drop(guard);
    prune_pool_versions_from_registry();

    Ok(())
}

// ── Plain/structured compression ─────────────────────────────────────────────

pub async fn compress_structured(data: impl Into<Bytes>) -> Result<Bytes> {
    compress_bytes(data.into(), CompressionDomain::Structured).await
}

pub async fn compress_plain(data: impl Into<Bytes>) -> Result<Bytes> {
    compress_bytes(data.into(), CompressionDomain::Plain).await
}

pub async fn compress(data: impl Into<Bytes>, domain: CompressionDomain) -> Result<Bytes> {
    compress_bytes(data.into(), domain).await
}

pub async fn decompress_structured(data: impl Into<Bytes>) -> Result<Bytes> {
    decompress_bytes(data.into(), CompressionDomain::Structured).await
}

pub async fn decompress_plain(data: impl Into<Bytes>) -> Result<Bytes> {
    decompress_bytes(data.into(), CompressionDomain::Plain).await
}

pub async fn decompress(data: impl Into<Bytes>, domain: CompressionDomain) -> Result<Bytes> {
    decompress_bytes(data.into(), domain).await
}

async fn compress_bytes(data: Bytes, domain: CompressionDomain) -> Result<Bytes> {
    let compressed = spawn_blocking(move || compress_blocking(&data, domain)).await??;
    Ok(Bytes::from(compressed))
}

async fn decompress_bytes(data: Bytes, domain: CompressionDomain) -> Result<Bytes> {
    if data.is_empty() {
        return Ok(Bytes::new());
    }

    if matches!(domain, CompressionDomain::Structured) {
        if data.len() < VERSION_HEADER_BYTES {
            return Err(anyhow::anyhow!(
                "missing compression version header (len={} < {})",
                data.len(),
                VERSION_HEADER_BYTES
            ));
        }
        let version = parse_frame_version(data.as_ref());
        if !ensure_structured_version_loaded(version).await? {
            return Err(anyhow::anyhow!(
                "missing dictionary for structured payload version={version} current_version={}",
                current_version(),
            ));
        }
    }

    let decompressed = spawn_blocking(move || decompress_blocking(&data, domain)).await??;
    Ok(Bytes::from(decompressed))
}

pub fn compress_blocking(data: &[u8], domain: CompressionDomain) -> Result<Vec<u8>> {
    match domain {
        CompressionDomain::Structured => compress_structured_blocking(data),
        CompressionDomain::Plain => compress_plain_blocking(data),
    }
}

pub fn decompress_blocking(data: &[u8], domain: CompressionDomain) -> Result<Vec<u8>> {
    match domain {
        CompressionDomain::Structured => decompress_structured_framed_blocking(data),
        CompressionDomain::Plain => {
            decompress_plain_payload_blocking(strip_legacy_plain_header(data))
        }
    }
}

fn compress_structured_blocking(data: &[u8]) -> Result<Vec<u8>> {
    compress_structured_with_snapshot_blocking(data, &structured_snapshot()?)
}

fn compress_structured_with_snapshot_blocking(
    data: &[u8],
    snapshot: &StructuredCompressionSnapshot,
) -> Result<Vec<u8>> {
    let compressed = compress_with_pool(
        PoolKey::Structured(snapshot.version),
        || {
            Compressor::with_dictionary(ZSTD_LEVEL, snapshot.dict.as_ref())
                .context("failed to create structured compressor")
        },
        data,
    )?;

    let mut output = Vec::with_capacity(VERSION_HEADER_BYTES + compressed.len());
    output.extend_from_slice(&snapshot.version.to_le_bytes());
    output.extend_from_slice(&compressed);
    Ok(output)
}

fn compress_plain_blocking(data: &[u8]) -> Result<Vec<u8>> {
    compress_with_pool(
        PoolKey::Plain,
        || Compressor::new(ZSTD_LEVEL).context("failed to create plain compressor"),
        data,
    )
}

fn compress_with_pool(
    key: PoolKey,
    create: impl FnOnce() -> Result<Compressor<'static>>,
    data: &[u8],
) -> Result<Vec<u8>> {
    let pool = codec_pools().compressor_pool(key);
    let mut compressor = match pool.take() {
        Some(compressor) => compressor,
        None => create()?,
    };
    let compressed = compressor.compress(data).context("compression failed");
    pool.put(compressor);
    compressed
}

fn decompress_structured_framed_blocking(data: &[u8]) -> Result<Vec<u8>> {
    let (version, payload) = decode_framed_payload(data)?;
    let dict = structured_dict_for_version(version)?;

    decompress_with_pool(
        PoolKey::Structured(version),
        || {
            Decompressor::with_dictionary(dict.as_ref())
                .context("failed to create structured decompressor")
        },
        payload,
    )
}

fn decompress_plain_payload_blocking(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() {
        return Ok(Vec::new());
    }

    decompress_with_pool(
        PoolKey::Plain,
        || Decompressor::new().context("failed to create plain decompressor"),
        data,
    )
}

fn decompress_with_pool(
    key: PoolKey,
    create: impl FnOnce() -> Result<Decompressor<'static>>,
    data: &[u8],
) -> Result<Vec<u8>> {
    let pool = codec_pools().decompressor_pool(key);
    let mut decompressor = match pool.take() {
        Some(decompressor) => decompressor,
        None => create()?,
    };
    let decompressed = decompressor
        .decompress(data, config::compression::MAX_DECOMPRESSED_BYTES)
        .map_err(|e| anyhow::anyhow!("decompression failed: {e}"));
    pool.put(decompressor);
    decompressed
}

fn decode_framed_payload(data: &[u8]) -> Result<(u64, &[u8])> {
    if data.len() < VERSION_HEADER_BYTES {
        return Err(anyhow::anyhow!(
            "missing compression version header (len={} < {})",
            data.len(),
            VERSION_HEADER_BYTES
        ));
    }
    Ok((parse_frame_version(data), &data[VERSION_HEADER_BYTES..]))
}

fn parse_frame_version(data: &[u8]) -> u64 {
    data[..VERSION_HEADER_BYTES]
        .try_into()
        .map_or(1, u64::from_le_bytes)
}

fn strip_legacy_plain_header(data: &[u8]) -> &[u8] {
    if data.starts_with(&ZSTD_FRAME_MAGIC) {
        return data;
    }

    if data.len() > VERSION_HEADER_BYTES
        && data[VERSION_HEADER_BYTES..].starts_with(&ZSTD_FRAME_MAGIC)
    {
        return &data[VERSION_HEADER_BYTES..];
    }

    data
}

// ── Dictionary swapping ─────────────────────────────────────────────────────

pub fn current_version() -> u64 {
    CURRENT_DICT_VERSION.load(Ordering::Relaxed)
}

pub async fn swap_dict(version: u64, dict: Vec<u8>) -> Result<()> {
    add_dict_version(version, dict).await?;
    activate_dict_version(version).await
}

pub async fn add_dict_version(version: u64, dict: Vec<u8>) -> Result<()> {
    if has_version(CompressionDomain::Structured, version) {
        return Ok(());
    }

    let key = format!("structured.v{version}");
    table_store::store_dict(key.as_bytes(), &dict).await?;

    write_registry().add_version(version, Arc::from(dict.into_boxed_slice()));
    prune_pool_versions_from_registry();
    Ok(())
}

/// Returns the dictionary for the given version as a cheap `Arc` clone — no byte copying.
pub fn get_dict_arc(version: u64) -> Option<Arc<[u8]>> {
    read_registry().get_dict(CompressionDomain::Structured, version)
}

pub fn has_version(domain: CompressionDomain, version: u64) -> bool {
    read_registry().get_dict(domain, version).is_some()
}

pub async fn activate_dict_version(version: u64) -> Result<()> {
    if current_version() == version {
        return Ok(());
    }
    if !ensure_structured_version_loaded(version).await? {
        anyhow::bail!("dictionary v{version} not found");
    }
    set_current_version(version).await?;
    recompression::notify_recompress();
    Ok(())
}

pub async fn set_current_version(version: u64) -> Result<()> {
    write_registry().current_version = version;
    CURRENT_DICT_VERSION.store(version, Ordering::Relaxed);
    table_store::store_dict(b"current_version", version.to_string().as_bytes()).await?;
    Ok(())
}
