//! Chat helper utilities.

use std::{
    collections::HashSet,
    sync::{LazyLock, Mutex},
};

use anyhow::{Context, anyhow};

use crate::{
    chat::{
        contact::{ChatContact, ContactList, ContactStatus},
        conversation::{self, ConversationEntry, ConversationIndex},
        local_store, record,
        signal::PeerSignal,
    },
    config,
    helpers::{async_utils::now_epoch_millis, spawn, store_lock::lock_store},
    models::pending_operation::{OpType, PendingOperation},
    platform::share_urls::{self, ShareUrl},
    storage::{background_errors::report_nonfatal, store_trait},
    sync::{
        mutate::{MutationResult, mutate},
        pending_ops,
    },
    user::{ctx::UserCtx, validation::validate_username},
    veilid::core::parse_record_key,
};

static CANCELED_CONTACT_WORK: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

/// Errors from parsing contact input strings.
#[derive(Debug, thiserror::Error)]
pub enum ChatInputError {
    #[error("Invalid format. expected: username|dht_key")]
    InvalidFormat,
    #[error("Input too long")]
    InputTooLong,
    #[error("Invalid username")]
    InvalidUsername,
    #[error("Not logged in")]
    NotLoggedIn,
    #[error("Contact already exists")]
    ContactExists,
    #[error("Invalid DHT key format")]
    InvalidDhtKey,
    #[error("Cannot add yourself as a contact")]
    SelfContact,
    #[error("Complete onboarding first — no DHT identity yet")]
    NoIdentity,
    #[error("Save failed: {0}")]
    SaveFailed(#[from] anyhow::Error),
}

fn canceled_contact_key(ctx: &UserCtx, dht_key_str: &str) -> String {
    format!("{}\0{dht_key_str}", ctx.account_id)
}

fn with_canceled_contact_work<R>(f: impl FnOnce(&mut HashSet<String>) -> R) -> R {
    let mut guard = match CANCELED_CONTACT_WORK.lock() {
        Ok(guard) => guard,
        Err(error) => error.into_inner(),
    };
    f(&mut guard)
}

fn clear_contact_work_cancellation(ctx: &UserCtx, dht_key_str: &str) {
    let key = canceled_contact_key(ctx, dht_key_str);
    with_canceled_contact_work(|entries| {
        entries.remove(&key);
    });
}

fn mark_contact_work_canceled(ctx: &UserCtx, dht_key_str: &str) {
    let key = canceled_contact_key(ctx, dht_key_str);
    with_canceled_contact_work(|entries| {
        entries.insert(key);
    });
}

fn contact_work_canceled(ctx: &UserCtx, dht_key_str: &str) -> bool {
    let key = canceled_contact_key(ctx, dht_key_str);
    with_canceled_contact_work(|entries| entries.contains(&key))
}

fn matches_invite_retry_work(
    op: &PendingOperation,
    ctx: &UserCtx,
    manifest_key_str: &str,
    dht_key_str: &str,
) -> bool {
    if op.target_key.as_deref() != Some(dht_key_str) {
        return false;
    }
    let Ok(manifest_key) = parse_record_key(manifest_key_str) else {
        return false;
    };
    let Ok(inviter_key) = parse_record_key(ctx.dht_key.as_ref()) else {
        return false;
    };
    match PeerSignal::from_bytes(&op.payload) {
        Ok(PeerSignal::ConversationInvite {
            manifest_key: candidate_manifest,
            inviter_key: candidate_inviter,
            ..
        }) => candidate_manifest == manifest_key && candidate_inviter == inviter_key,
        _ => false,
    }
}

fn matches_contact_queue_work(
    op: &PendingOperation,
    ctx: &UserCtx,
    provisional_key: &str,
    dht_key_str: &str,
    manifest_key_str: Option<&str>,
) -> bool {
    if op.username.as_ref() != ctx.username.as_ref() {
        return false;
    }
    match op.op_type {
        OpType::ConvRecordCreate => op.target_key.as_deref() == Some(provisional_key),
        OpType::ConvInviteSignal => manifest_key_str
            .is_some_and(|manifest_key_str| {
                matches_invite_retry_work(op, ctx, manifest_key_str, dht_key_str)
            }),
        _ => false,
    }
}

async fn cancel_contact_queue_work(
    ctx: &UserCtx,
    dht_key_str: &str,
    manifest_key_str: Option<&str>,
) -> Result<(), anyhow::Error> {
    let provisional_key = provisional_conversation_key(ctx, dht_key_str);
    let mut queued = pending_ops::list_pending().await?;
    queued.extend(pending_ops::list_dead_letter().await?);

    for op in queued.into_iter().filter(|op| {
        matches_contact_queue_work(op, ctx, &provisional_key, dht_key_str, manifest_key_str)
    }) {
        pending_ops::complete(&op).await?;
    }

    Ok(())
}

async fn remove_conversation_entry(
    ctx: &UserCtx,
    manifest_key_str: &str,
) -> Result<(), anyhow::Error> {
    let changed = mutate::<ConversationIndex, bool>(ctx, |index| {
        let changed = index.conversations.remove(manifest_key_str).is_some();
        if changed {
            index.last_updated = now_epoch_millis();
            Ok(MutationResult::modified(true))
        } else {
            Ok(MutationResult::unchanged(false))
        }
    })
    .await?;

    if changed {
        conversation::bump_conversation_list_version();
    }

    Ok(())
}

async fn cleanup_local_conversation_state(
    ctx: &UserCtx,
    dht_key_str: &str,
    manifest_key_str: Option<&str>,
) -> Result<(), anyhow::Error> {
    let provisional_key = provisional_conversation_key(ctx, dht_key_str);
    local_store::delete_for_account(ctx.account_id.as_ref(), &provisional_key).await?;

    if let Some(manifest_key_str) = manifest_key_str.filter(|key| !key.is_empty()) {
        remove_conversation_entry(ctx, manifest_key_str).await?;
        if manifest_key_str != provisional_key {
            local_store::delete_for_account(ctx.account_id.as_ref(), manifest_key_str).await?;
        }
    }

    Ok(())
}

fn contact_ready_for_bootstrap(contact_list: &ContactList, dht_key_str: &str) -> bool {
    contact_list
        .find_by_dht_key(dht_key_str)
        .is_some_and(|contact| {
            contact.status == ContactStatus::Pending && contact.conversation_record_key.is_empty()
        })
}

fn normalize_contact_parts<'a>(
    username: &'a str,
    dht_key: &'a str,
) -> Result<(&'a str, &'a str), ChatInputError> {
    let username = username.trim();
    let dht_key = dht_key.trim();
    if username.is_empty() || dht_key.is_empty() {
        return Err(ChatInputError::InvalidFormat);
    }
    if !validate_username(username) {
        return Err(ChatInputError::InvalidUsername);
    }
    Ok((username, dht_key))
}

