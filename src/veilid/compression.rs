//! Shared compression utilities for Veilid storage.
//!
//! All data is compressed with zstd level 22 + trained dictionaries.
//! Dictionaries are versioned to ensure decompression compatibility:
//! - Each compressed blob is prefixed with a dictionary version number
//! - Multiple dictionary versions are kept in memory for backward compatibility
//! - New dictionaries are trained from user data for continuous optimization
//! - Dictionaries sync across devices via DHT for cross-device compatibility

use anyhow::{Context, Result};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use tokio::sync::RwLock;
use zstd::bulk::{Compressor, Decompressor};

/// Maximum zstd compression level for best size reduction.
pub const ZSTD_LEVEL: i32 = 22;

/// Number of bytes used for dictionary version header.
pub const VERSION_HEADER_BYTES: usize = 8;

/// Maximum number of dictionary versions to keep in memory.
const MAX_DICT_VERSIONS: usize = 5;

/// Domain tag for dictionary selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompressionDomain {
    /// Chat messages — repetitive text with timestamps and usernames.
    Chat,
    /// Structured records — profiles, security settings, config.
    Structured,
}

// ── Dictionary registry (versioned) ──────────────────────────────────────────

/// Global dictionary registry with versioning support.
static REGISTRY: OnceLock<RwLock<DictionaryRegistry>> = OnceLock::new();

/// Get or initialize the registry.
fn get_registry() -> &'static RwLock<DictionaryRegistry> {
    REGISTRY.get_or_init(|| RwLock::new(DictionaryRegistry::new()))
}

/// Registry holding multiple dictionary versions.
struct DictionaryRegistry {
    /// Current dictionary version number.
    current_version: u64,
    /// Chat dictionaries by version (version -> dictionary bytes).
    chat_dicts: HashMap<u64, Arc<[u8]>>,
    /// Structured dictionaries by version.
    structured_dicts: HashMap<u64, Arc<[u8]>>,
}

impl DictionaryRegistry {
    fn new() -> Self {
        Self {
            current_version: 0,
            chat_dicts: HashMap::new(),
            structured_dicts: HashMap::new(),
        }
    }

    /// Get the dictionary for a specific version and domain.
    fn get_dict(&self, domain: CompressionDomain, version: u64) -> Option<Arc<[u8]>> {
        let dict_map = match domain {
            CompressionDomain::Chat => &self.chat_dicts,
            CompressionDomain::Structured => &self.structured_dicts,
        };
        dict_map.get(&version).cloned()
    }

    /// Get the current dictionary for a domain.
    fn get_current_dict(&self, domain: CompressionDomain) -> Option<Arc<[u8]>> {
        self.get_dict(domain, self.current_version)
    }

    /// Add a new dictionary version and optionally retire old versions.
    fn add_version(&mut self, domain: CompressionDomain, version: u64, dict: Arc<[u8]>) {
        let dict_map = match domain {
            CompressionDomain::Chat => &mut self.chat_dicts,
            CompressionDomain::Structured => &mut self.structured_dicts,
        };

        dict_map.insert(version, dict);

        // Retire old versions if we have too many
        while dict_map.len() > MAX_DICT_VERSIONS {
            let oldest = dict_map.keys().min().copied();
            if let Some(old_ver) = oldest {
                dict_map.remove(&old_ver);
            } else {
                break;
            }
        }
    }

    /// Set the current version.
    const fn set_current_version(&mut self, version: u64) {
        self.current_version = version;
    }
}

// ── Initialization ───────────────────────────────────────────────────────────

