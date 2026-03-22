use std::str::FromStr;

use dioxus::prelude::*;
use veilid_core::RecordKey;

use crate::{
    helpers::{
        spawn,
        sync::store_trait::{DhtSyncable, Mergeable},
    },
    models::{
        chat::{
            conversation::ConversationIndex,
            message::{ChatMessage, ChatMessageList},
        },
        user,
    },
    veilid::{dht_sync, veilid_core::{watch_conversation, unwatch_conversation}},
    CONVERSATION_META, USER,
};

#[derive(Clone, Copy)]
pub struct ChatStore {
    pub messages: Signal<Vec<ChatMessage>>,
    pub is_typing: Memo<bool>,
    pub send_message: Callback<String>,
    pub send_typing: Callback<()>,
}

pub fn use_chat_store(conversation_key: String) -> ChatStore {
    let mut messages = use_signal(Vec::<ChatMessage>::new);
    let key_memo = use_memo(move || conversation_key.clone());

    let identity_memo = use_memo(move || {
        USER.read().as_ref().map(|u| {
            (u.username().to_string(), u.keypair.clone(), u.dht_key().to_string())
        })
    });

    // 1. Load messages and mark as read
    use_resource(move || async move {
        let ck = key_memo();
        let Ok(mut msg_list) = ChatMessageList::load_local(ck.as_bytes()).await else {
            return;
        };

        // Try to fetch remote messages (sync)
        if let Some((username, Some(ref keypair), ref dht_key_str)) = identity_memo()
            && !dht_key_str.is_empty()
            && let Ok(dht_key) = RecordKey::from_str(dht_key_str)
            && let Some(secret) = user::dht_secret_for_username(&username).await
            && let Ok(conv_key) = dht_sync::resolve_child_key_for::<ConversationIndex>(dht_key, &secret, keypair).await
        {
             if let Ok(remote_msgs) = ChatMessageList::load_from_dht(conv_key.clone(), &secret).await {
                if msg_list.merge(&remote_msgs) {
                     let _ = msg_list.save_local(ck.as_bytes()).await;
                }
            }

            // Mark as read
            if let Some(last) = msg_list.messages.last() {
                if last.timestamp > 0 {
                    let _ = dht_sync::mark_messages_read(conv_key, &secret, last.timestamp).await;
                }
            }
        }
        
        messages.set(msg_list.messages);
    });

    // 2. Watch/Unwatch conversation
    use_effect(move || {
        let key = key_memo();
        spawn(async move {
            watch_conversation(&key).await;
        });
    });

    use_drop(move || {
        let key = key_memo();
        spawn(async move {
            unwatch_conversation(&key).await;
        });
    });

    // 3. Typing status
    let is_typing = use_memo(move || {
        CONVERSATION_META.read().get(&key_memo()).map_or(false, |(t, _)| *t)
    });

    // 4. Actions
    let send_message = Callback::new(move |text: String| {
        let text = text.trim().to_string();
        if text.is_empty() { return; }

        let ck = key_memo();
        let identity = identity_memo();

        spawn(async move {
            let Some((username, keypair, dht_key_str)) = identity else { return };
            
            // Re-load to ensure we append to latest
            let mut msg_list = ChatMessageList::load_local(ck.as_bytes()).await.unwrap_or_default();

            // Resolve DHT context
            let dht_ctx = if let Some(ref kp) = keypair
                && !dht_key_str.is_empty()
                && let Ok(dht_key) = RecordKey::from_str(&dht_key_str)
                && let Some(secret) = user::dht_secret_for_username(&username).await
                && let Ok(conv_dht_key) = dht_sync::resolve_child_key_for::<ConversationIndex>(dht_key, &secret, kp).await
            {
                Some((conv_dht_key, kp.clone(), secret))
            } else {
                None
            };

            let new_msg = if let Some((conv_dht_key, kp, secret)) = dht_ctx {
                 let msg = msg_list.send_and_sync_text(
                    ck.as_bytes(), &username, &text, conv_dht_key.clone(), kp, &secret
                ).await;
                let _ = dht_sync::clear_typing_indicator(conv_dht_key, &secret).await;
                msg
            } else {
                msg_list.send_text_message(ck.as_bytes(), &username, &text).await
            };

            if let Ok(msg) = new_msg {
                messages.write().push(msg);
            }
        });
    });

    let send_typing = Callback::new(move |()| {
        let ck = key_memo();
        let identity = identity_memo();
        spawn(async move {
            if let Some((username, Some(ref kp), ref dht_str)) = identity
                && !dht_str.is_empty()
                && let Ok(dht_key) = RecordKey::from_str(dht_str)
                && let Some(secret) = user::dht_secret_for_username(&username).await
                && let Ok(conv_key) = dht_sync::resolve_child_key_for::<ConversationIndex>(dht_key, &secret, kp).await
            {
                let _ = dht_sync::set_typing_indicator(conv_key, &secret).await;
            }
        });
    });

    ChatStore {
        messages,
        is_typing,
        send_message,
        send_typing,
    }
}
