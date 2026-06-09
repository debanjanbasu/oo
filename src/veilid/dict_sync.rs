//! Dictionary synchronization across devices via DHT.
//!
//! The current dictionary blob is stored in subkey 6 of the identity record.
//! Subkey 7 carries a retained version bundle so fresh devices can decode older
//! structured payloads before every row has been recompressed locally.
//! Subkey 5 holds version metadata (automerge CRDT).
//!
//! Both `publish_to_dht` and `check_and_sync` batch their DHT operations into a
//! single `with_record` call to avoid redundant open/close cycles.

use anyhow::Context;
use veilid_core::{KeyPair, RecordKey, SharedSecret};

use crate::{
    compression::codec::{self as compression, CompressionDomain},
    storage::{
        automerge::{from_automerge, reconcile_to_automerge},
        upgrade_status::{
            UpgradeDomain, clear_upgrade_status, increment_upgrade_progress, set_upgrade_status,
        },
    },
    user::sync_models::SyncPointers,
};

use super::{store, sync_manager};

/// DHT subkey for dictionary metadata in the identity record.
pub const SUBKEY_DICT_META: u32 = 5;

/// DHT subkey for the current dictionary blob.
pub const SUBKEY_DICT_BLOB: u32 = 6;

/// DHT subkey for the retained dictionary bundle.
pub const SUBKEY_DICT_BUNDLE: u32 = 7;

const DICT_BUNDLE_MAGIC: &[u8; 4] = b"OODB";
const DICT_BUNDLE_FORMAT_VERSION: u8 = 1;
const DICT_BUNDLE_HEADER_BYTES: usize = DICT_BUNDLE_MAGIC.len() + 1 + 4;
const DICT_BUNDLE_ENTRY_HEADER_BYTES: usize = 8 + 4;

