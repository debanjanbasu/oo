//! Shared compression utilities for Veilid storage.
//!
//! All runtime data is compressed with zstd level 22 + a trained dictionary.
//! The dictionary itself is stored using plain zstd (no dictionary) to
//! avoid circular dependencies — any device can decompress a received dict
//! blob without already having that dictionary version.

use std::{
    collections::HashMap,
    mem::size_of,
    sync::{Arc, OnceLock},
};

use anyhow::{Context, Result};
use bytes::Bytes;
use dioxus::logger::tracing::warn;
use zstd::{
    bulk::{Compressor, Decompressor},
    dict::from_samples,
};

use crate::{compression::recompression, helpers::spawn_blocking, veilid::table_store};

#[cfg(not(target_arch = "wasm32"))]
mod registry_lock {
    use super::DictionaryRegistry;

    pub(super) type RegistryLock = parking_lot::RwLock<DictionaryRegistry>;
    pub(super) type ReadGuard = parking_lot::RwLockReadGuard<'static, DictionaryRegistry>;
    pub(super) type WriteGuard = parking_lot::RwLockWriteGuard<'static, DictionaryRegistry>;

    pub(super) fn read(lock: &'static RegistryLock) -> ReadGuard {
        lock.read()
    }

    pub(super) fn write(lock: &'static RegistryLock) -> WriteGuard {
        lock.write()
    }
}

#[cfg(target_arch = "wasm32")]
mod registry_lock {
    use super::DictionaryRegistry;
    use std::sync::{LockResult, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

    pub(super) type RegistryLock = RwLock<DictionaryRegistry>;
    pub(super) type ReadGuard = RwLockReadGuard<'static, DictionaryRegistry>;
    pub(super) type WriteGuard = RwLockWriteGuard<'static, DictionaryRegistry>;

    fn recover_poison<T>(result: LockResult<T>) -> T {
        result.unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn read(lock: &'static RegistryLock) -> ReadGuard {
        recover_poison(lock.read())
    }

    pub(super) fn write(lock: &'static RegistryLock) -> WriteGuard {
        recover_poison(lock.write())
    }
}

use registry_lock::{
    ReadGuard as RegistryReadGuard,
    RegistryLock,
    WriteGuard as RegistryWriteGuard,
};

/// Embedded dictionary bytes — loaded at startup on all platforms.
mod embedded {
    pub const STRUCTURED_ZDICT: &[u8] = include_bytes!("../../assets/dict/structured.zdict");
}

/// Maximum zstd compression level for best size reduction.
pub const ZSTD_LEVEL: i32 = 22;

/// Number of bytes used for dictionary version header.
pub const VERSION_HEADER_BYTES: usize = size_of::<u64>();

/// Maximum dictionary versions kept in memory.
/// Set to 8 so recompression can finish migrating old blobs before eviction
/// removes a version still referenced by stored data.
const MAX_DICT_VERSIONS: usize = 8;

/// Maximum decompressed size for any single blob.
const MAX_DECOMPRESSED_BYTES: usize = 10 * 1024 * 1024;

/// Domain tag for dictionary selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompressionDomain {
    /// All application data — profiles, chat records, contacts, config.
    Structured,
    /// Plain zstd — no dictionary, just raw compression.
    Plain,
}

// ── Dictionary registry (versioned) ──────────────────────────────────────────

/// Global dictionary registry with versioning support.
static REGISTRY: OnceLock<RegistryLock> = OnceLock::new();

fn get_registry() -> &'static RegistryLock {
    REGISTRY.get_or_init(|| RegistryLock::new(DictionaryRegistry::default()))
}

/// Acquire a read lock (native: `parking_lot`, WASM: `std::sync` with poison recovery).
pub fn read_registry() -> RegistryReadGuard {
    registry_lock::read(get_registry())
}

