use dioxus::prelude::*;

use crate::{
    CONVERSATION_META, chat::signal::PeerSignal, helpers::async_utils::now_epoch_millis,
    veilid::core::parse_record_key,
};

use super::message_send_flow::signal_all_peers;

/// Typing indicator expiry threshold (5 seconds).
const TYPING_EXPIRY_MS: u64 = 5000;

#[derive(Clone, Copy)]
pub(super) struct TypingFlow {
    pub(super) is_typing: Memo<bool>,
    pub(super) send_typing: Callback<()>,
}

/// Typing is ephemeral — if a peer is offline, the indicator is simply dropped.
fn do_send_typing(ck: &str, peers: &[String]) {
    let Ok(conv_dht_key) = parse_record_key(ck) else {
        return;
    };
    signal_all_peers(
        peers,
        &PeerSignal::Typing {
            conv_key: conv_dht_key,
        },
    );
}

fn use_typing_state(key_memo: Memo<String>) -> Memo<bool> {
    use_memo(move || {
        CONVERSATION_META
            .read()
            .get(key_memo().as_str())
            .is_some_and(|snap| {
                snap.typing_at > 0
                    && now_epoch_millis().saturating_sub(snap.typing_at) < TYPING_EXPIRY_MS
            })
    })
}

fn use_send_typing(key_memo: Memo<String>, peer_keys: Signal<Vec<String>>) -> Callback<()> {
    Callback::new(move |()| {
        let ck = key_memo();
        let peers = peer_keys.peek();
        do_send_typing(&ck, peers.as_slice());
    })
}

pub(super) fn use_typing_state_action(
    key_memo: Memo<String>,
    peer_keys: Signal<Vec<String>>,
) -> TypingFlow {
    TypingFlow {
        is_typing: use_typing_state(key_memo),
        send_typing: use_send_typing(key_memo, peer_keys),
    }
}
