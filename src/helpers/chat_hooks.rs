//! Chat store hook: loads messages from participant feeds, watches for remote
//! changes, provides send/typing actions. Uses session epoch guards and
//! per-key store locks.

use std::{cmp::Reverse, str::FromStr, sync::Arc};

use anyhow::Result;
use dioxus::{logger::tracing::warn, prelude::*};
use veilid_core::RecordKey;

use crate::{
    helpers::{
        async_utils::now_epoch_millis,
        session,
        spawn,
        store_lock::lock_store,
        sync::store_trait::DhtSyncable,
    },
    models::{
        chat::{
            conversation::ConversationIndex,
            feed::{FeedMessage, MessageKind, MessagePage, ParticipantFeedMeta},
            manifest::ConversationRoster,
        },
        pending_operation::{OpType, PendingOperation},
        user,
    },
    queue::{pending_ops, sync_queue},
    veilid::{
        dht_sync,
        peer_signal::{self, PeerSignal},
        core::{watch_conversation, unwatch_conversation},
    },
    CONVERSATION_META, USER,
};

/// Typing indicator expiry threshold (5 seconds).
const TYPING_EXPIRY_MS: u64 = 5000;

/// Authenticated user identity snapshot. Uses `Arc<str>` to avoid
/// heap-allocating a new `String` on every `USER` signal read.
#[derive(Clone, PartialEq)]
struct Identity {
    username: Arc<str>,
    keypair: Option<veilid_core::KeyPair>,
    dht_key: Arc<str>,
}

#[derive(Clone, Copy)]
pub struct ChatStore {
    pub messages: Signal<Vec<FeedMessage>>,
    pub is_typing: Memo<bool>,
    pub send_message: Callback<String>,
    pub send_typing: Callback<()>,
}

/// Loads messages from all member feeds for a conversation (manifest key).
///
/// Reads the roster to find all feeds, loads each feed's head page from
/// local store, merges by timestamp, and returns the combined list.
async fn load_all_feed_messages(manifest_key: &str) -> Result<Vec<FeedMessage>> {
    let roster = ConversationRoster::load_local_roster(manifest_key.as_bytes()).await?;

    let mut all_messages = Vec::new();
    for member in roster.members.iter().filter(|m| !m.feed_key.is_empty()) {
        let page = MessagePage::load_local_page(member.feed_key.as_bytes()).await?;
        all_messages.extend(page.messages);
    }

    all_messages.sort_by_key(|m| m.timestamp);
    Ok(all_messages)
}

/// Resolves the user's own feed key for a conversation from the local roster.
async fn resolve_own_feed_key(manifest_key: &str, username: &str) -> Option<String> {
    let roster = ConversationRoster::load_local_roster(manifest_key.as_bytes())
        .await
        .ok()?;
    roster
        .find_member(username)
        .filter(|m| !m.feed_key.is_empty())
        .map(|m| m.feed_key.clone())
}

/// Clears the unread count for a conversation in the local `ConversationIndex`.
async fn clear_unread_for_conversation(conv_key: &str, username: &str) {
    let _guard = lock_store(username.as_bytes()).await;
    let Ok(mut conv_index) = ConversationIndex::load_local(username.as_bytes()).await else {
        return;
    };
    if let Some(entry) = conv_index
        .conversations
        .iter_mut()
        .find(|c| c.conversation_record_key == conv_key)
        && entry.unread_count > 0
    {
        entry.unread_count = 0;
        conv_index.last_updated = now_epoch_millis();
        if let Err(e) = conv_index.save_local(username.as_bytes()).await {
            warn!("Failed to clear unread count: {e}");
        }
    }
}

/// Updates `ConversationIndex` preview after sending a message.
async fn update_conversation_preview(conv_key: &str, username: &str, content: &str, timestamp: u64) {
    let _guard = lock_store(username.as_bytes()).await;
    let Ok(mut conv_index) = ConversationIndex::load_local(username.as_bytes()).await else {
        return;
    };
    if let Some(entry) = conv_index
        .conversations
        .iter_mut()
        .find(|c| c.conversation_record_key == conv_key)
    {
        entry.last_message_at = timestamp;
        entry.last_message_preview = content
            .char_indices()
            .take_while(|(i, _)| *i < 50)
            .map(|(_, c)| c)
            .collect();
        conv_index.last_updated = now_epoch_millis();
        conv_index
            .conversations
            .sort_by_key(|c| Reverse(c.last_message_at));
        if let Err(e) = conv_index.save_local(username.as_bytes()).await {
            warn!("Failed to update conversation preview: {e}");
        }
    }
}

