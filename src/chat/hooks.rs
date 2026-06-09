//! Chat store hook: loads messages from participant feeds, watches for remote
//! changes, and provides send/typing actions with session epoch guards.

#[path = "message_send_flow.rs"]
mod message_send_flow;

use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex, PoisonError},
};

use dioxus::prelude::*;
use veilid_core::RecordKey;

use crate::{
    CONVERSATION_META, USER,
    chat::{
        conversation::{self, TYPING_GENERATION, typing_version_for},
        manager::{unwatch_conversation_if_current, watch_conversation_if_current},
        signal::PeerSignal,
    },
    config,
    helpers::{
        async_utils::{now_epoch_millis, sleep_ms},
        spawn,
    },
    session::epoch as session,
    user::ctx::UserCtx,
    veilid::core::parse_record_key,
};

use crate::chat::feed::FeedMessage;
pub use message_send_flow::ConversationLoadState;
use message_send_flow::{
    MessageSendFlow, load_peer_keys_for_conversation, signal_all_peers,
};
use message_send_flow::hooks::use_messages_send_flow;

static WATCH_GENERATIONS: LazyLock<Mutex<HashMap<String, u64>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[derive(Clone, Copy)]
pub struct ChatStore {
    pub messages: Signal<Vec<FeedMessage>>,
    pub is_typing: Memo<bool>,
    pub send_error: Signal<Option<String>>,
    pub load_state: Signal<ConversationLoadState>,
    pub send_message: Callback<String>,
    pub send_typing: Callback<()>,
}

#[derive(Clone, Copy)]
struct TypingFlow {
    is_typing: Memo<bool>,
    send_typing: Callback<()>,
}

/// Returns the current user's DHT identity key, or `None` if not logged in.
fn local_identity_key() -> Option<RecordKey> {
    let guard = USER.read();
    let user = guard.as_ref()?;
    parse_record_key(user.dht_key()).ok()
}

fn send_typing_signal(ck: &str, peers: &[String], typing: bool) {
    let Ok(conv_dht_key) = parse_record_key(ck) else {
        return;
    };
    let Some(sender_identity) = local_identity_key() else {
        return;
    };
    let signal = if typing {
        PeerSignal::Typing { conv_key: conv_dht_key, sender_identity, proof: None }
    } else {
        PeerSignal::StopTyping { conv_key: conv_dht_key, sender_identity, proof: None }
    };
    signal_all_peers(peers, &signal);
}

/// Typing is ephemeral — if a peer is offline, the indicator is simply dropped.
fn do_send_typing(ck: &str, peers: &[String]) {
    send_typing_signal(ck, peers, true);
}

fn send_stop_typing(ck: &str, peers: &[String]) {
    send_typing_signal(ck, peers, false);
}

#[allow(clippy::future_not_send)]
fn use_typing_state(key_memo: Memo<String>) -> Memo<bool> {
    let mut tick = use_signal(|| 0u64);
    let mut last_ver = use_signal(|| 0u64);

    // Subscribe to the lightweight TYPING_GENERATION signal instead of the
    // entire CONVERSATION_META HashMap. This effect only fires on typing
    // changes — not on feed updates or read-receipt writes.
    use_effect(move || {
        let _gen = TYPING_GENERATION(); // reactive subscription
        let key = key_memo();

        // Per-conversation short-circuit: if THIS conversation's typing version
        // hasn't changed, another conversation triggered the generation bump.
        let current_ver = typing_version_for(&key);
        if current_ver == *last_ver.peek() {
            return;
        }
        last_ver.set(current_ver);

        // peek() avoids subscribing to CONVERSATION_META from this effect.
        let typing_at = CONVERSATION_META
            .peek()
            .get(key.as_str())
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
        let _ = last_ver(); // re-evaluate when this conversation's version changes
        CONVERSATION_META
            .peek()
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
            do_send_typing(
                &ck,
                if peers.is_empty() {
                    &cached_peers
                } else {
                    &peers
                },
            );
        });
    })
}

fn use_typing_state_action(key_memo: Memo<String>, peer_keys: Signal<Vec<String>>) -> TypingFlow {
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

#[allow(clippy::significant_drop_tightening)]
fn bump_watch_generation(key: &str) -> u64 {
    let mut map = WATCH_GENERATIONS
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let val = map.entry(key.to_owned()).or_insert(0);
    *val = val.wrapping_add(1);
    *val
}

#[allow(clippy::significant_drop_tightening)]
fn current_watch_generation(key: &str) -> u64 {
    let map = WATCH_GENERATIONS
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    map.get(key).copied().unwrap_or(0)
}

fn use_watch_lifecycle(key_memo: Memo<String>) {
    let session_guard = session::SessionGuard::capture();
    let effect_guard = session_guard.clone();
    let drop_guard = session_guard;
    let mut prev_watched_key = use_signal(|| Option::<String>::None);

    use_effect(move || {
        let key = key_memo();
        let old = prev_watched_key.replace(Some(key.clone()));
        if old.as_deref() == Some(key.as_str()) {
            return;
        }
        let generation = bump_watch_generation(&key);
        if let Some(old_key) = old.as_deref() {
            bump_watch_generation(old_key);
        }
        let guard = effect_guard.clone();
        spawn(async move {
            if !guard.is_current() {
                return;
            }
            if let Some(old) = old {
                conversation::clear_meta_entry(&old);
                unwatch_conversation_if_current(&old, &guard).await;
            }
            if guard.is_current() && current_watch_generation(&key) == generation {
                watch_conversation_if_current(&key, &guard).await;
            }
        });
    });

    use_drop(move || {
        if let Some(key) = prev_watched_key.peek().clone() {
            let guard = drop_guard.clone();
            bump_watch_generation(&key);
            if guard.is_current() {
                conversation::clear_meta_entry(&key);
            }
            spawn(async move {
                unwatch_conversation_if_current(&key, &guard).await;
            });
        }
    });
}

pub fn use_chat_store(conversation_key: String) -> ChatStore {
    let key_memo = use_memo(move || conversation_key.clone());
    let identity_memo = use_memo(UserCtx::try_current);

    let MessageSendFlow {
        messages,
        send_error,
        peer_keys,
        load_state,
        send_message,
    } = use_messages_send_flow(key_memo, identity_memo);

    use_watch_lifecycle(key_memo);

    let TypingFlow {
        is_typing,
        send_typing,
    } = use_typing_state_action(key_memo, peer_keys);

    ChatStore {
        messages,
        is_typing,
        send_error,
        load_state,
        send_message,
        send_typing,
    }
}
