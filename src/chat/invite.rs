//! Conversation invite/join handlers.

use std::{
    mem,
    sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError},
};

use anyhow::{Context, Result};
use dioxus::logger::tracing::{info, warn};
use dioxus::prelude::*;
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
        storage::{
            StoredPendingInvite, delete_pending_invite_for_account,
            load_pending_invites_for_account, store_pending_invite_for_account,
        },
    },
    helpers::{async_utils::now_epoch_millis, spawn},
    models::pending_operation::{OpType, PendingOperation},
    session::{epoch as session, phase::SESSION},
    storage::{background_errors::report_nonfatal, store_trait::load_local},
    sync::{mutate::MutationResult, pending_ops},
    user::ctx::UserCtx,
    veilid::core::parse_record_key,
};

/// A conversation invite from an unknown sender, awaiting user consent.
#[derive(Debug, Clone)]
pub struct PendingInvite {
    pub manifest_key: RecordKey,
    pub manifest_key_str: String,
    pub inviter_key: RecordKey,
    pub received_at: u64,
}

impl From<StoredPendingInvite> for PendingInvite {
    fn from(value: StoredPendingInvite) -> Self {
        Self {
            manifest_key: value.manifest_key,
            manifest_key_str: value.manifest_key_str,
            inviter_key: value.inviter_key,
            received_at: value.received_at,
        }
    }
}

/// Result of processing an invite. Stale-session attempts keep the durable
/// pending invite so the next authenticated session can retry safely.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum InviteProcessOutcome {
    Accepted,
    Preserved,
}

/// Pending invites from unknown senders, awaiting user accept/reject.
pub static PENDING_INVITES: GlobalSignal<Vec<PendingInvite>> = Signal::global(Vec::new);

static DEFERRED_PENDING_INVITES: LazyLock<Mutex<Vec<PendingInvite>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));

fn deferred_pending_invites() -> MutexGuard<'static, Vec<PendingInvite>> {
    match DEFERRED_PENDING_INVITES.lock() {
        Ok(guard) => guard,
        Err(e) => {
            warn!("pending invite queue lock poisoned, recovering");
            PoisonError::into_inner(e)
        }
    }
}

fn insert_pending_invite_signal(invite: PendingInvite) {
    PENDING_INVITES.with_mut(|invites| {
        if invites
            .iter()
            .any(|pending| pending.manifest_key_str == invite.manifest_key_str)
        {
            return;
        }
        invites.push(invite);
        invites.sort_by_key(|pending| pending.received_at);
    });
}

fn remove_pending_invite_signal(manifest_key_str: &str) {
    PENDING_INVITES.with_mut(|invites| {
        invites.retain(|pending| pending.manifest_key_str != *manifest_key_str);
    });
}

fn pending_invite_snapshot(manifest_key_str: &str) -> Option<PendingInvite> {
    PENDING_INVITES.with(|invites| {
        invites
            .iter()
            .find(|pending| pending.manifest_key_str == *manifest_key_str)
            .cloned()
    })
}

fn push_deferred_pending_invite(invite: PendingInvite) {
    let mut invites = deferred_pending_invites();
    if invites
        .iter()
        .any(|pending| pending.manifest_key_str == invite.manifest_key_str)
    {
        return;
    }
    invites.push(invite);
    invites.sort_by_key(|pending| pending.received_at);
}

fn drain_deferred_pending_invites() -> Vec<PendingInvite> {
    let mut invites = deferred_pending_invites();
    mem::take(&mut *invites)
}

fn current_session_user_ctx() -> Option<UserCtx> {
    UserCtx::try_current().or_else(|| SESSION.with(|phase| phase.user().map(UserCtx::from_user)))
}

pub fn clear_pending_invites() {
    PENDING_INVITES.write().clear();
    deferred_pending_invites().clear();
}

