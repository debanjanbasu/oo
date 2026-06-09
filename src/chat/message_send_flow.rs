use std::{collections::HashSet, sync::Arc};

use anyhow::Result;
use dioxus::{logger::tracing::warn, prelude::*};

use crate::{
    chat::{
        conversation,
        feed::{FeedMessage, MessageKind, generate_msg_id, message_sort_key, record_chat_sample},
        local_store, record,
        signal::{self, PeerSignal},
    },
    config,
    helpers::{
        async_utils::now_epoch_millis, bounded_concurrency::map_bounded, store_lock::lock_store,
    },
    models::pending_operation::OpType,
    session::epoch as session,
    storage::background_errors::report_nonfatal,
    user::ctx::UserCtx,
    veilid::core::parse_record_key,
};

#[path = "message_send_cold_open.rs"]
mod cold_open;
#[path = "message_send_hooks.rs"]
pub(super) mod hooks;

#[derive(Clone, Default, PartialEq, Eq)]
pub struct ConversationLoadState {
    pub loading_head: bool,
    pub loading_history: bool,
    pub error: Option<String>,
}

#[derive(Clone, Copy)]
pub(super) struct MessageSendFlow {
    pub(super) messages: Signal<Vec<FeedMessage>>,
    pub(super) send_error: Signal<Option<String>>,
    pub(super) peer_keys: Signal<Vec<String>>,
    pub(super) load_state: Signal<ConversationLoadState>,
    pub(super) send_message: Callback<String>,
}

/// Resolves all peer identity keys from the roster (everyone except self).
pub(super) fn resolve_peer_keys(
    roster: &crate::chat::manifest::ConversationRoster,
    my_dht: &str,
) -> Vec<String> {
    roster
        .members
        .iter()
        .filter(|member| member.identity_key != my_dht)
        .map(|member| member.identity_key.clone())
        .collect()
}

pub(super) async fn load_peer_keys_for_conversation(ck: &str, my_dht: &str) -> Vec<String> {
    match local_store::load(ck).await {
        Ok(conv) => resolve_peer_keys(&conv.roster, my_dht),
        Err(e) => {
            report_nonfatal(
                "chat.hooks",
                "Failed to load conversation while resolving peer keys",
                format!("{ck}: {e}"),
            );
            Vec::new()
        }
    }
}

pub(super) fn key_is_current(current_key: &Signal<String>, ck: &str, epoch: u64) -> bool {
    session::is_current(epoch) && current_key.peek().as_str() == ck
}

/// Sends a signal to every peer concurrently. Fire-and-forget.
pub(super) fn signal_all_peers(peers: &[String], sig: &PeerSignal) {
    if peers.is_empty() {
        return;
    }
    let mut unique = Vec::with_capacity(peers.len());
    let mut seen = HashSet::with_capacity(peers.len());
    for peer in peers {
        if seen.insert(peer.as_str()) {
            unique.push(peer.clone());
        }
    }
    let total = unique.len();
    let sig = sig.clone();
    session::spawn_session_scoped(async move {
        let Some(message) = signal::prepare_signal_bytes(&sig).await else {
            return;
        };
        let (results, dropped) = map_bounded(unique, config::chat::MAX_SIGNAL_FANOUT, {
            let message = Arc::clone(&message);
            move |peer| {
                let message = Arc::clone(&message);
                async move { signal::send_prepared_signal(&peer, message).await }
            }
        })
        .await;
        let mut failed = 0u32;
        for delivered in results {
            if !delivered {
                failed += 1;
            }
        }
        if dropped > 0 {
            failed = failed.saturating_add(u32::try_from(dropped).unwrap_or(u32::MAX));
            report_nonfatal(
                "chat.signal",
                "Signal fanout worker dropped before completion",
                format!("dropped={dropped}"),
            );
        }

        if failed > 0 {
            report_nonfatal(
                "chat.signal",
                "Realtime delivery degraded",
                format!("{failed}/{total} peers unreachable — message queued for DHT sync"),
            );
        }
    });
}

/// Loads all messages for a conversation from local storage.
///
/// With SMPL records, all messages for a conversation are stored locally
/// under the manifest key. Remote feed changes are merged into this
/// single local page.
pub(super) async fn load_all_feed_messages(manifest_key: &str) -> Result<Vec<FeedMessage>> {
    Ok(local_store::load(manifest_key).await?.messages)
}

/// Loads only messages after `offset` from local storage.
///
/// Used for incremental append: when the signal already holds `offset`
/// messages, this returns only the tail that the watcher added since last
/// load. Returns an empty Vec when there are no new messages.
pub(super) async fn load_feed_messages_since(
    manifest_key: &str,
    offset: usize,
) -> Result<Vec<FeedMessage>> {
    let all = local_store::load(manifest_key).await?.messages;
    if all.len() <= offset {
        return Ok(Vec::new());
    }
    Ok(all[offset..].to_vec())
}

fn insert_sorted_message(messages: &mut Vec<FeedMessage>, msg: FeedMessage) {
    let sort_key = message_sort_key(&msg);
    let insert_at = messages.partition_point(|current| message_sort_key(current) <= sort_key);
    if insert_at == messages.len() {
        messages.push(msg);
    } else {
        messages.insert(insert_at, msg);
    }
}

