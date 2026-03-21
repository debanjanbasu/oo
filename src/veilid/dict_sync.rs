//! Dictionary synchronization across devices via DHT.

use dioxus::logger::tracing::{info, warn};

use super::{
	compression::{self, CompressionDomain},
	sync_manager,
};
use crate::models::sync::SyncPointers;

/// DHT subkey for dictionary metadata in identity record.
pub const SUBKEY_DICT_META: u32 = 5;

/// DHT subkey for chat dictionary blob.
pub const SUBKEY_CHAT_DICT: u32 = 6;

/// DHT subkey for structured dictionary blob.
pub const SUBKEY_STRUCT_DICT: u32 = 7;

// ── Publishing ───────────────────────────────────────────────────────────────

/// Publish current dictionary version to identity record.
///
/// Called after training a new dictionary. Other devices will
/// pick up the change via DHT watcher and sync the new dictionary.
pub async fn publish_dict_version(
    identity_key: veilid_core::RecordKey,
    keypair: veilid_core::KeyPair,
    secret: &veilid_core::SharedSecret,
) -> anyhow::Result<()> {
    let version = compression::current_version();

    // Read current pointers
    let pointers: SyncPointers = sync_manager::read_subkey(identity_key.clone(), SUBKEY_DICT_META, secret)
        .await
        .map(|bytes| {
            crate::helpers::automerge::from_automerge(&bytes).unwrap_or_default()
        })
        .unwrap_or_default();

    // Update dict version
    let mut updated = pointers;
    updated.dict_version = version;

    // Write back
    let bytes = crate::helpers::automerge::reconcile_to_automerge(None, &updated)?;
    sync_manager::write_subkey(identity_key, Some(keypair), SUBKEY_DICT_META, &bytes, secret).await?;

    info!("Published dictionary version {} to DHT", version);

    Ok(())
}

/// Publish dictionary blobs to DHT for other devices to fetch.
pub async fn publish_dict_blobs(
    identity_key: veilid_core::RecordKey,
    keypair: veilid_core::KeyPair,
    secret: &veilid_core::SharedSecret,
) -> anyhow::Result<()> {
    let version = compression::current_version();

    // Get dictionary bytes
    let Some(chat_dict) = compression::get_dict_bytes(CompressionDomain::Chat, version) else {
        anyhow::bail!("chat dictionary v{version} not found");
    };
    let Some(struct_dict) = compression::get_dict_bytes(CompressionDomain::Structured, version) else {
        anyhow::bail!("structured dictionary v{version} not found");
    };

	// Compress dictionaries (they're already optimized, but we compress for storage)
	let chat_compressed = compression::compress(&chat_dict, CompressionDomain::Chat)?;
	let struct_compressed = compression::compress(&struct_dict, CompressionDomain::Structured)?;

    // Write to DHT
    sync_manager::write_subkey(identity_key.clone(), Some(keypair.clone()), SUBKEY_CHAT_DICT, &chat_compressed, secret).await?;
    sync_manager::write_subkey(identity_key, Some(keypair), SUBKEY_STRUCT_DICT, &struct_compressed, secret).await?;

    info!("Published dictionary blobs v{} to DHT ({} + {} bytes)", version, chat_compressed.len(), struct_compressed.len());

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
    // Read remote dict version
    let Ok(bytes) = sync_manager::read_subkey(identity_key.clone(), SUBKEY_DICT_META, secret).await else {
        return Ok(());
    };

    let remote_pointers: SyncPointers = crate::helpers::automerge::from_automerge(&bytes)?;
    let remote_version = remote_pointers.dict_version;
    let local_version = compression::current_version();

    if remote_version <= local_version {
        // We're up to date
        return Ok(());
    }

    info!(
        "Remote dictionary v{} > local v{}, syncing...",
        remote_version, local_version
    );

    // Fetch dictionaries from DHT
    sync_dictionaries(identity_key, secret, remote_version).await
}

