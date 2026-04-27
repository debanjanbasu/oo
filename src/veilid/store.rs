//! Generic DHT record service: CRUD over Veilid DHT with built-in zstd
//! compression and AEAD encryption. Callers pass raw bytes; compression and
//! encryption are handled transparently.

use std::sync::{Arc, LockResult, OnceLock, PoisonError, RwLock};

use anyhow::{Context, Result};
use tokio::sync::Mutex;
use veilid_core::{
    DHTRecordDescriptor, DHTSchema, KeyPair, RecordKey, RoutingContext, SharedSecret,
    VALID_CRYPTO_KINDS,
};

use crate::{
    compression::{
        codec::{self as compression, CompressionDomain},
        recompression,
    },
    helpers::{
        encryption::{decrypt_with_nonce, encrypt_with_nonce},
        spawn_blocking,
    },
    storage::automerge::{AutomergeSyncError, reconcile_to_automerge},
    veilid::{core::get_veilid_api, sync_manager},
};

/// Cached routing context — clearable on shutdown so Veilid restarts work.
static ROUTING_CONTEXT: OnceLock<RwLock<Option<Arc<RoutingContext>>>> = OnceLock::new();
static ROUTING_CONTEXT_INIT_LOCK: Mutex<()> = Mutex::const_new(());

pub trait RecordKeyArg {
    fn into_record_key(self) -> RecordKey;
}

impl RecordKeyArg for RecordKey {
    fn into_record_key(self) -> RecordKey {
        self
    }
}

impl RecordKeyArg for &RecordKey {
    fn into_record_key(self) -> RecordKey {
        self.clone()
    }
}

fn recover_poison<T>(result: LockResult<T>) -> T {
    result.unwrap_or_else(PoisonError::into_inner)
}

fn routing_context_cache() -> &'static RwLock<Option<Arc<RoutingContext>>> {
    ROUTING_CONTEXT.get_or_init(|| RwLock::new(None))
}

fn cached_routing_context() -> Option<Arc<RoutingContext>> {
    recover_poison(routing_context_cache().read())
        .as_ref()
        .map(Arc::clone)
}

fn set_cached_routing_context(value: Option<Arc<RoutingContext>>) {
    *recover_poison(routing_context_cache().write()) = value;
}

fn encrypt(data: &[u8], secret: &SharedSecret) -> Result<Vec<u8>> {
    let crypto = crate::helpers::encryption::crypto_system_sync()
        .context("crypto system not available")?;
    encrypt_with_nonce(data, secret, &crypto)
}

fn decrypt(data: &[u8], secret: &SharedSecret) -> Result<Vec<u8>> {
    let crypto = crate::helpers::encryption::crypto_system_sync()
        .context("crypto system not available")?;
    decrypt_with_nonce(data, secret, &crypto)
}

/// Compress and encrypt in a single blocking task.
///
/// Pipelines both operations to reduce context switch overhead while sharing
/// the same structured-compression implementation used by local storage.
async fn compress_and_encrypt(data: &[u8], secret: &SharedSecret) -> Result<Vec<u8>> {
    let secret = secret.clone();
    let data = data.to_vec();

    spawn_blocking(move || {
        let compressed = compression::compress_blocking(&data, CompressionDomain::Structured)?;
        let crypto = crate::helpers::encryption::crypto_system_sync()
            .context("failed to get crypto system")?;
        encrypt_with_nonce(&compressed, &secret, &crypto)
    })
    .await?
}

// ── Routing context helper ───────────────────────────────────────────

/// Get cached routing context, lazily initializing on first call.
///
/// The fast path is a shared read lock + `Arc` clone. Only initialization and
/// explicit reset take the async mutex.
async fn routing_context() -> Result<Arc<RoutingContext>> {
    if let Some(rc) = cached_routing_context() {
        return Ok(rc);
    }

    let _guard = ROUTING_CONTEXT_INIT_LOCK.lock().await;
    if let Some(rc) = cached_routing_context() {
        return Ok(rc);
    }

    let rc = Arc::new(
        get_veilid_api()
            .await?
            .routing_context()
            .context("failed to get routing context")?
            .with_default_safety()
            .context("failed to enable safety routing")?,
    );
    set_cached_routing_context(Some(Arc::clone(&rc)));
    Ok(rc)
}

