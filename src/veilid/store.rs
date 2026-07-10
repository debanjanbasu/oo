//! Generic DHT record service: CRUD over Veilid DHT with built-in zstd
//! compression and AEAD encryption. Callers pass raw bytes; compression and
//! encryption are handled transparently.

use std::sync::{Arc, LockResult, OnceLock, PoisonError, RwLock};

use anyhow::{Context, Result};
use bytes::Bytes;
use dioxus::logger::tracing::debug;
use tokio::sync::Mutex;
use veilid_core::{
    DHTRecordDescriptor, DHTRecordReport, DHTReportScope, DHTSchema, KeyPair, RecordKey,
    RoutingContext, SharedSecret, ValueSubkeyRangeSet, VALID_CRYPTO_KINDS,
};

use crate::{
    compression::{
        codec::{self as compression, CompressionDomain},
        recompression,
    },
    config,
    helpers::{
        encryption::{crypto_system_sync, decrypt_with_nonce, encrypt_with_nonce},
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
    let crypto = crypto_system_sync().context("crypto system not available")?;
    encrypt_with_nonce(data, secret, &crypto)
}

fn decrypt(data: &[u8], secret: &SharedSecret) -> Result<Vec<u8>> {
    let crypto = crypto_system_sync().context("crypto system not available")?;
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
        let crypto = crypto_system_sync().context("failed to get crypto system")?;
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
            .context("failed to get routing context")?,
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
pub async fn create_record_with_keypair(schema: DHTSchema, keypair: &KeyPair) -> Result<RecordKey> {
    let rc = routing_context().await?;
    let descriptor = rc
        .create_dht_record(VALID_CRYPTO_KINDS[0], schema, Some(keypair.clone()))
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

/// Inspect a DHT record to compare local vs network sequence numbers.
///
/// Returns a [`DHTRecordReport`] whose [`newer_online_subkeys()`] method yields
/// the subkey set where the network has newer data than the local copy.
/// The record must already be open.
///
/// Use [`DHTReportScope::SyncGet`] for a lightweight read-only comparison
/// (does not accept newer values). Use [`UpdateGet`] to also pull newer
/// values into the local Veilid cache.
pub async fn inspect_record<K: RecordKeyArg>(
    key: K,
    subkeys: Option<ValueSubkeyRangeSet>,
    scope: DHTReportScope,
) -> Result<DHTRecordReport> {
    let rc = routing_context().await?;
    rc.inspect_dht_record(key.into_record_key(), subkeys, scope)
        .await
        .context("failed to inspect DHT record")
}

// ── Unified store/load with mode ────────────────────────────────────

/// Internal write: compress (with mode-appropriate domain) then optionally encrypt.
async fn store_with_mode<K: RecordKeyArg>(
    key: K,
    subkey: u32,
    data: &[u8],
    secret: Option<&SharedSecret>,
    domain: CompressionDomain,
) -> Result<()> {
    let payload = if let Some(s) = secret.filter(|_| matches!(domain, CompressionDomain::Structured)) {
        // Pipeline both in one blocking task for structured+encrypted (hot path).
        compress_and_encrypt(data, s).await?
    } else {
        let compressed = match domain {
            CompressionDomain::Structured => compression::compress_structured(data.to_vec()).await?,
            CompressionDomain::Plain => compression::compress_plain(data.to_vec()).await?,
        };
        match secret {
            Some(s) => encrypt(&compressed, s)?,
            None => compressed.into(),
        }
    };
    let rc = routing_context().await?;
    rc.set_dht_value(key.into_record_key(), subkey, payload, None)
        .await
        .context("failed to write DHT subkey")?;
    Ok(())
}

/// Internal read: fetch, optionally decrypt, decompress with mode-appropriate domain.
async fn load_opt_with_mode<K: RecordKeyArg>(
    key: K,
    subkey: u32,
    secret: Option<&SharedSecret>,
    force_refresh: bool,
    domain: CompressionDomain,
) -> Result<Option<Bytes>> {
    let rc = routing_context().await?;
    let Some(value) = rc
        .get_dht_value(key.into_record_key(), subkey, force_refresh)
        .await
        .context("failed to read DHT subkey")?
    else {
        return Ok(None);
    };
    let after_decrypt = match secret {
        Some(s) => decrypt(value.data(), s)?,
        None => value.data().to_vec(),
    };
    if matches!(domain, CompressionDomain::Structured) {
        let version = recompression::extract_version(&after_decrypt);
        recompression::queue_version_track(version);
    }
    let decompressed = match domain {
        CompressionDomain::Structured => compression::decompress_structured(after_decrypt).await?,
        CompressionDomain::Plain => compression::decompress_plain(after_decrypt).await?,
    };
    Ok(Some(decompressed))
}

// ── Convenience wrappers (stable public API) ────────────────────────

/// Writes `data` to the given subkey after compressing with zstd + dictionary and
/// encrypting with AEAD. The record must already be open for writing.
pub async fn store<K: RecordKeyArg>(
    key: K,
    subkey: u32,
    data: &[u8],
    secret: &SharedSecret,
) -> Result<()> {
    store_with_mode(key, subkey, data, Some(secret), CompressionDomain::Structured).await
}

/// Reads a subkey value, decrypts, and decompresses it.
/// Returns `None` if the subkey has never been written.
pub async fn load_opt<K: RecordKeyArg>(
    key: K,
    subkey: u32,
    secret: &SharedSecret,
    force_refresh: bool,
    domain: CompressionDomain,
) -> Result<Option<Bytes>> {
    load_opt_with_mode(key, subkey, Some(secret), force_refresh, domain).await
}

/// Reads a subkey value, decrypts, and decompresses it using the structured
/// (dictionary) compression domain. Convenience wrapper over [`load_opt`] for the
/// ubiquitous `CompressionDomain::Structured` case, keeping `force_refresh`
/// explicit at the call site. Returns `None` if the subkey has never been written.
pub async fn load_structured<K: RecordKeyArg>(
    key: K,
    subkey: u32,
    secret: &SharedSecret,
    force_refresh: bool,
) -> Result<Option<Bytes>> {
    load_opt(key, subkey, secret, force_refresh, CompressionDomain::Structured).await
}

/// Writes raw bytes to a subkey **without** encryption (only zstd plain-compressed).
/// Used for data that is already encrypted (e.g. the keypair blob).
pub async fn store_unencrypted<K: RecordKeyArg>(key: K, subkey: u32, data: Vec<u8>) -> Result<()> {
    store_with_mode(key, subkey, &data, None, CompressionDomain::Plain).await
}

/// Reads raw bytes from a subkey, decompressing with plain zstd (no AEAD decryption).
/// Counterpart to [`store_unencrypted`]. Returns `None` if the subkey has never been written.
pub async fn load_unencrypted<K: RecordKeyArg>(
    key: K,
    subkey: u32,
    force_refresh: bool,
) -> Result<Option<Bytes>> {
    load_opt_with_mode(key, subkey, None, force_refresh, CompressionDomain::Plain).await
}

/// Writes `data` to the given subkey after encrypting with AEAD but **without**
/// dictionary compression. Used for dictionary blobs (avoids circular dependency).
pub async fn store_encrypted_no_dict<K: RecordKeyArg>(
    key: K,
    subkey: u32,
    data: Vec<u8>,
    secret: &SharedSecret,
) -> Result<()> {
    store_with_mode(key, subkey, &data, Some(secret), CompressionDomain::Plain).await
}

/// Reads a subkey value, decrypts, and decompresses it **without** dictionary
/// decompression. Used for dictionary blobs stored via [`store_encrypted_no_dict`].
pub async fn load_opt_no_dict<K: RecordKeyArg>(
    key: K,
    subkey: u32,
    secret: &SharedSecret,
    force_refresh: bool,
) -> Result<Option<Bytes>> {
    load_opt_with_mode(key, subkey, Some(secret), force_refresh, CompressionDomain::Plain).await
}

// ── Automerge reconcile-write helpers ────────────────────────────────

/// Errors from CRDT reconcile-write operations.
#[derive(Debug, thiserror::Error)]
pub enum ReconcileWriteError {
    #[error(transparent)]
    Automerge(Box<AutomergeSyncError>),
    #[error(transparent)]
    Storage(#[from] anyhow::Error),
}

impl From<AutomergeSyncError> for ReconcileWriteError {
    fn from(err: AutomergeSyncError) -> Self {
        Self::Automerge(Box::new(err))
    }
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

    // Compact: if existing doc exceeds threshold, discard CRDT history by
    // passing None — produces a fresh doc with only the current state.
    // Safe because SMPL records are single-writer-per-subkey.
    let feed = existing.as_ref().filter(|b| {
        let within = b.len() <= config::dht::AUTOMERGE_COMPACTION_THRESHOLD;
        if !within {
            debug!(
                key = %key,
                subkey,
                existing_len = b.len(),
                "automerge compaction: discarding CRDT history"
            );
        }
        within
    });
    let bytes = reconcile_to_automerge(feed.map(Bytes::as_ref), value)?;
    store(key, subkey, &bytes, secret).await?;
    Ok(())
}

/// Reconcile-write with automatic record lifecycle (open → write → close).
///
/// Convenience wrapper around [`reconcile_write_open`] + [`sync_manager::with_record`].
pub async fn reconcile_write<T: autosurgeon::Reconcile>(
    key: &RecordKey,
    keypair: Option<&KeyPair>,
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