/// Initial message load: load all feeds, set messages, and eagerly load roster.
async fn load_and_set_messages(
    key_memo: Memo<String>,
    identity_memo: Memo<Option<Identity>>,
    mut messages: Signal<Vec<FeedMessage>>,
) {
    let ck = key_memo();
    let identity = identity_memo();
    let epoch = session::current_epoch();

    // Try to load roster from DHT if we have identity
    if let Some(Identity { ref username, keypair: Some(_), .. }) = identity
        && let Ok(manifest_key) = RecordKey::from_str(&ck)
        && let Some(secret) = user::dht_secret_for_username(username).await
    {
        // Load roster from DHT and save locally
        if let Ok(roster) = dht_sync::load_roster(manifest_key, &secret).await
            && let Err(e) = roster.save_local_roster(ck.as_bytes()).await
        {
            warn!("Failed to save roster locally: {e}");
        }

        // Clear unread when opening conversation
        clear_unread_for_conversation(&ck, username).await;
    }

    match load_all_feed_messages(&ck).await {
        Ok(msgs) => {
            if session::is_current(epoch) {
                let last_ts = msgs.last().map_or(0, |m| m.timestamp);
                messages.set(msgs);
                if last_ts > 0
                    && let Ok(conv_dht_key) = RecordKey::from_str(&ck)
                    && let Some(ref id) = identity
                {
                    let username = Arc::clone(&id.username);
                    let ck = ck.clone();
                    spawn(async move {
                        if let Some(contact_dht_key) = resolve_contact_identity(&ck, &username).await {
                            peer_signal::send_signal(
                                &contact_dht_key,
                                &PeerSignal::ReadUpTo { conv_key: conv_dht_key, timestamp: last_ts },
                            )
                            .await;
                        }
                    });
                }
            }
        }
        Err(e) => warn!("Failed to load feed messages: {e}"),
    }

    // Seed ConversationMetaSnapshot
    if session::is_current(epoch) {
        CONVERSATION_META.write().entry(ck).or_default();
    }
}

/// Send a message: append to own feed's head page, enqueue for DHT sync.
async fn do_send_message(
    ck: &str,
    identity: Option<Identity>,
    epoch: u64,
    messages: &mut Signal<Vec<FeedMessage>>,
    text: &str,
) {
    let Some(Identity { ref username, .. }) = identity else {
        return;
    };

    let Some(feed_key) = resolve_own_feed_key(ck, username).await else {
        warn!("No feed key found for user {username} in conversation {ck}");
        return;
    };

    let guard = lock_store(feed_key.as_bytes()).await;

    // Load current feed meta and head page
    let mut meta = ParticipantFeedMeta::load_local_meta(feed_key.as_bytes())
        .await
        .unwrap_or_default();
    let mut page = MessagePage::load_local_page(feed_key.as_bytes())
        .await
        .unwrap_or_default();

    // Create and add message
    let next_seq = meta.last_seq + 1;
    let msg = FeedMessage {
        seq: next_seq,
        sender_username: username.to_string(),
        content: text.to_string(),
        timestamp: now_epoch_millis(),
        kind: MessageKind::Text,
    };

    page.add_message(msg.clone());
    meta.last_seq = next_seq;
    meta.last_message_at = msg.timestamp;

    if let Err(e) = page.save_local_page(feed_key.as_bytes()).await {
        warn!("Failed to save message page locally: {e}");
        return;
    }

    if page.is_full()
        && let Some(Identity { keypair: Some(ref kp), .. }) = identity
        && let Ok(schema) = veilid_core::DHTSchema::dflt(1)
    {
        match crate::veilid::dht_store::create_record_with_keypair(schema, kp.clone()).await {
            Ok(new_page_key) => {
                let new_page = MessagePage {
                    prev_page_key: meta.head_page_key.clone(),
                    page_seq_start: next_seq + 1,
                    ..MessagePage::default()
                };
                meta.head_page_key = new_page_key.to_string();
                if let Err(e) = new_page.save_local_page(new_page_key.to_string().as_bytes()).await {
                    warn!("Failed to save rotated page locally: {e}");
                }
                if let Err(e) = crate::veilid::dht_store::close_record(new_page_key).await {
                    warn!("Failed to close new page record: {e}");
                }
            }
            Err(e) => warn!("Failed to create page record for rotation: {e}"),
        }
    }

    if let Err(e) = meta.save_local_meta(feed_key.as_bytes()).await {
        warn!("Failed to save feed meta locally: {e}");
        return;
    }

    // Enqueue for DHT sync
    let seq = pending_ops::next_sequence_number();
    let mut op = PendingOperation::new(username, OpType::FeedMessages, Vec::new(), seq);
    op.target_key = Some(feed_key.clone());
    if let Err(e) = pending_ops::enqueue(op).await {
        warn!("Failed to enqueue feed message sync: {e}");
    }
    sync_queue::notify_sync();

    drop(guard);

    if session::is_current(epoch) {
        messages.write().push(msg.clone());
    }

    // Send StopTyping + NewData nudge directly to peers
    if let Ok(conv_dht_key) = RecordKey::from_str(ck)
        && let Ok(feed_record_key) = RecordKey::from_str(&feed_key)
        && let Some(contact_dht_key) = resolve_contact_identity(ck, username).await
    {
        peer_signal::send_signal(
            &contact_dht_key,
            &PeerSignal::StopTyping { conv_key: conv_dht_key.clone() },
        )
        .await;
        peer_signal::send_signal(
            &contact_dht_key,
            &PeerSignal::NewData { conv_key: conv_dht_key, feed_key: feed_record_key },
        )
        .await;
    }

    update_conversation_preview(ck, username, &msg.content, msg.timestamp).await;
}

