use std::io::Cursor;

use anyhow::{Context, Result};
use zstd::{
    bulk::{Compressor, Decompressor},
    zstd_safe,
};

use crate::config;

use super::{
    CompressionDomain, PoolKey, StructuredCompressionSnapshot, VERSION_HEADER_BYTES, ZSTD_LEVEL,
    codec_pools, structured_dict_for_version, structured_snapshot,
};

pub(super) const fn parse_frame_version(data: &[u8]) -> u64 {
    u64::from_le_bytes([
        data[0], data[1], data[2], data[3], data[4], data[5], data[6], data[7],
    ])
}

pub(super) fn compress_blocking(data: &[u8], domain: CompressionDomain) -> Result<Vec<u8>> {
    match domain {
        CompressionDomain::Structured => compress_structured_blocking(data),
        CompressionDomain::Plain => compress_plain_blocking(data),
    }
}

pub(super) fn decompress_blocking(data: &[u8], domain: CompressionDomain) -> Result<Vec<u8>> {
    match domain {
        CompressionDomain::Structured => decompress_structured_framed_blocking(data),
        CompressionDomain::Plain => decompress_plain_payload_blocking(data),
    }
}

fn compress_structured_blocking(data: &[u8]) -> Result<Vec<u8>> {
    compress_structured_with_snapshot_blocking(data, &structured_snapshot()?)
}

fn compress_structured_with_snapshot_blocking(
    data: &[u8],
    snapshot: &StructuredCompressionSnapshot,
) -> Result<Vec<u8>> {
    let pool = codec_pools().compressor_pool(PoolKey::Structured(snapshot.version));
    let mut compressor = match pool.take() {
        Some(c) => c,
        None => Compressor::with_dictionary(ZSTD_LEVEL, snapshot.dict.as_ref())
            .context("failed to create structured compressor")?,
    };

    // Build [version_header | compressed_payload] in a single allocation.
    // NOTE: `Cursor<Vec<u8>>` is required because zstd-safe's `WriteBuf`
    // impl for bare `Vec<u8>` writes from byte 0 and calls `set_len(n)`
    // (absolute), clobbering any pre-existing content. The `Cursor` impl
    // correctly offsets writes by its position.
    let bound = zstd_safe::compress_bound(data.len());
    let mut output = Vec::with_capacity(VERSION_HEADER_BYTES + bound);
    output.extend_from_slice(&snapshot.version.to_le_bytes());
    let mut cursor = Cursor::new(output);
    cursor.set_position(VERSION_HEADER_BYTES as u64);
    let result = compressor
        .compress_to_buffer(data, &mut cursor)
        .context("compression failed");

    pool.put(compressor);
    result?;
    Ok(cursor.into_inner())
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

    decompress_with_pool(
        PoolKey::Structured(version),
        || {
            let dict = structured_dict_for_version(version)?;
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

    // Read the decompressed size from the zstd frame header (recorded by
    // `Compressor::compress` / `compress_to_buffer`) to right-size the output
    // buffer.  Without this, every call allocates `MAX_DECOMPRESSED_BYTES`
    // (10 MB) of capacity — wasteful for typical DHT payloads (< 32 KB).
    let max = config::compression::MAX_DECOMPRESSED_BYTES;
    let capacity = zstd_safe::get_frame_content_size(data)
        .ok()
        .flatten()
        .and_then(|n| usize::try_from(n).ok())
        .map_or(max, |n| n.min(max));

    let decompressed = decompressor
        .decompress(data, capacity)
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
