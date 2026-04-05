//! Build script that:
//! 1. Compiles Cap'n Proto (`.capnp`) schemas via `recapnc`
//! 2. Trains a zstd dictionary for structured data compression
//! 3. Generates `about_generated.rs` from `shared/about.json`
//!
//! The dictionary is cached via a hash file — training only runs when sample
//! data changes. On warm builds the step is skipped entirely.
//!
//! Training samples come from:
//! - `assets/dict/samples/structured.txt` — key-value records (null-separated)
//! - `assets/dict/samples/structured_capnp.bin` — serialized structured data (optional)

mod build_about;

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

// ── Entry point ────────────────────────────────────────────────────────────

#[tokio::main]
async fn main() -> Result<()> {
    println!("cargo:rerun-if-changed=src/schemas");
    println!("cargo:rerun-if-changed=assets/dict/samples");
    println!("cargo:rerun-if-changed=shared/about.json");

    let out_dir = PathBuf::from(
        std::env::var("OUT_DIR").context("OUT_DIR not set")?,
    );

    // Run independent build phases concurrently.
    let (schema_result, dict_result, about_result) = join!(
        // 1. Compile Cap'n Proto schemas
        compile_schemas(),
        // 2. Load training samples and train unified zstd dictionary
        async {
            let samples_dir = PathBuf::from("assets/dict/samples");
            let mut samples = load_samples(&samples_dir.join("structured.txt")).await?;
            samples
                .extend(load_binary_samples(&samples_dir.join("structured_capnp.bin")).await?);
            let dict_dir = PathBuf::from("assets/dict");
            fs::create_dir_all(&dict_dir).await?;
            train_dict("structured", samples, &dict_dir).await
        },
        // 3. Generate about_generated.rs from shared/about.json
        build_about::generate(&out_dir),
    );
    schema_result?;
    dict_result?;
    about_result?;

    Ok(())
}