/// Acquire a write lock (native: `parking_lot`, WASM: `std::sync` with poison recovery).
fn write_registry() -> RegistryWriteGuard {
    registry_lock::write(get_registry())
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

    pub(crate) fn get_current_dict(&self, domain: CompressionDomain) -> Option<Arc<[u8]>> {
        self.get_dict(domain, self.current_version)
    }

    fn add_version(&mut self, version: u64, dict: Arc<[u8]>) {
        self.dicts.insert(version, dict);
        while self.dicts.len() > MAX_DICT_VERSIONS {
            let Some(oldest) = self.dicts.keys().min().copied() else {
                break;
            };
            warn!("Evicting dictionary v{oldest} (max {MAX_DICT_VERSIONS} versions)");
            self.dicts.remove(&oldest);
        }
    }
}

// ── Initialization ───────────────────────────────────────────────────────────

/// Initialize dictionaries from compile-time embedded bytes.
pub fn init() {
    let mut guard = write_registry();
    guard.current_version = 1;
    guard.add_version(1, Arc::from(embedded::STRUCTURED_ZDICT));
    drop(guard);
}

fn retained_version_start(version: u64) -> u64 {
    version.saturating_sub(MAX_DICT_VERSIONS as u64 - 1).max(1)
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

    // Load dicts outside the lock to avoid holding it across awaits
    #[allow(clippy::cast_possible_truncation)]
    let mut loaded: Vec<(u64, Vec<u8>)> = Vec::with_capacity(
        table_version.saturating_sub(start) as usize + 1,
    );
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
    drop(guard);

    Ok(())
}

// ── Plain zstd compression ───────────────────────────────────────────────────

fn compress_plain_blocking(data: &[u8]) -> Result<Vec<u8>> {
    let mut compressor =
        Compressor::new(ZSTD_LEVEL).context("failed to create plain compressor")?;
    compressor
        .compress(data)
        .context("plain compression failed")
}

fn decompress_plain_blocking(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() {
        return Ok(Vec::new());
    }
    let mut decoder = Decompressor::new().context("failed to create plain decompressor")?;
    decoder
        .decompress(data, MAX_DECOMPRESSED_BYTES)
        .map_err(|e| anyhow::anyhow!("plain decompression failed: {e}"))
}

// ── Dictionary-based compression ─────────────────────────────────────────────

pub async fn compress(data: impl Into<Bytes>, domain: CompressionDomain) -> Result<Bytes> {
    let data = data.into();
    let version = current_version();

    let compressed = match domain {
        CompressionDomain::Structured => {
            let dict = read_registry()
                .get_current_dict(domain)
                .ok_or_else(|| anyhow::anyhow!("dictionary not initialized"))?;

            spawn_blocking(move || {
                let mut compressor = Compressor::with_dictionary(ZSTD_LEVEL, &dict)?;
                compressor.compress(&data).context("compression failed")
            })
            .await??
        }
        CompressionDomain::Plain => {
            spawn_blocking(move || compress_plain_blocking(&data)).await??
        }
    };

    let mut output = Vec::with_capacity(VERSION_HEADER_BYTES + compressed.len());
    output.extend_from_slice(&version.to_le_bytes());
    output.extend(compressed);
    Ok(Bytes::from(output))
}

pub async fn decompress(
    data: impl Into<Bytes>,
    domain: CompressionDomain,
) -> Result<Bytes> {
    let data = data.into();
    if data.is_empty() {
        return Ok(Bytes::new());
    }

    let decompressed =
        spawn_blocking(move || decompress_framed_blocking(&data, domain)).await??;
    Ok(Bytes::from(decompressed))
}

fn decompress_framed_blocking(
    data: &[u8],
    domain: CompressionDomain,
) -> Result<Vec<u8>> {
    let (version, payload) = decode_framed_payload(data)?;
    decompress_for_domain_blocking(payload, domain, version)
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
    let mut header = [0_u8; VERSION_HEADER_BYTES];
    header.copy_from_slice(&data[..VERSION_HEADER_BYTES]);
    u64::from_le_bytes(header)
}

