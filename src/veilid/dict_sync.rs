//! Dictionary synchronization across devices via DHT.
//!
//! Dictionary blobs are compressed with plain zstd (no dictionary) to avoid
//! circular dependencies — any device can decompress received dict blobs
//! without already having that dictionary version.

use dioxus::logger::tracing::debug;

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

/// Publish dictionary version metadata and blob data to DHT atomically.
///
/// Writes both the version pointer (subkey 5) and dictionary blobs
/// (subkeys 6-7). Both blobs are compressed with plain zstd so receiving
/// devices can decompress without prior knowledge.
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

    // Compress with plain zstd (no dictionary — avoids circular dependency)
    let chat_compressed = compression::compress(chat_dict, None).await?;
    let struct_compressed = compression::compress(struct_dict, None).await?;

    sync_manager::write_subkey(
        identity_key.clone(), Some(keypair.clone()), SUBKEY_CHAT_DICT,
        &chat_compressed, secret, CompressionDomain::Structured,
    ).await?;
    sync_manager::write_subkey(
        identity_key, Some(keypair), SUBKEY_STRUCT_DICT,
        &struct_compressed, secret, CompressionDomain::Structured,
    ).await?;

    debug!("Published dictionary v{} to DHT ({} + {} bytes)",
        version, chat_compressed.len(), struct_compressed.len());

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

    debug!("Remote dictionary v{} > local v{}, syncing...", remote_version, local_version);

    sync_one(&identity_key, secret, CompressionDomain::Chat, SUBKEY_CHAT_DICT, remote_version).await?;
    sync_one(&identity_key, secret, CompressionDomain::Structured, SUBKEY_STRUCT_DICT, remote_version).await?;
    compression::set_current_version(remote_version).await?;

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
        let compressed = sync_manager::read_subkey(
            identity_key.clone(), subkey, secret, CompressionDomain::Structured,
        ).await?;
        let dict = compression::decompress(compressed, None).await?;
        compression::add_dict_version(domain, version, dict.to_vec()).await?;
        debug!("Synced {} dictionary v{} from DHT", domain.prefix(), version);
    }
    Ok(())
}