/// Typing is ephemeral — if the peer is offline, the indicator is simply dropped.
async fn do_send_typing(ck: &str, identity: Option<Identity>) {
    let Some(Identity { ref username, .. }) = identity else {
        return;
    };
    let Ok(conv_dht_key) = RecordKey::from_str(ck) else {
        return;
    };

    if let Some(contact_dht_key) = resolve_contact_identity(ck, username).await {
        peer_signal::send_signal(
            &contact_dht_key,
            &PeerSignal::Typing { conv_key: conv_dht_key },
        )
        .await;
    }
}

/// Resolves a contact's identity DHT key from the local `ContactList`,
/// given a conversation record key. Returns `None` if not found.
async fn resolve_contact_identity(conv_key: &str, username: &str) -> Option<String> {
    use crate::models::chat::contact::ContactList;
    let list = ContactList::load_local(username.as_bytes()).await.ok()?;
    list.contacts
        .iter()
        .find(|c| c.conversation_record_key == conv_key)
        .map(|c| c.dht_key.clone())
}

pub fn use_chat_store(conversation_key: String) -> ChatStore {
    let mut messages = use_signal(Vec::<FeedMessage>::new);
    let key_memo = use_memo(move || conversation_key.clone());

    // Arc<str> clones are refcount bumps, not heap allocations.
    let identity_memo = use_memo(move || {
        USER.read().as_ref().map(|u| Identity {
            username: u.username_arc(),
            keypair: u.keypair.clone(),
            dht_key: u.dht_key_arc(),
        })
    });

    // 1. Load messages from all feeds and eagerly load roster
    use_resource(move || load_and_set_messages(key_memo, identity_memo, messages));

    // Re-fetch from local feeds when meta snapshot changes (e.g. new data nudge)
    let meta_version = use_memo(move || {
        CONVERSATION_META
            .read()
            .get(&key_memo())
            .map(|snap| (snap.read_up_to, snap.read_at))
    });

    use_effect(move || {
        let _ = meta_version();
        let ck = key_memo();
        let epoch = session::current_epoch();
        spawn(async move {
            match load_all_feed_messages(&ck).await {
                Ok(msgs) => {
                    if session::is_current(epoch) {
                        messages.set(msgs);
                    }
                }
                Err(e) => warn!("Failed to reload feed messages: {e}"),
            }
        });
    });

    // 2. Watch/Unwatch conversation (manifest key)
    let mut prev_watched_key = use_signal(|| Option::<String>::None);
    use_effect(move || {
        let key = key_memo();
        let old_key = prev_watched_key.replace(Some(key.clone()));
        spawn(async move {
            if let Some(ref old) = old_key {
                CONVERSATION_META.write().remove(old);
                unwatch_conversation(old).await;
            }
            watch_conversation(&key).await;
        });
    });

    use_drop(move || {
        if let Some(key) = prev_watched_key.peek().clone() {
            CONVERSATION_META.write().remove(&key);
            spawn(async move {
                unwatch_conversation(&key).await;
            });
        }
    });

    // 3. Typing status
    let is_typing = use_memo(move || {
        CONVERSATION_META.read().get(&key_memo()).is_some_and(|snap| {
            snap.typing_at > 0
                && now_epoch_millis().saturating_sub(snap.typing_at) < TYPING_EXPIRY_MS
        })
    });

    // 4. Send message — writes to own feed only
    let send_message = Callback::new(move |text: String| {
        let text = text.trim().to_string();
        if text.is_empty() {
            return;
        }

        let ck = key_memo();
        let identity = identity_memo();
        let epoch = session::current_epoch();

        spawn(async move {
            do_send_message(&ck, identity, epoch, &mut messages, &text).await;
        });
    });

    let send_typing = Callback::new(move |()| {
        let ck = key_memo();
        let identity = identity_memo();
        spawn(async move {
            do_send_typing(&ck, identity).await;
        });
    });

    ChatStore {
        messages,
        is_typing,
        send_message,
        send_typing,
    }
}
