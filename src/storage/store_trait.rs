//! Traits for models that sync to DHT via automerge CRDT.
//!
//! [`CrdtModel`] is the unified trait — dual-format storage for performance:
//! Cap'n Proto for fast local reads, automerge docs for CRDT merge.
//! [`DhtSubkey`] handles simple identity subkeys (profile, security, etc.).

use anyhow::{Error, Result};
use autosurgeon::{Hydrate, Reconcile};
use veilid_core::{KeyPair, RecordKey, SharedSecret};

use crate::{
    compression::codec::CompressionDomain,
    helpers::{async_utils::spawn_blocking, encryption::crypto_system_sync},
    models::pending_operation::OpType,
    storage::{
        automerge::{from_automerge, merge_and_hydrate, reconcile_to_automerge},
        background_errors::spawn_report,
        migration,
        snapshots::{self, DEFAULT_COMPACTION_THRESHOLD, RetentionPolicy},
    },
    user::{ctx::UserCtx, sync_models::FeatureId},
    veilid::{store, sync_manager, table_store},
};

const CURRENTNESS_META_PREFIX: &[u8] = b"\0oo.currentness\0";
const AUTOMERGE_CURRENT_KIND: u8 = b'a';

/// Loads the user's saved retention policy from `AppState`.
/// Falls back to default if no user is logged in or load fails.
async fn load_user_retention_policy() -> RetentionPolicy {
    let Some(ctx) = UserCtx::try_current() else {
        return RetentionPolicy::default();
    };
    load_local::<crate::models::app_state::AppState>(ctx.storage_key())
        .await
        .map_or_else(|_| RetentionPolicy::default(), |s| s.retention_policy)
}

fn currentness_meta_key(kind: u8, key: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(CURRENTNESS_META_PREFIX.len() + 1 + key.len());
    out.extend_from_slice(CURRENTNESS_META_PREFIX);
    out.push(kind);
    out.extend_from_slice(key);
    out
}

fn snapshot_currentness_marker(snapshot: &[u8]) -> Result<Vec<u8>> {
    Ok(Vec::from(crypto_system_sync()?.generate_hash(snapshot)))
}

async fn load_currentness_marker(
    table: &str,
    column: u32,
    key: &[u8],
    kind: u8,
) -> Result<Option<Vec<u8>>> {
    let meta_key = currentness_meta_key(kind, key);
    table_store::load_opt(table, DUAL_FORMAT_TABLE_COLS, column, &meta_key).await
}

async fn store_currentness_marker(
    table: &str,
    column: u32,
    key: &[u8],
    kind: u8,
    marker: &[u8],
) -> Result<()> {
    let meta_key = currentness_meta_key(kind, key);
    table_store::store(table, DUAL_FORMAT_TABLE_COLS, column, &meta_key, marker).await
}

pub async fn load_automerge_current_marker(table: &str, key: &[u8]) -> Result<Option<Vec<u8>>> {
    load_currentness_marker(table, COL_AUTOMERGE, key, AUTOMERGE_CURRENT_KIND).await
}

async fn store_automerge_current_marker(table: &str, key: &[u8], marker: &[u8]) -> Result<()> {
    store_currentness_marker(table, COL_AUTOMERGE, key, AUTOMERGE_CURRENT_KIND, marker).await
}

async fn store_snapshot_and_automerge_current(
    table: &str,
    key: &[u8],
    snapshot: &[u8],
    automerge: &[u8],
    marker: &[u8],
) -> Result<()> {
    table_store::store(table, DUAL_FORMAT_TABLE_COLS, COL_SNAPSHOT, key, snapshot).await?;
    table_store::store(table, DUAL_FORMAT_TABLE_COLS, COL_AUTOMERGE, key, automerge).await?;
    store_automerge_current_marker(table, key, marker).await
}

// ── CrdtModel ───────────────────────────────────────────────────────────

/// Column 0: Cap'n Proto snapshot (fast zero-copy reads).
pub const COL_SNAPSHOT: u32 = 0;

/// Column 1: Automerge document bytes (CRDT merge operations) plus reserved currentness metadata entries.
pub const COL_AUTOMERGE: u32 = 1;

/// Number of columns in dual-format local tables (snapshot + automerge).
pub const DUAL_FORMAT_TABLE_COLS: u32 = 2;

