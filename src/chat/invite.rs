//! Conversation invite/join handlers.

use std::{
    mem,
    sync::{LazyLock, Mutex, MutexGuard, PoisonError},
};

use anyhow::{Context, Result};
use dioxus::logger::tracing::{info, warn};
use dioxus::prelude::*;
use veilid_core::RecordKey;

use crate::{
    chat::{
        conversation::ConversationIndex,
        storage::{
            StoredPendingInvite, delete_pending_invite_for_account,
            load_pending_invites_for_account, store_pending_invite_for_account,
        },
    },
    helpers::{async_utils::now_epoch_millis, spawn},
    session::phase::SESSION,
    storage::{background_errors::report_nonfatal, store_trait::load_local},
    sync::pending_ops,
    user::ctx::UserCtx,
};

#[path = "invite_processing.rs"]
mod processing;

use processing::{
    InviteProcessOutcome, is_known_contact, matches_outbound_invite_retry, process_invite,
    send_invite_ack_for_ctx,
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

pub fn clear_pending_invites() {
    PENDING_INVITES.write().clear();
    deferred_pending_invites().clear();
}

pub async fn restore_pending_invites_for_current_session() -> Result<()> {
    let Some(ctx) = UserCtx::try_current() else {
        return Ok(());
    };

    for invite in {
        let mut invites = deferred_pending_invites();
        mem::take(&mut *invites)
    } {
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
    let Some(session_ctx) = UserCtx::try_current()
        .or_else(|| SESSION.with(|phase| phase.user().map(UserCtx::from_user)))
    else {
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
