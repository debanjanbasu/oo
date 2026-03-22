//! Shared compression utilities for Veilid storage.
//!
//! All runtime data is compressed with zstd level 22 + trained dictionaries.
//! Dictionaries themselves are stored using plain zstd (no dictionary) to
//! avoid circular dependencies — any device can decompress a received dict
//! blob without already having that dictionary version.
//!
//! Dictionary versioning:
//! - Each compressed blob is prefixed with a dictionary version number
//! - Multiple dictionary versions are kept in memory for backward compatibility
//! - New dictionaries are trained from user data for continuous optimization
//! - Dictionaries sync across devices via DHT and local `TableDB`

use crate::helpers::async_utils::spawn_thread_if_possible;
use anyhow::{Context, Result};
use bytes::Bytes;
use std::{
    collections::HashMap,
    sync::{Arc, OnceLock, RwLock},
};
use zstd::{
    bulk::{Compressor, Decompressor},
    dict::from_samples,
};

use crate::veilid::{recompression_manager, table_store};

/// Embedded dictionary bytes — loaded at startup on all platforms.
/// Updated at runtime via training (stored in `TableDB`).
mod embedded {
    pub const CHAT_ZDICT: &[u8] = include_bytes!("../../assets/dict/chat.zdict");
    pub const STRUCTURED_ZDICT: &[u8] = include_bytes!("../../assets/dict/structured.zdict");
}

/// Maximum zstd compression level for best size reduction.
pub const ZSTD_LEVEL: i32 = 22;

/// Number of bytes used for dictionary version header.
pub const VERSION_HEADER_BYTES: usize = 8;

/// Maximum number of dictionary versions to keep in memory.
const MAX_DICT_VERSIONS: usize = 5;

/// Maximum decompressed size for any single blob.
const MAX_DECOMPRESSED_BYTES: usize = 10 * 1024 * 1024;

/// Domain tag for dictionary selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompressionDomain {
    /// Chat messages — repetitive text with timestamps and usernames.
    Chat,
    /// Structured records — profiles, security settings, config.
    Structured,
}

impl CompressionDomain {
    /// Returns the string prefix used in dictionary key names.
    pub const fn prefix(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Structured => "structured",
        }
    }
}

// ── Dictionary registry (versioned) ──────────────────────────────────────────

/// Global dictionary registry with versioning support.
static REGISTRY: OnceLock<RwLock<DictionaryRegistry>> = OnceLock::new();

fn get_registry() -> &'static RwLock<DictionaryRegistry> {
    REGISTRY.get_or_init(|| RwLock::new(DictionaryRegistry::default()))
}

/// Acquire a read lock, recovering from poison.
fn read_registry() -> std::sync::RwLockReadGuard<'static, DictionaryRegistry> {
    get_registry()
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Acquire a write lock, recovering from poison.
fn write_registry() -> std::sync::RwLockWriteGuard<'static, DictionaryRegistry> {
    get_registry()
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Registry holding multiple dictionary versions.
#[derive(Default)]
struct DictionaryRegistry {
    current_version: u64,
    chat_dicts: HashMap<u64, Arc<[u8]>>,
    structured_dicts: HashMap<u64, Arc<[u8]>>,
}

impl DictionaryRegistry {
    fn get_dict(&self, domain: CompressionDomain, version: u64) -> Option<Arc<[u8]>> {
        self.dict_map(domain).get(&version).cloned()
    }

    fn get_current_dict(&self, domain: CompressionDomain) -> Option<Arc<[u8]>> {
        self.get_dict(domain, self.current_version)
    }

    fn add_version(&mut self, domain: CompressionDomain, version: u64, dict: Arc<[u8]>) {
        let map = self.dict_map_mut(domain);
        map.insert(version, dict);
        while map.len() > MAX_DICT_VERSIONS {
            let Some(oldest) = map.keys().min().copied() else {
                break;
            };
            map.remove(&oldest);
        }
    }

    const fn dict_map(&self, domain: CompressionDomain) -> &HashMap<u64, Arc<[u8]>> {
        match domain {
            CompressionDomain::Chat => &self.chat_dicts,
            CompressionDomain::Structured => &self.structured_dicts,
        }
    }

    const fn dict_map_mut(&mut self, domain: CompressionDomain) -> &mut HashMap<u64, Arc<[u8]>> {
        match domain {
            CompressionDomain::Chat => &mut self.chat_dicts,
            CompressionDomain::Structured => &mut self.structured_dicts,
        }
    }
}

