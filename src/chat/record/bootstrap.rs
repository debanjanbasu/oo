//! Local conversation construction and DHT bootstrap.

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use dioxus::logger::tracing::warn;
use dioxus::prelude::ReadableExt;
use veilid_core::{DHTSchema, DHTSchemaSMPLMember, bytes::Bytes};

use crate::{
    USER,
    chat::{
        feed::ParticipantFeedMeta,
        manifest::{
            ConvSubkey, ConversationKeyRing, ConversationManifest, ConversationRoster,
            KeyRingEntry, MemberEntry, MemberRole, MemberStatus,
        },
    },
    helpers::{
        async_utils::now_epoch_millis,
        encryption::{generate_conversation_key, wrap_conversation_key},
    },
    storage::{
        automerge::reconcile_to_automerge,
        background_errors::report_nonfatal,
    },
    models::pending_operation::PendingOperation,
    sync::pending_ops,
    user::identity_context::IdentityContext,
    veilid::core::parse_record_key,
    veilid::{store, sync_manager},
};

use super::{identity_to_member_id, member_feed_subkey, MEMBER_SUBKEY_COUNT, OWNER_SUBKEY_COUNT};

/// Builds all local conversation state (key ring, manifest, roster) without
/// any DHT calls. The caller is responsible for persisting the returned
/// `LocalConversation` and later bootstrapping the DHT record.
pub async fn build_local_conversation(
    my_username: &str,
    my_identity_key: &str,
    other_username: &str,
    other_identity_key: &str,
) -> Result<super::super::storage::LocalConversation> {
    let keypair = USER
        .read()
        .as_ref()
        .and_then(|u| u.runtime.keypair.clone())
        .context("No keypair available for conversation creation")?;

    let conv_key = generate_conversation_key().await?;

    let key_ring = ConversationKeyRing {
        entries: BTreeMap::from([
            (
                my_identity_key.to_owned(),
                KeyRingEntry {
                    identity_key: my_identity_key.to_owned(),
                    wrapped_key: wrap_conversation_key(&conv_key, &keypair, my_identity_key)
                        .await?,
                },
            ),
            (
                other_identity_key.to_owned(),
                KeyRingEntry {
                    identity_key: other_identity_key.to_owned(),
                    wrapped_key: wrap_conversation_key(&conv_key, &keypair, other_identity_key)
                        .await?,
                },
            ),
        ]),
        owner_identity_key: my_identity_key.to_owned(),
    };

    let manifest = ConversationManifest::new_direct(my_identity_key, other_username);

    let now = now_epoch_millis();
    let mut roster = ConversationRoster::default();
    roster.add_member(MemberEntry {
        username: my_username.to_owned(),
        identity_key: my_identity_key.to_owned(),
        role: MemberRole::Owner,
        status: MemberStatus::Active,
        joined_at: now,
        accepted_seq_end: 0,
    });
    roster.add_member(MemberEntry {
        username: other_username.to_owned(),
        identity_key: other_identity_key.to_owned(),
        role: MemberRole::Member,
        status: MemberStatus::Active,
        joined_at: now,
        accepted_seq_end: 0,
    });

    let mut conv = super::super::storage::LocalConversation::with_conv_key(&conv_key);
    conv.manifest = manifest;
    conv.roster = roster;
    conv.key_ring = key_ring;
    conv.my_feed_meta = ParticipantFeedMeta::default();

    Ok(conv)
}

/// Creates the SMPL DHT record and writes initial subkeys for a conversation
/// that was previously built locally via [`build_local_conversation`].
///
/// Idempotent: if `op.payload` already contains a record key from a prior
/// attempt, the existing DHT record is reused instead of creating a new one.
///
/// Returns the final manifest record key string so the caller (queue handler
/// in `chat_helpers`) can update `ConversationIndex` and `ContactList`.
pub async fn bootstrap_conversation_dht(
    op: &PendingOperation,
    ctx: &IdentityContext,
) -> Result<String> {
    let provisional_key = op
        .target_key
        .as_deref()
        .context("ConvRecordCreate op missing target_key (provisional key)")?;

    let account_id = ctx.user.account_id();
    let conv = super::super::storage::load_for_account(account_id, provisional_key).await?;
    let conv_key = conv.conv_secret();

    // Idempotent: reuse DHT record key from a prior attempt stored in payload.
    let manifest_key = if op.payload.is_empty() {
        let members: Vec<DHTSchemaSMPLMember> = conv
            .roster
            .members
            .iter()
            .map(|m| {
                Ok(DHTSchemaSMPLMember {
                    m_key: identity_to_member_id(&m.identity_key)?,
                    m_cnt: MEMBER_SUBKEY_COUNT,
                })
            })
            .collect::<Result<_>>()?;

        let schema = DHTSchema::smpl(OWNER_SUBKEY_COUNT, members)
            .map_err(|e| anyhow::anyhow!("failed to create SMPL schema: {e}"))?;

        let key = store::create_record_with_keypair(schema, ctx.keypair.clone()).await?;

        // Persist the created key into the op so retries are idempotent.
        let mut updated_op = op.clone();
        updated_op.payload = Bytes::copy_from_slice(key.to_string().as_bytes());
        if let Err(e) = pending_ops::update_op(updated_op).await {
            report_nonfatal(
                "chat.record",
                "Failed to persist DHT key into ConvRecordCreate op payload",
                e,
            );
        }

        // Close the freshly created record — with_record below will re-open it.
        if let Err(e) = store::close_record(key.clone()).await {
            warn!("Failed to close newly created SMPL record: {e}");
        }

        key
    } else {
        let key_str = std::str::from_utf8(&op.payload)
            .context("ConvRecordCreate op payload is not valid UTF-8")?;
        parse_record_key(key_str)
            .map_err(|e| anyhow::anyhow!("ConvRecordCreate op payload is not a valid key: {e}"))?
    };

    // Write manifest, roster, key ring, and initial feed meta to DHT.
    let manifest_bytes = reconcile_to_automerge(None, &conv.manifest)?;
    let roster_bytes = reconcile_to_automerge(None, &conv.roster)?;
    let key_ring_bytes = reconcile_to_automerge(None, &conv.key_ring)?;
    let feed_meta = ParticipantFeedMeta::default();
    let feed_meta_bytes = reconcile_to_automerge(None, &feed_meta)?;
    let feed_subkey = member_feed_subkey(0);

    let final_key = manifest_key.to_string();
    sync_manager::with_record(manifest_key, Some(ctx.keypair.clone()), |key| {
        let manifest_bytes = manifest_bytes.clone();
        let roster_bytes = roster_bytes.clone();
        let key_ring_bytes = key_ring_bytes.clone();
        let feed_meta_bytes = feed_meta_bytes.clone();
        let conv_key = conv_key.clone();
        async move {
            store::store(
                &key,
                ConversationManifest::SUBKEY,
                &manifest_bytes,
                &conv_key,
            )
            .await?;
            store::store(&key, ConversationRoster::SUBKEY, &roster_bytes, &conv_key).await?;
            store::store_unencrypted(&key, ConversationKeyRing::SUBKEY, key_ring_bytes).await?;
            store::store(&key, feed_subkey, &feed_meta_bytes, &conv_key).await
        }
    })
    .await?;

    // Save conversation locally under the final DHT key.
    super::super::storage::save_for_account(account_id, &final_key, &conv).await?;

    // Best-effort delete the provisional local row.
    if let Err(e) = super::super::storage::delete_for_account(account_id, provisional_key).await {
        warn!("Failed to delete provisional conversation row {provisional_key}: {e}");
    }

    Ok(final_key)
}
