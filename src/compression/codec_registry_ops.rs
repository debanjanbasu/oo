use std::sync::{Arc, atomic::Ordering};

use anyhow::Result;
use dioxus::logger::tracing::warn;

use crate::{compression::recompression, config, veilid::table_store};

use super::{
    CURRENT_DICT_VERSION, CompressionDomain, codec_pools, embedded,
    prune_pool_versions_from_registry, read_registry, write_registry,
};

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