/// Initialize dictionaries from disk. Must be called once at app startup.
///
/// Loads all versioned dictionaries from `assets/dict/`:
/// - `chat.zdict.v{n}` and `structured.zdict.v{n}` for each version
/// - Sets current version from `assets/dict/current_version` file
#[allow(clippy::significant_drop_tightening)]
pub fn init() -> Result<()> {
    let versions = discover_dict_versions();
    let current_version = load_current_version_file().unwrap_or(1);

    // Load all discovered versions (disk I/O without holding the lock)
    let mut chat_dicts_to_add: Vec<(u64, Vec<u8>)> = Vec::new();
    let mut struct_dicts_to_add: Vec<(u64, Vec<u8>)> = Vec::new();

    for v in &versions {
        if let Ok(chat_dict) = std::fs::read(format!("assets/dict/chat.zdict.v{v}")) {
            chat_dicts_to_add.push((*v, chat_dict));
        }
        if let Ok(struct_dict) = std::fs::read(format!("assets/dict/structured.zdict.v{v}")) {
            struct_dicts_to_add.push((*v, struct_dict));
        }
    }

    // Load legacy dicts if needed
    if chat_dicts_to_add.is_empty() {
        let chat = std::fs::read("assets/dict/chat.zdict")
            .context("chat.zdict not found — run `dx build` or `npx @tailwindcss/cli` first")?;
        chat_dicts_to_add.push((1, chat));
    }
    if struct_dicts_to_add.is_empty() {
        let structured = std::fs::read("assets/dict/structured.zdict").context(
            "structured.zdict not found — run `dx build` or `npx @tailwindcss/cli` first",
        )?;
        struct_dicts_to_add.push((1, structured));
    }

    // Populate registry (hold lock briefly)
    let mut guard = get_registry().blocking_write();
    guard.current_version = if chat_dicts_to_add.iter().any(|(v, _)| *v == current_version) {
        current_version
    } else {
        chat_dicts_to_add.first().map_or(1, |(v, _)| *v)
    };

    for (v, dict) in chat_dicts_to_add {
        guard.add_version(
            CompressionDomain::Chat,
            v,
            Arc::from(dict.into_boxed_slice()),
        );
    }
    for (v, dict) in struct_dicts_to_add {
        guard.add_version(
            CompressionDomain::Structured,
            v,
            Arc::from(dict.into_boxed_slice()),
        );
    }

    Ok(())
}

/// Discover all dictionary versions on disk.
fn discover_dict_versions() -> Vec<u64> {
    let Ok(entries) = std::fs::read_dir("assets/dict") else {
        return vec![1];
    };

    let mut versions: Vec<u64> = entries
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name();
            let name = name.to_str()?;
            // Parse version from "chat.zdict.v{n}" or "structured.zdict.v{n}"
            let version_str = name
                .strip_prefix("chat.zdict.v")
                .or_else(|| name.strip_prefix("structured.zdict.v"))?;
            version_str.parse().ok()
        })
        .collect();

    versions.sort_unstable();
    versions.dedup();

    if versions.is_empty() {
        vec![1]
    } else {
        versions
    }
}

/// Load current version from file.
fn load_current_version_file() -> Option<u64> {
    let content = std::fs::read_to_string("assets/dict/current_version").ok()?;
    content.trim().parse().ok()
}

/// Save current version to file.
fn save_current_version_file(version: u64) -> Result<()> {
    std::fs::write("assets/dict/current_version", version.to_string())
        .context("failed to write current_version file")
}

// ── Compression ─────────────────────────────────────────────────────────────

/// Compresses data using the specified domain dictionary.
///
/// Output format: `[version: 8 bytes][compressed_data: ...]`
#[allow(clippy::significant_drop_tightening)]
pub fn compress(data: &[u8], domain: CompressionDomain) -> Result<Vec<u8>> {
    let (version, dict) = {
        let registry = get_registry().blocking_read();
        let version = registry.current_version;
        let Some(dict) = registry.get_current_dict(domain) else {
            anyhow::bail!("dictionary not initialized — call compression::init() first");
        };
        (version, dict)
    };

    let mut compressor =
        Compressor::with_dictionary(ZSTD_LEVEL, &dict).context("failed to create compressor")?;
    let compressed = compressor.compress(data).context("compression failed")?;

    let mut output = Vec::with_capacity(VERSION_HEADER_BYTES + compressed.len());
    output.extend_from_slice(&version.to_le_bytes());
    output.extend(compressed);

    Ok(output)
}

// ── Decompression ───────────────────────────────────────────────────────────

/// Decompresses data using the specified domain dictionary.
///
/// Expects input format: `[version: 8 bytes][compressed_data: ...]`
pub fn decompress(data: &[u8], domain: CompressionDomain) -> Result<Vec<u8>> {
    if data.is_empty() {
        return Ok(Vec::new());
    }

    if data.len() < VERSION_HEADER_BYTES {
        // Legacy format without version header — try with version 1
        return decompress_with_version(data, domain, 1);
    }

    // Extract version
    let version = u64::from_le_bytes(data[..VERSION_HEADER_BYTES].try_into()?);
    let compressed = &data[VERSION_HEADER_BYTES..];

    decompress_with_version(compressed, domain, version)
}

