use std::{
    collections::HashSet,
    sync::{Arc, LazyLock, Mutex},
};

use anyhow::{Context, anyhow};

use crate::{
    chat::{
        contact::{ChatContact, ContactList, ContactStatus},
        conversation::{self, ConversationEntry, ConversationIndex},
        local_store, record,
        signal::PeerSignal,
    },
    helpers::{async_utils::now_epoch_millis, spawn, store_lock::lock_store},
    models::pending_operation::{OpType, PendingOperation},
    storage::{background_errors::report_nonfatal, store_trait},
    sync::{
        mutate::{MutationResult, mutate},
        pending_ops,
    },
    user::ctx::UserCtx,
    veilid::core::parse_record_key,
};

static CANCELED_CONTACT_WORK: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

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

pub(super) fn clear_contact_work_cancellation(ctx: &UserCtx, dht_key_str: &str) {
    let key = canceled_contact_key(ctx, dht_key_str);
    with_canceled_contact_work(|entries| {
        entries.remove(&key);
    });
}

pub(super) fn mark_contact_work_canceled(ctx: &UserCtx, dht_key_str: &str) {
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

fn provisional_conversation_key(ctx: &UserCtx, dht_key_str: &str) -> String {
    format!("provisional:{}:{dht_key_str}", ctx.account_id)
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
        OpType::ConvInviteSignal => manifest_key_str.is_some_and(|manifest_key_str| {
            matches_invite_retry_work(op, ctx, manifest_key_str, dht_key_str)
        }),
        _ => false,
    }
}

pub(super) async fn cancel_contact_queue_work(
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

pub(super) async fn cleanup_local_conversation_state(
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

pub(super) async fn setup_conversation_local(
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
        crate::nonfatal!("chat.chat_helpers", "Retry: failed to set up local conversation", setup_conversation_local(&ctx, &username, &dht_key).await);
    });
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

                let key_changed = &*contact.conversation_record_key != manifest_key_str;
                let status_changed = contact.status != ContactStatus::Active;
                if key_changed {
                    contact.conversation_record_key = Arc::from(manifest_key_str);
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

    let manifest_key = match parse_record_key(manifest_key_str) {
        Ok(k) => k,
        Err(e) => {
            report_nonfatal("chat.chat_helpers", "Failed to parse manifest key for invite retry (bug)", e);
            return Ok(());
        }
    };
    let my_identity_key = match parse_record_key(ctx.dht_key.as_ref()) {
        Ok(k) => k,
        Err(e) => {
            report_nonfatal("chat.chat_helpers", "Failed to parse own identity key for invite retry (bug)", e);
            return Ok(());
        }
    };
    if !contact_work_canceled(ctx, other_dht_key) {
        let signal = PeerSignal::ConversationInvite {
            manifest_key,
            inviter_key: my_identity_key,
            proof: None,
        };
        crate::nonfatal!("chat.chat_helpers", "Failed to enqueue invite retry", enqueue_invite_retry(ctx, other_dht_key, &signal).await);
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
        .ok_or_else(|| anyhow!("invite retry requires local keypair"))?;
    let mut op = ctx.new_op(
        OpType::ConvInviteSignal,
        signal.with_sender_proof(keypair).await?.to_bytes(),
    );
    op.target_key = Some(Arc::from(other_dht_key));
    pending_ops::enqueue(op).await?;
    Ok(())
}
