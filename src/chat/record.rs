//! Chat DHT record CRUD — SMPL conversation record operations.
//!
//! Each conversation uses a single SMPL (multi-writer) DHT record. The owner
//! gets subkeys 0–2 (manifest, roster, key ring). Each member gets 2
//! subkeys (feed meta, head message page) at offset `3 + member_index * 2`.

use std::str::FromStr;

use anyhow::{anyhow, Context, Result};
use dioxus::{logger::tracing::warn, prelude::ReadableExt};
use veilid_core::{BareMemberId, DHTSchema, DHTSchemaSMPLMember, RecordKey, SharedSecret};

use crate::{
    chat::{
        feed::ParticipantFeedMeta,
        manifest::{
            ConversationKeyRing, ConversationManifest, ConversationRoster, KeyRingEntry,
            MemberEntry, MemberRole, MemberStatus, SUBKEY_KEY_RING, SUBKEY_MANIFEST,
            SUBKEY_ROSTER,
        },
    },
    compression::codec::CompressionDomain,
    helpers::{
        automerge::reconcile_to_automerge,
        encryption::{generate_conversation_key, unwrap_conversation_key, wrap_conversation_key},
    },
    identity::context::IdentityContext,
    models::pending_operation::PendingOperation,
    veilid::{store, sync_manager},
    USER,
};

/// Owner subkey count in the SMPL schema (manifest, roster, key ring).
pub const OWNER_SUBKEY_COUNT: u16 = 3;

/// Subkeys per member (feed meta + head message page).
pub const MEMBER_SUBKEY_COUNT: u16 = 2;

/// Computes the feed meta subkey for a member at the given roster index.
#[allow(clippy::cast_possible_truncation)]
pub const fn member_feed_subkey(member_index: usize) -> u32 {
    OWNER_SUBKEY_COUNT as u32 + (member_index as u32) * MEMBER_SUBKEY_COUNT as u32
}

/// Computes the head page subkey for a member at the given roster index.
#[allow(clippy::cast_possible_truncation)]
pub const fn member_page_subkey(member_index: usize) -> u32 {
    member_feed_subkey(member_index) + 1
}

/// Writes default `ParticipantFeedMeta` to a member's feed subkey in the SMPL record.
/// Called when creating a conversation (owner writes own feed) and when accepting
/// an invite (invitee writes own feed).
pub async fn write_initial_feed_meta(
    manifest_key: RecordKey,
    keypair: veilid_core::KeyPair,
    member_index: usize,
    secret: &SharedSecret,
) -> Result<()> {
    let feed_subkey = member_feed_subkey(member_index);
    let meta = ParticipantFeedMeta::default();
    let meta_bytes = reconcile_to_automerge(None, &meta)?;

    sync_manager::with_record(manifest_key, Some(keypair), |key| {
        let meta_bytes = meta_bytes.clone();
        let secret = secret.clone();
        async move { store::store(&key, feed_subkey, &meta_bytes, &secret).await }
    })
    .await
}

/// Derives a `BareMemberId` from an identity key string.
///
/// Veilid public keys are 32 bytes = `MEMBER_ID_LENGTH`, so the raw key bytes
/// are the member ID (identity mapping, no hashing).
fn identity_to_member_id(identity_key: &str) -> Result<BareMemberId> {
    let rk = RecordKey::from_str(identity_key)
        .map_err(|e| anyhow::anyhow!("invalid identity key: {e}"))?;
    Ok(BareMemberId::new(rk.ref_value().ref_key().as_ref()))
}