/// Decompress data using a specific dictionary version.
fn decompress_with_version(
    data: &[u8],
    domain: CompressionDomain,
    version: u64,
) -> Result<Vec<u8>> {
    let dict = {
        let guard = get_registry().blocking_read();
        guard.get_dict(domain, version)
    };

    let Some(dict) = dict else {
        anyhow::bail!(
            "dictionary version {version} not found for {domain:?} — may need to sync from DHT"
        );
    };

    let mut decoder = Decompressor::with_dictionary(&dict).context("decoder creation failed")?;
    let capacity = 10 * 1024 * 1024; // 10MB max

    decoder
        .decompress(data, capacity)
        .map_err(|e| anyhow::anyhow!("decompression failed: {e}"))
}

// ── Dictionary swapping (for dict_trainer) ───────────────────────────────────

/// Get the current dictionary version.
pub fn current_version() -> u64 {
    get_registry().blocking_read().current_version
}

/// Swap both dictionaries to a new version (atomic operation).
pub fn swap_both_dicts(version: u64, chat_dict: Vec<u8>, structured_dict: Vec<u8>) -> Result<()> {
    // Save both to disk first
    std::fs::write(format!("assets/dict/chat.zdict.v{version}"), &chat_dict)
        .with_context(|| format!("failed to write chat.zdict.v{version}"))?;
    std::fs::write(
        format!("assets/dict/structured.zdict.v{version}"),
        &structured_dict,
    )
    .with_context(|| format!("failed to write structured.zdict.v{version}"))?;

    // Update registry atomically
    {
        let mut guard = get_registry().blocking_write();
        guard.add_version(
            CompressionDomain::Chat,
            version,
            Arc::from(chat_dict.into_boxed_slice()),
        );
        guard.add_version(
            CompressionDomain::Structured,
            version,
            Arc::from(structured_dict.into_boxed_slice()),
        );
        guard.set_current_version(version);
    }

    save_current_version_file(version)?;

    Ok(())
}

/// Add a dictionary version from sync (don't make it current).
pub fn add_dict_version(domain: CompressionDomain, version: u64, dict: Vec<u8>) -> Result<()> {
    std::fs::write(
        format!(
            "assets/dict/{}.zdict.v{version}",
            match domain {
                CompressionDomain::Chat => "chat",
                CompressionDomain::Structured => "structured",
            }
        ),
        &dict,
    )?;

    get_registry().blocking_write().add_version(
        domain,
        version,
        Arc::from(dict.into_boxed_slice()),
    );
    Ok(())
}

/// Get a specific dictionary version bytes (for sync).
pub fn get_dict_bytes(domain: CompressionDomain, version: u64) -> Option<Vec<u8>> {
    let guard = get_registry().blocking_read();
    guard.get_dict(domain, version).map(|arc| arc.to_vec())
}

/// Check if we have a specific dictionary version.
pub fn has_version(domain: CompressionDomain, version: u64) -> bool {
    get_registry()
        .blocking_read()
        .get_dict(domain, version)
        .is_some()
}

/// Set current version (after syncing).
pub fn set_current_version(version: u64) -> Result<()> {
    get_registry().blocking_write().set_current_version(version);
    save_current_version_file(version)
}

// ── Dictionary training ─────────────────────────────────────────────────────

/// Train a dictionary from samples (used by `dict_trainer`).
pub fn train_dictionary(samples: &[&[u8]], dict_size: usize) -> Result<Vec<u8>> {
    zstd::dict::from_samples(samples, dict_size).context("dictionary training failed")
}

// ── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn test_version_roundtrip() {
        let data = b"Hello, world!";

        // Simulate compression with version
        let version: u64 = 42;
        let compressed = {
            let mut out = version.to_le_bytes().to_vec();
            out.extend(data.as_slice());
            out
        };

        // Extract version
        let extracted = u64::from_le_bytes(compressed[..8].try_into().unwrap());
        assert_eq!(extracted, version);
        assert_eq!(&compressed[8..], data.as_slice());
    }

    #[test]
    fn test_legacy_format_detection() {
        // Data shorter than header should be treated as legacy
        let short_data = b"hi";
        assert!(short_data.len() < VERSION_HEADER_BYTES);

        // Data exactly header length could be either
        let header_only: Vec<u8> = (1u64).to_le_bytes().to_vec();
        assert_eq!(header_only.len(), VERSION_HEADER_BYTES);
    }
}