fn rollback_optimistic_message(
    messages: &mut Signal<Vec<FeedMessage>>,
    msg: &FeedMessage,
    epoch: u64,
) {
    if !session::is_current(epoch) {
        return;
    }
    let mut current = messages.write();
    if current.last().is_some_and(|m| m.msg_id == msg.msg_id) {
        current.pop();
    } else {
        current.retain(|m| m.msg_id != msg.msg_id);
    }
}

/// Clears the unread count for a conversation in the local `ConversationIndex`.
async fn clear_unread_for_conversation(conv_key: &str) {
    conversation::mutate_entry(conv_key, |entry| {
        if entry.unread_count == 0 {
            return false;
        }
        entry.unread_count = 0;
        true
    })
    .await;
}
/// Enqueue feed sync and signal peers if successful.
async fn enqueue_and_signal(
    ck: &str,
    my_member_subkey: u32,
    peers: &[String],
    send_error: &mut Signal<Option<String>>,
) {
    let enqueue_ok = if let Some(ctx) = UserCtx::try_current() {
        match ctx.enqueue_for_target(OpType::ConvFeedSync, ck).await {
            Ok(()) => true,
            Err(e) => {
                report_nonfatal("chat.hooks", "Failed to enqueue conv feed sync", e);
                send_error.set(Some(
                    "Message saved locally, but sync is delayed. It will retry automatically."
                        .to_string(),
                ));
                false
            }
        }
    } else {
        false
    };

    if enqueue_ok
        && let Ok(conv_dht_key) = parse_record_key(ck)
        && let Some(sender_identity) =
            UserCtx::try_current().and_then(|c| parse_record_key(&c.dht_key).ok())
    {
        signal_all_peers(
            peers,
            &PeerSignal::StopTyping {
                conv_key: conv_dht_key.clone(),
                sender_identity: sender_identity.clone(),
                proof: None,
            },
        );
        signal_all_peers(
            peers,
            &PeerSignal::NewData {
                conv_key: conv_dht_key,
                sender_identity,
                member_subkey: my_member_subkey,
                proof: None,
            },
        );
    }
}

/// Send a message: append to local page keyed by manifest key, enqueue for DHT sync.
pub(super) async fn do_send_message(
    ck: &str,
    identity: Option<UserCtx>,
    epoch: u64,
    messages: &mut Signal<Vec<FeedMessage>>,
    send_error: &mut Signal<Option<String>>,
    text: Arc<str>,
) {
    let Some(UserCtx {
        ref username,
        ref dht_key,
        ..
    }) = identity
    else {
        return;
    };

    let (my_member_subkey, peers, timestamp) = {
        let guard = lock_store(ck.as_bytes()).await;

        let mut conv = match local_store::load(ck).await {
            Ok(conv) => conv,
            Err(e) => {
                report_nonfatal(
                    "chat.hooks",
                    "Failed to load conversation before send",
                    format!("{ck}: {e}"),
                );
                send_error.set(Some(
                    "Conversation could not be loaded. Please reopen it and try again.".to_string(),
                ));
                return;
            }
        };
        if !conv.has_conv_key() {
            warn!("Cannot send message: conversation key not initialized for {ck}");
            send_error.set(Some(
                "Conversation key is not ready yet. Please wait and try again.".to_string(),
            ));
            return;
        }
        let peers = resolve_peer_keys(&conv.roster, dht_key.as_ref());
        let Some(my_member_subkey) = conv
            .roster
            .members
            .iter()
            .position(|member| member.identity_key == dht_key.as_ref())
            .map(record::member_feed_subkey)
        else {
            warn!("Cannot send NewData nudge: sender not found in roster for {ck}");
            send_error.set(Some(
                "Unable to send in this conversation right now. Please reopen it and try again."
                    .to_string(),
            ));
            return;
        };

        let next_seq = conv.my_feed_meta.last_seq + 1;
        let timestamp = now_epoch_millis();
        let msg = FeedMessage {
            seq: next_seq,
            sender_username: Arc::clone(username),
            content: Arc::clone(&text),
            timestamp,
            kind: MessageKind::Text,
            msg_id: generate_msg_id(),
        };
        record_chat_sample(username, text.as_ref());

        insert_sorted_message(&mut conv.messages, msg.clone());
        conv.my_feed_meta.last_seq = next_seq;
        conv.my_feed_meta.last_message_at = timestamp;

        if session::is_current(epoch) {
            let mut current = messages.write();
            insert_sorted_message(&mut current, msg.clone());
        }

        if let Err(e) = local_store::save(ck, conv).await {
            rollback_optimistic_message(messages, &msg, epoch);
            report_nonfatal("chat.hooks", "Failed to save conversation locally", e);
            send_error.set(Some(
                "Message could not be saved locally. Please try again.".to_string(),
            ));
            return;
        }

        drop(guard);
        (my_member_subkey, peers, timestamp)
    };

    enqueue_and_signal(ck, my_member_subkey, &peers, send_error).await;

    conversation::update_conversation_preview(ck, text.as_ref(), timestamp, None).await;
}