/// Sync dictionaries from DHT for a specific version.
async fn sync_dictionaries(
    identity_key: veilid_core::RecordKey,
    secret: &veilid_core::SharedSecret,
    version: u64,
) -> anyhow::Result<()> {
	// Fetch chat dictionary
	if !compression::has_version(CompressionDomain::Chat, version) {
		let chat_compressed = sync_manager::read_subkey(identity_key.clone(), SUBKEY_CHAT_DICT, secret).await?;
		let chat_dict = compression::decompress(&chat_compressed, CompressionDomain::Chat)?;

		compression::add_dict_version(CompressionDomain::Chat, version, chat_dict)?;
		info!("Synced chat dictionary v{} from DHT", version);
	}

	// Fetch structured dictionary
	if !compression::has_version(CompressionDomain::Structured, version) {
		let struct_compressed = sync_manager::read_subkey(identity_key, SUBKEY_STRUCT_DICT, secret).await?;
		let struct_dict = compression::decompress(&struct_compressed, CompressionDomain::Structured)?;

		compression::add_dict_version(CompressionDomain::Structured, version, struct_dict)?;
		info!("Synced structured dictionary v{} from DHT", version);
	}

    // Update current version
    compression::set_current_version(version)?;

    Ok(())
}

// ── Chat Partner Sync ────────────────────────────────────────────────────────

/// Dictionary info included in conversation metadata for chat partners.
#[derive(Debug, Clone)]
pub struct DictInfo {
    pub version: u64,
    pub chat_dict_hash: String,
    pub structured_dict_hash: String,
}

/// Get dictionary info for sharing with chat partners.
pub fn get_dict_info() -> DictInfo {
    use std::hash::{Hash, Hasher, DefaultHasher};

    let version = compression::current_version();

    let chat_dict = compression::get_dict_bytes(CompressionDomain::Chat, version);
    let struct_dict = compression::get_dict_bytes(CompressionDomain::Structured, version);

    let chat_hash = chat_dict.map(|d| {
        let mut hasher = DefaultHasher::new();
        d.hash(&mut hasher);
        format!("{:016x}", hasher.finish())
    }).unwrap_or_default();

    let struct_hash = struct_dict.map(|d| {
        let mut hasher = DefaultHasher::new();
        d.hash(&mut hasher);
        format!("{:016x}", hasher.finish())
    }).unwrap_or_default();

    DictInfo {
        version,
        chat_dict_hash: chat_hash,
        structured_dict_hash: struct_hash,
    }
}

/// Share dictionary with a chat partner.
///
/// Stores dictionary in the conversation record for the partner to fetch.
#[allow(clippy::needless_pass_by_value)]
pub fn share_with_partner(
    _conversation_key: veilid_core::RecordKey,
    _keypair: veilid_core::KeyPair,
    _secret: &veilid_core::SharedSecret,
    partner_needs_version: u64,
) {
    let current = compression::current_version();

    if partner_needs_version > current {
        warn!(
            "Partner has newer dictionary v{}, we have v{}",
            partner_needs_version, current
        );
        return;
    }

    info!(
        "Partner needs dictionary v{}, we have v{} (available via identity)",
        partner_needs_version, current
    );
}

// ── Request Dictionary from Peer ─────────────────────────────────────────────

/// Request a missing dictionary version from a peer.
///
/// When we receive data compressed with an unknown version,
/// we need to request that dictionary from the sender.
pub async fn request_missing_dict(
    peer_identity_key: &str,
    version: u64,
    secret: &veilid_core::SharedSecret,
) -> anyhow::Result<()> {
    info!(
        "Requesting dictionary v{} from peer {}",
        version, peer_identity_key
    );

    // Parse peer's identity key
    let Ok(record_key) = veilid_core::RecordKey::try_from(peer_identity_key) else {
        anyhow::bail!("invalid peer identity key");
    };

    // Open and read dictionary blobs
    sync_dictionaries(record_key, secret, version).await
}
