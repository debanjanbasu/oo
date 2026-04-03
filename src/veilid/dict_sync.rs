//! Dictionary synchronization across devices via DHT.
//!
//! Dictionary blobs are stored as raw zstd dictionary bytes in subkeys 6-7
//! of the identity record. Subkey 5 holds version metadata (automerge CRDT).
//!
//! Both `publish_to_dht` and `check_and_sync` batch all DHT operations into
//! a single `with_record` call to avoid redundant open/close cycles.

use anyhow::Context;
use dioxus::logger::tracing::debug;
use veilid_core::{KeyPair, RecordKey, SharedSecret};

use crate::{
    helpers::{
        automerge::{from_automerge, reconcile_to_automerge},
        sync::upgrade_status::{clear_upgrade_status, set_upgrade_status, UpgradeDomain},
    },
    models::sync::SyncPointers,
};
use crate::compression::codec::{self as compression, CompressionDomain};
use super::{dht_store, sync_manager};

/// DHT subkey for dictionary metadata in identity record.
pub const SUBKEY_DICT_META: u32 = 5;

/// DHT subkey for chat dictionary blob.
pub const SUBKEY_CHAT_DICT: u32 = 6;

/// DHT subkey for structured dictionary blob.
pub const SUBKEY_STRUCT_DICT: u32 = 7;

// ── Publishing ───────────────────────────────────────────────────────────────

/// Publish dictionary version metadata and blob data to DHT.
///
/// Batches the metadata read/write and both dictionary blob writes into a
/// single `with_record` call, avoiding 3 extra open/close round-trips.
pub async fn publish_to_dht(
    identity_key: RecordKey,
    keypair: KeyPair,
    secret: &SharedSecret,
) -> anyhow::Result<()> {
    let version = compression::current_version();

    let Some(chat_dict) = compression::get_dict_bytes(CompressionDomain::Chat, version) else {
        anyhow::bail!("chat dictionary v{version} not found");
    };
    let Some(struct_dict) = compression::get_dict_bytes(CompressionDomain::Structured, version) else {
        anyhow::bail!("structured dictionary v{version} not found");
    };

    let chat_len = chat_dict.len();
    let struct_len = struct_dict.len();

    sync_manager::with_record(identity_key, Some(keypair), |key| async move {
        // Read current metadata, update dict_version, reconcile
        let existing = dht_store::load_opt(
            &key, SUBKEY_DICT_META, secret, true, CompressionDomain::Structured,
        ).await?;

        let mut pointers: SyncPointers = match existing.as_deref() {
            Some(b) => from_automerge(b)?,
            None => SyncPointers::default(),
        };
        pointers.dict_version = version;

        let meta_bytes = reconcile_to_automerge(existing.as_deref(), &pointers)?;
        dht_store::store(&key, SUBKEY_DICT_META, &meta_bytes, secret, CompressionDomain::Structured).await?;
        // Dictionary blobs use encrypted-only storage (no dictionary compression)
        // to avoid circular dependency — they can't require themselves to decompress.
        dht_store::store_encrypted_no_dict(&key, SUBKEY_CHAT_DICT, &chat_dict, secret).await?;
        dht_store::store_encrypted_no_dict(&key, SUBKEY_STRUCT_DICT, &struct_dict, secret).await?;

        Ok(())
    }).await?;

    debug!(
        "Published dictionary v{} to DHT ({} + {} bytes)",
        version, chat_len, struct_len
    );

    Ok(())
}

// ── Receiving ────────────────────────────────────────────────────────────────

/// Check if remote dictionaries are newer and sync them locally.
///
/// Batches the metadata read and both dictionary blob reads into a single
/// `with_record` call, avoiding 2 extra open/close round-trips.
/// Called by the DHT watcher when the identity record changes.
pub async fn check_and_sync(
    identity_key: RecordKey,
    secret: &SharedSecret,
) -> anyhow::Result<()> {
    sync_manager::with_record(identity_key, None, |key| async move {
        let Some(meta_bytes) = dht_store::load_opt(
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

        set_upgrade_status(UpgradeDomain::Chat, 2);

        debug!("Remote dictionary v{} > local v{}, syncing...", remote_version, local_version);

        let result: anyhow::Result<()> = async {
            if !compression::has_version(CompressionDomain::Chat, remote_version) {
                let dict = dht_store::load_opt_no_dict(
                    &key, SUBKEY_CHAT_DICT, secret, true,
                )
                    .await?
                    .context("Chat dict not found on DHT")?;
                compression::add_dict_version(CompressionDomain::Chat, remote_version, dict).await?;
                debug!("Synced chat dictionary v{} from DHT", remote_version);
            }

            if !compression::has_version(CompressionDomain::Structured, remote_version) {
                let dict = dht_store::load_opt_no_dict(
                    &key, SUBKEY_STRUCT_DICT, secret, true,
                )
                    .await?
                    .context("Structured dict not found on DHT")?;
                compression::add_dict_version(CompressionDomain::Structured, remote_version, dict).await?;
                debug!("Synced structured dictionary v{} from DHT", remote_version);
            }

            compression::set_current_version(remote_version).await?;
            Ok(())
        }.await;

        clear_upgrade_status();

        result
    }).await
}
