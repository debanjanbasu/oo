//! Shared compression utilities for Veilid storage.
//!
//! All runtime data is compressed with zstd level 22 + trained dictionaries.
//! Dictionaries themselves are stored using plain zstd (no dictionary) to
//! avoid circular dependencies — any device can decompress a received dict
//! blob without already having that dictionary version.

use crate::helpers::spawn_blocking;
use anyhow::{Context, Result};
use bytes::Bytes;
use dioxus::logger::tracing::{debug, warn};
use std::{
  collections::HashMap,
  mem::size_of,
  sync::{Arc, OnceLock},
};
use zstd::{
  bulk::{Compressor, Decompressor},
  dict::from_samples,
};

use crate::veilid::{recompression_manager, table_store};

#[cfg(not(target_arch = "wasm32"))]
use parking_lot::RwLock;
#[cfg(target_arch = "wasm32")]
use std::sync::RwLock;

/// Embedded dictionary bytes — loaded at startup on all platforms.
mod embedded {
    pub const CHAT_ZDICT: &[u8] = include_bytes!("../../assets/dict/chat.zdict");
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
    /// Chat messages — repetitive text with timestamps and usernames.
    Chat,
    /// Structured records — profiles, security settings, config.
    Structured,
    /// Plain zstd — no dictionary, just raw compression.
    Plain,
}

impl CompressionDomain {
    /// Returns the string prefix used in dictionary key names.
    pub const fn prefix(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Structured => "structured",
            Self::Plain => "plain",
        }
    }
}

// ── Dictionary registry (versioned) ──────────────────────────────────────────

/// Global dictionary registry with versioning support.
static REGISTRY: OnceLock<RwLock<DictionaryRegistry>> = OnceLock::new();

fn get_registry() -> &'static RwLock<DictionaryRegistry> {
  REGISTRY.get_or_init(|| RwLock::new(DictionaryRegistry::default()))
}

/// Acquire a read lock (native: `parking_lot`, WASM: `std::sync` with poison recovery).
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::redundant_pub_crate)]
pub(crate) fn read_registry() -> parking_lot::RwLockReadGuard<'static, DictionaryRegistry> {
    get_registry().read()
}

/// Acquire a write lock (native: `parking_lot`, WASM: `std::sync` with poison recovery).
#[cfg(not(target_arch = "wasm32"))]
fn write_registry() -> parking_lot::RwLockWriteGuard<'static, DictionaryRegistry> {
  get_registry().write()
}

/// Acquire a read lock (native: `parking_lot`, WASM: `std::sync` with poison recovery).
#[cfg(target_arch = "wasm32")]
#[allow(clippy::redundant_pub_crate)]
pub(crate) fn read_registry() -> std::sync::RwLockReadGuard<'static, DictionaryRegistry> {
    get_registry()
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Acquire a write lock (native: `parking_lot`, WASM: `std::sync` with poison recovery).
#[cfg(target_arch = "wasm32")]
fn write_registry() -> std::sync::RwLockWriteGuard<'static, DictionaryRegistry> {
  get_registry()
    .write()
    .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Registry holding multiple dictionary versions.
#[derive(Default)]
pub struct DictionaryRegistry {
    current_version: u64,
    chat_dicts: HashMap<u64, Arc<[u8]>>,
    structured_dicts: HashMap<u64, Arc<[u8]>>,
}

impl DictionaryRegistry {
    fn get_dict(&self, domain: CompressionDomain, version: u64) -> Option<Arc<[u8]>> {
        self.dict_map(domain)?.get(&version).cloned()
    }

    pub(crate) fn get_current_dict(&self, domain: CompressionDomain) -> Option<Arc<[u8]>> {
        self.get_dict(domain, self.current_version)
    }

    fn add_version(&mut self, domain: CompressionDomain, version: u64, dict: Arc<[u8]>) {
        let Some(map) = self.dict_map_mut(domain) else {
            return;
        };
        map.insert(version, dict);
        while map.len() > MAX_DICT_VERSIONS {
            let Some(oldest) = map.keys().min().copied() else {
                break;
            };
            warn!("Evicting dictionary v{oldest} for {domain:?} (max {MAX_DICT_VERSIONS} versions)");
            map.remove(&oldest);
        }
    }

    const fn dict_map(&self, domain: CompressionDomain) -> Option<&HashMap<u64, Arc<[u8]>>> {
        match domain {
            CompressionDomain::Chat => Some(&self.chat_dicts),
            CompressionDomain::Structured => Some(&self.structured_dicts),
            CompressionDomain::Plain => None,
        }
    }

    const fn dict_map_mut(&mut self, domain: CompressionDomain) -> Option<&mut HashMap<u64, Arc<[u8]>>> {
        match domain {
            CompressionDomain::Chat => Some(&mut self.chat_dicts),
            CompressionDomain::Structured => Some(&mut self.structured_dicts),
            CompressionDomain::Plain => None,
        }
    }
}

