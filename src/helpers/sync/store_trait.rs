//! Traits for models that sync to DHT via automerge CRDT.
//!
//! [`CrdtModel`] is the unified trait — dual-format storage for performance:
//! Cap'n Proto for fast local reads, automerge docs for CRDT merge.
//! [`DhtSubkey`] handles simple identity subkeys (profile, security, etc.).

use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};
use veilid_core::{KeyPair, RecordKey, SharedSecret};

use crate::{
    compression::codec::CompressionDomain,
    helpers::{
        sync::{
            automerge::{from_automerge, merge_and_hydrate, reconcile_to_automerge},
            background_errors::spawn_report,
            snapshots::{self, DEFAULT_COMPACTION_THRESHOLD, RetentionPolicy},
        },
        user_ctx::UserCtx,
    },
    identity::models::FeatureId,
    models::pending_operation::OpType,
    veilid::{store, sync_manager, table_store},
};

// ── CrdtModel ───────────────────────────────────────────────────────────

/// Column 0: Cap'n Proto snapshot (fast zero-copy reads).
pub const COL_SNAPSHOT: u32 = 0;

/// Column 1: Automerge document bytes (CRDT merge operations).
pub const COL_AUTOMERGE: u32 = 1;

/// Number of columns in dual-format local tables (snapshot + automerge).
pub const DUAL_FORMAT_TABLE_COLS: u32 = 2;

/// A model persisted locally with dual-format storage and synced to DHT.
///
/// **Read path**: Cap'n Proto snapshot (col 0) — zero-copy, fast.
/// **Write path**: Cap'n Proto snapshot (col 0) only — fast, single write.
/// **Sync path**: automerge doc (col 1) reconciled on-demand before DHT push/pull.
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

    /// Feature ID for child record resolution.
    fn feature_id() -> FeatureId;

    /// Current schema version for migration support.
    const SCHEMA_VERSION: u32 = 1;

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

// ── Read operations ─────────────────────────────────────────────────────

/// Load a model from local Cap'n Proto snapshot (fast path).
/// Returns `Default` if snapshot is missing.
pub async fn load_local<T: CrdtModel>(key: &[u8]) -> Result<T> {
    let name = table_name::<T>();

    // Fast path: Cap'n Proto snapshot
    if let Some(bytes) =
        table_store::load_opt(&name, DUAL_FORMAT_TABLE_COLS, COL_SNAPSHOT, key).await?
    {
        let (value, version) = T::unpack(&bytes)?;
        if version < T::SCHEMA_VERSION {
            let repacked = value.pack()?;
            let key = key.to_vec();
            spawn_report("sync.store_trait", "Failed to repack stale snapshot", async move {
                table_store::store(
                    &table_name::<T>(),
                    DUAL_FORMAT_TABLE_COLS,
                    COL_SNAPSHOT,
                    &key,
                    &repacked,
                )
                .await
            });
            return Ok(value);
        }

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
    table_store::store(
        &table_name::<T>(),
        DUAL_FORMAT_TABLE_COLS,
        COL_SNAPSHOT,
        key,
        &snapshot,
    )
    .await
}

/// Save local + enqueue for background DHT sync.
pub async fn save_and_enqueue<T: CrdtModel>(
    key: &[u8],
    value: &T,
    ctx: &UserCtx,
) -> Result<()> {
    save_local::<T>(key, value).await?;
    ctx.enqueue(T::OP_TYPE, Vec::<u8>::new()).await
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
/// Returns `None` if no snapshot exists (new/empty model — falls back to
/// existing automerge doc for the migration path).
async fn ensure_automerge_current<T: CrdtModel>(
    name: &str,
    key: &[u8],
) -> Result<Option<Vec<u8>>> {
    let snapshot_bytes =
        table_store::load_opt(name, DUAL_FORMAT_TABLE_COLS, COL_SNAPSHOT, key).await?;
    let Some(snapshot_bytes) = snapshot_bytes else {
        return table_store::load_opt(name, DUAL_FORMAT_TABLE_COLS, COL_AUTOMERGE, key).await;
    };

    let (current_value, _version) = T::unpack(&snapshot_bytes)?;
    let existing_doc =
        table_store::load_opt(name, DUAL_FORMAT_TABLE_COLS, COL_AUTOMERGE, key).await?;

    let doc_bytes = crate::helpers::async_utils::spawn_blocking(move || {
        reconcile_to_automerge(existing_doc.as_deref(), &current_value)
    })
    .await??;

    table_store::store(name, DUAL_FORMAT_TABLE_COLS, COL_AUTOMERGE, key, &doc_bytes).await?;

    if doc_bytes.len() > DEFAULT_COMPACTION_THRESHOLD {
        let key = key.to_vec();
        let snapshot = snapshot_bytes;
        let doc = doc_bytes.clone();
        spawn_report(
            "sync.store_trait",
            "Failed to compact CRDT snapshot/doc pair",
            async move {
                snapshots::maybe_compact::<T>(
                    &key,
                    &doc,
                    &snapshot,
                    DEFAULT_COMPACTION_THRESHOLD,
                    RetentionPolicy::default(),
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
    let child_key = crate::identity::record::resolve_child_key_for_id(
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
        table_store::store(
            &name,
            DUAL_FORMAT_TABLE_COLS,
            COL_AUTOMERGE,
            storage_key,
            &merged_bytes,
        )
        .await?;
        let snapshot = merged_value.pack()?;
        table_store::store(
            &name,
            DUAL_FORMAT_TABLE_COLS,
            COL_SNAPSHOT,
            storage_key,
            &snapshot,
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
        from_automerge(&bytes)
    }

    /// Write this type to a DHT subkey with CRDT reconciliation.
    async fn write_to(
        &self,
        record_key: RecordKey,
        keypair: Option<KeyPair>,
        secret: &SharedSecret,
    ) -> Result<()> {
        store::reconcile_write(record_key, keypair, Self::SUBKEY, secret, false, self).await
    }
}
