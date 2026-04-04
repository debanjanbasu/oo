//! Chat store hook: loads messages from participant feeds, watches for remote
//! changes, provides send/typing actions. Uses session epoch guards and
//! per-key store locks.

use std::{str::FromStr, sync::Arc};

use anyhow::Result;
use dioxus::{logger::tracing::warn, prelude::*};
use veilid_core::RecordKey;

use crate::{
    chat::{
        feed::{FeedMessage, MessageKind},
        local_store,
        manager::{unwatch_conversation, watch_conversation},
        record,
        signal::{self, PeerSignal},
    },
    helpers::{
        async_utils::now_epoch_millis,
        session,
        spawn,
        store_lock::lock_store,
        user_ctx::UserCtx,
    },
    models::pending_operation::{OpType, PendingOperation},
    sync::{pending_ops, queue as sync_queue},
    CONVERSATION_META,
};

/// Typing indicator expiry threshold (5 seconds).
const TYPING_EXPIRY_MS: u64 = 5000;

#[derive(Clone, Copy)]
pub struct ChatStore {
    pub messages: Signal<Vec<FeedMessage>>,
    pub is_typing: Memo<bool>,
    pub send_message: Callback<String>,
    pub send_typing: Callback<()>,
}

/// Resolves all peer identity keys from the roster (everyone except self).
fn resolve_peer_keys(roster: &crate::chat::manifest::ConversationRoster, my_dht: &str) -> Vec<String> {
    roster.members.iter()
        .filter(|m| m.identity_key != my_dht)
        .map(|m| m.identity_key.clone())
        .collect()
}

/// Sends a signal to every peer concurrently. Fire-and-forget.
fn signal_all_peers(peers: &[String], sig: &PeerSignal) {
    for peer in peers {
        let peer = peer.clone();
        let sig = sig.clone();
        spawn(async move {
            signal::send_signal(&peer, &sig).await;
        });
    }
}

/// Loads all messages for a conversation from local storage.
///
/// With SMPL records, all messages for a conversation are stored locally
/// under the manifest key. Remote feed changes are merged into this
/// single local page.
async fn load_all_feed_messages(manifest_key: &str) -> Result<Vec<FeedMessage>> {
    let conv = local_store::load(manifest_key).await?;
    let mut messages = conv.messages;
    messages.sort_by_key(|m| m.timestamp);
    Ok(messages)
}

/// Cold-start hydration: pull conversation data from DHT when the local
/// store has no cached conversation key (new device scenario).
/// Delegates to the shared [`record::hydrate_conversation`] function.
async fn hydrate_conversation_from_dht(
    manifest_key: RecordKey,
    manifest_key_str: &str,
    ctx: &UserCtx,
) -> Result<local_store::LocalConversation> {
    let kp = ctx.keypair.as_ref().context("No keypair")?;
    record::hydrate_conversation(
        manifest_key,
        manifest_key_str,
        ctx.account_id.as_ref(),
        &ctx.dht_key,
        kp,
    )
    .await
}

/// Clears the unread count for a conversation in the local `ConversationIndex`.
async fn clear_unread_for_conversation(conv_key: &str) {
    super::conversation::mutate_entry(conv_key, |entry| {
        if entry.unread_count == 0 {
            return false;
        }
        entry.unread_count = 0;
        true
    }).await;
}