fn encode_dict_bundle(entries: &[(u64, Vec<u8>)]) -> anyhow::Result<Vec<u8>> {
    let count =
        u32::try_from(entries.len()).context("dictionary bundle entry count exceeds u32")?;
    let mut out = Vec::new();
    out.extend_from_slice(DICT_BUNDLE_MAGIC);
    out.push(DICT_BUNDLE_FORMAT_VERSION);
    out.extend_from_slice(&count.to_le_bytes());

    for (version, dict) in entries {
        let len = u32::try_from(dict.len()).context("dictionary blob exceeds u32")?;
        out.extend_from_slice(&version.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(dict);
    }

    Ok(out)
}

fn decode_dict_bundle(bytes: &[u8]) -> anyhow::Result<Vec<(u64, Vec<u8>)>> {
    if bytes.len() < DICT_BUNDLE_HEADER_BYTES || !bytes.starts_with(DICT_BUNDLE_MAGIC) {
        anyhow::bail!("missing dictionary bundle header");
    }

    let format_version = bytes[DICT_BUNDLE_MAGIC.len()];
    if format_version != DICT_BUNDLE_FORMAT_VERSION {
        anyhow::bail!("unsupported dictionary bundle format version: {format_version}");
    }

    let mut offset = DICT_BUNDLE_MAGIC.len() + 1;
    let count = u32::from_le_bytes(
        bytes[offset..offset + 4]
            .try_into()
            .context("invalid dictionary bundle entry-count header")?,
    );
    offset += 4;

    let count = usize::try_from(count).context("dictionary bundle entry count exceeds usize")?;
    let mut entries = Vec::with_capacity(count);

    for _ in 0..count {
        if offset + DICT_BUNDLE_ENTRY_HEADER_BYTES > bytes.len() {
            anyhow::bail!("truncated dictionary bundle entry header");
        }
        let version = u64::from_le_bytes(
            bytes[offset..offset + 8]
                .try_into()
                .context("invalid dictionary bundle version header")?,
        );
        let len = u32::from_le_bytes(
            bytes[offset + 8..offset + DICT_BUNDLE_ENTRY_HEADER_BYTES]
                .try_into()
                .context("invalid dictionary bundle length header")?,
        );
        let len = usize::try_from(len).context("dictionary bundle entry length exceeds usize")?;
        offset += DICT_BUNDLE_ENTRY_HEADER_BYTES;
        if offset + len > bytes.len() {
            anyhow::bail!("truncated dictionary bundle payload");
        }
        entries.push((version, bytes[offset..offset + len].to_vec()));
        offset += len;
    }

    if offset != bytes.len() {
        anyhow::bail!("dictionary bundle had trailing bytes");
    }

    Ok(entries)
}

async fn missing_retained_versions(remote_version: u64) -> anyhow::Result<Vec<u64>> {
    let mut missing = Vec::new();

    for version in compression::retained_version_start(remote_version)..=remote_version {
        if !compression::ensure_structured_version_loaded(version).await? {
            missing.push(version);
        }
    }

    Ok(missing)
}

// ── Publishing ───────────────────────────────────────────────────────────────

/// Publish dictionary version metadata and blob data to DHT.
///
/// Batches the metadata read/write and dictionary blob writes into a single
/// `with_record` call, avoiding extra open/close round-trips.
pub async fn publish_to_dht(
    identity_key: &RecordKey,
    keypair: &KeyPair,
    secret: &SharedSecret,
) -> anyhow::Result<()> {
    let version = compression::current_version();

    let Some(dict) = compression::get_dict_arc(version) else {
        anyhow::bail!("dictionary v{version} not found");
    };

    let bundle = encode_dict_bundle(&compression::current_structured_dict_window().await?)?;

    sync_manager::with_record(identity_key, Some(keypair), |key| async move {
        // Write blobs FIRST so peers always see them when the version pointer updates.
        // Encrypted-only (no dictionary compression) to avoid circular dependency.
        store::store_encrypted_no_dict(&key, SUBKEY_DICT_BLOB, dict.to_vec(), secret).await?;
        store::store_encrypted_no_dict(&key, SUBKEY_DICT_BUNDLE, bundle, secret).await?;

        // Now update metadata with the new dict_version.
        let existing = store::load_opt(
            &key,
            SUBKEY_DICT_META,
            secret,
            true,
            CompressionDomain::Structured,
        )
        .await?;

        let mut pointers: SyncPointers = match existing.as_deref() {
            Some(b) => from_automerge(b)?,
            None => SyncPointers::default(),
        };
        pointers.dict_version = version;

        let meta_bytes = reconcile_to_automerge(existing.as_deref(), &pointers)?;
        store::store(&key, SUBKEY_DICT_META, &meta_bytes, secret).await?;

        Ok(())
    })
    .await
}

// ── Receiving ────────────────────────────────────────────────────────────────

/// Check if remote dictionary data is newer or locally incomplete and sync it.
///
/// Batches the metadata read and dictionary blob reads into a single
/// `with_record` call. Called by the DHT watcher when the identity record changes.
pub async fn check_and_sync(identity_key: RecordKey, secret: &SharedSecret) -> anyhow::Result<()> {
    sync_manager::with_record(&identity_key, None::<&KeyPair>, |key| async move {
        let Some(meta_bytes) = store::load_opt(
            &key,
            SUBKEY_DICT_META,
            secret,
            true,
            CompressionDomain::Structured,
        )
        .await?
        else {
            return Ok(());
        };

        let remote_pointers: SyncPointers = from_automerge(&meta_bytes)?;
        let remote_version = remote_pointers.dict_version;
        if remote_version == 0 {
            return Ok(());
        }

        let local_version = compression::current_version();
        let missing_versions = missing_retained_versions(remote_version).await?;

        if remote_version <= local_version && missing_versions.is_empty() {
            return Ok(());
        }

        let missing_count = u64::try_from(missing_versions.len())
            .context("missing dictionary count exceeds u64")?;
        let total_steps = if missing_count == 0 && remote_version > local_version {
            1
        } else {
            missing_count
        };
        set_upgrade_status(UpgradeDomain::Structured, total_steps);

        let result: anyhow::Result<()> = async {
            if !missing_versions.is_empty()
                && let Some(bundle_bytes) =
                    store::load_opt_no_dict(&key, SUBKEY_DICT_BUNDLE, secret, true).await?
            {
                for (version, dict) in decode_dict_bundle(&bundle_bytes)? {
                    if !missing_versions.contains(&version) {
                        continue;
                    }
                    if compression::ensure_structured_version_loaded(version).await? {
                        continue;
                    }
                    compression::add_dict_version(version, dict).await?;
                    increment_upgrade_progress(1);
                }
            }

            if !compression::ensure_structured_version_loaded(remote_version).await? {
                let dict = store::load_opt_no_dict(&key, SUBKEY_DICT_BLOB, secret, true)
                    .await?
                    .context("Dictionary not found on DHT")?;
                // to_vec() needed: add_dict_version takes owned Vec for storage
                compression::add_dict_version(remote_version, dict.to_vec()).await?;
                increment_upgrade_progress(1);
            } else if missing_count == 0 && remote_version > local_version {
                increment_upgrade_progress(1);
            }

            if remote_version > local_version {
                compression::activate_dict_version(remote_version).await?;
            }
            Ok(())
        }
        .await;

        clear_upgrade_status();
        result
    })
    .await
}