pub fn parse_contact_input(input: &str) -> Result<(String, String), ChatInputError> {
    let trimmed = input.trim();

    if trimmed.len() > config::chat::MAX_CONTACT_INPUT_LEN {
        return Err(ChatInputError::InputTooLong);
    }

    // Multi-line paste: extract a known URL/token from a share message block.
    if trimmed.contains('\n')
        && let Some(token) = share_urls::extract_contact_share_token(trimmed)
    {
        return parse_contact_input(token);
    }

    if let Some(ShareUrl::Contact { username, dht_key }) = share_urls::parse_share_url(trimmed) {
        let (username, dht_key) = normalize_contact_parts(username.as_ref(), dht_key.as_ref())?;
        return Ok((username.to_string(), dht_key.to_string()));
    }

    // Compact identity: oo:username#dht_key
    if let Some(rest) = trimmed.strip_prefix("oo:") {
        let Some((username, dht_key)) = rest.split_once('#') else {
            return Err(ChatInputError::InvalidFormat);
        };
        let (username, dht_key) = normalize_contact_parts(username, dht_key)?;
        return Ok((username.to_string(), dht_key.to_string()));
    }

    // Raw username|dht_key
    let mut parts = trimmed.split('|');
    let Some(username) = parts.next() else {
        return Err(ChatInputError::InvalidFormat);
    };
    let Some(dht_key) = parts.next() else {
        return Err(ChatInputError::InvalidFormat);
    };

    if parts.next().is_some() {
        return Err(ChatInputError::InvalidFormat);
    }

    let (username, dht_key) = normalize_contact_parts(username, dht_key)?;
    Ok((username.to_string(), dht_key.to_string()))
}