/// Clear the cached routing context. Must be called on Veilid shutdown
/// so the next `get_veilid_api()` cycle creates a fresh context.
pub async fn clear_routing_context() {
    let _guard = ROUTING_CONTEXT_INIT_LOCK.lock().await;
    set_cached_routing_context(None);
}

// ── Public API ───────────────────────────────────────────────────────

/// Creates a new DHT record with a specific owner keypair.
/// The record is owned by `keypair`, so all writes with this keypair are authorized.
pub async fn create_record_with_keypair(schema: DHTSchema, keypair: KeyPair) -> Result<RecordKey> {
    let rc = routing_context().await?;
    let descriptor = rc
        .create_dht_record(VALID_CRYPTO_KINDS[0], schema, Some(keypair))
        .await
        .context("failed to create DHT record")?;
    Ok(descriptor.key())
}

/// Opens an existing DHT record for reading (or writing if `writer` is provided).
pub async fn open_record<K: RecordKeyArg>(
    key: K,
    writer: Option<KeyPair>,
) -> Result<DHTRecordDescriptor> {
    let rc = routing_context().await?;
    rc.open_dht_record(key.into_record_key(), writer)
        .await
        .context("failed to open DHT record")
}

/// Closes a previously opened DHT record.
pub async fn close_record<K: RecordKeyArg>(key: K) -> Result<()> {
    let rc = routing_context().await?;
    rc.close_dht_record(key.into_record_key())
        .await
        .context("failed to close DHT record")
}

/// Writes `data` to the given subkey after compressing with zstd + dictionary and
/// encrypting with AEAD. The record must already be open for writing.
pub async fn store<K: RecordKeyArg>(
    key: K,
    subkey: u32,
    data: &[u8],
    secret: &SharedSecret,
) -> Result<()> {
    let encrypted = compress_and_encrypt(data, secret).await?;
    let rc = routing_context().await?;
    rc.set_dht_value(key.into_record_key(), subkey, encrypted, None)
        .await
        .context("failed to write DHT subkey")?;
    Ok(())
}

/// Reads a subkey value, decrypts, and decompresses it.
/// Returns `None` if the subkey has never been written.
pub async fn load_opt<K: RecordKeyArg>(
    key: K,
    subkey: u32,
    secret: &SharedSecret,
    force_refresh: bool,
    domain: CompressionDomain,
) -> Result<Option<Vec<u8>>> {
    let rc = routing_context().await?;
    let Some(value) = rc
        .get_dht_value(key.into_record_key(), subkey, force_refresh)
        .await
        .context("failed to read DHT subkey")?
    else {
        return Ok(None);
    };
    let decrypted = decrypt(value.data(), secret)?;
    if matches!(domain, CompressionDomain::Structured) {
        let version = recompression::extract_version(&decrypted);
        recompression::queue_version_track(version);
    }
    let decompressed = match domain {
        CompressionDomain::Structured => compression::decompress_structured(decrypted).await?,
        CompressionDomain::Plain => compression::decompress_plain(decrypted).await?,
    };
    Ok(Some(decompressed.to_vec()))
}

/// Writes raw bytes to a subkey **without** encryption (only zstd compressed).
/// Used for data that is already encrypted (e.g. the keypair blob).
///
/// Note: `compressed.to_vec()` is required because `set_dht_value` accepts
/// `Vec<u8>`, not `Bytes` or `&[u8]`.
pub async fn store_unencrypted<K: RecordKeyArg>(key: K, subkey: u32, data: Vec<u8>) -> Result<()> {
    let compressed = compression::compress_plain(data).await?;
    let rc = routing_context().await?;
    rc.set_dht_value(key.into_record_key(), subkey, compressed.to_vec(), None)
        .await
        .context("failed to write unencrypted DHT subkey")?;
    Ok(())
}

