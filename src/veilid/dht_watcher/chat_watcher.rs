//! Chat-specific DHT change handling.
//!
//! Handles `ValueChange` events for participant feed records and conversation
//! manifest/roster records.

use std::{cmp::Reverse, collections::HashSet, str::FromStr, sync::Arc};

use dioxus::{
    logger::tracing::{debug, warn},
    prelude::ReadableExt,
};
use veilid_core::{RecordKey, ValueSubkeyRangeSet};

use crate::{
    helpers::{
        async_utils::now_epoch_millis,
        session,
        store_lock::lock_store,
        sync::store_trait::DhtSyncable,
    },
    models::chat::{
        conversation::ConversationIndex,
        feed::{MessagePage, ParticipantFeedMeta, SUBKEY_FEED_META},
        manifest::{ConversationRoster, SUBKEY_ROSTER},
    },
    user,
    veilid::dht_sync,
    USER,
};

/// Handle `ValueChange` for a participant feed record.
///
/// Loads the updated feed metadata from DHT, merges any new messages from
/// the head page into local storage, and updates the `ConversationIndex` preview.
pub async fn handle_feed_change(
    feed_key_str: String,
    manifest_key_str: String,
    changed_subkeys: ValueSubkeyRangeSet,
    epoch: u64,
) {
    let username: Arc<str> = {
        let user_guard = USER.read();
        let Some(user) = user_guard.as_ref() else {
            return;
        };
        user.username_arc()
    };

    let Some(secret) = user::dht_secret_for_username(&username).await else {
        return;
    };

    if !session::is_current(epoch) {
        return;
    }

    let Ok(feed_key) = RecordKey::from_str(&feed_key_str) else {
        return;
    };

    // Only process if feed meta (subkey 0) changed
    if !changed_subkeys.contains(SUBKEY_FEED_META) {
        return;
    }

    // Load remote feed meta to get head page key
    let Ok(remote_meta) = dht_sync::load_feed_meta(feed_key, &secret).await else {
        return;
    };

    if remote_meta.head_page_key.is_empty() {
        return;
    }

    // Load the head page from DHT
    let Ok(head_page_key) = RecordKey::from_str(&remote_meta.head_page_key) else {
        return;
    };
    let remote_page_bytes = crate::veilid::sync_manager::read_subkey(
        head_page_key,
        crate::models::chat::feed::SUBKEY_PAGE_DATA,
        &secret,
        crate::compression::codec::CompressionDomain::Chat,
    )
    .await;
    let Ok(remote_page_bytes) = remote_page_bytes else {
        return;
    };
    let Ok(remote_page) = crate::helpers::automerge::from_automerge::<MessagePage>(&remote_page_bytes) else {
        return;
    };

    // Merge new messages into local page store
    let _guard = lock_store(feed_key_str.as_bytes()).await;

    let mut local_page = MessagePage::load_local_page(feed_key_str.as_bytes())
        .await
        .unwrap_or_default();

    let old_seq_end = local_page.page_seq_end;
    let mut changed = false;
    for msg in &remote_page.messages {
        if msg.seq > old_seq_end {
            local_page.messages.push(msg.clone());
            local_page.page_seq_end = local_page.page_seq_end.max(msg.seq);
            changed = true;
        }
    }

    if changed {
        local_page.messages.sort_by_key(|m| m.timestamp);
        if let Err(e) = local_page.save_local_page(feed_key_str.as_bytes()).await {
            warn!("Failed to save merged feed page: {e}");
        }

        // Update local feed meta
        let mut local_meta = ParticipantFeedMeta::load_local_meta(feed_key_str.as_bytes())
            .await
            .unwrap_or_default();
        local_meta.last_seq = local_meta.last_seq.max(remote_meta.last_seq);
        local_meta.last_message_at = local_meta.last_message_at.max(remote_meta.last_message_at);
        local_meta.head_page_key = remote_meta.head_page_key;
        if let Err(e) = local_meta.save_local_meta(feed_key_str.as_bytes()).await {
            warn!("Failed to save merged feed meta: {e}");
        }

        // Update ConversationIndex preview for the manifest
        update_conversation_preview_from_feed(&manifest_key_str, &username, &local_page).await;
    }
}