/// Creates a new SMPL conversation record with two initial members.
///
/// Layout: `o_cnt=3` owner subkeys + 2 subkeys per member.
/// Writes manifest (subkey 0), roster (subkey 1), key ring (subkey 2).
/// Returns `(record_key, conversation_key)`.
pub async fn create_smpl_conversation(
    my_username: &str,
    my_identity_key: &str,
    other_username: &str,
    other_identity_key: &str,
) -> Result<(RecordKey, SharedSecret)> {
    let keypair = USER
        .read()
        .as_ref()
        .and_then(|u| u.keypair.clone())
        .context("No keypair available for conversation creation")?;

    let my_member_id = identity_to_member_id(my_identity_key)?;
    let other_member_id = identity_to_member_id(other_identity_key)?;

    let members = vec![
        DHTSchemaSMPLMember { m_key: my_member_id, m_cnt: MEMBER_SUBKEY_COUNT },
        DHTSchemaSMPLMember { m_key: other_member_id, m_cnt: MEMBER_SUBKEY_COUNT },
    ];

    let schema = DHTSchema::smpl(OWNER_SUBKEY_COUNT, members)
        .map_err(|e| anyhow::anyhow!("failed to create SMPL schema: {e}"))?;

    let key = store::create_record_with_keypair(schema, keypair.clone()).await?;

    let conv_key = generate_conversation_key().await?;

    let wrapped_owner = wrap_conversation_key(&conv_key, &keypair, my_identity_key).await?;
    let wrapped_other = wrap_conversation_key(&conv_key, &keypair, other_identity_key).await?;
    let key_ring = ConversationKeyRing {
        entries: vec![
            KeyRingEntry { identity_key: my_identity_key.to_string(), wrapped_key: wrapped_owner },
            KeyRingEntry { identity_key: other_identity_key.to_string(), wrapped_key: wrapped_other },
        ],
    };
    let key_ring_bytes = reconcile_to_automerge(None, &key_ring)?;

    let manifest = ConversationManifest::new_direct(my_identity_key, other_username);
    let manifest_bytes = reconcile_to_automerge(None, &manifest)?;

    let now = crate::helpers::async_utils::now_epoch_millis();
    let mut roster = ConversationRoster::default();
    roster.add_member(MemberEntry {
        username: my_username.to_string(),
        identity_key: my_identity_key.to_string(),
        role: MemberRole::Owner,
        status: MemberStatus::Active,
        joined_at: now,
        accepted_seq_end: 0,
    });
    roster.add_member(MemberEntry {
        username: other_username.to_string(),
        identity_key: other_identity_key.to_string(),
        role: MemberRole::Member,
        status: MemberStatus::Active,
        joined_at: now,
        accepted_seq_end: 0,
    });
    let roster_bytes = reconcile_to_automerge(None, &roster)?;

    let result: Result<()> = async {
        store::store(&key, SUBKEY_MANIFEST, &manifest_bytes, &conv_key).await?;
        store::store(&key, SUBKEY_ROSTER, &roster_bytes, &conv_key).await?;
        store::store_unencrypted(&key, SUBKEY_KEY_RING, key_ring_bytes).await
    }.await;

    store::close_record(key.clone()).await?;
    result?;

    let key_str = key.to_string();
    let mut conv = super::local_store::LocalConversation::with_conv_key(&conv_key);
    conv.key_ring = key_ring;
    super::local_store::save(&key_str, &conv).await?;

    Ok((key, conv_key))
}

/// Loads the manifest from a conversation DHT record.
pub async fn load_manifest(
    manifest_key: RecordKey,
    secret: &SharedSecret,
) -> Result<ConversationManifest> {
    let bytes = sync_manager::read_subkey(
        manifest_key, SUBKEY_MANIFEST, secret, CompressionDomain::Structured,
    )
    .await?;
    crate::helpers::automerge::from_automerge(&bytes)
}

/// Loads the roster from a conversation DHT record.
pub async fn load_roster(
    manifest_key: RecordKey,
    secret: &SharedSecret,
) -> Result<ConversationRoster> {
    let bytes = sync_manager::read_subkey(
        manifest_key, SUBKEY_ROSTER, secret, CompressionDomain::Structured,
    )
    .await?;
    crate::helpers::automerge::from_automerge(&bytes)
}

// ── Conversation sync functions ─────────────────────────────────────────

/// Resolves the conversation key from local storage, with key ring recovery.
async fn conversation_secret(
    target: &str,
    identity_key: &str,
    keypair: &veilid_core::KeyPair,
    fallback_secret: &SharedSecret,
) -> Result<SharedSecret> {
    let conv = super::local_store::load(target).await?;
    if conv.conv_key_bytes != [0u8; 32] {
        return Ok(conv.conv_secret());
    }
    if let Some(entry) = conv.key_ring.find_entry(identity_key)
        && let Ok(conv_key) = unwrap_conversation_key(&entry.wrapped_key, keypair, &conv.manifest.owner_identity_key).await
    {
        let mut updated = conv;
        updated.set_conv_key(&conv_key);
        if let Err(e) = super::local_store::save(target, &updated).await {
            warn!("Failed to re-cache conversation key: {e}");
        }
        return Ok(conv_key);
    }
    Ok(fallback_secret.clone())
}

