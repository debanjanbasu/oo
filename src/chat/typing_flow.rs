use dioxus::prelude::*;
use veilid_core::RecordKey;

use crate::{
    CONVERSATION_META, USER,
    chat::{conversation, signal::PeerSignal},
    config,
    helpers::async_utils::{now_epoch_millis, sleep_ms},
    session::epoch as session,
    user::ctx::UserCtx,
    veilid::core::parse_record_key,
};

use super::message_send_flow::{load_peer_keys_for_conversation, signal_all_peers};

#[derive(Clone, Copy)]
pub(super) struct TypingFlow {
    pub(super) is_typing: Memo<bool>,
    pub(super) send_typing: Callback<()>,
}

/// Returns the current user's DHT identity key, or `None` if not logged in.
fn local_identity_key() -> Option<RecordKey> {
    let guard = USER.read();
    let user = guard.as_ref()?;
    parse_record_key(user.dht_key()).ok()
}

/// Typing is ephemeral — if a peer is offline, the indicator is simply dropped.
fn do_send_typing(ck: &str, peers: &[String]) {
    let Ok(conv_dht_key) = parse_record_key(ck) else {
        return;
    };
    let Some(sender_identity) = local_identity_key() else {
        return;
    };
    signal_all_peers(
        peers,
        &PeerSignal::Typing {
            conv_key: conv_dht_key,
            sender_identity,
            proof: None,
        },
    );
}

fn send_stop_typing(ck: &str, peers: &[String]) {
    let Ok(conv_dht_key) = parse_record_key(ck) else {
        return;
    };
    let Some(sender_identity) = local_identity_key() else {
        return;
    };
    signal_all_peers(
        peers,
        &PeerSignal::StopTyping {
            conv_key: conv_dht_key,
            sender_identity,
            proof: None,
        },
    );
}

#[allow(clippy::future_not_send)]
fn use_typing_state(key_memo: Memo<String>) -> Memo<bool> {
    let mut tick = use_signal(|| 0u64);

    // Poll every second while `typing_at > 0` so the memo re-evaluates and
    // detects expiry.  The effect re-runs whenever `CONVERSATION_META` changes,
    // starting the tick loop when a typing signal arrives and naturally stopping
    // once typing_at is cleared or expired.
    use_effect(move || {
        let typing_at = CONVERSATION_META
            .read()
            .get(key_memo().as_str())
            .map_or(0, |snap| snap.typing_at);

        if typing_at > 0 {
            spawn(async move {
                sleep_ms(1000).await;
                tick += 1;
            });
        }
    });

    use_memo(move || {
        let _ = tick();
        CONVERSATION_META
            .read()
            .get(key_memo().as_str())
            .is_some_and(|snap| {
                snap.typing_at > 0
                    && now_epoch_millis().saturating_sub(snap.typing_at) < config::typing::EXPIRY_MS
            })
    })
}

fn use_send_typing(key_memo: Memo<String>, peer_keys: Signal<Vec<String>>) -> Callback<()> {
    Callback::new(move |()| {
        let ck = key_memo();
        let cached_peers = peer_keys.peek().clone();
        let my_dht = UserCtx::try_current().map(|ctx| ctx.dht_key);
        session::spawn_session_scoped(async move {
            let Some(my_dht) = my_dht else {
                return;
            };
            let peers = load_peer_keys_for_conversation(&ck, my_dht.as_ref()).await;
            do_send_typing(&ck, if peers.is_empty() { &cached_peers } else { &peers });
        });
    })
}

pub(super) fn use_typing_state_action(
    key_memo: Memo<String>,
    peer_keys: Signal<Vec<String>>,
) -> TypingFlow {
    // On unmount (conversation exit), send StopTyping to all peers and clear
    // the local typing indicator so the remote side doesn't show a stale state.
    use_drop(move || {
        let ck = key_memo.peek().clone();
        let peers = peer_keys.peek().clone();
        send_stop_typing(&ck, &peers);
        conversation::clear_meta_entry(&ck);
    });

    TypingFlow {
        is_typing: use_typing_state(key_memo),
        send_typing: use_send_typing(key_memo, peer_keys),
    }
}
