//! Cold-start conversation hydration and failed-hydration tracking.

use anyhow::{Result, bail};
use tokio::sync::Semaphore;
use veilid_core::RecordKey;

use crate::{chat::local_store, session::epoch as session};

#[path = "hydration_heads.rs"]
pub mod heads;

pub use super::archive_backfill::{
    backfill_conversation_archives, load_archive_chain, spawn_archive_backfill,
};
pub use heads::{collect_messages, hydrate_conversation_heads, merge_messages};

/// Pulls a single conversation's full state from DHT (key ring, manifest,
/// roster, all member head pages) and saves it locally.
///
/// Persists hydrated head state before archive backfill so watcher/signal paths
/// can authenticate the conversation while archive loads are still in flight.
///
/// Used during new-device pairing and lazy on-open recovery. Failures on
/// individual conversations are non-fatal and logged.
pub async fn hydrate_conversation(
    manifest_key: RecordKey,
    manifest_key_str: &str,
    account_id: &str,
    my_identity_key: &str,
    keypair: &veilid_core::KeyPair,
    budget: &std::sync::Arc<Semaphore>,
) -> Result<local_store::LocalConversation> {
    let guard = session::SessionGuard::capture();
    let hydrated = hydrate_conversation_heads(
        manifest_key,
        manifest_key_str,
        account_id,
        my_identity_key,
        keypair,
        budget,
    )
    .await?;

    if !guard.is_current() {
        bail!("session changed during conversation hydration");
    }

    let archive_messages = super::archive_backfill::load_archive_messages(
        manifest_key_str,
        &hydrated.feed_metas,
        &hydrated.conv.conv_secret(),
        budget,
        Some(&guard),
    )
    .await?;
    if archive_messages.is_empty() {
        return Ok(hydrated.conv);
    }

    if !guard.is_current() {
        bail!("session changed during conversation hydration");
    }

    let (conv, _) = super::archive_backfill::merge_loaded_archive_messages(
        account_id,
        manifest_key_str,
        archive_messages,
        Some(guard.clone()),
    )
    .await?;
    Ok(conv)
}
