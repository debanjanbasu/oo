use std::sync::Arc;

use dioxus::logger::tracing::warn;
use veilid_core::{NodeId, RecordKey, ValueSubkeyRangeSet};

use crate::{
    CONVERSATION_META, config,
    chat::{
        conversation::ConversationMetaSnapshot, invite::handle_conversation_invite,
        manager::is_watched_conversation, watcher::handle_conversation_change,
    },
    components::report_overlay_error,
    helpers::{async_utils::now_epoch_millis, spawn},
    storage::background_errors::report_nonfatal,
    session::epoch as session,
};

use super::wire::PeerSignal;

fn apply_typing_from_peer(key: Arc<str>, peer: Arc<str>, now: u64) {
    CONVERSATION_META.with_mut(|map| {
        let entry = map
            .entry(key)
            .or_insert_with(ConversationMetaSnapshot::default);
        if entry.typing_at > 0 && now.saturating_sub(entry.typing_at) > config::typing::STALE_MS {
            entry.typing_peers.clear();
        }
        entry.typing_peers.insert(peer);
        entry.typers_count = u32::try_from(entry.typing_peers.len()).unwrap_or(u32::MAX);
        entry.typing_at = now;
    });
}

fn clear_typing_entry(entry: &mut ConversationMetaSnapshot, peer: &str) {
    if entry.typing_peers.is_empty() {
        return;
    }
    if !entry.typing_peers.remove(peer) {
        return;
    }
    entry.typers_count = u32::try_from(entry.typing_peers.len()).unwrap_or(u32::MAX);
    if entry.typers_count == 0 {
        entry.typing_at = 0;
    }
}

fn clear_typing_from_peer(key: &str, peer: &str) {
    CONVERSATION_META.with_mut(|map| {
        if let Some(entry) = map.get_mut(key) {
            clear_typing_entry(entry, peer);
        }
    });
}

fn source_typing_peer(source_identity: &str) -> Arc<str> {
    Arc::from(source_identity)
}

fn conv_key_arc(conv_key: &RecordKey) -> Arc<str> {
    Arc::from(conv_key.to_string())
}

fn handle_typing_signal(conv_key: &RecordKey, source_identity: &str) {
    let key = conv_key_arc(conv_key);
    if !is_watched_conversation(&key) {
        return;
    }
    let now = now_epoch_millis();
    let epoch = session::current_epoch();
    let peer = source_typing_peer(source_identity);
    spawn(async move {
        if !session::is_current(epoch) {
            return;
        }
        apply_typing_from_peer(key, peer, now);
    });
}

fn handle_stop_typing_signal(conv_key: &RecordKey, source_identity: &str) {
    let key = conv_key_arc(conv_key);
    let epoch = session::current_epoch();
    let peer = source_typing_peer(source_identity);
    spawn(async move {
        if !session::is_current(epoch) {
            return;
        }
        clear_typing_from_peer(&key, &peer);
    });
}

/// Handles an incoming `AppMessage` by parsing it as a `PeerSignal` and
/// dispatching to the appropriate handler.
///
/// Rejects messages with no source identity to prevent anonymous/unauthenticated
/// peers from mutating local state.
pub fn handle_app_message(message: &[u8], source_key: Option<&NodeId>) {
    if source_key.is_none() {
        warn!("Rejected app_message with no source identity");
        return;
    }
    let Ok(signal) = PeerSignal::from_bytes(message) else {
        return;
    };

    match signal {
        PeerSignal::Typing {
            conv_key,
            sender_identity,
        } => {
            handle_typing_signal(&conv_key, &sender_identity.to_string());
        }
        PeerSignal::StopTyping {
            conv_key,
            sender_identity,
        } => {
            handle_stop_typing_signal(&conv_key, &sender_identity.to_string());
        }
        PeerSignal::ReadUpTo {
            conv_key,
            timestamp,
        } => {
            let key = conv_key_arc(&conv_key);
            let epoch = session::current_epoch();
            spawn(async move {
                if !session::is_current(epoch) {
                    return;
                }
                CONVERSATION_META.with_mut(|map| {
                    if let Some(entry) = map.get_mut(&*key)
                        && timestamp > entry.read_up_to
                    {
                        let now = now_epoch_millis();
                        let max_allowed = now + 60_000;
                        entry.read_up_to = timestamp.min(max_allowed);
                        entry.read_at = now;
                    }
                });
            });
        }
        PeerSignal::NewData {
            conv_key,
            member_subkey,
        } => {
            let conv_key_str = conv_key.to_string();
            spawn(async move {
                handle_conversation_change(
                    conv_key_str,
                    ValueSubkeyRangeSet::single(member_subkey),
                    crate::session::epoch::current_epoch(),
                )
                .await;
            });
        }
        PeerSignal::ConversationInvite {
            manifest_key,
            inviter_key,
        } => {
            let epoch = crate::session::epoch::current_epoch();
            let manifest_key_str = manifest_key.to_string();
            spawn(async move {
                if !crate::session::epoch::is_current(epoch) {
                    return;
                }
                if let Err(e) =
                    handle_conversation_invite(manifest_key, &manifest_key_str, inviter_key).await
                {
                    report_nonfatal("chat.signal", "Failed to handle conversation invite", e);
                    report_overlay_error(
                        "chat.signal",
                        "Failed to process an incoming conversation invite.",
                    );
                }
            });
        }
    }
}