fn decompress_for_domain_blocking(
    data: &[u8],
    domain: CompressionDomain,
    version: u64,
) -> Result<Vec<u8>> {
    match domain {
        CompressionDomain::Plain => decompress_plain_blocking(data),
        CompressionDomain::Structured => {
            decompress_with_version_blocking(data, version)
        }
    }
}

fn decompress_with_version_blocking(
    data: &[u8],
    version: u64,
) -> Result<Vec<u8>> {
    let registry = read_registry();

    let dict = registry.get_dict(CompressionDomain::Structured, version);
    let current_version = registry.current_version;
    drop(registry);

    if let Some(dict) = dict {
        return decompress_structured_with_dict(data, &dict)
            .map_err(|e| anyhow::anyhow!("decompression failed: {e}"));
    }

    Err(anyhow::anyhow!(
        "missing dictionary for structured payload version={version} current_version={current_version}",
    ))
}

fn decompress_structured_with_dict(data: &[u8], dict: &[u8]) -> Result<Vec<u8>> {
    let mut decoder = Decompressor::with_dictionary(dict)?;
    decoder
        .decompress(data, MAX_DECOMPRESSED_BYTES)
        .map_err(anyhow::Error::from)
}

// ── Dictionary swapping ─────────────────────────────────────────────────────

pub fn current_version() -> u64 {
    read_registry().current_version
}

pub async fn swap_dict(version: u64, dict: Vec<u8>) -> Result<()> {
    add_dict_version(version, dict).await?;
    set_current_version(version).await?;
    recompression::notify_recompress();
    Ok(())
}

pub async fn add_dict_version(version: u64, dict: Vec<u8>) -> Result<()> {
    if has_version(CompressionDomain::Structured, version) {
        return Ok(());
    }

    let key = format!("structured.v{version}");
    table_store::store_dict(key.as_bytes(), &dict).await?;

    write_registry().add_version(version, Arc::from(dict.into_boxed_slice()));
    Ok(())
}

pub fn get_dict_bytes(version: u64) -> Option<Vec<u8>> {
    read_registry()
        .get_dict(CompressionDomain::Structured, version)
        .map(|arc| arc.to_vec())
}

pub fn has_version(domain: CompressionDomain, version: u64) -> bool {
    read_registry().get_dict(domain, version).is_some()
}

pub async fn set_current_version(version: u64) -> Result<()> {
    write_registry().current_version = version;
    table_store::store_dict(b"current_version", version.to_string().as_bytes()).await?;
    Ok(())
}

pub fn train_dictionary(samples: &[&[u8]], dict_size: usize) -> Result<Vec<u8>> {
    from_samples(samples, dict_size).context("dictionary training failed")
}

#[cfg(test)]
mod tests {
    use super::{decode_framed_payload, retained_version_start, VERSION_HEADER_BYTES};

    #[test]
    fn retained_version_start_stays_at_one_for_early_versions() {
        assert_eq!(retained_version_start(0), 1);
        assert_eq!(retained_version_start(1), 1);
        assert_eq!(retained_version_start(8), 1);
    }

    #[test]
    fn retained_version_start_moves_window_after_limit() {
        assert_eq!(retained_version_start(9), 2);
        assert_eq!(retained_version_start(42), 35);
    }

    #[test]
    fn decode_framed_payload_extracts_header_and_payload() {
        let version = 42_u64;
        let payload = b"structured-payload";
        let mut framed = Vec::with_capacity(VERSION_HEADER_BYTES + payload.len());
        framed.extend_from_slice(&version.to_le_bytes());
        framed.extend_from_slice(payload);

        let decoded = decode_framed_payload(&framed);
        assert!(decoded.is_ok());

        let Ok((decoded_version, decoded_payload)) = decoded else {
            return;
        };

        assert_eq!(decoded_version, version);
        assert_eq!(decoded_payload, payload);
    }

    #[test]
    fn decode_framed_payload_rejects_missing_header() {
        let result = decode_framed_payload(&[1, 2, 3, 4, 5, 6, 7]);
        assert!(result.is_err());

        if let Err(err) = result {
            let message = err.to_string();
            assert!(message.contains("missing compression version header"));
        }
    }
}
