//! Traits for models that sync to DHT via automerge CRDT.
//!
//! [`CrdtModel`] is the unified trait — dual-format storage for performance:
//! Cap'n Proto for fast local reads, automerge docs for CRDT merge.
//! [`DhtSubkey`] handles simple identity subkeys (profile, security, etc.).

use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};
use bytes::Bytes;
use veilid_core::{KeyPair, RecordKey, SharedSecret};

use crate::{
    compression::codec::CompressionDomain,
    models::pending_operation::OpType,
    storage::automerge::{from_automerge, merge_and_hydrate},
    user::{ctx::UserCtx, sync_models::FeatureId},
    veilid::{store, sync_manager, table_store},
};

#[path = "store_trait_automerge.rs"]
mod automerge_local;

pub use automerge_local::load_automerge_current_marker;
use automerge_local::{
    ensure_automerge_current, load_snapshot_with_migration, snapshot_currentness_marker,
    store_snapshot_and_automerge_current,
};
// ── CrdtModel ───────────────────────────────────────────────────────────

macro_rules! impl_crdt_model {
    (
        $ty:ty,
        id = $id:literal,
        display = $display:literal,
        op = $op:expr,
        schema = $schema:expr,
        feature = $feature:literal,
        pack = $pack:path,
        unpack = $unpack:path $(,)?
    ) => {
        impl CrdtModel for $ty {
            const ID: &'static str = $id;
            const TABLE_NAME: &'static str = concat!("oo_", $id);
            const DISPLAY_NAME: &'static str = $display;
            const OP_TYPE: OpType = $op;
            const SCHEMA_VERSION: u32 = $schema;

            fn feature_id() -> crate::user::sync_models::FeatureId {
                crate::user::sync_models::FeatureId::new($feature)
            }

            fn pack(&self) -> anyhow::Result<Vec<u8>> {
                $pack(self)
            }

            fn unpack(bytes: &[u8]) -> anyhow::Result<(Self, u32)> {
                $unpack(bytes)
            }
        }
    };
}

pub(crate) use impl_crdt_model;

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

    /// `TableDB` table name derived from ID (`"oo_<ID>"`). Zero-alloc on access.
    const TABLE_NAME: &'static str;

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

/// Table name for model — zero-alloc, uses compile-time const.
const fn table_name<T: CrdtModel>() -> &'static str {
    T::TABLE_NAME
}

// ── Read operations ─────────────────────────────────────────────────────

/// Load a model from local Cap'n Proto snapshot (fast path).
/// Returns `Default` if snapshot is missing.
pub async fn load_local<T: CrdtModel>(key: &[u8]) -> Result<T> {
    let name = table_name::<T>();

    // Fast path: Cap'n Proto snapshot
    if let Some(bytes) =
        table_store::load_opt(name, DUAL_FORMAT_TABLE_COLS, COL_SNAPSHOT, key).await?
    {
        let (value, _version) = load_snapshot_with_migration::<T>(name, key, &bytes)?;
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
    // Cap'n Proto packing is fast (sub-microsecond for typical models) — inline it
    // to avoid clone + spawn_blocking overhead.
    let snapshot = value.pack()?;
    table_store::store(table_name::<T>(), DUAL_FORMAT_TABLE_COLS, COL_SNAPSHOT, key, &snapshot).await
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
) -> Result<Bytes> {
    sync_manager::read_subkey(&record_key, T::SUBKEY, secret, CompressionDomain::Structured).await
}

/// Pull remote doc from DHT, merge with local automerge doc, save both formats.
/// Returns `true` if local state changed.
pub async fn pull_and_merge<T: CrdtModel>(
    account_id: &str,
    user_key: &RecordKey,
    secret: &SharedSecret,
    keypair: &KeyPair,
) -> Result<bool> {
    let remote_bytes = fetch_remote::<T>(user_key, secret, keypair).await?;
    merge_remote_into_local::<T>(account_id, &remote_bytes).await
}

/// Resolve child record and fetch remote automerge doc bytes from DHT.
pub async fn fetch_remote<T: CrdtModel>(
    user_key: &RecordKey,
    secret: &SharedSecret,
    keypair: &KeyPair,
) -> Result<Bytes> {
    let child_key = crate::user::record::resolve_child_key_for_id(
        user_key.clone(),
        secret,
        keypair,
        T::ID,
        T::CHILD_SUBKEYS,
    )
    .await?;
    load_from_dht::<T>(child_key, secret).await
}

/// Merge remote automerge bytes into local state. Returns `true` if local state changed.
pub async fn merge_remote_into_local<T: CrdtModel>(
    account_id: &str,
    remote_bytes: &[u8],
) -> Result<bool> {
    let storage_key = account_id.as_bytes();
    let _guard = crate::helpers::store_lock::lock_store(storage_key).await;

    let name = table_name::<T>();

    // Bring local automerge doc up to date with current snapshot before merging.
    let local_bytes = ensure_automerge_current::<T>(name, storage_key).await?;

    let (merged_bytes, merged_value): (Vec<u8>, T) =
        merge_and_hydrate(local_bytes.as_deref(), remote_bytes)?;

    let changed = local_bytes.as_deref() != Some(merged_bytes.as_slice());
    if changed {
        let snapshot = merged_value.pack()?;
        let snapshot_marker = snapshot_currentness_marker(&snapshot)?;
        store_snapshot_and_automerge_current(
            name,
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
    async fn read_from(record_key: &RecordKey, secret: &SharedSecret) -> Result<Self> {
        let bytes =
            sync_manager::read_subkey(record_key, Self::SUBKEY, secret, Self::DOMAIN).await?;
        Ok(from_automerge(&bytes)?)
    }

    /// Write this type to a DHT subkey with CRDT reconciliation.
    async fn write_to(
        &self,
        record_key: &RecordKey,
        keypair: Option<&KeyPair>,
        secret: &SharedSecret,
    ) -> Result<()> {
        store::reconcile_write(record_key, keypair, Self::SUBKEY, secret, false, self)
            .await
            .map_err(anyhow::Error::from)
    }
}