/// Reads raw bytes from a subkey, decompressing with plain zstd (no AEAD decryption).
/// Counterpart to [`store_unencrypted`]. Returns `None` if the subkey has never been written.
pub async fn load_unencrypted<K: RecordKeyArg>(
    key: K,
    subkey: u32,
    force_refresh: bool,
) -> Result<Option<Vec<u8>>> {
    let rc = routing_context().await?;
    let Some(value) = rc
        .get_dht_value(key.into_record_key(), subkey, force_refresh)
        .await
        .context("failed to read unencrypted DHT subkey")?
    else {
        return Ok(None);
    };
    let decompressed = compression::decompress_plain(value.data().to_vec()).await?;
    Ok(Some(decompressed.to_vec()))
}

/// Writes `data` to the given subkey after encrypting with AEAD but **without**
/// dictionary compression. Used for dictionary blobs that must not be
/// dictionary-compressed (to avoid circular dependency).
pub async fn store_encrypted_no_dict<K: RecordKeyArg>(
    key: K,
    subkey: u32,
    data: Vec<u8>,
    secret: &SharedSecret,
) -> Result<()> {
    let compressed = compression::compress_plain(data).await?;
    let encrypted = encrypt(&compressed, secret)?;
    let rc = routing_context().await?;
    rc.set_dht_value(key.into_record_key(), subkey, encrypted, None)
        .await
        .context("failed to write DHT subkey (no dict)")?;
    Ok(())
}

/// Reads a subkey value, decrypts, and decompresses it **without** dictionary
/// decompression. Used for dictionary blobs stored via [`store_encrypted_no_dict`].
pub async fn load_opt_no_dict<K: RecordKeyArg>(
    key: K,
    subkey: u32,
    secret: &SharedSecret,
    force_refresh: bool,
) -> Result<Option<Vec<u8>>> {
    let rc = routing_context().await?;
    let Some(value) = rc
        .get_dht_value(key.into_record_key(), subkey, force_refresh)
        .await
        .context("failed to read DHT subkey")?
    else {
        return Ok(None);
    };
    let decrypted = decrypt(value.data(), secret)?;
    let decompressed = compression::decompress_plain(decrypted).await?;
    Ok(Some(decompressed.to_vec()))
}

// ── Automerge reconcile-write helpers ────────────────────────────────

/// Errors from CRDT reconcile-write operations.
#[derive(Debug, thiserror::Error)]
pub enum ReconcileWriteError {
    #[error(transparent)]
    Automerge(#[from] AutomergeSyncError),
    #[error(transparent)]
    Storage(#[from] anyhow::Error),
}

/// Reconcile-write an Automerge value to an already-open DHT record.
///
/// Loads the existing subkey, merges via CRDT reconciliation, then stores.
/// The record must already be open (caller manages open/close lifecycle).
/// Always uses `CompressionDomain::Structured` — all Automerge data is structured.
pub async fn reconcile_write_open<T: autosurgeon::Reconcile>(
    key: &RecordKey,
    subkey: u32,
    secret: &SharedSecret,
    force_refresh: bool,
    value: &T,
) -> std::result::Result<(), ReconcileWriteError> {
    let existing = load_opt(
        key,
        subkey,
        secret,
        force_refresh,
        CompressionDomain::Structured,
    )
    .await?;
    let bytes = reconcile_to_automerge(existing.as_deref(), value)?;
    store(key, subkey, &bytes, secret).await?;
    Ok(())
}

/// Reconcile-write with automatic record lifecycle (open → write → close).
///
/// Convenience wrapper around [`reconcile_write_open`] + [`sync_manager::with_record`].
pub async fn reconcile_write<T: autosurgeon::Reconcile>(
    key: RecordKey,
    keypair: Option<KeyPair>,
    subkey: u32,
    secret: &SharedSecret,
    force_refresh: bool,
    value: &T,
) -> std::result::Result<(), ReconcileWriteError> {
    let secret = secret.clone();
    sync_manager::with_record(key, keypair, |k| async move {
        reconcile_write_open(&k, subkey, &secret, force_refresh, value)
            .await
            .map_err(anyhow::Error::from)
    })
    .await
    .map_err(ReconcileWriteError::from)
}
