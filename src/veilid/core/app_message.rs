//! Incoming `AppMessage` dispatch — parses `PeerSignal` and routes to handlers.

use dioxus::logger::tracing::debug;
use veilid_core::ValueSubkeyRangeSet;

use crate::{
    helpers::spawn,
    models::chat::conversation::ConversationMetaSnapshot,
    veilid::peer_signal,
    CONVERSATION_META,
};

use super::{
    invite::{handle_conversation_invite, handle_conversation_join},
    watches::is_watched_conversation,
};

/// Handles an incoming `AppMessage` by parsing it as a `PeerSignal` and
/// dispatching to the appropriate handler.
pub(super) fn handle_app_message(message: &[u8]) {
    let signal = match peer_signal::PeerSignal::from_bytes(message) {
        Ok(s) => s,
        Err(e) => {
            debug!("Ignoring unparseable app_message ({} bytes): {e}", message.len());
            return;
        }
    };

    debug!("Received direct signal: {signal:?}");

    match signal {
        peer_signal::PeerSignal::Typing { conv_key } => {
            let key_str = conv_key.to_string();
            if is_watched_conversation(&key_str) {
                CONVERSATION_META.with_mut(|map| {
                    let entry = map.entry(key_str).or_insert_with(ConversationMetaSnapshot::default);
                    entry.typing_at = crate::helpers::async_utils::now_epoch_millis();
                });
            }
        }
        peer_signal::PeerSignal::StopTyping { conv_key } => {
            let key_str = conv_key.to_string();
            CONVERSATION_META.with_mut(|map| {
                if let Some(entry) = map.get_mut(&key_str) {
                    entry.typing_at = 0;
                }
            });
        }
        peer_signal::PeerSignal::ReadUpTo { conv_key, timestamp } => {
            let key_str = conv_key.to_string();
            CONVERSATION_META.with_mut(|map| {
                if let Some(entry) = map.get_mut(&key_str)
                    && timestamp > entry.read_up_to
                {
                    entry.read_up_to = timestamp;
                    entry.read_at = crate::helpers::async_utils::now_epoch_millis();
                }
            });
        }
        peer_signal::PeerSignal::NewData { conv_key, feed_key } => {
            let conv_key_str = conv_key.to_string();
            let feed_key_str = feed_key.to_string();
            spawn(async move {
                crate::veilid::dht_watcher::handle_feed_change(
                    feed_key_str,
                    conv_key_str,
                    ValueSubkeyRangeSet::single(0),
                    crate::helpers::session::current_epoch(),
                )
                .await;
            });
        }
        peer_signal::PeerSignal::ConversationInvite { manifest_key } => {
            let manifest_key_str = manifest_key.to_string();
            debug!("Received conversation invite for manifest {manifest_key_str}");
            spawn(async move {
                handle_conversation_invite(manifest_key, &manifest_key_str).await;
            });
        }
        peer_signal::PeerSignal::ConversationJoin { manifest_key, feed_key: _ } => {
            let manifest_key_str = manifest_key.to_string();
            debug!("Received conversation join for manifest {manifest_key_str}");
            spawn(async move {
                handle_conversation_join(manifest_key, &manifest_key_str).await;
            });
        }
    }
}
