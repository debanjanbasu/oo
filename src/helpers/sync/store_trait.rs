//! Shared traits and macros for models that persist locally and sync to DHT.
//!
//! [`DhtSyncable`] eliminates duplicated load/save/sync boilerplate across
//! models. [`Mergeable`] standardises conflict-free merge for the DHT watcher.
//! Use [`impl_dht_syncable!`] to implement `DhtSyncable` in one line.

use std::collections::HashMap;

use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};
use veilid_core::{KeyPair, RecordKey, SharedSecret};

use crate::{
    helpers::{
        automerge::{from_automerge, reconcile_to_automerge},
        migration::{enqueue_stale_rewrite, migrate_and_unpack},
    },
    models::{
        pending_operation::{OpType, PendingOperation},
        sync::{ChildPointer, FeatureId, SyncPointers},
    },
    veilid::{compression::CompressionDomain, pending_ops, sync_manager, table_store::Table},
};

/// A model that can be saved locally (`TableDB`) and synced to DHT via automerge.
///
/// Implementors supply constants plus `pack_capnp` / `unpack_capnp`.
/// All async methods have default implementations.
///
/// **Public API:** Use [`DhtContext::persist()`] or [`DhtContext::persist_to()`]
/// instead of calling trait methods directly. The trait methods are internal
/// building blocks used by the sync infrastructure.
pub trait DhtSyncable: Sized + Default + Reconcile + Hydrate {
    /// Local `TableDB` table name.
    const TABLE: &'static str;
    /// Number of columns in the table.
    const TABLE_COLS: u32;
    /// Column index for this model.
    const COL: u32;
    /// DHT subkey within the record.
    const SUBKEY: u32;
    /// Compression domain (`Chat` or `Structured`).
    const DOMAIN: CompressionDomain;
    /// Pending operation type for queue-based sync.
    const OP_TYPE: OpType;
    /// Current schema version stamped on write. Old data reads as default `1`.
    const SCHEMA_VERSION: u32;
    /// Type name for migration registry lookups.
    const TYPE_NAME: &'static str;

    /// Serialize to Cap'n Proto packed bytes.
    /// Must set the embedded `schemaVersion` field to [`Self::SCHEMA_VERSION`].
    fn pack_capnp(&self) -> Result<Vec<u8>>;

    /// Deserialize from Cap'n Proto packed bytes, returning `(data, schema_version)`.
    /// The version is read from the embedded `schemaVersion` field in the message.
    fn unpack_capnp(bytes: &[u8]) -> Result<(Self, u32)>;

    /// Load from local `TableDB`. Returns `Default` if no entry exists.
    ///
    /// On stale data (`version < SCHEMA_VERSION`):
    /// - Breaking migrations (registered in `MIGRATION_REGISTRY`) run synchronously.
    /// - Non-breaking staleness spawns a background re-write to clean deprecated bytes.
    async fn load_local(key: &[u8]) -> Result<Self> {
        let Some(bytes) =
            Self::table().await?.load_opt(Self::COL, key).await?
        else {
            return Ok(Self::default());
        };

        let (data, version) = migrate_and_unpack(
            Self::TYPE_NAME,
            Self::SCHEMA_VERSION,
            bytes,
            Self::unpack_capnp,
        )?;

        // Stale but non-breaking: re-pack in background to drop deprecated field bytes.
        if version < Self::SCHEMA_VERSION {
            let cleaned = data.pack_capnp()?;
            enqueue_stale_rewrite(
                Self::TABLE,
                Self::TABLE_COLS,
                Self::COL,
                key.to_vec(),
                cleaned,
                Self::TYPE_NAME,
            );
        }

        Ok(data)
    }

    /// Save to local `TableDB`.
    async fn save_local(&self, key: &[u8]) -> Result<()> {
        let buf = self.pack_capnp()?;
        Self::table().await?.store(Self::COL, key, &buf).await
    }

    /// Sync to DHT via automerge CRDT reconciliation.
    async fn sync_to_dht(
        &self,
        record_key: RecordKey,
        keypair: KeyPair,
        secret: &SharedSecret,
    ) -> Result<()> {
        let subkey = Self::SUBKEY;
        let domain = Self::DOMAIN;
        let secret = secret.clone();
        sync_manager::with_record(record_key, Some(keypair), |k| async move {
            let existing = crate::veilid::dht_store::load_opt(
                &k, subkey, &secret, false, domain,
            )
            .await?;
            let bytes = reconcile_to_automerge(existing.as_deref(), self)?;
            crate::veilid::dht_store::store(&k, subkey, &bytes, &secret, domain).await
        })
        .await
    }

    /// Load from DHT via automerge hydration.
    async fn load_from_dht(record_key: RecordKey, secret: &SharedSecret) -> Result<Self> {
        let bytes =
            sync_manager::read_subkey(record_key, Self::SUBKEY, secret, Self::DOMAIN).await?;
        from_automerge(&bytes)
    }

