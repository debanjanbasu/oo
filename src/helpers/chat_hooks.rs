use std::{str::FromStr, sync::Arc};

use anyhow::Result;
use dioxus::{logger::tracing::warn, prelude::*};
use veilid_core::RecordKey;

use crate::{
    helpers::{
        spawn,
        sync::store_trait::{DhtSyncable, Mergeable},
    },
    models::{
        chat::message::{ChatMessage, ChatMessageList},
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

/// Loads messages from local + DHT, merges, and optionally marks as read.
async fn fetch_and_merge(
    ck: &str,
    identity: Option<&(String, Option<veilid_core::KeyPair>, Arc<str>)>,
    mark_read: bool,
    read_info: Option<(u64, u64)>,
) -> Result<Vec<ChatMessage>> {
    let mut msg_list = ChatMessageList::load_local(ck.as_bytes()).await?;

    if let Some((username, Some(keypair), _)) = identity
        && let Ok(conv_dht_key) = RecordKey::from_str(ck)
        && let Some(secret) = user::dht_secret_for_username(username).await
    {
        let remote_msgs = ChatMessageList::load_from_dht(conv_dht_key.clone(), &secret).await?;
        let remote_changed = msg_list.merge(&remote_msgs);

        let read_changed = if let Some((read_up_to, read_at)) = read_info
            && msg_list.apply_read_up_to(username, read_up_to, read_at)
        {
            true
        } else {
            false
        };

        let changed = remote_changed || read_changed;

        if changed
            && let Err(e) = msg_list.save_local(ck.as_bytes()).await
        {
            warn!("Failed to save merged/read-updated messages locally: {e}");
        }

        if mark_read
            && let Some(last) = msg_list.messages.last()
            && last.timestamp > 0
            && let Err(e) =
                dht_sync::mark_messages_read(conv_dht_key, Some(keypair.clone()), &secret, last.timestamp)
                    .await
        {
            warn!("Failed to mark messages as read: {e}");
        }
    }

    Ok(msg_list.messages)
}

pub fn use_chat_store(conversation_key: String) -> ChatStore {
    let mut messages = use_signal(Vec::<ChatMessage>::new);
    let key_memo = use_memo(move || conversation_key.clone());

    let identity_memo = use_memo(move || {
        USER.read().as_ref().map(|u| {
            (u.username().to_string(), u.keypair.clone(), u.dht_key_arc())
        })
    });

    // 1. Load messages and mark as read
    use_resource(move || async move {
        let ck = key_memo();
        let identity = identity_memo();
        match fetch_and_merge(&ck, identity.as_ref(), true, None).await {
            Ok(msgs) => messages.set(msgs),
            Err(e) => warn!("Failed to load/merge chat messages: {e}"),
        }
    });

    // Reload messages when CONVERSATION_META changes (indicates DHT push)
    use_effect(move || {
        let Some((_, read_up_to, read_at)) = CONVERSATION_META.read().get(&key_memo()).copied() else {
            return;
        };
        let ck = key_memo();
        let identity = identity_memo();
        spawn(async move {
            match fetch_and_merge(&ck, identity.as_ref(), false, Some((read_up_to, read_at))).await {
                Ok(msgs) => messages.set(msgs),
                Err(e) => warn!("Failed to apply conversation meta update: {e}"),
            }
        });
    });

    // 2. Watch/Unwatch conversation — track previous key to unwatch old before watching new
    let mut prev_watched_key = use_signal(|| Option::<String>::None);
    use_effect(move || {
        let key = key_memo();
        let old_key = prev_watched_key.replace(Some(key.clone()));
        spawn(async move {
            if let Some(ref old) = old_key {
                unwatch_conversation(old).await;
            }
            watch_conversation(&key).await;
        });
    });

    use_drop(move || {
        if let Some(key) = prev_watched_key.peek().clone() {
            spawn(async move {
                unwatch_conversation(&key).await;
            });
        }
    });

    // 3. Typing status
    let is_typing = use_memo(move || {
        CONVERSATION_META.read().get(&key_memo()).is_some_and(|(t, _, _)| *t)
    });

    // 4. Actions
    let send_message = Callback::new(move |text: String| {
        let text = text.trim().to_string();
        if text.is_empty() { return; }

        let ck = key_memo();
        let identity = identity_memo();

        spawn(async move {
            let Some((username, keypair, _)) = identity else { return };
            
            // Re-load to ensure we append to latest
            let mut msg_list = ChatMessageList::load_local(ck.as_bytes()).await.unwrap_or_default();

            // Resolve DHT context — ck IS the conversation DHT record key
            let dht_ctx = if let Some(ref kp) = keypair
                && let Ok(conv_dht_key) = RecordKey::from_str(&ck)
                && let Some(secret) = user::dht_secret_for_username(&username).await
            {
                Some((conv_dht_key, kp.clone(), secret))
            } else {
                None
            };

            let new_msg = if let Some((conv_dht_key, kp, secret)) = dht_ctx {
                 let msg = msg_list.send_and_sync_text(
                    ck.as_bytes(), &username, &text, conv_dht_key.clone(), kp.clone(), &secret
                ).await;
                let _ = dht_sync::clear_typing_indicator(conv_dht_key, Some(kp), &secret).await;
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
            if let Some((username, Some(ref kp), _)) = identity
                && let Ok(conv_dht_key) = RecordKey::from_str(&ck)
                && let Some(secret) = user::dht_secret_for_username(&username).await
            {
                let _ = dht_sync::set_typing_indicator(conv_dht_key, Some(kp.clone()), &secret).await;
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