pub async fn restore_pending_invites_for_current_session() -> Result<()> {
    let Some(ctx) = UserCtx::try_current() else {
        return Ok(());
    };

    for invite in drain_deferred_pending_invites() {
        if let Err(e) = store_pending_invite_for_account(
            &ctx.account_id,
            &invite.manifest_key_str,
            &invite.inviter_key,
            invite.received_at,
        )
        .await
        {
            push_deferred_pending_invite(invite);
            return Err(e);
        }
    }

    let existing_index: ConversationIndex = match load_local(ctx.storage_key()).await {
        Ok(index) => index,
        Err(e) => {
            report_nonfatal(
                "chat.invite",
                "Failed to load ConversationIndex while restoring pending invites",
                &e,
            );
            ConversationIndex::default()
        }
    };

    let mut restored = Vec::new();
    for invite in load_pending_invites_for_account(&ctx.account_id).await? {
        if existing_index
            .conversations
            .contains_key(&invite.manifest_key_str)
        {
            if let Err(e) =
                delete_pending_invite_for_account(&ctx.account_id, &invite.manifest_key_str).await
            {
                report_nonfatal(
                    "chat.invite",
                    "Failed to clear stale accepted invite during session restore",
                    format!("{}: {e}", invite.manifest_key_str),
                );
            }
            continue;
        }
        restored.push(PendingInvite::from(invite));
    }
    restored.sort_by_key(|invite| invite.received_at);
    for invite in &restored {
        send_invite_ack_for_ctx(&ctx, &invite.manifest_key, &invite.inviter_key).await;
    }
    *PENDING_INVITES.write() = restored;

    Ok(())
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
async fn is_known_contact(ctx: &UserCtx, inviter_dht_key: &str) -> bool {
    let contacts: ContactList = match load_local(ctx.storage_key()).await {
        Ok(c) => c,
        Err(_) => return false,
    };
    contacts.find_by_dht_key(inviter_dht_key).is_some()
}

async fn send_invite_ack_for_ctx(ctx: &UserCtx, manifest_key: &RecordKey, target_key: &RecordKey) {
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

fn matches_outbound_invite_retry(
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

pub async fn handle_conversation_invite_ack(
    manifest_key: RecordKey,
    owner_key: RecordKey,
    ack_sender_key: RecordKey,
) -> Result<()> {
    let mut queued = pending_ops::list_pending().await?;
    queued.extend(pending_ops::list_dead_letter().await?);
    let ack_sender_key_str = ack_sender_key.to_string();

    for op in queued.into_iter().filter(|op| {
        matches_outbound_invite_retry(op, &manifest_key, &owner_key, &ack_sender_key_str)
    }) {
        pending_ops::complete(&op).await?;
    }

    Ok(())
}

pub async fn handle_conversation_invite(
    manifest_key: RecordKey,
    manifest_key_str: &str,
    inviter_key: RecordKey,
) -> Result<()> {
    let invite = PendingInvite {
        manifest_key: manifest_key.clone(),
        manifest_key_str: manifest_key_str.to_string(),
        inviter_key: inviter_key.clone(),
        received_at: now_epoch_millis(),
    };
    let Some(session_ctx) = current_session_user_ctx() else {
        info!("Invite queued until a session is ready: {manifest_key_str}");
        push_deferred_pending_invite(invite);
        return Ok(());
    };

    store_pending_invite_for_account(
        &session_ctx.account_id,
        manifest_key_str,
        &inviter_key,
        invite.received_at,
    )
    .await?;
    send_invite_ack_for_ctx(&session_ctx, &manifest_key, &inviter_key).await;

    let Some(ctx) = UserCtx::try_current() else {
        info!("Invite stored until the authenticated session is ready: {manifest_key_str}");
        return Ok(());
    };
    if !ctx.has_identity() || ctx.keypair.is_none() {
        info!("Invite stored until the active identity is ready: {manifest_key_str}");
        return Ok(());
    }

    let inviter_key_str = inviter_key.to_string();
    if !is_known_contact(&ctx, &inviter_key_str).await {
        info!("Invite from unknown sender {inviter_key_str} queued as pending");
        insert_pending_invite_signal(invite);
        return Ok(());
    }

    match process_invite(ctx.clone(), manifest_key, manifest_key_str).await {
        Ok(InviteProcessOutcome::Accepted) => {
            if let Err(e) =
                delete_pending_invite_for_account(&ctx.account_id, manifest_key_str).await
            {
                report_nonfatal(
                    "chat.invite",
                    "Failed to clear processed invite after auto-accept",
                    format!("{manifest_key_str}: {e}"),
                );
            }
            remove_pending_invite_signal(manifest_key_str);
            Ok(())
        }
        Ok(InviteProcessOutcome::Preserved) => {
            info!("Invite acceptance preserved for retry after session change: {manifest_key_str}");
            Ok(())
        }
        Err(e) => {
            warn!("Invite processing failed for {manifest_key_str}: {e}");
            insert_pending_invite_signal(invite);
            Err(e)
        }
    }
}

/// Accepts a pending invite by manifest key. Safer than index-based access
/// when the invite list can mutate between renders.
pub async fn accept_pending_invite_by_key(manifest_key_str: &str) -> Result<()> {
    let invite = pending_invite_snapshot(manifest_key_str)
        .with_context(|| format!("Pending invite not found for key {manifest_key_str}"))?;
    let ctx = UserCtx::try_current().context("Not logged in")?;
    if process_invite(ctx.clone(), invite.manifest_key, manifest_key_str).await?
        == InviteProcessOutcome::Accepted
    {
        if let Err(e) = delete_pending_invite_for_account(&ctx.account_id, manifest_key_str).await {
            report_nonfatal(
                "chat.invite",
                "Failed to clear pending invite after acceptance",
                format!("{manifest_key_str}: {e}"),
            );
        }
        remove_pending_invite_signal(manifest_key_str);
    }
    Ok(())
}

/// Rejects (dismisses) a pending invite by manifest key.
pub fn reject_pending_invite_by_key(manifest_key_str: &str) {
    let account_id = UserCtx::try_current().map(|ctx| ctx.account_id);
    let key = manifest_key_str.to_string();
    remove_pending_invite_signal(&key);
    if let Some(account_id) = account_id {
        spawn(async move {
            if let Err(e) = delete_pending_invite_for_account(&account_id, &key).await {
                report_nonfatal(
                    "chat.invite",
                    "Failed to dismiss pending invite",
                    format!("{key}: {e}"),
                );
            }
        });
    }
}

/// Core invite processing — resolves key, hydrates conversation, signals peers.
async fn process_invite(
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
                sender_identity: Some(sender_identity.clone()),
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