/// Initial message load: load all feeds, eagerly load roster, and resolve
/// the contact's DHT key from the roster into a cached signal.
async fn load_and_set_messages(
    key_memo: Memo<String>,
    identity_memo: Memo<Option<UserCtx>>,
    mut messages: Signal<Vec<FeedMessage>>,
    mut peer_keys: Signal<Vec<String>>,
) {
    let ck = key_memo();
    let identity = identity_memo();
    let epoch = session::current_epoch();

    // Try to load roster from DHT if we have identity
    if let Some(ref ctx) = identity
        && ctx.keypair.is_some()
        && let Ok(manifest_key) = RecordKey::from_str(&ck)
    {
        let conv = local_store::load(&ck).await.unwrap_or_default();
        if conv.has_conv_key() {
            // Warm path: conversation key already cached
            let secret = conv.conv_secret();
            if let Ok(roster) = record::load_roster(manifest_key, &secret).await {
                let resolved = resolve_peer_keys(&roster, &ctx.dht_key);
                if session::is_current(epoch) {
                    peer_keys.set(resolved);
                }
                let mut updated = conv;
                updated.roster = roster;
                if let Err(e) = local_store::save(&ck, &updated).await {
                    warn!("Failed to save roster locally: {e}");
                }
            }
        } else {
            // Cold-start: new device, no cached conversation key.
            // Pull everything from DHT: key ring → secret → manifest/roster/messages.
            match hydrate_conversation_from_dht(manifest_key, &ck, ctx).await {
                Ok(conv) => {
                    let resolved = resolve_peer_keys(&conv.roster, &ctx.dht_key);
                    if session::is_current(epoch) {
                        peer_keys.set(resolved);
                    }
                }
                Err(e) => warn!("Cold-start hydration failed for {ck}: {e}"),
            }
        }

        clear_unread_for_conversation(&ck).await;
    }

    match load_all_feed_messages(&ck).await {
        Ok(msgs) => {
            if session::is_current(epoch) {
                let last_ts = msgs.last().map_or(0, |m| m.timestamp);
                messages.set(msgs);
                if last_ts > 0
                    && let Ok(conv_dht_key) = RecordKey::from_str(&ck)
                    && identity.is_some()
                {
                    let peers = peer_keys.peek().clone();
                    let sig = PeerSignal::ReadUpTo { conv_key: conv_dht_key, timestamp: last_ts };
                    signal_all_peers(&peers, &sig);
                }
            }
        }
        Err(e) => warn!("Failed to load feed messages: {e}"),
    }

    // Seed ConversationMetaSnapshot
    if session::is_current(epoch) {
        CONVERSATION_META.write().entry(Arc::from(&*ck)).or_default();
    }
}

/// Send a message: append to local page keyed by manifest key, enqueue for DHT sync.
async fn do_send_message(
    ck: &str,
    identity: Option<UserCtx>,
    epoch: u64,
    messages: &mut Signal<Vec<FeedMessage>>,
    text: &str,
    peers: Vec<String>,
) {
    let Some(UserCtx { ref username, ref dht_key, .. }) = identity else {
        return;
    };

    let _guard = lock_store(ck.as_bytes()).await;

    let mut conv = local_store::load(ck).await.unwrap_or_default();
    if !conv.has_conv_key() {
        warn!("Cannot send message: conversation key not initialized for {ck}");
        return;
    }
    let mut meta = conv.my_feed_meta.clone();
    let mut page = conv.as_message_page();

    let next_seq = meta.last_seq + 1;
    let timestamp = now_epoch_millis();
    let content = text.to_string();
    let msg = FeedMessage {
        seq: next_seq,
        sender_username: username.to_string(),
        content: content.clone(),
        timestamp,
        kind: MessageKind::Text,
    };

    page.add_message(msg);
    meta.last_seq = next_seq;
    meta.last_message_at = timestamp;

    let Some(my_member_subkey) = conv
        .roster
        .members
        .iter()
        .position(|m| m.identity_key == dht_key.as_ref())
        .map(record::member_feed_subkey)
    else {
        warn!("Cannot send NewData nudge: sender not found in roster for {ck}");
        return;
    };

    conv.messages = page.messages;
    conv.my_feed_meta = meta;
    if let Err(e) = local_store::save(ck, &conv).await {
        warn!("Failed to save conversation locally: {e}");
        return;
    }

    // Enqueue for DHT sync — target is the conversation (SMPL) record key
    let seq = pending_ops::next_sequence_number();
    let mut op = PendingOperation::new(username, OpType::ConvFeedSync, Vec::new(), seq);
    op.target_key = Some(ck.to_string());
    if let Err(e) = pending_ops::enqueue(op).await {
        warn!("Failed to enqueue conv feed sync: {e}");
    }
    sync_queue::notify_sync();

    if session::is_current(epoch) {
        messages.write().push(FeedMessage {
            seq: next_seq,
            sender_username: username.to_string(),
            content: content.clone(),
            timestamp,
            kind: MessageKind::Text,
        });
    }

    // Send StopTyping + NewData nudge to all peers
    if let Ok(conv_dht_key) = RecordKey::from_str(ck) {
        signal_all_peers(
            &peers,
            &PeerSignal::StopTyping { conv_key: conv_dht_key.clone() },
        );
        signal_all_peers(
            &peers,
            &PeerSignal::NewData { conv_key: conv_dht_key, member_subkey: my_member_subkey },
        );
    }

    super::conversation::update_conversation_preview(ck, &content, timestamp, None).await;
}

