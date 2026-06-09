use std::sync::Arc;

use dioxus::prelude::*;

use crate::{
    CONVERSATION_META,
    chat::{feed::FeedMessage, local_store},
    session::epoch as session,
    storage::background_errors::report_nonfatal,
    user::ctx::UserCtx,
};

use super::{
    ConversationLoadState, MessageSendFlow, cold_open, do_send_message, key_is_current,
    load_feed_messages_since, resolve_peer_keys,
};

fn use_initial_messages_load(
    key_memo: Memo<String>,
    identity_memo: Memo<Option<UserCtx>>,
    current_key: Signal<String>,
    messages: Signal<Vec<FeedMessage>>,
    peer_keys: Signal<Vec<String>>,
    load_state: Signal<ConversationLoadState>,
) {
    use_resource(move || {
        cold_open::load_and_set_messages(
            key_memo,
            identity_memo,
            current_key,
            messages,
            peer_keys,
            load_state,
        )
    });
}

fn use_message_reload_on_meta_change(
    key_memo: Memo<String>,
    identity_memo: Memo<Option<UserCtx>>,
    current_key: Signal<String>,
    mut messages: Signal<Vec<FeedMessage>>,
    mut peer_keys: Signal<Vec<String>>,
) {
    let meta_version = use_memo(move || {
        CONVERSATION_META
            .read()
            .get(key_memo().as_str())
            .map(|snap| (snap.read_up_to, snap.read_at, snap.last_feed_update))
    });

    use_effect(move || {
        meta_version();
        let ck = key_memo();
        let identity = identity_memo();
        let epoch = session::current_epoch();
        let watermark = messages.peek().len();
        session::spawn_session_scoped(async move {
            match local_store::load(&ck).await {
                Ok(conv) => {
                    let my_dht = identity.as_ref().map_or("", |id| id.dht_key.as_ref());
                    let resolved = resolve_peer_keys(&conv.roster, my_dht);
                    if key_is_current(&current_key, &ck, epoch) {
                        peer_keys.set(resolved);
                    }
                }
                Err(e) => report_nonfatal("chat.hooks", "Failed to load conversation for peer key resolution", e),
            }

            // Incremental append: skip full reload when we already have messages.
            if watermark == 0 {
                // First load handled by use_initial_messages_load; skip here.
                return;
            }
            match load_feed_messages_since(&ck, watermark).await {
                Ok(new_msgs) => {
                    if !new_msgs.is_empty() && key_is_current(&current_key, &ck, epoch) {
                        messages.with_mut(|m| m.extend(new_msgs));
                    }
                }
                Err(e) => report_nonfatal("chat.hooks", "Failed to load incremental feed messages", e),
            }
        });
    });
}

fn use_send_message_action(
    key_memo: Memo<String>,
    identity_memo: Memo<Option<UserCtx>>,
    mut messages: Signal<Vec<FeedMessage>>,
    mut send_error: Signal<Option<String>>,
) -> Callback<String> {
    Callback::new(move |text: String| {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        let text: Arc<str> = Arc::from(trimmed);

        let ck = key_memo();
        let identity = identity_memo();
        let epoch = session::current_epoch();

        session::spawn_session_scoped(async move {
            do_send_message(&ck, identity, epoch, &mut messages, &mut send_error, text).await;
        });
    })
}

pub fn use_messages_send_flow(
    key_memo: Memo<String>,
    identity_memo: Memo<Option<UserCtx>>,
) -> MessageSendFlow {
    let initial_key = key_memo();
    let mut current_key = use_signal(|| initial_key);
    let mut messages = use_signal(Vec::<FeedMessage>::new);
    let mut send_error = use_signal(|| None::<String>);
    let mut peer_keys = use_signal(Vec::<String>::new);
    let mut load_state = use_signal(ConversationLoadState::default);

    use_effect(move || {
        let key = key_memo();
        if current_key.peek().as_str() == key.as_str() {
            return;
        }
        current_key.set(key);
        messages.set(Vec::new());
        send_error.set(None);
        peer_keys.set(Vec::new());
        load_state.set(ConversationLoadState::default());
    });

    use_initial_messages_load(
        key_memo,
        identity_memo,
        current_key,
        messages,
        peer_keys,
        load_state,
    );
    use_message_reload_on_meta_change(key_memo, identity_memo, current_key, messages, peer_keys);
    let send_message = use_send_message_action(key_memo, identity_memo, messages, send_error);

    MessageSendFlow {
        messages,
        send_error,
        peer_keys,
        load_state,
        send_message,
    }
}
