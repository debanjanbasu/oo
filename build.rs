//! Build script that:
//! 1. Compiles Cap'n Proto (`.capnp`) schemas via `recapnc`
//! 2. Trains zstd dictionaries for chat and structured data compression
//!
//! Dictionaries are cached via hash files — training only runs when sample
//! data changes. On warm builds, both steps are skipped entirely.
//!
//! Training samples come from:
//! - `assets/dict/samples/chat.txt` — raw text samples (sender:message format)
//! - `assets/dict/samples/structured.txt` — key-value records (null-separated)
//! - `assets/dict/samples/chat_capnp.bin` — serialized Cap'n Proto chat (optional)
//! - `assets/dict/samples/structured_capnp.bin` — serialized structured data (optional)

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use tokio::{fs, join};

/// Deterministic FNV-1a hash of byte slices (no random seed, stable across runs).
#[allow(clippy::unreadable_literal)]
fn hash_samples(samples: &[Vec<u8>]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for s in samples {
        hash ^= s.len() as u64;
        hash = hash.wrapping_mul(0x100000001b3);
        for &b in s {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x100000001b3);
        }
    }
    hash
}

/// Check if cached dict and hash file match the current sample hash.
/// Returns `true` when the cached dictionary is still valid.
async fn is_cached(dict_path: &Path, expected_hash: u64) -> bool {
    if !dict_path.exists() {
        return false;
    }
    let hash_path = dict_path.with_extension("zdict.hash");
    let Ok(stored) = fs::read_to_string(&hash_path).await else {
        return false;
    };
    stored.trim() == expected_hash.to_string()
}

/// Train a zstd dictionary from samples, writing both the dict and hash file.
/// Skips entirely when the cached dict matches the current sample hash.
async fn train_dict(name: &str, samples: Vec<Vec<u8>>, dict_dir: &Path) -> Result<()> {
    let hash = hash_samples(&samples);
    let dict_path = dict_dir.join(format!("{name}.zdict"));
    let hash_path = dict_path.with_extension("zdict.hash");

    if is_cached(&dict_path, hash).await {
        return Ok(());
    }

    let refs: Vec<&[u8]> = samples.iter().map(Vec::as_slice).collect();
    let dict = zstd::dict::from_samples(&refs, 16384)
        .with_context(|| format!("failed to train {name} dictionary"))?;

    fs::write(&dict_path, &dict)
        .await
        .with_context(|| format!("failed to write {name}.zdict"))?;
    fs::write(&hash_path, hash.to_string())
        .await
        .with_context(|| format!("failed to write {name}.zdict.hash"))?;

    println!(
        "cargo:warning=Trained {name} dictionary: {} bytes from {} samples",
        dict.len(),
        samples.len()
    );

    Ok(())
}

// ── Cap'n Proto compilation ────────────────────────────────────────────────

async fn compile_schemas() -> Result<()> {
    let schema_dir = PathBuf::from("src/schemas");
    if !schema_dir.exists() {
        return Ok(());
    }

    let mut schemas = Vec::new();
    let mut entries = fs::read_dir(&schema_dir).await?;
    while let Some(entry) = entries.next_entry().await? {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "capnp") {
            schemas.push(path);
        }
    }
    if schemas.is_empty() {
        return Ok(());
    }

    let mut cmd = recapnc::CapnpCommand::new();
    cmd.src_prefix("src/schemas");
    for s in &schemas {
        cmd.file(s);
    }
    cmd.write_to_out_dir();

    Ok(())
}

// ── Training sample loading ────────────────────────────────────────────────

/// Load training samples from an external text file.
/// Format:
/// - One sample per line
/// - Lines starting with `#` are comments (ignored)
/// - Empty lines are ignored
/// - Lines are converted to bytes as-is
async fn load_samples(path: &Path) -> Result<Vec<Vec<u8>>> {
    let content = fs::read_to_string(path)
        .await
        .with_context(|| format!("failed to read {}", path.display()))?;

    let samples: Vec<Vec<u8>> = content
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| line.as_bytes().to_vec())
        .collect();

    Ok(samples)
}

/// Load length-prefixed binary samples from a file.
/// Format: [length: 4 bytes][data] repeated
async fn load_binary_samples(path: &Path) -> Result<Vec<Vec<u8>>> {
    if !path.exists() {
        return Ok(Vec::new());
    }

    let data = fs::read(path)
        .await
        .with_context(|| format!("failed to read {}", path.display()))?;

    let mut samples = Vec::new();
    let mut offset = 0;

    while offset + 4 <= data.len() {
        let len = u32::from_le_bytes([
            data[offset],
            data[offset + 1],
            data[offset + 2],
            data[offset + 3],
        ]) as usize;
        offset += 4;

        if offset + len > data.len() {
            break;
        }

        samples.push(data[offset..offset + len].to_vec());
        offset += len;
    }

    Ok(samples)
}

/// Expand chat samples into variations for better dictionary coverage.
#[allow(clippy::literal_string_with_formatting_args)]
fn expand_chat_samples(raw_samples: &[Vec<u8>]) -> Vec<Vec<u8>> {
    // Pre-allocate: each sample produces up to 3 variations
    let mut samples = Vec::with_capacity(raw_samples.len() * 3);

    for raw in raw_samples {
        // Keep the original sample
        samples.push(raw.clone());

        // Also generate variations with common message prefixes
        let line = String::from_utf8_lossy(raw);
        if let Some((sender, content)) = line.split_once(':') {
            // Add structured-like format
            let structured = format!(
                "sender\0{}\0content\0{}\0type\0text",
                sender.trim(),
                content.trim()
            );
            samples.push(structured.into_bytes());

            // Add timestamp-prefixed format (common in logs)
            let ts_prefixed = format!("[1710000000000] {}: {}", sender.trim(), content.trim());
            samples.push(ts_prefixed.into_bytes());
        }
    }

    samples
}

// ── Entry point ────────────────────────────────────────────────────────────

#[tokio::main]
async fn main() -> Result<()> {
    println!("cargo:rerun-if-changed=src/schemas");
    println!("cargo:rerun-if-changed=assets/dict/samples");

    // 1. Compile Cap'n Proto schemas
    compile_schemas().await?;

    // 2. Load training samples
    let samples_dir = PathBuf::from("assets/dict/samples");

    // Load raw text samples
    let chat_raw = load_samples(&samples_dir.join("chat.txt")).await?;
    let struct_raw = load_samples(&samples_dir.join("structured.txt")).await?;

    // Load binary samples (if available from sample_generator)
    let chat_binary = load_binary_samples(&samples_dir.join("chat_capnp.bin")).await?;
    let struct_binary = load_binary_samples(&samples_dir.join("structured_capnp.bin")).await?;

    // Combine: expanded text + binary samples
    let mut chat_samples = expand_chat_samples(&chat_raw);
    chat_samples.extend(chat_binary);

    let mut struct_samples = struct_raw;
    struct_samples.extend(struct_binary);

    // 3. Train zstd dictionaries in parallel (skipped when cached)
    let dict_dir = PathBuf::from("assets/dict");
    fs::create_dir_all(&dict_dir).await?;

    let (chat_result, struct_result) = join!(
        train_dict("chat", chat_samples, &dict_dir),
        train_dict("structured", struct_samples, &dict_dir),
    );
    chat_result?;
    struct_result?;

    Ok(())
}
