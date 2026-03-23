//! Dictionary synchronization across devices via DHT.
//!
//! Dictionary blobs are stored as raw zstd dictionary bytes. The `write_subkey`
//! and `read_subkey` functions handle compression/decompression with the
//! structured dictionary domain, avoiding double compression.

use dioxus::logger::tracing::debug;

use super::{
    compression::{self, CompressionDomain},
    sync_manager,
};
use crate::helpers::sync::upgrade_status::{clear_upgrade_status, set_upgrade_status, UpgradeDomain};
use crate::models::sync::SyncPointers;

/// DHT subkey for dictionary metadata in identity record.
pub const SUBKEY_DICT_META: u32 = 5;

/// DHT subkey for chat dictionary blob.
pub const SUBKEY_CHAT_DICT: u32 = 6;

/// DHT subkey for structured dictionary blob.
pub const SUBKEY_STRUCT_DICT: u32 = 7;

// ── Publishing ───────────────────────────────────────────────────────────────

/// Publish dictionary version metadata and blob data to DHT atomically.
///
/// Writes both the version pointer (subkey 5) and dictionary blobs
/// (subkeys 6-7). Raw dictionary bytes are passed directly to `write_subkey`,
/// which handles compression with the structured dictionary.
pub async fn publish_to_dht(
    identity_key: veilid_core::RecordKey,
    keypair: veilid_core::KeyPair,
    secret: &veilid_core::SharedSecret,
) -> anyhow::Result<()> {
    let version = compression::current_version();

    // ── Publish version metadata ──
    let pointers: SyncPointers = sync_manager::read_subkey(
        identity_key.clone(), SUBKEY_DICT_META, secret, CompressionDomain::Structured,
    )
        .await
        .map(|bytes| crate::helpers::automerge::from_automerge(&bytes).unwrap_or_default())
        .unwrap_or_default();

    let mut updated = pointers;
    updated.dict_version = version;

    let bytes = crate::helpers::automerge::reconcile_to_automerge(None, &updated)?;
    sync_manager::write_subkey(
        identity_key.clone(), Some(keypair.clone()), SUBKEY_DICT_META,
        &bytes, secret, CompressionDomain::Structured,
    ).await?;

// ── Publish dictionary blobs ──
	let Some(chat_dict) = compression::get_dict_bytes(CompressionDomain::Chat, version) else {
		anyhow::bail!("chat dictionary v{version} not found");
	};
	let Some(struct_dict) = compression::get_dict_bytes(CompressionDomain::Structured, version) else {
		anyhow::bail!("structured dictionary v{version} not found");
	};

	// Pass raw dictionary bytes directly — write_subkey handles compression
	sync_manager::write_subkey(
		identity_key.clone(), Some(keypair.clone()), SUBKEY_CHAT_DICT,
		&chat_dict, secret, CompressionDomain::Structured,
	).await?;
	sync_manager::write_subkey(
		identity_key, Some(keypair), SUBKEY_STRUCT_DICT,
		&struct_dict, secret, CompressionDomain::Structured,
	).await?;

	debug!("Published dictionary v{} to DHT ({} + {} bytes)",
		version, chat_dict.len(), struct_dict.len());

    Ok(())
}

// ── Receiving ────────────────────────────────────────────────────────────────

/// Check if we need to sync dictionaries from DHT.
///
/// Called by DHT watcher when identity record changes.
pub async fn check_and_sync(
    identity_key: veilid_core::RecordKey,
    secret: &veilid_core::SharedSecret,
) -> anyhow::Result<()> {
    let Ok(bytes) = sync_manager::read_subkey(
        identity_key.clone(), SUBKEY_DICT_META, secret, CompressionDomain::Structured,
    ).await else {
        return Ok(());
    };

    let remote_pointers: SyncPointers = crate::helpers::automerge::from_automerge(&bytes)?;
    let remote_version = remote_pointers.dict_version;
    let local_version = compression::current_version();

    if remote_version <= local_version {
        return Ok(());
    }

    set_upgrade_status(UpgradeDomain::Chat, 2);

    debug!("Remote dictionary v{} > local v{}, syncing...", remote_version, local_version);

    sync_one(&identity_key, secret, CompressionDomain::Chat, SUBKEY_CHAT_DICT, remote_version).await?;
    sync_one(&identity_key, secret, CompressionDomain::Structured, SUBKEY_STRUCT_DICT, remote_version).await?;
    compression::set_current_version(remote_version).await?;

    clear_upgrade_status();

    Ok(())
}

/// Sync a single dictionary from DHT for a specific version.
async fn sync_one(
	identity_key: &veilid_core::RecordKey,
	secret: &veilid_core::SharedSecret,
	domain: CompressionDomain,
	subkey: u32,
	version: u64,
) -> anyhow::Result<()> {
	if !compression::has_version(domain, version) {
		// read_subkey already decompresses — pass bytes directly
		let dict = sync_manager::read_subkey(
			identity_key.clone(), subkey, secret, CompressionDomain::Structured,
		).await?;
		compression::add_dict_version(domain, version, dict).await?;
		debug!("Synced {} dictionary v{} from DHT", domain.prefix(), version);
	}
	Ok(())
}
