//! Generic DHT record service: CRUD over Veilid DHT with built-in zstd
//! compression and AEAD encryption. Callers pass raw bytes; compression and
//! encryption are handled transparently.

use crate::{
    helpers::encryption::crypto_system,
    veilid::{
        compression::{self, CompressionDomain},
        recompression_manager,
        veilid_core::get_veilid_api,
    },
};
use anyhow::{Context, Result, bail};
use veilid_core::{
    DHTRecordDescriptor, DHTSchema, KeyPair, Nonce, RecordKey, RoutingContext, SharedSecret,
    VALID_CRYPTO_KINDS,
};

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
    let nonce_len = Nonce::default().bytes().len();
    if data.len() < nonce_len {
        bail!("ciphertext too short for nonce");
    }
    let nonce = Nonce::new(&data[..nonce_len]);
    crypto_system!(crypto);
    crypto
        .decrypt_aead(&data[nonce_len..], &nonce, secret, None)
        .context("AEAD decryption failed")
}

// ── Routing context helper ───────────────────────────────────────────

async fn routing_context() -> Result<RoutingContext> {
    get_veilid_api()
        .await?
        .routing_context()
        .context("failed to get routing context")
}

// ── Public API ───────────────────────────────────────────────────────

/// Creates a new DHT record with the given schema.
/// Returns the record key and the owner keypair.
pub async fn create_record(schema: DHTSchema) -> Result<(RecordKey, KeyPair)> {
    let rc = routing_context().await?;
    let descriptor = rc
        .create_dht_record(VALID_CRYPTO_KINDS[0], schema, None)
        .await
        .context("failed to create DHT record")?;
    let key = descriptor.key();
    let owner = descriptor
        .owner_keypair()
        .context("no owner keypair on newly created record")?;
    Ok((key, owner))
}

/// Opens an existing DHT record for reading (or writing if `writer` is provided).
pub async fn open_record(
    key: RecordKey,
    writer: Option<KeyPair>,
) -> Result<DHTRecordDescriptor> {
    let rc = routing_context().await?;
    rc.open_dht_record(key, writer)
        .await
        .context("failed to open DHT record")
}

/// Closes a previously opened DHT record.
pub async fn close_record(key: RecordKey) -> Result<()> {
    let rc = routing_context().await?;
    rc.close_dht_record(key)
        .await
        .context("failed to close DHT record")
}

/// Writes `data` to the given subkey after compressing with zstd + dictionary and
/// encrypting with AEAD. The record must already be open for writing.
pub async fn store(
    key: RecordKey,
    subkey: u32,
    data: &[u8],
    secret: &SharedSecret,
) -> Result<()> {
    let compressed = compression::compress(data, CompressionDomain::Structured)?;
    let encrypted = encrypt(&compressed, secret).await?;
    let rc = routing_context().await?;
    rc.set_dht_value(key, subkey, encrypted, None)
        .await
        .context("failed to write DHT subkey")?;
    Ok(())
}

/// Writes `data` to the given subkey with chat dictionary compression.
pub async fn store_chat(
    key: RecordKey,
    subkey: u32,
    data: &[u8],
    secret: &SharedSecret,
) -> Result<()> {
    let compressed = compression::compress(data, CompressionDomain::Chat)?;
    let encrypted = encrypt(&compressed, secret).await?;
    let rc = routing_context().await?;
    rc.set_dht_value(key, subkey, encrypted, None)
        .await
        .context("failed to write DHT subkey")?;
    Ok(())
}

/// Reads a subkey value, decrypts, and decompresses it.
/// Returns `None` if the subkey has never been written.
pub async fn load_opt(
    key: RecordKey,
    subkey: u32,
    secret: &SharedSecret,
    force_refresh: bool,
) -> Result<Option<Vec<u8>>> {
    let rc = routing_context().await?;
    let Some(value) = rc
        .get_dht_value(key, subkey, force_refresh)
        .await
        .context("failed to read DHT subkey")?
    else {
        return Ok(None);
    };
    let decrypted = decrypt(value.data(), secret).await?;
    let decompressed = compression::decompress(&decrypted, CompressionDomain::Structured)?;
    recompression_manager::track_version(CompressionDomain::Structured, &decrypted);
    Ok(Some(decompressed))
}

/// Reads a subkey with chat dictionary decompression.
pub async fn load_chat(
    key: RecordKey,
    subkey: u32,
    secret: &SharedSecret,
    force_refresh: bool,
) -> Result<Option<Vec<u8>>> {
    let rc = routing_context().await?;
    let Some(value) = rc
        .get_dht_value(key, subkey, force_refresh)
        .await
        .context("failed to read DHT subkey")?
    else {
        return Ok(None);
    };
    let decrypted = decrypt(value.data(), secret).await?;
    let decompressed = compression::decompress(&decrypted, CompressionDomain::Chat)?;
    recompression_manager::track_version(CompressionDomain::Chat, &decrypted);
    Ok(Some(decompressed))
}

/// Writes raw bytes to a subkey **without** encryption (only zstd + dictionary compressed).
/// Used for data that is already encrypted (e.g. the keypair blob).
pub async fn store_unencrypted(key: RecordKey, subkey: u32, data: &[u8]) -> Result<()> {
    let compressed = compression::compress(data, CompressionDomain::Structured)?;
    let rc = routing_context().await?;
    rc.set_dht_value(key, subkey, compressed, None)
        .await
        .context("failed to write unencrypted DHT subkey")?;
    Ok(())
}