// ── Initialization ───────────────────────────────────────────────────────────

/// Initialize dictionaries from compile-time embedded bytes.
///
/// After Veilid is available, call [`reload_from_tablestore`] to load any
/// runtime-trained versions from `TableDB`.
#[allow(clippy::unnecessary_wraps)]
pub fn init() -> Result<()> {
    let mut guard = write_registry();
    guard.current_version = 1;
    guard.add_version(CompressionDomain::Chat, 1, Arc::from(embedded::CHAT_ZDICT));
    guard.add_version(
        CompressionDomain::Structured,
        1,
        Arc::from(embedded::STRUCTURED_ZDICT),
    );
    drop(guard);
    Ok(())
}

/// Reload dictionary versions from `TableDB` after Veilid is available.
///
/// Merges `TableDB` versions into the in-memory registry, skipping versions
/// already loaded (e.g. the embedded v1). Updates `current_version` if the
/// stored version is newer. Only loads recent versions (within
/// `MAX_DICT_VERSIONS` of the latest).
pub async fn reload_from_tablestore() -> Result<()> {
    let Some(version_bytes) = table_store::load_dict_opt(b"current_version").await? else {
        return Ok(());
    };
    let version_str = String::from_utf8(version_bytes)?;
    let table_version: u64 = version_str.trim().parse().unwrap_or(1);

    // Only load recent versions — older ones would be evicted anyway
    let start = table_version
        .saturating_sub(MAX_DICT_VERSIONS as u64 - 1)
        .max(1);

    // Load all dicts first (outside lock)
    let mut chat_dicts: Vec<(u64, Vec<u8>)> = Vec::new();
    let mut struct_dicts: Vec<(u64, Vec<u8>)> = Vec::new();
    for v in start..=table_version {
        let chat_key = format!("{}.v{v}", CompressionDomain::Chat.prefix());
        let struct_key = format!("{}.v{v}", CompressionDomain::Structured.prefix());
        if let Some(d) = table_store::load_dict_opt(chat_key.as_bytes()).await? {
            chat_dicts.push((v, d));
        }
        if let Some(d) = table_store::load_dict_opt(struct_key.as_bytes()).await? {
            struct_dicts.push((v, d));
        }
    }

    // Single lock cycle — insert all versions at once
    let mut guard = write_registry();
    for (v, dict) in chat_dicts {
        if guard.get_dict(CompressionDomain::Chat, v).is_none() {
            guard.add_version(
                CompressionDomain::Chat,
                v,
                Arc::from(dict.into_boxed_slice()),
            );
        }
    }
    for (v, dict) in struct_dicts {
        if guard.get_dict(CompressionDomain::Structured, v).is_none() {
            guard.add_version(
                CompressionDomain::Structured,
                v,
                Arc::from(dict.into_boxed_slice()),
            );
        }
    }
    if table_version > guard.current_version {
        guard.current_version = table_version;
    }
    drop(guard);

    Ok(())
}

// ── Plain zstd compression (for dictionary blobs) ────────────────────────────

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

// ── Dictionary-based compression (for runtime data) ─────────────────────────

/// Compresses data using the specified domain dictionary.
///
/// Output format: `[version: 8 bytes][compressed_data: ...]`
pub async fn compress(data: impl Into<Bytes>, domain: Option<CompressionDomain>) -> Result<Bytes> {
    let data = data.into();
    let version = current_version();

    if let Some(domain) = domain {
        let dict = read_registry().get_current_dict(domain).ok_or_else(|| {
            anyhow::anyhow!("dictionary not initialized — call compression::init() first")
        })?;

        let data_vec = data.to_vec();
        let compressed = spawn_thread_if_possible(move || {
            let mut compressor = Compressor::with_dictionary(ZSTD_LEVEL, &dict)
                .context("failed to create compressor")?;
            compressor.compress(&data_vec).context("compression failed")
        })
        .await??;

        let mut output = Vec::with_capacity(VERSION_HEADER_BYTES + compressed.len());
        output.extend_from_slice(&version.to_le_bytes());
        output.extend(compressed);
        Ok(Bytes::from(output))
    } else {
        let data_vec = data.to_vec();
        let compressed =
            spawn_thread_if_possible(move || compress_plain_blocking(&data_vec)).await??;
        let mut output = Vec::with_capacity(VERSION_HEADER_BYTES + compressed.len());
        output.extend_from_slice(&version.to_le_bytes());
        output.extend(compressed);
        Ok(Bytes::from(output))
    }
}

