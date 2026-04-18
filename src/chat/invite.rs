//! Conversation invite/join handlers.

use anyhow::{Context, Result};
use dioxus::logger::tracing::info;
use dioxus::prelude::*;
use veilid_core::{RecordKey, SharedSecret};

use crate::{
    chat::{
        contact::{ChatContact, ContactList, ContactStatus},
        conversation::{ConversationEntry, ConversationIndex},
        local_store,
        manifest::{ConvSubkey, ConversationKeyRing},
        record, signal,
    },
    helpers::{async_utils::now_epoch_millis, encryption::unwrap_conversation_key},
    models::pending_operation::OpType,
    session::epoch as session,
    storage::{
        automerge::from_automerge, background_errors::report_nonfatal, store_trait::load_local,
    },
    sync::mutate::MutationResult,
    user::ctx::UserCtx,
    veilid::{core::parse_record_key, store, sync_manager},
};

/// A conversation invite from an unknown sender, awaiting user consent.
#[derive(Debug, Clone)]
pub struct PendingInvite {
    pub manifest_key: RecordKey,
    pub manifest_key_str: String,
    pub inviter_key: RecordKey,
    pub received_at: u64,
}

/// Pending invites from unknown senders, awaiting user accept/reject.
pub static PENDING_INVITES: GlobalSignal<Vec<PendingInvite>> = Signal::global(Vec::new);

pub fn clear_pending_invites() {
    PENDING_INVITES.write().clear();
}

/// Loads the key ring from DHT, unwraps the conversation key for this member,
/// and caches both locally. Returns the conversation secret on success.
async fn resolve_invite_secret(
    account_id: &str,
    manifest_key: &RecordKey,
    my_dht_key_str: &str,
    kp: &veilid_core::KeyPair,
    inviter_key: &RecordKey,
) -> Result<SharedSecret> {
    let guard = session::SessionGuard::capture();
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

    if !guard.is_current() {
        return Ok(secret);
    }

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

/// Checks whether `inviter_dht_key` is a known (active or pending) contact.
async fn is_known_contact(ctx: &UserCtx, inviter_dht_key: &str) -> bool {
    let contacts: ContactList = match load_local(ctx.storage_key()).await {
        Ok(c) => c,
        Err(_) => return false,
    };
    contacts.find_by_dht_key(inviter_dht_key).is_some()
}

pub async fn handle_conversation_invite(
    manifest_key: RecordKey,
    manifest_key_str: &str,
    inviter_key: RecordKey,
) -> Result<()> {
    let Some(ctx) = UserCtx::try_current() else {
        return Ok(());
    };
    if !ctx.has_identity() || ctx.keypair.is_none() {
        return Ok(());
    }

    let guard = session::SessionGuard::capture();
    let inviter_key_str = inviter_key.to_string();

    // Gate unknown senders — known contacts auto-accept.
    if !is_known_contact(&ctx, &inviter_key_str).await {
        if !guard.is_current() {
            return Ok(());
        }
        info!("Invite from unknown sender {inviter_key_str} queued as pending");
        PENDING_INVITES.with_mut(|invites| {
            if !invites
                .iter()
                .any(|p| p.manifest_key_str == *manifest_key_str)
            {
                invites.push(PendingInvite {
                    manifest_key,
                    manifest_key_str: manifest_key_str.to_string(),
                    inviter_key,
                    received_at: now_epoch_millis(),
                });
            }
        });
        return Ok(());
    }

    if !guard.is_current() {
        return Ok(());
    }

    process_invite(ctx, manifest_key, manifest_key_str, inviter_key).await
}

/// Accepts a pending invite by manifest key. Safer than index-based access
/// when the invite list can mutate between renders.
pub async fn accept_pending_invite_by_key(manifest_key_str: &str) -> Result<()> {
    let invite = PENDING_INVITES.with_mut(|invites| {
        invites
            .iter()
            .position(|p| p.manifest_key_str == *manifest_key_str)
            .map(|i| invites.remove(i))
    });
    let Some(invite) = invite else {
        anyhow::bail!("Pending invite not found for key {manifest_key_str}");
    };
    let Some(ctx) = UserCtx::try_current() else {
        return Ok(());
    };
    process_invite(
        ctx,
        invite.manifest_key,
        &invite.manifest_key_str,
        invite.inviter_key,
    )
    .await
}

/// Rejects (dismisses) a pending invite by manifest key.
pub fn reject_pending_invite_by_key(manifest_key_str: &str) {
    PENDING_INVITES.with_mut(|invites| {
        invites.retain(|p| p.manifest_key_str != *manifest_key_str);
    });
}

/// Core invite processing — resolves key, hydrates conversation, signals peers.
async fn process_invite(
    ctx: UserCtx,
    manifest_key: RecordKey,
    manifest_key_str: &str,
    inviter_key: RecordKey,
) -> Result<()> {
    let Some(kp) = ctx.keypair.as_ref() else {
        return Ok(());
    };

    let guard = session::SessionGuard::capture();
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

    if !guard.is_current() {
        return Ok(());
    }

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

    if !guard.is_current() {
        return Ok(());
    }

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

    if !guard.is_current() {
        return Ok(());
    }

    let Some(sender_identity) = parse_record_key(&ctx.dht_key).ok() else {
        return Ok(());
    };
    let my_feed_subkey = record::member_feed_subkey(member_index);
    for member in &roster.members {
        if member.identity_key == *ctx.dht_key {
            continue;
        }
        signal::send_signal(
            &member.identity_key,
            &signal::PeerSignal::NewData {
                conv_key: manifest_key.clone(),
                sender_identity: Some(sender_identity.clone()),
                member_subkey: my_feed_subkey,
                proof: None,
            },
        )
        .await;
    }
    Ok(())
}