/// Adds a contact from structured username + DHT key input.
/// Creates a conversation DHT record, adds the contact to the local list,
/// and enqueues sync operations.
/// Uses store locks to prevent concurrent mutation races.
pub async fn add_contact(username: &str, dht_key_str: &str) -> Result<(), ChatInputError> {
    let (username, dht_key_str) = normalize_contact_parts(username, dht_key_str)?;

    // Validate DHT key format early before any expensive operations
    if parse_record_key(dht_key_str).is_err() {
        return Err(ChatInputError::InvalidDhtKey);
    }

    // Get current user context
    let ctx = UserCtx::try_current().ok_or(ChatInputError::NotLoggedIn)?;

    // Bug #27: prevent adding yourself as a contact (by username or DHT key)
    if username == ctx.username.as_ref() || dht_key_str == ctx.dht_key.as_ref() {
        return Err(ChatInputError::SelfContact);
    }

    // Bug #26: fail clearly if identity doesn't exist yet
    if !ctx.has_identity() {
        return Err(ChatInputError::NoIdentity);
    }

    // Use store lock to prevent concurrent contact list mutations (bug #4)
    let _guard = lock_store(ctx.storage_key()).await;

    let mut contact_list = store_trait::load_local::<ContactList>(ctx.storage_key())
        .await
        .map_err(ChatInputError::SaveFailed)?;

    // Check if contact already exists by username or DHT key
    if contact_list.find_by_username(username).is_some()
        || contact_list.find_by_dht_key(dht_key_str).is_some()
    {
        return Err(ChatInputError::ContactExists);
    }

    // Save contact in Pending state first — ensures local consistency even if DHT fails
    let contact = ChatContact::new(username, dht_key_str, username);
    contact_list.add_contact(contact);
    contact_list
        .persist_and_sync(&ctx)
        .await
        .map_err(ChatInputError::SaveFailed)?;
    clear_contact_work_cancellation(&ctx, dht_key_str);

    // Build conversation locally and enqueue DHT bootstrap in background.
    if ctx.keypair.is_some() {
        let ctx_clone = ctx.clone();
        let username = username.to_string();
        let dht_key_str = dht_key_str.to_string();
        spawn(async move {
            if let Err(e) = setup_conversation_local(&ctx_clone, &username, &dht_key_str).await {
                report_nonfatal(
                    "chat.chat_helpers",
                    "Failed to set up local conversation",
                    e,
                );
            }
        });
    }

    Ok(())
}

/// Adds a contact from a text input string.
pub async fn add_contact_from_input(input: &str) -> Result<(), ChatInputError> {
    let (username, dht_key_str) = parse_contact_input(input)?;
    add_contact(&username, &dht_key_str).await
}

fn provisional_conversation_key(ctx: &UserCtx, dht_key_str: &str) -> String {
    format!("provisional:{}:{dht_key_str}", ctx.account_id)
}

/// Undoes a recently added contact by removing it from the local contact list.
pub async fn undo_add_contact(input: &str) -> anyhow::Result<()> {
    let (_, dht_key_str) = parse_contact_input(input).map_err(|e| anyhow!("parse failed: {e}"))?;
    let ctx = UserCtx::try_current().ok_or_else(|| anyhow!("not logged in"))?;

    let (manifest_key, removed_contact) = {
        let _guard = lock_store(ctx.storage_key()).await;
        let mut contact_list = store_trait::load_local::<ContactList>(ctx.storage_key()).await?;
        let manifest_key = contact_list
            .find_by_dht_key(&dht_key_str)
            .and_then(|contact| {
                (!contact.conversation_record_key.is_empty())
                    .then(|| contact.conversation_record_key.clone())
            });
        let removed_contact = contact_list.remove_by_dht_key(&dht_key_str);
        if removed_contact {
            contact_list.persist_and_sync(&ctx).await?;
        }
        mark_contact_work_canceled(&ctx, &dht_key_str);
        (manifest_key, removed_contact)
    };

    if removed_contact && manifest_key.is_none() {
        conversation::bump_conversation_list_version();
    }

    cancel_contact_queue_work(&ctx, &dht_key_str, manifest_key.as_deref()).await?;
    cleanup_local_conversation_state(&ctx, &dht_key_str, manifest_key.as_deref()).await?;
    Ok(())
}

/// Retries DHT conversation setup for a contact still in `Pending` state.
///
/// Re-enqueues a `ConvRecordCreate` op. If the provisional local conversation
/// still exists, the queue handler will bootstrap the DHT record. If a prior
/// attempt already completed, the handler will detect the record key in the
/// payload and skip re-creation (idempotent).
pub fn retry_pending_contact(contact: &ChatContact) {
    if contact.status != ContactStatus::Pending {
        return;
    }
    let Some(ctx) = UserCtx::try_current() else {
        return;
    };
    if ctx.keypair.is_none() {
        return;
    }
    clear_contact_work_cancellation(&ctx, &contact.dht_key);
    let username = contact.username.clone();
    let dht_key = contact.dht_key.clone();
    spawn(async move {
        if let Err(e) = setup_conversation_local(&ctx, &username, &dht_key).await {
            report_nonfatal(
                "chat.chat_helpers",
                "Retry: failed to set up local conversation",
                e,
            );
        }
    });
}

