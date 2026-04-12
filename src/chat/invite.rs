//! Conversation invite/join handlers.

use anyhow::{Context, Result};
use veilid_core::{RecordKey, SharedSecret};

use crate::{
    chat::{
        contact::{ChatContact, ContactList, ContactStatus},
        conversation::{ConversationEntry, ConversationIndex},
        local_store,
        manifest::{ConvSubkey, ConversationKeyRing},
        record, signal,
    },
    helpers::{
        encryption::unwrap_conversation_key, sync::automerge::from_automerge,
        sync::background_errors::report_nonfatal,
    },
    models::pending_operation::OpType,
    sync::mutate::MutationResult,
    user::ctx::UserCtx,
    veilid::{store, sync_manager},
};

/// Loads the key ring from DHT, unwraps the conversation key for this member,
/// and caches both locally. Returns the conversation secret on success.
async fn resolve_invite_secret(
    account_id: &str,
    manifest_key: &RecordKey,
    my_dht_key_str: &str,
    kp: &veilid_core::KeyPair,
    inviter_key: &RecordKey,
) -> Result<SharedSecret> {
    let key_ring_bytes = sync_manager::with_record(manifest_key.clone(), None, |key| async move {
        store::load_unencrypted(&key, ConversationKeyRing::SUBKEY, true)
            .await?
            .context("Key ring not found on manifest")
    })
    .await?;
    let key_ring: ConversationKeyRing = from_automerge(&key_ring_bytes)?;
    let entry = key_ring
        .find_entry(my_dht_key_str)
        .context("No key ring entry for this member")?;
    let inviter_key_str = inviter_key.to_string();
    let secret = unwrap_conversation_key(&entry.wrapped_key, kp, &inviter_key_str).await?;

    let manifest_key_str = manifest_key.to_string();
    let mut conv = local_store::load_for_account(account_id, &manifest_key_str).await?;
    conv.key_ring = key_ring;
    conv.set_conv_key(&secret);
    local_store::save_for_account(account_id, &manifest_key_str, &conv).await?;

    Ok(secret)
}

/// Saves local conversation/contact state after accepting an invite.
async fn save_invite_local_state(
    ctx: &UserCtx,
    manifest_key_str: &str,
    owner_username: &str,
    owner_identity_key: &str,
    title: &str,
) -> Result<()> {
    crate::sync::mutate::mutate::<ConversationIndex, ()>(ctx, |index| {
        index.add_entry(ConversationEntry::new(
            manifest_key_str,
            owner_username,
            title,
        ));
        Ok(MutationResult::modified(()))
    })
    .await?;

    crate::sync::mutate::mutate::<ContactList, ()>(ctx, |list| {
        if list.find_by_username(owner_username).is_none() {
            let mut contact = ChatContact::new(owner_username, owner_identity_key, owner_username);
            contact.conversation_record_key = manifest_key_str.to_string();
            contact.status = ContactStatus::Active;
            list.add_contact(contact);
            Ok(MutationResult::modified(()))
        } else {
            Ok(MutationResult::unchanged(()))
        }
    })
    .await?;

    Ok(())
}

pub async fn handle_conversation_invite(
    manifest_key: RecordKey,
    manifest_key_str: &str,
    inviter_key: RecordKey,
) -> Result<()> {
    let Some(ctx) = UserCtx::try_current() else {
        return Ok(());
    };
    if !ctx.has_identity() {
        return Ok(());
    }
    let Some(kp) = ctx.keypair.as_ref() else {
        return Ok(());
    };

    let secret = resolve_invite_secret(
        &ctx.account_id,
        &manifest_key,
        &ctx.dht_key,
        kp,
        &inviter_key,
    )
    .await?;

    let manifest = record::load_manifest(manifest_key.clone(), &secret).await?;
    let roster = record::load_roster(manifest_key.clone(), &secret).await?;

    let Some(member_index) = roster
        .members
        .iter()
        .position(|m| m.identity_key == *ctx.dht_key)
    else {
        return Ok(());
    };

    // Save manifest, roster, and default feed meta locally FIRST.
    // The ConvFeedSync enqueue below handles DHT write via the queue.
    {
        let mut conv = local_store::load_for_account(&ctx.account_id, manifest_key_str).await?;
        conv.manifest = manifest.clone();
        conv.roster = roster.clone();
        conv.my_feed_meta = crate::chat::feed::ParticipantFeedMeta::default();
        local_store::save_for_account(&ctx.account_id, manifest_key_str, &conv).await?;
    }

    let owner_username = roster
        .members
        .iter()
        .find(|m| m.identity_key == manifest.owner_identity_key)
        .map_or("Unknown", |m| m.username.as_str());

    save_invite_local_state(
        &ctx,
        manifest_key_str,
        owner_username,
        &manifest.owner_identity_key,
        &manifest.title,
    )
    .await?;

    if let Err(e) = ctx
        .enqueue_for_target(OpType::ConvFeedSync, manifest_key_str)
        .await
    {
        report_nonfatal(
            "chat.invite",
            "Failed to enqueue ConvFeedSync after invite",
            e,
        );
    }

    let my_feed_subkey = record::member_feed_subkey(member_index);
    for member in &roster.members {
        if member.identity_key == *ctx.dht_key {
            continue;
        }
        signal::send_signal(
            &member.identity_key,
            &signal::PeerSignal::NewData {
                conv_key: manifest_key.clone(),
                member_subkey: my_feed_subkey,
            },
        )
        .await;
    }
    Ok(())
}