/// A model persisted locally with dual-format storage and synced to DHT.
///
/// **Read path**: Cap'n Proto snapshot (col 0) — zero-copy, fast.
/// **Write path**: Cap'n Proto snapshot (col 0) only.
/// **Sync path**: automerge doc (col 1) reconciled on-demand and marked current by hashing the authoritative snapshot bytes.
/// **Merge path**: automerge `doc.merge()` (col 1) — true CRDT semantics.
/// **DHT path**: automerge `reconcile_write` — loads existing, reconciles, stores.
pub trait CrdtModel: Default + Clone + Send + Reconcile + Hydrate + 'static {
    /// Unique identifier. Core: `"totp"`, `"contacts"`, `"conversations"`.
    const ID: &'static str;

    /// Human-readable name for logs.
    const DISPLAY_NAME: &'static str;

    /// DHT subkey within the child record (almost always 0).
    const SUBKEY: u32 = 0;

    /// Expected subkeys for the child DHT record.
    const CHILD_SUBKEYS: u16 = 1;

    /// Pending operation type for queue-based sync.
    const OP_TYPE: OpType;

    /// Current Cap'n Proto schema version for this model.
    const SCHEMA_VERSION: u32 = 1;

    /// Feature ID for child record resolution.
    fn feature_id() -> FeatureId;

    /// Serialize to Cap'n Proto packed bytes for fast local storage.
    fn pack(&self) -> Result<Vec<u8>>;

    /// Deserialize from Cap'n Proto packed bytes.
    /// Returns `(data, stored_schema_version)`.
    fn unpack(bytes: &[u8]) -> Result<(Self, u32)>;

    /// Save locally and enqueue for background DHT sync.
    async fn persist_and_sync(&self, ctx: &UserCtx) -> Result<()> {
        save_and_enqueue::<Self>(ctx.storage_key(), self, ctx).await
    }
}

/// Derive the `TableDB` table name from model ID.
fn table_name<T: CrdtModel>() -> String {
    format!("oo_{}", T::ID)
}

fn queue_stale_snapshot_rewrite<T: CrdtModel>(table: &str, key: &[u8], value: &T) -> Result<()> {
    let cleaned = value.pack()?;
    migration::enqueue_stale_rewrite(
        table,
        DUAL_FORMAT_TABLE_COLS,
        COL_SNAPSHOT,
        key.to_vec(),
        cleaned,
        T::DISPLAY_NAME,
    );
    Ok(())
}

fn load_snapshot_with_migration<T: CrdtModel>(
    table: &str,
    key: &[u8],
    snapshot_bytes: &[u8],
) -> Result<(T, u32)> {
    let (value, version) = migration::migrate_and_unpack(
        T::DISPLAY_NAME,
        T::SCHEMA_VERSION,
        snapshot_bytes,
        T::unpack,
    )?;
    if version < T::SCHEMA_VERSION {
        queue_stale_snapshot_rewrite::<T>(table, key, &value)?;
    }
    Ok((value, version))
}

// ── Read operations ─────────────────────────────────────────────────────

/// Load a model from local Cap'n Proto snapshot (fast path).
/// Returns `Default` if snapshot is missing.
pub async fn load_local<T: CrdtModel>(key: &[u8]) -> Result<T> {
    let name = table_name::<T>();

    // Fast path: Cap'n Proto snapshot
    if let Some(bytes) =
        table_store::load_opt(&name, DUAL_FORMAT_TABLE_COLS, COL_SNAPSHOT, key).await?
    {
        let (value, _version) = load_snapshot_with_migration::<T>(&name, key, &bytes)?;
        return Ok(value);
    }

    Ok(T::default())
}

// ── Write operations ────────────────────────────────────────────────────

/// Save a model locally: Cap'n Proto snapshot only (col 0).
///
/// The automerge doc (col 1) is reconciled on-demand when needed for
/// DHT sync (see [`ensure_automerge_current`] / [`pull_and_merge`]).
pub async fn save_local<T: CrdtModel>(key: &[u8], value: &T) -> Result<()> {
    let snapshot = crate::helpers::async_utils::spawn_blocking({
        let value = value.clone();
        move || value.pack()
    })
    .await??;
    let name = table_name::<T>();

    table_store::store(&name, DUAL_FORMAT_TABLE_COLS, COL_SNAPSHOT, key, &snapshot).await
}

/// Save local + enqueue for background DHT sync.
pub async fn save_and_enqueue<T: CrdtModel>(key: &[u8], value: &T, ctx: &UserCtx) -> Result<()> {
    save_local::<T>(key, value).await?;
    ctx.enqueue(T::OP_TYPE, veilid_core::bytes::Bytes::new())
        .await
}

// ── DHT operations ──────────────────────────────────────────────────────

/// Load raw automerge doc bytes from DHT.
pub async fn load_from_dht<T: CrdtModel>(
    record_key: RecordKey,
    secret: &SharedSecret,
) -> Result<Vec<u8>> {
    sync_manager::read_subkey(record_key, T::SUBKEY, secret, CompressionDomain::Structured).await
}

