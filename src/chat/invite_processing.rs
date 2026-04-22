use std::sync::Arc;

use anyhow::{Context, Result};
use tokio::sync::Semaphore;
use veilid_core::RecordKey;

use crate::{
    chat::{
        contact::{ChatContact, ContactList, ContactStatus},
        conversation::{self, ConversationEntry, ConversationIndex},
        record::{
            self,
            hydration::{hydrate_conversation_heads, spawn_archive_backfill},
        },
        signal,
    },
    helpers::async_utils::now_epoch_millis,
    models::pending_operation::{OpType, PendingOperation},
    session::epoch as session,
    storage::store_trait::load_local,
    sync::mutate::MutationResult,
    user::ctx::UserCtx,
    veilid::core::parse_record_key,
};

/// Result of processing an invite. Stale-session attempts keep the durable
/// pending invite so the next authenticated session can retry safely.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum InviteProcessOutcome {
    Accepted,
    Preserved,
}

/// Saves local conversation/contact state after accepting an invite.
async fn save_invite_local_state(
    ctx: &UserCtx,
    manifest_key_str: &str,
    owner_username: &str,
    owner_identity_key: &str,
    title: &str,
) -> Result<()> {
    let entry_changed = crate::sync::mutate::mutate::<ConversationIndex, bool>(ctx, |index| {
        if let Some(entry) = index.conversations.get_mut(manifest_key_str) {
            let contact_changed = if entry.contact_username == owner_username {
                false
            } else {
                owner_username.clone_into(&mut entry.contact_username);
                true
            };
            let title_changed = if entry.title == title {
                false
            } else {
                title.clone_into(&mut entry.title);
                true
            };
            if contact_changed || title_changed {
                index.last_updated = now_epoch_millis();
                return Ok(MutationResult::modified(true));
            }
            return Ok(MutationResult::unchanged(false));
        }

        index.add_entry(ConversationEntry::new(
            manifest_key_str,
            owner_username,
            title,
        ));
        Ok(MutationResult::modified(true))
    })
    .await?;

    let contact_changed = crate::sync::mutate::mutate::<ContactList, bool>(ctx, |list| {
        let now = now_epoch_millis();
        if let Some(contact) = list.contacts.values_mut().find(|contact| {
            contact.dht_key == owner_identity_key || contact.username == owner_username
        }) {
            let key_changed = if contact.conversation_record_key == manifest_key_str {
                false
            } else {
                manifest_key_str.clone_into(&mut contact.conversation_record_key);
                true
            };
            let status_changed = if contact.status == ContactStatus::Active {
                false
            } else {
                contact.status = ContactStatus::Active;
                true
            };
            if key_changed || status_changed {
                contact.updated_at = now;
                list.last_updated = now;
                return Ok(MutationResult::modified(true));
            }
            return Ok(MutationResult::unchanged(false));
        }

        let mut contact = ChatContact::new(owner_username, owner_identity_key, owner_username);
        contact.conversation_record_key = manifest_key_str.to_string();
        contact.status = ContactStatus::Active;
        list.add_contact(contact);
        Ok(MutationResult::modified(true))
    })
    .await?;

    if entry_changed || contact_changed {
        conversation::bump_conversation_list_version();
    }

    Ok(())
}

/// Checks whether `inviter_dht_key` is a known (active or pending) contact.
pub(super) async fn is_known_contact(ctx: &UserCtx, inviter_dht_key: &str) -> bool {
    let contacts: ContactList = match load_local(ctx.storage_key()).await {
        Ok(c) => c,
        Err(_) => return false,
    };
    contacts.find_by_dht_key(inviter_dht_key).is_some()
}

