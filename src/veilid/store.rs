//! Generic DHT record service: CRUD over Veilid DHT with built-in zstd
//! compression and AEAD encryption. Callers pass raw bytes; compression and
//! encryption are handled transparently.

use crate::{
    compression::{
        codec::{self as compression, CompressionDomain, read_registry, ZSTD_LEVEL, current_version},
        recompression,
    },
    helpers::{encryption::crypto_system, spawn_blocking},
    veilid::core::get_veilid_api,
};
use anyhow::{Context, Result, bail};
use tokio::sync::OnceCell;
use veilid_core::{
    DHTRecordDescriptor, DHTSchema, KeyPair, Nonce, RecordKey, RoutingContext, SharedSecret,
    VALID_CRYPTO_KINDS,
};
use zstd::bulk::Compressor;

/// Cached routing context to avoid repeated API calls.
static ROUTING_CONTEXT: OnceCell<RoutingContext> = OnceCell::const_new();

// ── Encryption helpers ───────────────────────────────────────────────

async fn encrypt(data: &[u8], secret: &SharedSecret) -> Result<Vec<u8>> {
    crypto_system!(crypto);
    let nonce = crypto.random_nonce();
    let encrypted = crypto
        .encrypt_aead(data, &nonce, secret, None)
        .context("AEAD encryption failed")?;
    let nonce_bytes = nonce.bytes();
    let mut out = Vec::with_capacity(nonce_bytes.len() + encrypted.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend(encrypted);
    Ok(out)
}

async fn decrypt(data: &[u8], secret: &SharedSecret) -> Result<Vec<u8>> {
    crypto_system!(crypto);
    let nonce_len = crypto.nonce_length();
    if data.len() < nonce_len {
        bail!("ciphertext too short for nonce");
    }
    let nonce = Nonce::new(&data[..nonce_len]);
    crypto
        .decrypt_aead(&data[nonce_len..], &nonce, secret, None)
        .context("AEAD decryption failed")
}

/// Compress and encrypt in a single blocking task.
///
/// Pipelines both operations to reduce context switch overhead.
async fn compress_and_encrypt(
    data: &[u8],
    secret: &SharedSecret,
) -> Result<Vec<u8>> {
    let secret = secret.clone();
    let data = data.to_vec();

    spawn_blocking(move || {
        // Compression (domain must be Structured — Plain bypasses this path)
        let compressed = {
            let dict = read_registry()
                .get_current_dict(CompressionDomain::Structured)
                .ok_or_else(|| anyhow::anyhow!("dictionary not initialized"))?;
            let mut compressor = Compressor::with_dictionary(ZSTD_LEVEL, &dict)
                .context("failed to create compressor")?;
            compressor.compress(&data).context("compression failed")?
        };

        let version = current_version();
        let mut with_header = Vec::with_capacity(8 + compressed.len());
        with_header.extend_from_slice(&version.to_le_bytes());
        with_header.extend(compressed);

        // Encryption
        let crypto = crate::helpers::encryption::crypto_system_sync()
            .context("failed to get crypto system")?;
        let nonce = crypto.random_nonce();
        let encrypted = crypto
            .encrypt_aead(&with_header, &nonce, &secret, None)
            .context("AEAD encryption failed")?;
        let nonce_bytes = nonce.bytes();
        let mut output = Vec::with_capacity(nonce_bytes.len() + encrypted.len());
        output.extend_from_slice(&nonce_bytes);
        output.extend(encrypted);

        Ok::<_, anyhow::Error>(output)
    })
    .await?
}

// ── Routing context helper ───────────────────────────────────────────

/// Get cached routing context.
async fn routing_context() -> Result<&'static RoutingContext> {
    ROUTING_CONTEXT
        .get_or_try_init(|| async {
            get_veilid_api()
                .await?
                .routing_context()
                .context("failed to get routing context")?
                .with_default_safety()
                .context("failed to enable safety routing")
        })
        .await
}

// ── Public API ───────────────────────────────────────────────────────

/// Creates a new DHT record with a specific owner keypair.
/// The record is owned by `keypair`, so all writes with this keypair are authorized.
pub async fn create_record_with_keypair(schema: DHTSchema, keypair: KeyPair) -> Result<RecordKey> {
    let rc = routing_context().await?.clone();
    let descriptor = rc
        .create_dht_record(VALID_CRYPTO_KINDS[0], schema, Some(keypair))
        .await
        .context("failed to create DHT record")?;
    Ok(descriptor.key())
}

/// Opens an existing DHT record for reading (or writing if `writer` is provided).
pub async fn open_record(
    key: RecordKey,
    writer: Option<KeyPair>,
) -> Result<DHTRecordDescriptor> {
    let rc = routing_context().await?.clone();
    rc.open_dht_record(key, writer)
        .await
        .context("failed to open DHT record")
}

