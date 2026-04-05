//! Chat store hook: loads messages from participant feeds, watches for remote
//! changes, provides send/typing actions. Uses session epoch guards and
//! per-key store locks.

#[path = "message_send_flow.rs"]
mod message_send_flow;
#[path = "typing_flow.rs"]
mod typing_flow;
#[path = "watch_lifecycle.rs"]
mod watch_lifecycle;

use dioxus::prelude::*;

use crate::chat::feed::FeedMessage;
use crate::helpers::user_ctx::UserCtx;
use message_send_flow::{use_messages_send_flow, MessageSendFlow};
use typing_flow::{use_typing_state_action, TypingFlow};
use watch_lifecycle::use_watch_lifecycle;

#[derive(Clone, Copy)]
pub struct ChatStore {
    pub messages: Signal<Vec<FeedMessage>>,
    pub is_typing: Memo<bool>,
    pub send_error: Signal<Option<String>>,
    pub send_message: Callback<String>,
    pub send_typing: Callback<()>,
}

pub fn use_chat_store(conversation_key: String) -> ChatStore {
    let key_memo = use_memo(move || conversation_key.clone());
    let identity_memo = use_memo(UserCtx::try_current);

    // 1. Message flow: load/reload, peer-key cache, and send lifecycle.
    let MessageSendFlow {
        messages,
        send_error,
        peer_keys,
        send_message,
    } = use_messages_send_flow(key_memo, identity_memo);

    // 2. Watch lifecycle: watch current conversation and unwatch old on swap/drop.
    use_watch_lifecycle(key_memo);

    // 3. Typing state and typing-signal action.
    let TypingFlow {
        is_typing,
        send_typing,
    } = use_typing_state_action(key_memo, peer_keys);

    ChatStore {
        messages,
        is_typing,
        send_error,
        send_message,
        send_typing,
    }
}
