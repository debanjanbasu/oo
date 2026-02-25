//! Generic DHT record service: CRUD over Veilid DHT with built-in zstd
//! compression and AEAD encryption. Callers pass raw bytes; compression and
//! encryption are handled transparently.

use crate::helpers::encryption::crypto_system;
use crate::veilid::veilid_core::get_veilid_api;
use anyhow::{Context, Result};
use veilid_core::{
    DHTRecordDescriptor, DHTSchema, KeyPair, Nonce, RecordKey, SharedSecret,
    VALID_CRYPTO_KINDS, ValueSubkeyRangeSet,
};

/// Maximum zstd compression level.
const ZSTD_LEVEL: i32 = 22;

// ── Compression helpers ──────────────────────────────────────────────

fn compress(data: &[u8]) -> Result<Vec<u8>> {
    Ok(zstd::encode_all(data, ZSTD_LEVEL)?)
}

fn decompress(data: &[u8]) -> Result<Vec<u8>> {
    Ok(zstd::decode_all(data)?)
}

// ── Encryption helpers ───────────────────────────────────────────────

async fn encrypt(data: &[u8], secret: &SharedSecret) -> Result<Vec<u8>> {
    crypto_system!(crypto);
    let nonce = crypto.random_nonce();
    let mut buf = data.to_vec();
    crypto.encrypt_in_place_aead(&mut buf, &nonce, secret, None)?;
    let mut out = Vec::with_capacity(nonce.bytes().len() + buf.len());
    out.extend_from_slice(nonce.bytes());
    out.extend_from_slice(&buf);
    Ok(out)
}

async fn decrypt(data: &[u8], secret: &SharedSecret) -> Result<Vec<u8>> {
    let nonce_len = Nonce::default().bytes().len();
    if data.len() < nonce_len {
        anyhow::bail!("ciphertext too short for nonce");
    }
    let nonce = Nonce::new(&data[..nonce_len]);
    let mut buf = data[nonce_len..].to_vec();
    crypto_system!(crypto);
    crypto
        .decrypt_in_place_aead(&mut buf, &nonce, secret, None)
        .map_err(|_| anyhow::anyhow!("AEAD decrypt failed"))?;
    Ok(buf)
}

// ── Routing context helper ───────────────────────────────────────────

async fn routing_context() -> Result<veilid_core::RoutingContext> {
    Ok(get_veilid_api().await?.routing_context()?)
}

// ── Public API ───────────────────────────────────────────────────────

/// Creates a new DHT record with the given schema.
/// Returns the record key and the owner keypair.
pub async fn create_record(schema: DHTSchema) -> Result<(RecordKey, KeyPair)> {
    let rc = routing_context().await?;
    let descriptor = rc
        .create_dht_record(VALID_CRYPTO_KINDS[0], schema, None)
        .await?;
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
    Ok(rc.open_dht_record(key, writer).await?)
}

/// Closes a previously opened DHT record.
pub async fn close_record(key: RecordKey) -> Result<()> {
    let rc = routing_context().await?;
    rc.close_dht_record(key).await?;
    Ok(())
}

/// Writes `data` to the given subkey after compressing with zstd and
/// encrypting with AEAD. The record must already be open for writing.
pub async fn store(
    key: RecordKey,
    subkey: u32,
    data: &[u8],
    secret: &SharedSecret,
) -> Result<()> {
    let compressed = compress(data)?;
    let encrypted = encrypt(&compressed, secret).await?;
    let rc = routing_context().await?;
    rc.set_dht_value(key, subkey, encrypted, None).await?;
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
    let Some(value) = rc.get_dht_value(key, subkey, force_refresh).await? else {
        return Ok(None);
    };
    let decrypted = decrypt(value.data(), secret).await?;
    let decompressed = decompress(&decrypted)?;
    Ok(Some(decompressed))
}

/// Writes raw bytes to a subkey **without** encryption (only zstd compressed).
/// Used for data that is already encrypted (e.g. the keypair blob).
pub async fn store_unencrypted(key: RecordKey, subkey: u32, data: &[u8]) -> Result<()> {
    let compressed = compress(data)?;
    let rc = routing_context().await?;
    rc.set_dht_value(key, subkey, compressed, None).await?;
    Ok(())
}

/// Reads raw bytes from a subkey **without** decryption (only zstd decompressed).
pub async fn load_unencrypted_opt(
    key: RecordKey,
    subkey: u32,
    force_refresh: bool,
) -> Result<Option<Vec<u8>>> {
    let rc = routing_context().await?;
    let Some(value) = rc.get_dht_value(key, subkey, force_refresh).await? else {
        return Ok(None);
    };
    let decompressed = decompress(value.data())?;
    Ok(Some(decompressed))
}

/// Registers a watch on the given subkeys so `VeilidUpdate::ValueChange`
/// fires when they are modified by another device.
pub async fn watch(key: RecordKey, subkeys: ValueSubkeyRangeSet) -> Result<bool> {
    let rc = routing_context().await?;
    Ok(rc
        .watch_dht_values(key, Some(subkeys), None, None)
        .await?)
}