/// Typing is ephemeral — if a peer is offline, the indicator is simply dropped.
fn do_send_typing(ck: &str, peers: &[String]) {
    let Ok(conv_dht_key) = RecordKey::from_str(ck) else {
        return;
    };
    signal_all_peers(
        peers,
        &PeerSignal::Typing { conv_key: conv_dht_key },
    );
}

pub fn use_chat_store(conversation_key: String) -> ChatStore {
    let mut messages = use_signal(Vec::<FeedMessage>::new);
    let key_memo = use_memo(move || conversation_key.clone());

    let identity_memo = use_memo(UserCtx::try_current);

    let mut peer_keys = use_signal(Vec::<String>::new);

    // 1. Load messages from all feeds and eagerly load roster
    use_resource(move || load_and_set_messages(key_memo, identity_memo, messages, peer_keys));

    // Re-fetch from local feeds when meta snapshot changes (e.g. new data nudge)
    let meta_version = use_memo(move || {
        CONVERSATION_META
            .read()
            .get(key_memo().as_str())
            .map(|snap| (snap.read_up_to, snap.read_at, snap.last_feed_update))
    });

    use_effect(move || {
        let _ = meta_version();
        let ck = key_memo();
        let identity = identity_memo();
        let epoch = session::current_epoch();
        spawn(async move {
            // Refresh peer keys from local roster in case it changed
            if let Ok(conv) = local_store::load(&ck).await {
                let my_dht = identity.as_ref().map_or("", |id| id.dht_key.as_ref());
                let resolved = resolve_peer_keys(&conv.roster, my_dht);
                if session::is_current(epoch) {
                    peer_keys.set(resolved);
                }
            }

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
        let old = prev_watched_key.replace(Some(key.clone()));
        spawn(async move {
            if let Some(old) = old {
                CONVERSATION_META.write().remove(old.as_str());
                unwatch_conversation(&old).await;
            }
            watch_conversation(&key).await;
        });
    });

    use_drop(move || {
        if let Some(key) = prev_watched_key.peek().clone() {
            CONVERSATION_META.write().remove(key.as_str());
            spawn(async move {
                unwatch_conversation(&key).await;
            });
        }
    });

    // 3. Typing status
    let is_typing = use_memo(move || {
        CONVERSATION_META.read().get(key_memo().as_str()).is_some_and(|snap| {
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
        let peers = peer_keys.peek().clone();

        spawn(async move {
            do_send_message(&ck, identity, epoch, &mut messages, &text, peers).await;
        });
    });

    let send_typing = Callback::new(move |()| {
        let ck = key_memo();
        let peers = peer_keys.peek().clone();
        do_send_typing(&ck, &peers);
    });

    ChatStore {
        messages,
        is_typing,
        send_message,
        send_typing,
    }
}