    /// Save local + enqueue for background DHT sync.
    /// This is the default local-first pattern: always persist locally, queue DHT writes.
    /// Reuses the serialized bytes from `save_local` to avoid double serialization.
    async fn save_local_then_enqueue(&self, key: &[u8], username: &str) -> Result<()> {
        let bytes = self.pack_capnp()?;
        Self::table().await?.store(Self::COL, key, &bytes).await?;
        let seq = crate::veilid::pending_ops::next_sequence_number().await?;
        let op = PendingOperation::new(username, Self::OP_TYPE, bytes, seq);
        pending_ops::enqueue(op).await?;
        crate::veilid::sync_queue::notify_sync();
        Ok(())
    }

    /// Internal helper to enqueue a sync operation with a fresh sequence number.
    async fn enqueue_sync(&self, username: &str) -> Result<()> {
        let bytes = self.pack_capnp()?;
        let seq = crate::veilid::pending_ops::next_sequence_number().await?;
        let op = PendingOperation::new(username, Self::OP_TYPE, bytes, seq);
        pending_ops::enqueue(op).await?;
        crate::veilid::sync_queue::notify_sync();
        Ok(())
    }

    /// Enqueue a sync operation with an explicit DHT target key.
    ///
    /// Used when the DHT record key differs from the identity record
    /// (e.g. per-conversation chat messages).
    async fn enqueue_with_target(&self, username: &str, target_key: &str) -> Result<()> {
        let bytes = self.pack_capnp()?;
        let seq = crate::veilid::pending_ops::next_sequence_number().await?;
        let mut op = PendingOperation::new(username, Self::OP_TYPE, bytes, seq);
        op.target_key = Some(target_key.to_string());
        pending_ops::enqueue(op).await?;
        crate::veilid::sync_queue::notify_sync();
        Ok(())
    }

    /// Returns a cached table handle for this type.
    async fn table() -> Result<Table> {
        Table::open(Self::TABLE, Self::TABLE_COLS).await
    }

}

/// A collection that can merge remote state into local state.
/// Returns `true` if any changes were applied.
pub trait Mergeable {
    /// Merge remote data into `self`, returning `true` if anything changed.
    fn merge(&mut self, remote: &Self) -> bool;
}

/// Generic merge: update existing items by key when remote is newer, push new ones, then sort.
///
/// Uses a two-phase approach: immutable lookup followed by mutable apply.
/// Callers pass borrowed keys (e.g. `&str`) to avoid cloning on every item.
pub fn merge_by_key<T: Clone, K: Eq + std::hash::Hash + ?Sized>(
    local: &mut Vec<T>,
    remote: &[T],
    key: impl for<'a> Fn(&'a T) -> &'a K,
    timestamp: impl Fn(&T) -> u64,
    mut sort: impl FnMut(&mut [T]),
) -> bool {
    if remote.is_empty() {
        return false;
    }

    // Phase 1: build lookup and categorise remote items by index.
    let key_to_idx: HashMap<&K, usize> =
        local.iter().enumerate().map(|(i, t)| (key(t), i)).collect();

    let mut to_update: Vec<(usize, usize)> = Vec::new();
    let mut to_add: Vec<usize> = Vec::new();

    for (ri, remote_item) in remote.iter().enumerate() {
        if let Some(&idx) = key_to_idx.get(key(remote_item)) {
            if timestamp(remote_item) > timestamp(&local[idx]) {
                to_update.push((idx, ri));
            }
        } else {
            to_add.push(ri);
        }
    }

    // Phase 2: apply mutations after releasing the immutable borrow.
    drop(key_to_idx);

    let changed = !to_update.is_empty() || !to_add.is_empty();
    for (local_idx, remote_idx) in to_update {
        local[local_idx] = remote[remote_idx].clone();
    }
    for remote_idx in to_add {
        local.push(remote[remote_idx].clone());
    }

    if changed {
        sort(local);
    }
    changed
}

/// Merge variant for callers that produce owned keys (e.g. tuple composites).
///
/// Same two-phase semantics as [`merge_by_key`] but the key function returns
/// an owned `K` instead of a reference, for types where a borrowed key cannot
/// be expressed without GATs (e.g. `(String, String)`).
pub fn merge_by_owned_key<T: Clone, K: Eq + std::hash::Hash>(
    local: &mut Vec<T>,
    remote: &[T],
    key: impl Fn(&T) -> K,
    timestamp: impl Fn(&T) -> u64,
    mut sort: impl FnMut(&mut [T]),
) -> bool {
    if remote.is_empty() {
        return false;
    }

    let key_to_idx: HashMap<K, usize> =
        local.iter().enumerate().map(|(i, t)| (key(t), i)).collect();

    let mut to_update: Vec<(usize, usize)> = Vec::new();
    let mut to_add: Vec<usize> = Vec::new();

    for (ri, remote_item) in remote.iter().enumerate() {
        if let Some(&idx) = key_to_idx.get(&key(remote_item)) {
            if timestamp(remote_item) > timestamp(&local[idx]) {
                to_update.push((idx, ri));
            }
        } else {
            to_add.push(ri);
        }
    }

    drop(key_to_idx);

    let changed = !to_update.is_empty() || !to_add.is_empty();
    for (local_idx, remote_idx) in to_update {
        local[local_idx] = remote[remote_idx].clone();
    }
    for remote_idx in to_add {
        local.push(remote[remote_idx].clone());
    }

    if changed {
        sort(local);
    }
    changed
}