/// Ensures the automerge doc (col 1) reflects the current snapshot (col 0).
///
/// Loads the snapshot, reconciles it into the existing automerge doc (or creates
/// a fresh doc if none exists), saves the updated doc, and returns its bytes.
/// Returns `None` if no snapshot exists.
async fn ensure_automerge_current<T: CrdtModel>(name: &str, key: &[u8]) -> Result<Option<Vec<u8>>> {
    let snapshot_bytes =
        table_store::load_opt(name, DUAL_FORMAT_TABLE_COLS, COL_SNAPSHOT, key).await?;
    let Some(snapshot_bytes) = snapshot_bytes else {
        return Ok(None);
    };

    let snapshot_marker = snapshot_currentness_marker(&snapshot_bytes)?;
    let mut existing_doc =
        table_store::load_opt(name, DUAL_FORMAT_TABLE_COLS, COL_AUTOMERGE, key).await?;

    if load_automerge_current_marker(name, key).await?.as_deref()
        == Some(snapshot_marker.as_slice())
        && let Some(doc) = existing_doc.take()
    {
        return Ok(Some(doc));
    }

    let (current_value, _version) = load_snapshot_with_migration::<T>(name, key, &snapshot_bytes)?;
    let (doc_bytes, current_value) = spawn_blocking(move || {
        let doc_bytes = reconcile_to_automerge(existing_doc.as_deref(), &current_value)?;
        Ok::<_, Error>((doc_bytes, current_value))
    })
    .await??;

    table_store::store(name, DUAL_FORMAT_TABLE_COLS, COL_AUTOMERGE, key, &doc_bytes).await?;
    store_automerge_current_marker(name, key, &snapshot_marker).await?;

    if doc_bytes.len() > DEFAULT_COMPACTION_THRESHOLD {
        let key = key.to_vec();
        let snapshot = snapshot_bytes;
        let doc = doc_bytes.clone();
        spawn_report(
            "sync.store_trait",
            "Failed to compact CRDT snapshot/doc pair",
            async move {
                let fresh_doc = spawn_blocking(move || {
                    reconcile_to_automerge(None, &current_value).map_err(Error::from)
                })
                .await??;
                let policy = load_user_retention_policy().await;
                snapshots::maybe_compact::<T>(
                    &key,
                    &doc,
                    &snapshot,
                    &fresh_doc,
                    &snapshot_marker,
                    DEFAULT_COMPACTION_THRESHOLD,
                    policy,
                )
                .await
                .map(|_| ())
            },
        );
    }

    Ok(Some(doc_bytes))
}

/// Pull remote doc from DHT, merge with local automerge doc, save both formats.
/// Returns `true` if local state changed.
pub async fn pull_and_merge<T: CrdtModel>(
    account_id: &str,
    user_key: &RecordKey,
    secret: &SharedSecret,
    keypair: &KeyPair,
) -> Result<bool> {
    let child_key = crate::user::record::resolve_child_key_for_id(
        user_key.clone(),
        secret,
        keypair,
        T::ID,
        T::CHILD_SUBKEYS,
    )
    .await?;
    let remote_bytes = load_from_dht::<T>(child_key, secret).await?;
    let storage_key = account_id.as_bytes();
    let _guard = crate::helpers::store_lock::lock_store(storage_key).await;

    let name = table_name::<T>();

    // Bring local automerge doc up to date with current snapshot before merging.
    // The doc may be stale since save_local only writes the snapshot.
    let local_bytes = ensure_automerge_current::<T>(&name, storage_key).await?;

    let (merged_bytes, merged_value): (Vec<u8>, T) =
        merge_and_hydrate(local_bytes.as_deref(), &remote_bytes)?;

    let changed = local_bytes.as_deref() != Some(merged_bytes.as_slice());
    if changed {
        let snapshot = merged_value.pack()?;
        let snapshot_marker = snapshot_currentness_marker(&snapshot)?;
        store_snapshot_and_automerge_current(
            &name,
            storage_key,
            &snapshot,
            &merged_bytes,
            &snapshot_marker,
        )
        .await?;
    }
    Ok(changed)
}

// ── DhtSubkey ───────────────────────────────────────────────────────────

/// A type read/written to a specific DHT subkey (no local `TableDB` storage).
///
/// Used for identity subkeys: `SyncProfile`, `SyncSecurity`, `SyncAppState`, `SyncPointers`.
pub trait DhtSubkey: Sized + Default + Reconcile + Hydrate {
    /// DHT subkey within the identity record.
    const SUBKEY: u32;
    /// Compression domain for this subkey.
    const DOMAIN: CompressionDomain;

    /// Read this type from a DHT subkey.
    async fn read_from(record_key: RecordKey, secret: &SharedSecret) -> Result<Self> {
        let bytes =
            sync_manager::read_subkey(record_key, Self::SUBKEY, secret, Self::DOMAIN).await?;
        Ok(from_automerge(&bytes)?)
    }

    /// Write this type to a DHT subkey with CRDT reconciliation.
    async fn write_to(
        &self,
        record_key: RecordKey,
        keypair: Option<KeyPair>,
        secret: &SharedSecret,
    ) -> Result<()> {
        store::reconcile_write(record_key, keypair, Self::SUBKEY, secret, false, self)
            .await
            .map_err(anyhow::Error::from)
    }
}