/// Builds conversation state locally and enqueues a `ConvRecordCreate` op
/// for background DHT bootstrap. No DHT calls happen here.
///
/// Steps: build local conv → save under provisional key → enqueue bootstrap op.
async fn setup_conversation_local(
    ctx: &UserCtx,
    username: &str,
    dht_key_str: &str,
) -> Result<(), anyhow::Error> {
    let keypair = ctx
        .keypair
        .as_ref()
        .context("No keypair available for conversation setup")?;
    let provisional_key = provisional_conversation_key(ctx, dht_key_str);
    let _guard = lock_store(ctx.storage_key()).await;

    if contact_work_canceled(ctx, dht_key_str) {
        return Ok(());
    }

    let contact_list = store_trait::load_local::<ContactList>(ctx.storage_key()).await?;
    if !contact_ready_for_bootstrap(&contact_list, dht_key_str) {
        return Ok(());
    }

    let existing = local_store::load_for_account(ctx.account_id.as_ref(), &provisional_key).await?;
    if !existing.has_conv_key() {
        let conv = record::build_local_conversation(
            ctx.username.as_ref(),
            ctx.dht_key.as_ref(),
            username,
            dht_key_str,
            keypair,
        )
        .await?;

        local_store::save_for_account(ctx.account_id.as_ref(), &provisional_key, &conv).await?;
    }

    ctx.enqueue_for_target(OpType::ConvRecordCreate, &provisional_key)
        .await?;

    Ok(())
}

/// Called by the queue handler after [`record::bootstrap_conversation_dht`]
/// succeeds. Updates `ConversationIndex`, marks contact `Active`, and sends
/// the invite signal.
pub async fn finalize_conversation_bootstrap(
    ctx: &UserCtx,
    manifest_key_str: &str,
    other_username: &str,
    other_dht_key: &str,
) -> Result<(), anyhow::Error> {
    let (finalized, list_changed) = {
        let _guard = lock_store(ctx.storage_key()).await;
        if contact_work_canceled(ctx, other_dht_key) {
            (false, false)
        } else {
            let mut contact_list =
                store_trait::load_local::<ContactList>(ctx.storage_key()).await?;
            if let Some(contact) = contact_list.contacts.get_mut(other_dht_key) {
                let mut conv_index =
                    store_trait::load_local::<ConversationIndex>(ctx.storage_key())
                        .await
                        .unwrap_or_default();
                let index_changed = if conv_index.conversations.contains_key(manifest_key_str) {
                    false
                } else {
                    conv_index.add_entry(ConversationEntry::new(
                        manifest_key_str,
                        other_username,
                        other_username,
                    ));
                    conv_index.persist_and_sync(ctx).await?;
                    true
                };

                let key_changed = contact.conversation_record_key != manifest_key_str;
                let status_changed = contact.status != ContactStatus::Active;
                if key_changed {
                    contact.conversation_record_key = manifest_key_str.to_string();
                }
                if status_changed {
                    contact.status = ContactStatus::Active;
                }
                let contact_changed = key_changed || status_changed;
                if contact_changed {
                    contact.updated_at = now_epoch_millis();
                    contact_list.persist_and_sync(ctx).await?;
                }
                (true, index_changed || contact_changed)
            } else {
                (false, false)
            }
        }
    };

    if list_changed {
        conversation::bump_conversation_list_version();
    }

    if !finalized || contact_work_canceled(ctx, other_dht_key) {
        cleanup_local_conversation_state(ctx, other_dht_key, Some(manifest_key_str)).await?;
        return Ok(());
    }

    if let Ok(manifest_key) = parse_record_key(manifest_key_str)
        && let Ok(my_identity_key) = parse_record_key(ctx.dht_key.as_ref())
        && !contact_work_canceled(ctx, other_dht_key)
    {
        let signal = PeerSignal::ConversationInvite {
            manifest_key,
            inviter_key: my_identity_key,
            proof: None,
        };
        if let Err(e) = enqueue_invite_retry(ctx, other_dht_key, &signal).await {
            report_nonfatal("chat.chat_helpers", "Failed to enqueue invite retry", e);
        }
    }
    Ok(())
}

/// Enqueues a `ConvInviteSignal` op so the sync queue keeps retrying delivery
/// until the recipient acknowledges durable receipt.
async fn enqueue_invite_retry(
    ctx: &UserCtx,
    other_dht_key: &str,
    signal: &PeerSignal,
) -> Result<(), anyhow::Error> {
    let keypair = ctx
        .keypair
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("invite retry requires local keypair"))?;
    let mut op = ctx.new_op(
        OpType::ConvInviteSignal,
        signal.with_sender_proof(keypair).await?.to_bytes(),
    );
    op.target_key = Some(other_dht_key.to_string());
    pending_ops::enqueue(op).await?;
    Ok(())
}