/// Updates the `ConversationIndex` preview from feed page data.
async fn update_conversation_preview_from_feed(
    manifest_key_str: &str,
    username: &str,
    page: &MessagePage,
) {
    let _guard = lock_store(username.as_bytes()).await;

    let Ok(mut conv_index) = ConversationIndex::load_local(username.as_bytes()).await else {
        return;
    };

    let Some(entry) = conv_index
        .conversations
        .iter_mut()
        .find(|c| c.conversation_record_key == manifest_key_str)
    else {
        return;
    };

    if let Some(last_msg) = page.messages.last()
        && last_msg.timestamp > entry.last_message_at
    {
        let old_last_at = entry.last_message_at;
        entry.last_message_at = last_msg.timestamp;
        entry.last_message_preview = last_msg
            .content
            .char_indices()
            .take_while(|(i, _)| *i < 50)
            .map(|(_, c)| c)
            .collect();

        let new_unread: u32 = page
            .messages
            .iter()
            .filter(|m| m.timestamp > old_last_at && m.sender_username != username)
            .count()
            .try_into()
            .unwrap_or(u32::MAX);
        entry.unread_count = entry.unread_count.saturating_add(new_unread);

        conv_index.last_updated = now_epoch_millis();
        conv_index
            .conversations
            .sort_by_key(|c| Reverse(c.last_message_at));
        if let Err(e) = conv_index.save_local(username.as_bytes()).await {
            warn!("Failed to update conversation index from feed: {e}");
        }
    }
}

/// Handle `ValueChange` for a manifest record.
///
/// Checks roster changes (subkey 1) to detect new members or removals.
pub(super) async fn handle_manifest_change(
    manifest_key_str: String,
    changed_subkeys: ValueSubkeyRangeSet,
    epoch: u64,
) {
    if !changed_subkeys.contains(SUBKEY_ROSTER) {
        return;
    }

    let username: Arc<str> = {
        let user_guard = USER.read();
        let Some(user) = user_guard.as_ref() else {
            return;
        };
        user.username_arc()
    };

    let Some(secret) = user::dht_secret_for_username(&username).await else {
        return;
    };

    if !session::is_current(epoch) {
        return;
    }

    let Ok(manifest_key) = RecordKey::from_str(&manifest_key_str) else {
        return;
    };

    // Load updated manifest metadata from DHT
    if let Ok(manifest) = dht_sync::load_manifest(manifest_key.clone(), &secret).await
        && let Err(e) = manifest.save_local_manifest(manifest_key_str.as_bytes()).await
    {
        warn!("Failed to save manifest locally: {e}");
    }

    // Load old roster for diffing before overwriting
    let old_feed_keys: HashSet<String> =
        ConversationRoster::load_local_roster(manifest_key_str.as_bytes())
            .await
            .map(|r| {
                r.active_members()
                    .filter(|m| !m.feed_key.is_empty())
                    .map(|m| m.feed_key.clone())
                    .collect()
            })
            .unwrap_or_default();

    // Load updated roster from DHT
    let Ok(roster) = dht_sync::load_roster(manifest_key, &secret).await else {
        return;
    };

    if let Err(e) = roster.save_local_roster(manifest_key_str.as_bytes()).await {
        warn!("Failed to save updated roster: {e}");
    }

    debug!(
        "Roster updated for manifest {manifest_key_str}: {} members",
        roster.members.len()
    );

    // Only pull feeds that are newly added (not in old roster)
    // Also start watching new feeds if this is the active conversation
    let my_dht_key = crate::USER
        .read()
        .as_ref()
        .map(|u| u.dht_key().to_string())
        .unwrap_or_default();
    for member in roster.active_members().filter(|m| !m.feed_key.is_empty()) {
        if !old_feed_keys.contains(&member.feed_key) {
            if member.identity_key != my_dht_key
                && let Ok(api) = crate::veilid::core::get_veilid_api().await
                && let Ok(ctx) = api.routing_context()
            {
                crate::veilid::core::watch_feed(&ctx, &member.feed_key, &manifest_key_str).await;
            }

            handle_feed_change(
                member.feed_key.clone(),
                manifest_key_str.clone(),
                ValueSubkeyRangeSet::single(0),
                epoch,
            )
            .await;
        }
    }
}