/// Sync feed meta + head page to the conversation SMPL record.
pub async fn sync_conv_feed(op: &PendingOperation, ctx: &IdentityContext) -> Result<()> {
    let target = op
        .target_key
        .as_deref()
        .context("ConvFeedSync op missing target_key")?;

    let record_key =
        RecordKey::from_str(target).map_err(|e| anyhow!("Invalid conv target_key: {e}"))?;
    let conv = super::local_store::load(target).await?;
    let secret = if conv.conv_key_bytes == [0u8; 32] {
        conversation_secret(target, ctx.user.dht_key(), &ctx.keypair, &ctx.secret).await?
    } else {
        conv.conv_secret()
    };
    let my_key = ctx.user.dht_key();
    let member_index = conv
        .roster
        .members
        .iter()
        .position(|m| m.identity_key == my_key)
        .context("Not in roster")?;

    let feed_subkey = member_feed_subkey(member_index);
    let page_subkey = member_page_subkey(member_index);

    let meta_bytes = reconcile_to_automerge(None, &conv.my_feed_meta)?;
    let page = conv.as_message_page();
    let page_bytes = reconcile_to_automerge(None, &page)?;

    sync_manager::with_record(record_key, Some(ctx.keypair.clone()), |key| async move {
        store::store(&key, feed_subkey, &meta_bytes, &secret).await?;
        store::store(&key, page_subkey, &page_bytes, &secret).await
    })
    .await
}

/// Sync manifest to the conversation DHT record.
pub async fn sync_conv_manifest(op: &PendingOperation, ctx: &IdentityContext) -> Result<()> {
    let target = op
        .target_key
        .as_deref()
        .context("ConvManifestSync op missing target_key")?;
    let record_key =
        RecordKey::from_str(target).map_err(|e| anyhow!("Invalid manifest target_key: {e}"))?;
    let secret = conversation_secret(target, ctx.user.dht_key(), &ctx.keypair, &ctx.secret).await?;

    let conv = super::local_store::load(target).await?;
    let manifest_bytes = reconcile_to_automerge(None, &conv.manifest)?;

    sync_manager::with_record(record_key, Some(ctx.keypair.clone()), |key| async move {
        store::store(&key, SUBKEY_MANIFEST, &manifest_bytes, &secret).await
    })
    .await
}

/// Sync roster to the conversation DHT record.
pub async fn sync_conv_roster(op: &PendingOperation, ctx: &IdentityContext) -> Result<()> {
    let target = op
        .target_key
        .as_deref()
        .context("ConvRosterSync op missing target_key")?;
    let record_key =
        RecordKey::from_str(target).map_err(|e| anyhow!("Invalid roster target_key: {e}"))?;
    let secret = conversation_secret(target, ctx.user.dht_key(), &ctx.keypair, &ctx.secret).await?;

    let conv = super::local_store::load(target).await?;
    let roster_bytes = reconcile_to_automerge(None, &conv.roster)?;

    sync_manager::with_record(record_key, Some(ctx.keypair.clone()), |key| async move {
        store::store(&key, SUBKEY_ROSTER, &roster_bytes, &secret).await
    })
    .await
}

/// Sync key ring to the conversation DHT record (subkey 2, unencrypted).
pub async fn sync_conv_key_ring(op: &PendingOperation, ctx: &IdentityContext) -> Result<()> {
    let target = op
        .target_key
        .as_deref()
        .context("ConvKeyRingSync op missing target_key")?;
    let record_key =
        RecordKey::from_str(target).map_err(|e| anyhow!("Invalid key ring target_key: {e}"))?;

    let conv = super::local_store::load(target).await?;
    let key_ring_bytes = reconcile_to_automerge(None, &conv.key_ring)?;

    sync_manager::with_record(record_key, Some(ctx.keypair.clone()), |key| async move {
        store::store_unencrypted(&key, SUBKEY_KEY_RING, key_ring_bytes).await
    })
    .await
}
