//! Chat-specific DHT change handling for SMPL conversation records.
//!
//! Handles `ValueChange` events for conversation records. Owner subkeys
//! (0–2) trigger manifest/roster/key-ring updates. Member subkeys
//! trigger feed meta + head page merges.

use std::{collections::HashSet, str::FromStr, sync::Arc};

use dioxus::{
    logger::tracing::warn,
    prelude::ReadableExt,
};
use veilid_core::{RecordKey, ValueSubkeyRangeSet};

use crate::{
    helpers::{async_utils::now_epoch_millis, session, store_lock::lock_store},
    chat::{
        conversation::ConversationMetaSnapshot,
        feed::MessagePage,
        local_store,
        manifest::SUBKEY_ROSTER,
        record,
    },
    veilid::{store, sync_manager},
    CONVERSATION_META, USER,
};

/// Owner subkey count — subkeys 0..2 are owner-only.
const OWNER_SUBKEYS: u32 = 3;

/// Handle `ValueChange` for a conversation SMPL record.
///
/// Dispatches by subkey: owner subkeys (0–2) for manifest/roster changes,
/// member subkeys for feed meta + head page changes.
pub async fn handle_conversation_change(
    manifest_key_str: String,
    changed_subkeys: ValueSubkeyRangeSet,
    epoch: u64,
) {
    // Handle roster changes (subkey 1)
    if changed_subkeys.contains(SUBKEY_ROSTER) {
        handle_roster_change(&manifest_key_str, epoch).await;
    }

    // Handle member subkey changes (feed meta + head pages)
    let conv = match local_store::load(&manifest_key_str).await {
        Ok(c) if c.conv_key_bytes != [0u8; 32] => c,
        _ => return,
    };
    let secret = conv.conv_secret();

    if !session::is_current(epoch) {
        return;
    }

    let username: Arc<str> = {
        let user_guard = USER.read();
        let Some(user) = user_guard.as_ref() else {
            return;
        };
        user.username_arc()
    };

    let Ok(manifest_key) = RecordKey::from_str(&manifest_key_str) else {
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
    let Ok(remote_pages) = sync_manager::with_record(
        manifest_key, None, |key| {
            let secret = secret.clone();
            async move {
                let mut pages = Vec::with_capacity(page_subkeys.len());
                for &ps in &page_subkeys {
                    let bytes = store::load_opt(
                        &key, ps, &secret, true,
                        crate::compression::codec::CompressionDomain::Structured,
                    ).await?;
                    pages.push(bytes);
                }
                Ok(pages)
            }
        },
    ).await else { return };

    // Merge each fetched page into local storage
    for raw in remote_pages.into_iter().flatten() {
        merge_remote_page(&manifest_key_str, &raw, &username).await;
    }
}

/// Merges a single remote page (raw automerge bytes) into local storage
/// and updates conversation meta + preview.
async fn merge_remote_page(manifest_key_str: &str, raw: &[u8], username: &str) {
    let Ok(remote_page) = crate::helpers::automerge::from_automerge::<MessagePage>(raw) else {
        return;
    };

    let local_page = {
        let _guard = lock_store(manifest_key_str.as_bytes()).await;

        let mut conv = local_store::load(manifest_key_str).await.unwrap_or_default();
        let mut local_page = conv.as_message_page();

        let old_seq_end = local_page.page_seq_end;
        let mut seen = local_page
            .messages
            .iter()
            .map(|m| (m.seq, m.sender_username.clone()))
            .collect::<HashSet<_>>();
        let mut changed = false;
        for msg in &remote_page.messages {
            let key = (msg.seq, msg.sender_username.clone());
            if msg.seq > old_seq_end
                || !seen.contains(&key)
            {
                local_page.messages.push(msg.clone());
                local_page.page_seq_end = local_page.page_seq_end.max(msg.seq);
                seen.insert(key);
                changed = true;
            }
        }

        if !changed {
            return;
        }

        local_page.messages.sort_by_key(|m| m.timestamp);
        let mut dedup_seen = HashSet::<(u64, String)>::new();
        local_page
            .messages
            .retain(|m| dedup_seen.insert((m.seq, m.sender_username.clone())));
        conv.messages = local_page.messages.clone();
        if let Err(e) = local_store::save(manifest_key_str, &conv).await {
            warn!("Failed to save merged page: {e}");
        }

        local_page
    };

    CONVERSATION_META.with_mut(|map| {
        let entry = map.entry(manifest_key_str.to_string())
            .or_insert_with(ConversationMetaSnapshot::default);
        entry.last_feed_update = now_epoch_millis();
    });

    update_conversation_preview(manifest_key_str, username, &local_page).await;
}

/// Handle roster change — load updated roster from DHT and save locally.
async fn handle_roster_change(manifest_key_str: &str, epoch: u64) {
    let conv = match local_store::load(manifest_key_str).await {
        Ok(c) if c.conv_key_bytes != [0u8; 32] => c,
        _ => return,
    };
    let secret = conv.conv_secret();

    if !session::is_current(epoch) {
        return;
    }

    let Ok(manifest_key) = RecordKey::from_str(manifest_key_str) else {
        return;
    };

    let mut updated = conv;

    // Load and save updated manifest
    if let Ok(manifest) = record::load_manifest(manifest_key.clone(), &secret).await {
        updated.manifest = manifest;
    }

    // Load and save updated roster
    let Ok(roster) = record::load_roster(manifest_key, &secret).await else {
        return;
    };
    updated.roster = roster.clone();

    if let Err(e) = local_store::save(manifest_key_str, &updated).await {
        warn!("Failed to save updated conversation: {e}");
    }
}

/// Updates the `ConversationIndex` preview from page data.
async fn update_conversation_preview(
    manifest_key_str: &str,
    username: &str,
    page: &MessagePage,
) {
    let Some(last_msg) = page.messages.last() else {
        return;
    };
    let last_ts = last_msg.timestamp;
    let preview: String = last_msg
        .content
        .char_indices()
        .take_while(|(i, _)| *i < 50)
        .map(|(_, c)| c)
        .collect();

    super::conversation::mutate_entry(username, manifest_key_str, |entry| {
        if last_ts < entry.last_message_at
            || (last_ts == entry.last_message_at && preview == entry.last_message_preview)
        {
            return false;
        }
        let old_last_at = entry.last_message_at;
        entry.last_message_at = last_ts;
        entry.last_message_preview = preview;
        let new_unread: u32 = page
            .messages
            .iter()
            .filter(|m| m.timestamp > old_last_at && m.sender_username != username)
            .count()
            .try_into()
            .unwrap_or(u32::MAX);
        entry.unread_count = entry.unread_count.saturating_add(new_unread);
        true
    }).await;
}