/// Decompresses data using the specified domain dictionary.
///
/// Expects input format: `[version: 8 bytes][compressed_data: ...]`
pub async fn decompress(
    data: impl Into<Bytes>,
    domain: Option<CompressionDomain>,
) -> Result<Bytes> {
    let data = data.into();
    if data.is_empty() {
        return Ok(Bytes::new());
    }

    if data.len() < VERSION_HEADER_BYTES {
        let data_vec = data.to_vec();
        let decompressed = spawn_thread_if_possible(move || {
            domain.map_or_else(
                || decompress_plain_blocking(&data_vec),
                |domain_val| decompress_with_version_blocking(&data_vec, domain_val, 1),
            )
        })
        .await??;
        return Ok(Bytes::from(decompressed));
    }

    let version = u64::from_le_bytes(data[..VERSION_HEADER_BYTES].try_into()?);
    let compressed = data[VERSION_HEADER_BYTES..].to_vec();

    let decompressed = spawn_thread_if_possible(move || {
        domain.map_or_else(
            || decompress_plain_blocking(&compressed),
            |domain_val| decompress_with_version_blocking(&compressed, domain_val, version),
        )
    })
    .await??;
    Ok(Bytes::from(decompressed))
}

fn decompress_with_version_blocking(
    data: &[u8],
    domain: CompressionDomain,
    version: u64,
) -> Result<Vec<u8>> {
    let dict = read_registry().get_dict(domain, version);

    let Some(dict) = dict else {
        anyhow::bail!(
            "dictionary version {version} not found for {domain:?} — may need to sync from DHT"
        );
    };

    let mut decoder = Decompressor::with_dictionary(&dict).context("decoder creation failed")?;

    decoder
        .decompress(data, MAX_DECOMPRESSED_BYTES)
        .map_err(|e| anyhow::anyhow!("decompression failed: {e}"))
}

// ── Dictionary swapping ─────────────────────────────────────────────────────

/// Get the current dictionary version.
pub fn current_version() -> u64 {
    read_registry().current_version
}

/// Swap both dictionaries to a new version. Composes [`add_dict_version`] and
/// [`set_current_version`] to store in `TableDB` and update the in-memory registry.
pub async fn swap_both_dicts(
    version: u64,
    chat_dict: Vec<u8>,
    structured_dict: Vec<u8>,
) -> Result<()> {
    add_dict_version(CompressionDomain::Chat, version, chat_dict).await?;
    add_dict_version(CompressionDomain::Structured, version, structured_dict).await?;
    set_current_version(version).await?;
    recompression_manager::notify_recompress();
    Ok(())
}

/// Add a dictionary version from sync (stores in `TableDB`, adds to registry).
/// Idempotent — skips if the version already exists.
pub async fn add_dict_version(
    domain: CompressionDomain,
    version: u64,
    dict: Vec<u8>,
) -> Result<()> {
    // Skip if already loaded
    if has_version(domain, version) {
        return Ok(());
    }

    let key = format!("{}.v{version}", domain.prefix());
    table_store::store_dict(key.as_bytes(), &dict).await?;

    write_registry().add_version(domain, version, Arc::from(dict.into_boxed_slice()));
    Ok(())
}

/// Get a specific dictionary version bytes (for sync).
pub fn get_dict_bytes(domain: CompressionDomain, version: u64) -> Option<Vec<u8>> {
    read_registry()
        .get_dict(domain, version)
        .map(|arc| arc.to_vec())
}

/// Check if we have a specific dictionary version.
pub fn has_version(domain: CompressionDomain, version: u64) -> bool {
    read_registry().get_dict(domain, version).is_some()
}

/// Set current version in-memory and in `TableDB`.
pub async fn set_current_version(version: u64) -> Result<()> {
    write_registry().current_version = version;
    table_store::store_dict(b"current_version", version.to_string().as_bytes()).await?;
    Ok(())
}

// ── Dictionary training ─────────────────────────────────────────────────────

/// Train a dictionary from samples (used by `dict_trainer`).
pub fn train_dictionary(samples: &[&[u8]], dict_size: usize) -> Result<Vec<u8>> {
    from_samples(samples, dict_size).context("dictionary training failed")
}