pub(super) async fn send_invite_ack_for_ctx(
    ctx: &UserCtx,
    manifest_key: &RecordKey,
    target_key: &RecordKey,
) {
    let Some(keypair) = ctx.keypair.as_ref() else {
        return;
    };
    let Ok(sender_key) = parse_record_key(ctx.dht_key.as_ref()) else {
        return;
    };
    let signal = signal::PeerSignal::ConversationInviteAck {
        manifest_key: manifest_key.clone(),
        inviter_key: target_key.clone(),
        invitee_key: sender_key.clone(),
        proof: None,
    };
    let target_key_str = target_key.to_string();
    signal::send_signal_as(&target_key_str, &signal, &sender_key, keypair).await;
}

pub(super) fn matches_outbound_invite_retry(
    op: &PendingOperation,
    manifest_key: &RecordKey,
    owner_key: &RecordKey,
    invitee_key_str: &str,
) -> bool {
    if op.op_type != OpType::ConvInviteSignal || op.target_key.as_deref() != Some(invitee_key_str) {
        return false;
    }
    match signal::PeerSignal::from_bytes(&op.payload) {
        Ok(signal::PeerSignal::ConversationInvite {
            manifest_key: candidate_manifest,
            inviter_key: candidate_inviter,
            ..
        }) => candidate_manifest == *manifest_key && candidate_inviter == *owner_key,
        _ => false,
    }
}

/// Core invite processing — resolves key, hydrates conversation, signals peers.
pub(super) async fn process_invite(
    ctx: UserCtx,
    manifest_key: RecordKey,
    manifest_key_str: &str,
) -> Result<InviteProcessOutcome> {
    let kp = ctx
        .keypair
        .as_ref()
        .context("No keypair for invite processing")?;
    let guard = session::SessionGuard::capture();
    let budget = Arc::new(Semaphore::new(crate::config::chat::MAX_HYDRATE_CONCURRENCY));
    let hydrated = hydrate_conversation_heads(
        manifest_key.clone(),
        manifest_key_str,
        &ctx.account_id,
        &ctx.dht_key,
        kp,
        &budget,
    )
    .await?;

    if !guard.is_current() {
        return Ok(InviteProcessOutcome::Preserved);
    }

    ctx.enqueue_for_target(OpType::ConvFeedSync, manifest_key_str)
        .await
        .context("Failed to enqueue ConvFeedSync after invite")?;

    if !guard.is_current() {
        return Ok(InviteProcessOutcome::Preserved);
    }

    let owner_username = hydrated
        .conv
        .roster
        .members
        .iter()
        .find(|member| member.identity_key == hydrated.conv.manifest.owner_identity_key)
        .map_or("Unknown", |member| member.username.as_str());

    save_invite_local_state(
        &ctx,
        manifest_key_str,
        owner_username,
        &hydrated.conv.manifest.owner_identity_key,
        &hydrated.conv.manifest.title,
    )
    .await?;

    if !guard.is_current() {
        return Ok(InviteProcessOutcome::Preserved);
    }

    spawn_archive_backfill(
        guard.clone(),
        ctx.account_id.to_string(),
        manifest_key_str.to_string(),
        hydrated.feed_metas,
        hydrated.conv.conv_secret(),
    );

    if !guard.is_current() {
        return Ok(InviteProcessOutcome::Preserved);
    }

    let Some(sender_identity) = parse_record_key(&ctx.dht_key).ok() else {
        return Ok(InviteProcessOutcome::Accepted);
    };
    let my_feed_subkey = record::member_feed_subkey(hydrated.member_index);
    for member in &hydrated.conv.roster.members {
        if !guard.is_current() {
            return Ok(InviteProcessOutcome::Preserved);
        }
        if member.identity_key == *ctx.dht_key {
            continue;
        }
        signal::send_signal(
            &member.identity_key,
            &signal::PeerSignal::NewData {
                conv_key: manifest_key.clone(),
                sender_identity: sender_identity.clone(),
                member_subkey: my_feed_subkey,
                proof: None,
            },
        )
        .await;
    }
    if !guard.is_current() {
        return Ok(InviteProcessOutcome::Preserved);
    }
    Ok(InviteProcessOutcome::Accepted)
}