/// Closes a previously opened DHT record.
pub async fn close_record(key: RecordKey) -> Result<()> {
    let rc = routing_context().await?.clone();
    rc.close_dht_record(key)
        .await
        .context("failed to close DHT record")
}

/// Writes `data` to the given subkey after compressing with zstd + dictionary and
/// encrypting with AEAD. The record must already be open for writing.
pub async fn store(
    key: &RecordKey,
    subkey: u32,
    data: &[u8],
    secret: &SharedSecret,
) -> Result<()> {
    let encrypted = compress_and_encrypt(data, secret).await?;
    let rc = routing_context().await?.clone();
    rc.set_dht_value(key.clone(), subkey, encrypted, None)
        .await
        .context("failed to write DHT subkey")?;
    Ok(())
}

/// Reads a subkey value, decrypts, and decompresses it.
/// Returns `None` if the subkey has never been written.
pub async fn load_opt(
    key: &RecordKey,
    subkey: u32,
    secret: &SharedSecret,
    force_refresh: bool,
    domain: CompressionDomain,
) -> Result<Option<Vec<u8>>> {
    let rc = routing_context().await?.clone();
    let Some(value) = rc
        .get_dht_value(key.clone(), subkey, force_refresh)
        .await
        .context("failed to read DHT subkey")?
    else {
        return Ok(None);
    };
    let decrypted = decrypt(value.data(), secret).await?;
    let version = recompression::extract_version(&decrypted);
    recompression::queue_version_track(version);
    let decompressed = compression::decompress(decrypted, domain).await?;
    Ok(Some(decompressed.to_vec()))
}

/// Writes raw bytes to a subkey **without** encryption (only zstd + dictionary compressed).
/// Used for data that is already encrypted (e.g. the keypair blob).
///
/// Note: `compressed.to_vec()` is required because `set_dht_value` accepts
/// `Vec<u8>`, not `Bytes` or `&[u8]`.
pub async fn store_unencrypted(key: &RecordKey, subkey: u32, data: Vec<u8>) -> Result<()> {
    let compressed = compression::compress(data, CompressionDomain::Plain).await?;
    let rc = routing_context().await?.clone();
    rc.set_dht_value(key.clone(), subkey, compressed.to_vec(), None)
        .await
        .context("failed to write unencrypted DHT subkey")?;
    Ok(())
}

/// Reads raw bytes from a subkey, decompressing with plain zstd (no AEAD decryption).
/// Counterpart to [`store_unencrypted`]. Returns `None` if the subkey has never been written.
pub async fn load_unencrypted(
    key: &RecordKey,
    subkey: u32,
    force_refresh: bool,
) -> Result<Option<Vec<u8>>> {
    let rc = routing_context().await?.clone();
    let Some(value) = rc
        .get_dht_value(key.clone(), subkey, force_refresh)
        .await
        .context("failed to read unencrypted DHT subkey")?
    else {
        return Ok(None);
    };
    let decompressed =
        compression::decompress(value.data().to_vec(), CompressionDomain::Plain).await?;
    Ok(Some(decompressed.to_vec()))
}

/// Writes `data` to the given subkey after encrypting with AEAD but **without**
/// dictionary compression. Used for dictionary blobs that must not be
/// dictionary-compressed (to avoid circular dependency).
pub async fn store_encrypted_no_dict(
    key: &RecordKey,
    subkey: u32,
    data: Vec<u8>,
    secret: &SharedSecret,
) -> Result<()> {
    let compressed = compression::compress(data, CompressionDomain::Plain).await?;
    let encrypted = encrypt(&compressed, secret).await?;
    let rc = routing_context().await?.clone();
    rc.set_dht_value(key.clone(), subkey, encrypted, None)
        .await
        .context("failed to write DHT subkey (no dict)")?;
    Ok(())
}

/// Reads a subkey value, decrypts, and decompresses it **without** dictionary
/// decompression. Used for dictionary blobs stored via [`store_encrypted_no_dict`].
pub async fn load_opt_no_dict(
    key: &RecordKey,
    subkey: u32,
    secret: &SharedSecret,
    force_refresh: bool,
) -> Result<Option<Vec<u8>>> {
    let rc = routing_context().await?.clone();
    let Some(value) = rc
        .get_dht_value(key.clone(), subkey, force_refresh)
        .await
        .context("failed to read DHT subkey")?
    else {
        return Ok(None);
    };
    let decrypted = decrypt(value.data(), secret).await?;
    let decompressed = compression::decompress(decrypted, CompressionDomain::Plain).await?;
    Ok(Some(decompressed.to_vec()))
}
