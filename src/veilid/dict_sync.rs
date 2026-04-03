//! Dictionary synchronization across devices via DHT.
//!
//! The dictionary blob is stored in subkey 6 of the identity record.
//! Subkey 5 holds version metadata (automerge CRDT).
//!
//! Both `publish_to_dht` and `check_and_sync` batch all DHT operations into
//! a single `with_record` call to avoid redundant open/close cycles.

use anyhow::Context;
use dioxus::logger::tracing::debug;
use veilid_core::{KeyPair, RecordKey, SharedSecret};

use crate::{
    compression::codec::{self as compression, CompressionDomain},
    helpers::{
        automerge::{from_automerge, reconcile_to_automerge},
        sync::upgrade_status::{clear_upgrade_status, set_upgrade_status, UpgradeDomain},
    },
    identity::models::SyncPointers,
};

use super::{store, sync_manager};

/// DHT subkey for dictionary metadata in identity record.
pub const SUBKEY_DICT_META: u32 = 5;

/// DHT subkey for the dictionary blob.
pub const SUBKEY_DICT_BLOB: u32 = 6;

// ── Publishing ───────────────────────────────────────────────────────────────

/// Publish dictionary version metadata and blob data to DHT.
///
/// Batches the metadata read/write and dictionary blob write into a
/// single `with_record` call, avoiding extra open/close round-trips.
pub async fn publish_to_dht(
    identity_key: RecordKey,
    keypair: KeyPair,
    secret: &SharedSecret,
) -> anyhow::Result<()> {
    let version = compression::current_version();

    let Some(dict) = compression::get_dict_bytes(version) else {
        anyhow::bail!("dictionary v{version} not found");
    };

    let dict_len = dict.len();

    sync_manager::with_record(identity_key, Some(keypair), |key| async move {
        // Read current metadata, update dict_version, reconcile
        let existing = store::load_opt(
            &key, SUBKEY_DICT_META, secret, true, CompressionDomain::Structured,
        ).await?;

        let mut pointers: SyncPointers = match existing.as_deref() {
            Some(b) => from_automerge(b)?,
            None => SyncPointers::default(),
        };
        pointers.dict_version = version;

        let meta_bytes = reconcile_to_automerge(existing.as_deref(), &pointers)?;
        store::store(&key, SUBKEY_DICT_META, &meta_bytes, secret).await?;
        // Dictionary blob uses encrypted-only storage (no dictionary compression)
        // to avoid circular dependency — it can't require itself to decompress.
        store::store_encrypted_no_dict(&key, SUBKEY_DICT_BLOB, dict, secret).await?;

        Ok(())
    }).await?;

    debug!("Published dictionary v{version} to DHT ({dict_len} bytes)");

    Ok(())
}

// ── Receiving ────────────────────────────────────────────────────────────────

/// Check if remote dictionary is newer and sync it locally.
///
/// Batches the metadata read and dictionary blob read into a single
/// `with_record` call. Called by the DHT watcher when the identity record changes.
pub async fn check_and_sync(
    identity_key: RecordKey,
    secret: &SharedSecret,
) -> anyhow::Result<()> {
    sync_manager::with_record(identity_key, None, |key| async move {
        let Some(meta_bytes) = store::load_opt(
            &key, SUBKEY_DICT_META, secret, true, CompressionDomain::Structured,
        ).await? else {
            return Ok(());
        };

        let remote_pointers: SyncPointers = from_automerge(&meta_bytes)?;
        let remote_version = remote_pointers.dict_version;
        let local_version = compression::current_version();

        if remote_version <= local_version {
            return Ok(());
        }

        set_upgrade_status(UpgradeDomain::Structured, 1);

        debug!("Remote dictionary v{remote_version} > local v{local_version}, syncing...");

        let result: anyhow::Result<()> = async {
            if !compression::has_version(CompressionDomain::Structured, remote_version) {
                let dict = store::load_opt_no_dict(
                    &key, SUBKEY_DICT_BLOB, secret, true,
                )
                    .await?
                    .context("Dictionary not found on DHT")?;
                compression::add_dict_version(remote_version, dict).await?;
                debug!("Synced dictionary v{remote_version} from DHT");
            }

            compression::set_current_version(remote_version).await?;
            Ok(())
        }.await;

        clear_upgrade_status();

        result
    }).await
}
