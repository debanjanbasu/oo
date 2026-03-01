//! Shared compression utilities for Veilid storage.
//!
//! Provides consistent zstd compression across DHT and table store operations.

use anyhow::{Context, Result};

/// Maximum zstd compression level for best size reduction.
pub const ZSTD_LEVEL: i32 = 22;

/// Decompresses zstd-compressed data.
pub fn decompress(data: &[u8]) -> Result<Vec<u8>> {
    zstd::decode_all(data).context("decompression failed")
}

/// Compresses data, always applying compression regardless of size.
pub fn compress_force(data: &[u8]) -> Result<Vec<u8>> {
    zstd::encode_all(data, ZSTD_LEVEL).context("compression failed")
}
