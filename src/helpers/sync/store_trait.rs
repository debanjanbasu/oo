//! Shared traits and macros for models that persist locally and sync to DHT.
//!
//! [`DhtSyncable`] eliminates duplicated load/save/sync boilerplate across
//! models. [`Mergeable`] standardises conflict-free merge for the DHT watcher.
//! Use [`impl_dht_syncable!`] to implement `DhtSyncable` in one line.

use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};
use dioxus::logger::tracing::debug;
use veilid_core::{KeyPair, RecordKey, SharedSecret};

use crate::{
    helpers::automerge::{from_automerge, reconcile_to_automerge},
    models::{
        pending_operation::{OpType, PendingOperation},
        sync::{ChildPointer, SyncPointers},
    },
    veilid::{compression::CompressionDomain, pending_ops, sync_manager, table_store},
};

/// A model that can be saved locally (`TableDB`) and synced to DHT via automerge.
///
/// Implementors supply constants plus `pack_capnp` / `unpack_capnp`.
/// All async methods (`load_local`, `save_local`, `sync_to_dht`, `load_from_dht`,
/// `save_local_then_enqueue`, `save_local_then_sync`) have default implementations.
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

    /// Serialize to Cap'n Proto packed bytes.
    /// The `schemaVersion` field is handled by the Cap'n Proto schema default.
    fn pack_capnp(&self) -> Result<Vec<u8>>;

    /// Deserialize from Cap'n Proto packed bytes, returning `(data, schema_version)`.
    /// The version is read from the embedded `schemaVersion` field in the message.
    fn unpack_capnp(bytes: &[u8]) -> Result<(Self, u32)>;

    /// Load from local `TableDB`. Returns `Default` if no entry exists.
    async fn load_local(key: &[u8]) -> Result<Self> {
        let Some(bytes) =
            table_store::load_opt(Self::TABLE, Self::TABLE_COLS, Self::COL, key).await?
        else {
            return Ok(Self::default());
        };
        let (data, _version) = Self::unpack_capnp(&bytes)?;
        Ok(data)
    }

    /// Save to local `TableDB`.
    async fn save_local(&self, key: &[u8]) -> Result<()> {
        let buf = self.pack_capnp()?;
        table_store::store(Self::TABLE, Self::TABLE_COLS, Self::COL, key, &buf).await
    }

    /// Sync to DHT via automerge CRDT reconciliation.
    async fn sync_to_dht(
        &self,
        record_key: RecordKey,
        keypair: KeyPair,
        secret: &SharedSecret,
    ) -> Result<()> {
        let existing =
            crate::veilid::dht_store::load_opt(&record_key, Self::SUBKEY, secret, false, Self::DOMAIN)
                .await
                .ok()
                .flatten();
        let bytes = reconcile_to_automerge(existing.as_deref(), self)?;
        let subkey = Self::SUBKEY;
        let domain = Self::DOMAIN;
        let secret = secret.clone();
        sync_manager::with_record(record_key, Some(keypair), |k| async move {
            crate::veilid::dht_store::store(&k, subkey, &bytes, &secret, domain).await
        })
        .await
    }

    /// Load from DHT via automerge hydration.
    async fn load_from_dht(record_key: RecordKey, secret: &SharedSecret) -> Result<Self> {
        let bytes =
            crate::veilid::dht_store::load(&record_key, Self::SUBKEY, secret, Self::DOMAIN).await?;
        from_automerge(&bytes)
    }

    /// Save local + enqueue for background DHT sync.
    /// This is the default local-first pattern: always persist locally, queue DHT writes.
    /// Reuses the serialized bytes from `save_local` to avoid double serialization.
    async fn save_local_then_enqueue(&self, key: &[u8], username: &str) -> Result<()> {
        let bytes = self.pack_capnp()?;
        table_store::store(Self::TABLE, Self::TABLE_COLS, Self::COL, key, &bytes).await?;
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

    /// Save local + immediate DHT write, queue as fallback on failure.
    /// Use for real-time data (e.g. chat messages) where remote latency matters.
    async fn save_local_then_sync(
        &self,
        key: &[u8],
        username: &str,
        record_key: RecordKey,
        keypair: KeyPair,
        secret: &SharedSecret,
    ) -> Result<()> {
        self.save_local(key).await?;
        if let Err(e) = self.sync_to_dht(record_key, keypair, secret).await {
            debug!("Immediate DHT sync failed, enqueueing: {e}");
            self.enqueue_sync(username).await?;
        }
        Ok(())
    }
}

/// A collection that can merge remote state into local state.
/// Returns `true` if any changes were applied.
pub trait Mergeable {
    /// Merge remote data into `self`, returning `true` if anything changed.
    fn merge(&mut self, remote: &Self) -> bool;
}

/// Generic merge: update existing items by key when remote is newer, push new ones, then sort.
pub fn merge_by_key<T, K>(
    local: &mut Vec<T>,
    remote: &[T],
    key: impl Fn(&T) -> K,
    timestamp: impl Fn(&T) -> u64,
    mut sort: impl FnMut(&mut [T]),
) -> bool
where
    T: Clone,
    K: Eq + std::hash::Hash,
{
    use std::collections::HashMap;
    if remote.is_empty() {
        return false;
    }
    let key_to_idx: HashMap<K, usize> = local.iter().enumerate().map(|(i, t)| (key(t), i)).collect();
    let mut changed = false;
    for remote_item in remote {
        if let Some(&idx) = key_to_idx.get(&key(remote_item)) {
            if timestamp(remote_item) > timestamp(&local[idx]) {
                local[idx] = remote_item.clone();
                changed = true;
            }
        } else {
            local.push(remote_item.clone());
            changed = true;
        }
    }
    if changed {
        sort(local);
    }
    changed
}

/// A [`DhtSyncable`] model stored in a child DHT record, resolvable from the
/// parent identity's `SyncPointers` subkey.
///
/// Implementing this trait enables generic `resolve → load_local → sync_to_dht`
/// flows in the sync queue and DHT watcher, eliminating per-type boilerplate.
pub trait DhtSyncableChild: DhtSyncable {
    /// Unique identifier for this feature (used in Registry).
    const FEATURE_ID: &'static str;
    /// Expected subkey count for the child DHT record.
    const CHILD_SUBKEYS: u16;

    /// Extract this child's pointer from the parent's `SyncPointers`.
    fn child_pointer(pointers: &SyncPointers) -> Option<&ChildPointer>;

    /// Set this child's pointer in the parent's `SyncPointers`.
    fn set_child_pointer(pointers: &mut SyncPointers, cp: ChildPointer);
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
            .await
            .ok()
            .flatten();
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
