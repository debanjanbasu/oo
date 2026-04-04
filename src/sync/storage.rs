//! Generic storage operations for [`SyncModel`] types.
//!
//! All local persistence and DHT sync for `SyncModel` types is handled here.
//! Callers use [`load_local`], [`save_local`], [`sync_to_dht`] — the framework
//! derives table names, compression domains, and record keys from `SyncModel::ID`.

use anyhow::Result;
use dioxus::logger::tracing::warn;
use veilid_core::{KeyPair, RecordKey, SharedSecret};

use crate::{
    compression::codec::CompressionDomain,
    helpers::sync::{automerge::from_automerge, store_trait::Mergeable},
    veilid::{store, sync_manager, table_store},
};

use super::model::SyncModel;

/// Load a `SyncModel` from local `TableDB`. Returns `Default` if not found.
///
/// On stale data (`version < SCHEMA_VERSION`): spawns a background re-write
/// via `table_store::store` to clean deprecated bytes.
///
/// # Errors
///
/// Returns an error if the table cannot be opened or deserialization fails.
pub async fn load_local<T: SyncModel>(key: &[u8]) -> Result<T> {
    let table_name = table_name_for::<T>();
    let Some(bytes) = table_store::load_opt(&table_name, 1, 0, key).await? else {
        return Ok(T::default());
    };

    let (data, version) = T::unpack(&bytes)?;

    if version < T::SCHEMA_VERSION {
        let owned_key = key.to_vec();
        if let Ok(cleaned) = data.pack() {
            let name = table_name.clone();
            crate::helpers::spawn(async move {
                if let Err(e) = table_store::store(&name, 1, 0, &owned_key, &cleaned).await {
                    warn!("Stale rewrite failed for {} ({}): {e}", T::DISPLAY_NAME, name);
                }
            });
        }
    }

    Ok(data)
}

/// Save a `SyncModel` to local `TableDB`.
///
/// # Errors
///
/// Returns an error if serialization or the table write fails.
pub async fn save_local<T: SyncModel>(model: &T, key: &[u8]) -> Result<()> {
    let buf = model.pack()?;
    table_store::store(&table_name_for::<T>(), 1, 0, key, &buf).await
}

/// Load from DHT via automerge hydration.
///
/// # Errors
///
/// Returns an error if the DHT read or automerge hydration fails.
pub async fn load_from_dht<T: SyncModel>(
    record_key: RecordKey,
    secret: &SharedSecret,
) -> Result<T> {
    let bytes = sync_manager::read_subkey(
        record_key,
        T::SUBKEY,
        secret,
        CompressionDomain::Structured,
    )
    .await?;
    from_automerge(&bytes)
}

/// Sync to DHT via automerge CRDT reconciliation.
///
/// # Errors
///
/// Returns an error if record open, reconciliation, or DHT write fails.
pub async fn sync_to_dht<T: SyncModel>(
    model: &T,
    record_key: RecordKey,
    keypair: KeyPair,
    secret: &SharedSecret,
) -> Result<()> {
    store::reconcile_write(record_key, Some(keypair), T::SUBKEY, secret, false, model).await
}

/// Pull remote data from a child DHT record and merge into local storage.
///
/// Used by the identity watcher (ongoing sync) and device pairing (initial
/// pull). Acquires a per-key store lock to serialize with concurrent
/// local mutations.
///
/// Returns `true` if any local changes were applied.
pub async fn pull_and_merge<T: SyncModel + Mergeable>(
    account_id: &str,
    user_key: &RecordKey,
    secret: &SharedSecret,
    keypair: &KeyPair,
) -> Result<bool> {
    let child_key =
        crate::identity::record::resolve_child_key_for_id(
            user_key.clone(),
            secret,
            keypair,
            T::ID,
            T::CHILD_SUBKEYS,
        )
        .await?;
    let remote = load_from_dht::<T>(child_key, secret).await?;
    let _guard = crate::helpers::store_lock::lock_store(account_id.as_bytes()).await;
    let mut local = load_local::<T>(account_id.as_bytes()).await?;

    if !local.merge(&remote) {
        return Ok(false);
    }

    save_local(&local, account_id.as_bytes()).await?;
    Ok(true)
}

/// Derive the `TableDB` table name from the model's ID.
fn table_name_for<T: SyncModel>() -> String {
    format!("oo_{}", T::ID)
}
