//! Shared compression utilities for Veilid storage.
//!
//! All runtime data is compressed with zstd level 22 + a trained dictionary.
//! The dictionary itself is stored using plain zstd (no dictionary) to
//! avoid circular dependencies — any device can decompress a received dict
//! blob without already having that dictionary version.

use std::{
    collections::HashMap,
    mem::size_of,
    sync::{Arc, OnceLock, atomic::AtomicU64},
};

use anyhow::Result;
use bytes::Bytes;
use dioxus::logger::tracing::warn;

use crate::helpers::spawn_blocking;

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

#[path = "codec_blocking.rs"]
mod blocking;
#[path = "codec_registry_ops.rs"]
mod codec_registry_ops;

/// Maximum zstd compression level for best size reduction.
pub use crate::config::compression::ZSTD_LEVEL;

/// Number of bytes used for dictionary version header.
pub const VERSION_HEADER_BYTES: usize = size_of::<u64>();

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
pub(super) enum PoolKey {
    Plain,
    Structured(u64),
}

#[derive(Clone)]
struct StructuredCompressionSnapshot {
    version: u64,
    dict: Arc<[u8]>,
}

use zstd::bulk::{Compressor, Decompressor};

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

pub use codec_registry_ops::{
    activate_dict_version, add_dict_version, current_structured_dict_window, current_version,
    ensure_structured_version_loaded, get_dict_arc, init, reload_from_tablestore,
    retained_version_start, swap_dict,
};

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

/// Run a blocking codec operation inline or on a background thread depending on data size.
async fn run_codec(data: Bytes, f: impl FnOnce(&[u8]) -> Result<Vec<u8>> + Send + 'static) -> Result<Bytes> {
    if data.len() < crate::config::compression::INLINE_COMPRESS_THRESHOLD {
        return Ok(Bytes::from(f(&data)?));
    }
    Ok(Bytes::from(spawn_blocking(move || f(&data)).await??))
}

async fn compress_bytes(data: Bytes, domain: CompressionDomain) -> Result<Bytes> {
    run_codec(data, move |d| compress_blocking(d, domain)).await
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
        let version = blocking::parse_frame_version(data.as_ref());
        if !ensure_structured_version_loaded(version).await? {
            return Err(anyhow::anyhow!(
                "missing dictionary for structured payload version={version} current_version={}",
                current_version(),
            ));
        }
    }

    run_codec(data, move |d| decompress_blocking(d, domain)).await
}

pub fn compress_blocking(data: &[u8], domain: CompressionDomain) -> Result<Vec<u8>> {
    blocking::compress_blocking(data, domain)
}

pub fn decompress_blocking(data: &[u8], domain: CompressionDomain) -> Result<Vec<u8>> {
    blocking::decompress_blocking(data, domain)
}

pub(super) struct ContextPool<T> {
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
    pub(super) fn take(&self) -> Option<T> {
        sync_lock::lock(&self.items).pop()
    }

    pub(super) fn put(&self, value: T) {
        let mut items = sync_lock::lock(&self.items);
        if items.len() < MAX_IDLE_CONTEXTS_PER_POOL {
            items.push(value);
        }
    }
}

pub(super) struct CodecPools {
    compressors: sync_lock::RwLock<HashMap<PoolKey, Arc<ContextPool<Compressor<'static>>>>>,
    decompressors: sync_lock::RwLock<HashMap<PoolKey, Arc<ContextPool<Decompressor<'static>>>>>,
}

impl Default for CodecPools {
    fn default() -> Self {
        Self {
            compressors: sync_lock::RwLock::new(HashMap::new()),
            decompressors: sync_lock::RwLock::new(HashMap::new()),
        }
    }
}

impl CodecPools {
    pub(super) fn compressor_pool(&self, key: PoolKey) -> Arc<ContextPool<Compressor<'static>>> {
        if let Some(pool) = sync_lock::read(&self.compressors).get(&key).cloned() {
            return pool;
        }

        let mut pools = sync_lock::write(&self.compressors);
        pools
            .entry(key)
            .or_insert_with(|| Arc::new(ContextPool::default()))
            .clone()
    }

    pub(super) fn decompressor_pool(
        &self,
        key: PoolKey,
    ) -> Arc<ContextPool<Decompressor<'static>>> {
        if let Some(pool) = sync_lock::read(&self.decompressors).get(&key).cloned() {
            return pool;
        }

        let mut pools = sync_lock::write(&self.decompressors);
        pools
            .entry(key)
            .or_insert_with(|| Arc::new(ContextPool::default()))
            .clone()
    }

    pub(super) fn clear(&self) {
        sync_lock::write(&self.compressors).clear();
        sync_lock::write(&self.decompressors).clear();
    }

    pub(super) fn prune_structured_versions(&self, valid_versions: &[u64]) {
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

pub(super) fn codec_pools() -> &'static CodecPools {
    CODEC_POOLS.get_or_init(CodecPools::default)
}