/// A collection that can merge by key with automatic `last_updated` tracking.
///
/// Implementors provide item accessors and key/timestamp extractors.
/// The blanket `Mergeable` impl handles the merge logic.
pub trait MergeableByKey: Mergeable {
    type Item: Clone + PartialEq;
    type Key: Eq + std::hash::Hash;

    fn items(&self) -> &[Self::Item];
    fn items_mut(&mut self) -> &mut Vec<Self::Item>;
    fn item_key(item: &Self::Item) -> Self::Key;
    fn item_timestamp(item: &Self::Item) -> u64;
    fn sort_items(items: &mut [Self::Item]);
    fn last_updated(&self) -> u64;
    fn set_last_updated(&mut self, ts: u64);
}

impl<T: MergeableByKey> Mergeable for T {
    fn merge(&mut self, remote: &Self) -> bool {
        let changed = merge_by_owned_key(
            self.items_mut(),
            remote.items(),
            T::item_key,
            T::item_timestamp,
            T::sort_items,
        );
        if changed {
            self.set_last_updated(self.last_updated().max(remote.last_updated()));
        }
        changed
    }
}

/// A [`DhtSyncable`] model stored in a child DHT record, resolvable from the
/// parent identity's `SyncPointers` subkey.
///
/// Implementing this trait enables generic `resolve → load_local → sync_to_dht`
/// flows in the sync queue and DHT watcher, eliminating per-type boilerplate.
pub trait DhtSyncableChild: DhtSyncable {
    /// Typed identifier for this feature (used in Registry).
    const FEATURE_ID: FeatureId;
    /// Expected subkey count for the child DHT record.
    const CHILD_SUBKEYS: u16;

    /// Extract this child's pointer from the parent's `SyncPointers`.
    fn child_pointer(pointers: &SyncPointers) -> Option<&ChildPointer> {
        pointers.pointer_for(Self::FEATURE_ID)
    }

    /// Set this child's pointer in the parent's `SyncPointers`.
    fn set_child_pointer(pointers: &mut SyncPointers, cp: ChildPointer) {
        pointers.set_pointer_for(Self::FEATURE_ID, cp);
    }
}

/// A type that can be read from / written to a specific DHT subkey.
///
/// Unlike [`DhtSyncable`], these types have no local `TableDB` storage —
/// they exist only as DHT subkeys (e.g. `SyncProfile`, `SyncSecurity`).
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
        let subkey = Self::SUBKEY;
        let domain = Self::DOMAIN;
        let secret = secret.clone();
        sync_manager::with_record(record_key, keypair, |k| async move {
            let existing = crate::veilid::dht_store::load_opt(
                &k, subkey, &secret, true, domain,
            )
            .await?;
            let bytes = reconcile_to_automerge(existing.as_deref(), self)?;
            crate::veilid::dht_store::store(&k, subkey, &bytes, &secret, domain).await
        })
        .await
    }
}

/// Implements [`DhtSyncable`] for a type given its storage constants and
/// Cap'n Proto pack/unpack functions.
///
/// # Example
///
/// ```ignore
/// impl_dht_syncable!(ContactList {
///     table: "oo_chat_contacts",
///     cols: 1,
///     col: 0,
///     subkey: CONTACTS_SUBKEY,
///     domain: CompressionDomain::Chat,
///     op_type: OpType::ChatContacts,
///     schema_version: 1,
///     type_name: "ChatContactList",
///     pack: pack_contact_list,
///     unpack: unpack_contact_list,
/// });
/// ```
macro_rules! impl_dht_syncable {
    ($type:ty {
        table: $table:expr,
        cols: $cols:expr,
        col: $col:expr,
        subkey: $subkey:expr,
        domain: $domain:expr,
        op_type: $op_type:expr,
        schema_version: $version:expr,
        type_name: $type_name:expr,
        pack: $pack:expr,
        unpack: $unpack:expr $(,)?
    }) => {
        impl $crate::helpers::sync::store_trait::DhtSyncable for $type {
            const TABLE: &'static str = $table;
            const TABLE_COLS: u32 = $cols;
            const COL: u32 = $col;
            const SUBKEY: u32 = $subkey;
            const DOMAIN: $crate::veilid::compression::CompressionDomain = $domain;
            const OP_TYPE: $crate::models::pending_operation::OpType = $op_type;
            const SCHEMA_VERSION: u32 = $version;
            const TYPE_NAME: &'static str = $type_name;

            fn pack_capnp(&self) -> ::anyhow::Result<Vec<u8>> {
                $pack(self)
            }

            fn unpack_capnp(bytes: &[u8]) -> ::anyhow::Result<(Self, u32)> {
                $unpack(bytes)
            }
        }
    };
}

pub(crate) use impl_dht_syncable;