// ── Initialization ───────────────────────────────────────────────────────────

/// Initialize dictionaries from compile-time embedded bytes.
#[allow(clippy::unnecessary_wraps)]
pub fn init() -> Result<()> {
    debug!("Initializing compression dictionaries...");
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

    let start = table_version
        .saturating_sub(MAX_DICT_VERSIONS as u64 - 1)
        .max(1);

    #[allow(clippy::cast_possible_truncation)]
    let capacity = table_version.saturating_sub(start) as usize + 1;
    let mut chat_dicts: Vec<(u64, Vec<u8>)> = Vec::with_capacity(capacity);
    let mut struct_dicts: Vec<(u64, Vec<u8>)> = Vec::with_capacity(capacity);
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

    match domain {
        CompressionDomain::Chat | CompressionDomain::Structured => {
            let dict = read_registry()
                .get_current_dict(domain)
                .ok_or_else(|| anyhow::anyhow!("dictionary not initialized"))?;

            let compressed = spawn_blocking(move || {
                let mut compressor = Compressor::with_dictionary(ZSTD_LEVEL, &dict)?;
                compressor.compress(&data).context("compression failed")
            })
            .await??;

            let mut output = Vec::with_capacity(VERSION_HEADER_BYTES + compressed.len());
            output.extend_from_slice(&version.to_le_bytes());
            output.extend(compressed);
            Ok(Bytes::from(output))
        }
        CompressionDomain::Plain => {
            let compressed = spawn_blocking(move || compress_plain_blocking(&data)).await??;
            let mut output = Vec::with_capacity(VERSION_HEADER_BYTES + compressed.len());
            output.extend_from_slice(&version.to_le_bytes());
            output.extend(compressed);
            Ok(Bytes::from(output))
        }
    }
}

pub async fn decompress(
    data: impl Into<Bytes>,
    domain: CompressionDomain,
) -> Result<Bytes> {
    let data = data.into();
    if data.is_empty() {
        return Ok(Bytes::new());
    }

    if data.len() < VERSION_HEADER_BYTES {
        let decompressed = spawn_blocking(move || {
            match domain {
                CompressionDomain::Plain => decompress_plain_blocking(&data),
                CompressionDomain::Chat | CompressionDomain::Structured => {
                    decompress_with_version_blocking(&data, domain, 1)
                }
            }
        })
        .await??;
        return Ok(Bytes::from(decompressed));
    }

    let version = u64::from_le_bytes(data[..VERSION_HEADER_BYTES].try_into()?);
    let compressed = data.slice(VERSION_HEADER_BYTES..);

    let decompressed = spawn_blocking(move || {
        match domain {
            CompressionDomain::Plain => decompress_plain_blocking(&compressed),
            CompressionDomain::Chat | CompressionDomain::Structured => {
                decompress_with_version_blocking(&compressed, domain, version)
            }
        }
    })
    .await??;
    Ok(Bytes::from(decompressed))
}

fn decompress_with_version_blocking(
    data: &[u8],
    domain: CompressionDomain,
    version: u64,
) -> Result<Vec<u8>> {
    let registry = read_registry();

    // Try the requested version first
    if let Some(dict) = registry.get_dict(domain, version) {
        let mut decoder = Decompressor::with_dictionary(&dict)?;
        return decoder
            .decompress(data, MAX_DECOMPRESSED_BYTES)
            .map_err(|e| anyhow::anyhow!("decompression failed: {e}"));
    }

    // Version not found — fall back to current version
    if version != registry.current_version
        && let Some(dict) = registry.get_current_dict(domain)
    {
        warn!("compression: requested dict version {version} not found, falling back to current");
        let mut decoder = Decompressor::with_dictionary(&dict)?;
        return decoder
            .decompress(data, MAX_DECOMPRESSED_BYTES)
            .map_err(|e| anyhow::anyhow!("decompression failed with current dict: {e}"));
    }

    // Drop registry before the final fallback
    drop(registry);

    // Last resort: try plain decompression (no dictionary)
    warn!("compression: all dictionary decompression failed, attempting plain decompression — data may be pre-versioning");
    decompress_plain_blocking(data)
}

// ── Dictionary swapping ─────────────────────────────────────────────────────

pub fn current_version() -> u64 {
    read_registry().current_version
}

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

pub async fn add_dict_version(
    domain: CompressionDomain,
    version: u64,
    dict: Vec<u8>,
) -> Result<()> {
    if has_version(domain, version) {
        return Ok(());
    }

    let key = format!("{}.v{version}", domain.prefix());
    table_store::store_dict(key.as_bytes(), &dict).await?;

    write_registry().add_version(domain, version, Arc::from(dict.into_boxed_slice()));
    Ok(())
}

pub fn get_dict_bytes(domain: CompressionDomain, version: u64) -> Option<Vec<u8>> {
    read_registry()
        .get_dict(domain, version)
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
