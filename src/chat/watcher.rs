//! Chat-specific DHT change handling for SMPL conversation records.
//!
//! Handles `ValueChange` events for conversation records. Owner subkeys
//! (0–2) trigger manifest/roster/key-ring updates. Member subkeys
//! trigger feed meta + head page merges.

use std::{
    collections::HashSet,
    hash::{Hash, Hasher},
    mem,
    sync::Arc,
};

use veilid_core::ValueSubkeyRangeSet;

use crate::{
    CONVERSATION_META,
    chat::{
        conversation::ConversationMetaSnapshot,
        feed::MessagePage,
        local_store,
        manifest::{ConvSubkey, ConversationRoster},
        record,
    },
    storage::automerge::from_automerge,
    storage::{background_errors::report_nonfatal, merge_under_lock::merge_under_lock},
    helpers::{async_utils::now_epoch_millis, store_lock::lock_store},
    session::epoch as session,
    user::ctx::UserCtx,
    veilid::core::parse_record_key,
    veilid::{store, sync_manager},
};

/// Owner subkey count — subkeys 0..2 are owner-only.
const OWNER_SUBKEYS: u32 = 3;

fn sender_fingerprint(sender: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    sender.hash(&mut hasher);
    hasher.finish()
}

/// Handle `ValueChange` for a conversation SMPL record.
///
/// Dispatches by subkey: owner subkeys (0–2) for manifest/roster changes,
/// member subkeys for feed meta + head page changes.
pub async fn handle_conversation_change(
    manifest_key_str: String,
    changed_subkeys: ValueSubkeyRangeSet,
    epoch: u64,
) {
    let Some(ctx) = UserCtx::try_current() else {
        return;
    };

    // Handle roster changes (subkey 1)
    if changed_subkeys.contains(ConversationRoster::SUBKEY) {
        handle_roster_change(&ctx.account_id, &manifest_key_str, epoch).await;
    }

    // Handle member subkey changes (feed meta + head pages)

    let conv = match local_store::load_for_account(&ctx.account_id, &manifest_key_str).await {
        Ok(c) if c.has_conv_key() => c,
        _ => return,
    };
    let secret = conv.conv_secret();

    if !session::is_current(epoch) {
        return;
    }

    let Ok(manifest_key) = parse_record_key(&manifest_key_str) else {
        return;
    };

    // Deduplicate by member_index so we only process each member once
    // regardless of whether feed meta or head page (or both) changed.
    let mut page_subkeys = Vec::new();
    let mut seen_members = HashSet::new();
    for subkey in changed_subkeys.iter() {
        if subkey < OWNER_SUBKEYS {
            continue;
        }
        let member_index = ((subkey - OWNER_SUBKEYS) / 2) as usize;
        if seen_members.contains(&member_index) {
            continue;
        }
        seen_members.insert(member_index);
        page_subkeys.push(record::member_feed_subkey(member_index) + 1);
    }

    if page_subkeys.is_empty() {
        return;
    }

    // Open the SMPL record once and read all changed member head pages
    let Ok(remote_pages) = sync_manager::with_record(manifest_key, None, |key| {
        let secret = secret.clone();
        async move {
            let mut pages = Vec::with_capacity(page_subkeys.len());
            for &ps in &page_subkeys {
                let bytes = store::load_opt(
                    &key,
                    ps,
                    &secret,
                    true,
                    crate::compression::codec::CompressionDomain::Structured,
                )
                .await?;
                pages.push(bytes);
            }
            Ok(pages)
        }
    })
    .await
    else {
        return;
    };

    // Merge each fetched page into local storage
    for raw in remote_pages.into_iter().flatten() {
        merge_remote_page(&ctx.account_id, &manifest_key_str, &raw).await;
    }
}

/// Merges a single remote page (raw automerge bytes) into local storage
/// and updates conversation meta + preview.
async fn merge_remote_page(account_id: &str, manifest_key_str: &str, raw: &[u8]) {
    let Ok(remote_page) = from_automerge::<MessagePage>(raw) else {
        return;
    };

    let merged = merge_under_lock(
        manifest_key_str.as_bytes(),
        || async {
            local_store::load_for_account(account_id, manifest_key_str).await
        },
        |conv| {
            let mut local_page = conv.as_message_page();
            let mut seen: HashSet<(u64, u64)> = HashSet::with_capacity(
                local_page
                    .messages
                    .len()
                    .saturating_add(remote_page.messages.len()),
            );
            seen.extend(
                local_page
                    .messages
                    .iter()
                    .map(|m| (m.seq, sender_fingerprint(&m.sender_username))),
            );
            let mut changed = false;
            let mut needs_sort = false;
            for msg in &remote_page.messages {
                if seen.insert((msg.seq, sender_fingerprint(&msg.sender_username))) {
                    if local_page
                        .messages
                        .last()
                        .is_some_and(|last| msg.timestamp < last.timestamp)
                    {
                        needs_sort = true;
                    }
                    local_page.messages.push(msg.clone());
                    local_page.page_seq_end = local_page.page_seq_end.max(msg.seq);
                    changed = true;
                }
            }

            if changed {
                if needs_sort {
                    local_page.messages.sort_by_key(|m| m.timestamp);
                }
                conv.messages = mem::take(&mut local_page.messages);
                return conv.messages.last().cloned();
            }

            None
        },
        |conv| async move {
            local_store::save_for_account_owned(account_id, manifest_key_str, conv).await
        },
    )
    .await;

    let last_msg = match merged {
        Ok(Some(last_msg)) => last_msg,
        Ok(None) => return,
        Err(e) => {
            report_nonfatal(
                "chat.watcher",
                "Failed to save merged page",
                format!("{manifest_key_str}: {e}"),
            );
            return;
        }
    };

    CONVERSATION_META.with_mut(|map| {
        let entry = map
            .entry(Arc::from(manifest_key_str))
            .or_insert_with(ConversationMetaSnapshot::default);
        entry.last_feed_update = now_epoch_millis();
    });

    super::models::conversation::update_conversation_preview(
        manifest_key_str,
        &last_msg.content,
        last_msg.timestamp,
        Some(&remote_page),
    )
    .await;
}

/// Handle roster change — load updated roster from DHT and save locally.
async fn handle_roster_change(account_id: &str, manifest_key_str: &str, epoch: u64) {
    let conv = match local_store::load_for_account(account_id, manifest_key_str).await {
        Ok(c) if c.has_conv_key() => c,
        _ => return,
    };
    let secret = conv.conv_secret();

    if !session::is_current(epoch) {
        return;
    }

    let Ok(manifest_key) = parse_record_key(manifest_key_str) else {
        return;
    };

    // Load updated manifest and roster from DHT before acquiring lock
    let new_manifest = match record::load_manifest(manifest_key.clone(), &secret).await {
        Ok(m) => Some(m),
        Err(e) => {
            report_nonfatal("chat.watcher", "Failed to load manifest from DHT", e);
            None
        }
    };
    let Ok(roster) = record::load_roster(manifest_key, &secret).await else {
        return;
    };

    let _guard = lock_store(manifest_key_str.as_bytes()).await;
    let mut updated = local_store::load_for_account(account_id, manifest_key_str)
        .await
        .unwrap_or(conv);
    if let Some(manifest) = new_manifest {
        updated.manifest = manifest;
    }
    updated.roster = roster;

    if let Err(e) = local_store::save_for_account(account_id, manifest_key_str, &updated).await {
        report_nonfatal(
            "chat.watcher",
            "Failed to save updated conversation",
            format!("{manifest_key_str}: {e}"),
        );
    }
}
