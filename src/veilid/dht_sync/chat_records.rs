//! Chat DHT record CRUD — manifest, roster, and participant feed operations.

use crate::{
    helpers::automerge::{from_automerge, reconcile_to_automerge},
    models::chat::{
        feed::{ParticipantFeedMeta, FEED_EXPECTED_SUBKEYS, SUBKEY_FEED_META},
        manifest::{
            ConversationManifest, ConversationRoster, MemberEntry, MemberRole, MemberStatus,
            MANIFEST_EXPECTED_SUBKEYS, SUBKEY_MANIFEST, SUBKEY_ROSTER,
        },
    },
    compression::codec::CompressionDomain,
    veilid::{dht_store, sync_manager, core::get_veilid_api},
    USER,
};

use super::identity::write_initial;

use anyhow::{Context, Result};
use dioxus::prelude::ReadableExt;
use veilid_core::{DHTSchema, KeyPair, RecordKey, SharedSecret};

/// Creates a new manifest DHT record (DFLT(4)) for a conversation.
///
/// Writes the initial manifest (subkey 0) and roster (subkey 1).
/// Both participants are added to the roster — the creator as `Owner/Active`
/// and the other user as `Member/Active`.
pub async fn create_manifest_record(
    my_username: &str,
    my_identity_key: &str,
    other_username: &str,
    other_identity_key: &str,
    secret: &SharedSecret,
) -> Result<RecordKey> {
    let keypair = USER
        .read()
        .as_ref()
        .and_then(|u| u.keypair.clone())
        .context("No keypair available for manifest creation")?;

    let key = dht_store::create_record_with_keypair(
        DHTSchema::dflt(MANIFEST_EXPECTED_SUBKEYS)?,
        keypair,
    )
    .await?;

    let manifest = ConversationManifest::new_direct(my_identity_key, other_username);
    let manifest_bytes = reconcile_to_automerge(None, &manifest)?;
    dht_store::store(&key, SUBKEY_MANIFEST, &manifest_bytes, secret, CompressionDomain::Chat).await?;

    let now = crate::helpers::async_utils::now_epoch_millis();
    let mut roster = ConversationRoster::default();
    roster.add_member(MemberEntry {
        username: my_username.to_string(),
        identity_key: my_identity_key.to_string(),
        feed_key: String::new(),
        role: MemberRole::Owner,
        status: MemberStatus::Active,
        joined_at: now,
        accepted_seq_end: 0,
    });
    roster.add_member(MemberEntry {
        username: other_username.to_string(),
        identity_key: other_identity_key.to_string(),
        feed_key: String::new(),
        role: MemberRole::Member,
        status: MemberStatus::Active,
        joined_at: now,
        accepted_seq_end: 0,
    });
    let roster_bytes = reconcile_to_automerge(None, &roster)?;
    dht_store::store(&key, SUBKEY_ROSTER, &roster_bytes, secret, CompressionDomain::Chat).await?;

    get_veilid_api().await?.routing_context()?.close_dht_record(key.clone()).await?;

    Ok(key)
}

/// Creates a new participant feed DHT record (DFLT(2)) for a member.
///
/// Uses the caller's identity keypair so future writes are authorized.
/// Returns the feed record key.
pub async fn create_participant_feed(
    keypair: &KeyPair,
    secret: &SharedSecret,
) -> Result<RecordKey> {
    let key = dht_store::create_record_with_keypair(
        DHTSchema::dflt(FEED_EXPECTED_SUBKEYS)?,
        keypair.clone(),
    )
    .await?;

    write_initial(&key, SUBKEY_FEED_META, &ParticipantFeedMeta::default(), secret, CompressionDomain::Chat).await?;

    get_veilid_api().await?.routing_context()?.close_dht_record(key.clone()).await?;

    Ok(key)
}

/// Updates a member's `feed_key` in the manifest roster.
///
/// The caller must have write access to the manifest record (i.e. be the owner).
pub async fn update_roster_feed_key(
    manifest_key: RecordKey,
    keypair: Option<KeyPair>,
    secret: &SharedSecret,
    username: &str,
    feed_key: &str,
) -> Result<()> {
    sync_manager::with_record(manifest_key, keypair, |key| async move {
        let existing = dht_store::load_opt(
            &key, SUBKEY_ROSTER, secret, false, CompressionDomain::Chat,
        )
        .await?;
        let mut roster: ConversationRoster = match &existing {
            Some(bytes) => from_automerge(bytes)?,
            None => return Err(anyhow::anyhow!("Roster not found")),
        };

        let member = roster
            .find_member_mut(username)
            .context("Member not found in roster")?;
        member.feed_key = feed_key.to_string();
        roster.last_updated = crate::helpers::async_utils::now_epoch_millis();

        let bytes = reconcile_to_automerge(existing.as_deref(), &roster)?;
        dht_store::store(&key, SUBKEY_ROSTER, &bytes, secret, CompressionDomain::Chat).await
    })
    .await
}

/// Loads the manifest from a DHT record.
pub async fn load_manifest(
    manifest_key: RecordKey,
    secret: &SharedSecret,
) -> Result<ConversationManifest> {
    let bytes = sync_manager::read_subkey(
        manifest_key, SUBKEY_MANIFEST, secret, CompressionDomain::Chat,
    )
    .await?;
    from_automerge(&bytes)
}

/// Loads the roster from a DHT record.
pub async fn load_roster(
    manifest_key: RecordKey,
    secret: &SharedSecret,
) -> Result<ConversationRoster> {
    let bytes = sync_manager::read_subkey(
        manifest_key, SUBKEY_ROSTER, secret, CompressionDomain::Chat,
    )
    .await?;
    from_automerge(&bytes)
}

/// Loads participant feed metadata from a feed DHT record.
pub async fn load_feed_meta(
    feed_key: RecordKey,
    secret: &SharedSecret,
) -> Result<ParticipantFeedMeta> {
    let bytes = sync_manager::read_subkey(
        feed_key, SUBKEY_FEED_META, secret, CompressionDomain::Chat,
    )
    .await?;
    from_automerge(&bytes)
}

/// Writes participant feed metadata to a feed DHT record.
pub async fn write_feed_meta(
    feed_key: RecordKey,
    keypair: Option<KeyPair>,
    secret: &SharedSecret,
    meta: &ParticipantFeedMeta,
) -> Result<()> {
    sync_manager::with_record(feed_key, keypair, |key| async move {
        let existing = dht_store::load_opt(
            &key, SUBKEY_FEED_META, secret, false, CompressionDomain::Chat,
        )
        .await?;
        let bytes = reconcile_to_automerge(existing.as_deref(), meta)?;
        dht_store::store(&key, SUBKEY_FEED_META, &bytes, secret, CompressionDomain::Chat).await
    })
    .await
}
