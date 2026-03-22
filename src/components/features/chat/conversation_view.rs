//! Conversation view with `DaisyUI` chat bubbles.

use std::{borrow::Cow, str::FromStr};

use dioxus::prelude::*;
use veilid_core::RecordKey;

use crate::{
    components::shared::CenteredPage,
    helpers::{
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

/// Conversation view showing messages with `DaisyUI` chat bubbles.
#[component]
pub fn ConversationView(conversation_key: String) -> Element {
    let mut messages = use_signal(Vec::<ChatMessage>::new);
    let mut input_text = use_signal(String::new);
    let error = use_signal(|| None::<String>);

    // Store key in a memo so closures can cheaply ref it
    let key_memo = use_memo(move || conversation_key.clone());

    let identity_memo = use_memo(move || {
        USER.read().as_ref().map(|u| {
            (u.username().to_string(), u.keypair.clone(), u.dht_key().to_string())
        })
    });

    // Load messages and metadata
    use_resource(move || async move {
        let (username, _, dht_key_str) = identity_memo()
            .ok_or_else(|| "Not logged in".to_string())?;
        let ck = key_memo();

        let mut msg_list = ChatMessageList::load_local(ck.as_bytes()).await
            .map_err(|e| format!("Failed to load messages: {e}"))?;

        if let Some((_, Some(ref keypair), _)) = identity_memo()
            && !dht_key_str.is_empty()
            && let Ok(dht_key) = RecordKey::from_str(&dht_key_str)
            && let Some(secret) = user::dht_secret_for_username(&username).await
            && let Ok(conv_key) = dht_sync::resolve_child_key_for::<ConversationIndex>(dht_key, &secret, keypair).await
        {
            if let Ok(remote_msgs) = ChatMessageList::load_from_dht(conv_key.clone(), &secret).await {
                msg_list.merge(&remote_msgs);
            }

            let latest_ts = msg_list.messages.last().map_or(0, |m| m.timestamp);
            if latest_ts > 0 {
                let _ = dht_sync::mark_messages_read(conv_key, (*keypair).clone(), &secret, latest_ts).await;
            }
        }

        messages.set(msg_list.messages);
        Ok::<(), String>(())
    });


    // Watch conversation record for reactive typing/read updates
    let ck_for_watch = key_memo();
    use_resource(move || {
        let key = ck_for_watch.clone();
        async move {
            watch_conversation(&key).await;
        }
    });

    let typing_state = use_memo(move || {
        CONVERSATION_META.read().get(&key_memo()).copied().unwrap_or((false, 0))
    });

    // Unwatch on unmount
    let ck_for_drop = key_memo();
    use_drop(move || {
        let key = ck_for_drop;
        spawn(async move {
            unwatch_conversation(&key).await;
        });
    });

    let send = move |_| {
        let text = input_text.read().trim().to_string();
        if text.is_empty() {
            return;
        }
        input_text.set(String::new());

        let identity = identity_memo();
        let ck = key_memo();
        spawn(async move {
            let Some((username, keypair, dht_key_str)) = identity else {
                return;
            };

            let msg = ChatMessage::new_text(&username, &text);

            // Optimistically append to UI
            messages.write().push(msg.clone());

            if let Some(ref kp) = keypair
                && !dht_key_str.is_empty()
                && let Ok(dht_key) = RecordKey::from_str(&dht_key_str)
                && let Some(secret) = user::dht_secret_for_username(&username).await
                && let Ok(conv_dht_key) = dht_sync::resolve_child_key_for::<ConversationIndex>(dht_key, &secret, kp).await
            {
                // Save local + immediate DHT write
                let msg_list = messages.read();
                let list_to_save = ChatMessageList {
                    messages: msg_list.clone(),
                    ..Default::default()
                };
                drop(msg_list);

                let _ = list_to_save.save_local_then_sync(
                    ck.as_bytes(), &username, conv_dht_key.clone(), kp.clone(), &secret,
                ).await;
                let _ = dht_sync::clear_typing_indicator(conv_dht_key, kp.clone(), &secret).await;
            } else {
                let msg_list = messages.read();
                let list_to_save = ChatMessageList {
                    messages: msg_list.clone(),
                    ..Default::default()
                };
                drop(msg_list);
                let _ = list_to_save.save_local(ck.as_bytes()).await;
            }
        });

    };

    rsx! {
        CenteredPage {
            div { class: "w-full max-w-md text-xs flex flex-col h-[calc(100vh-5rem)]",
                // Header
                div { class: "flex items-center gap-3 mb-3",
                    a {
                        class: "btn btn-ghost btn-sm btn-circle",
                        href: "/chat",
                        span { class: "icon-[heroicons--arrow-left] size-4" }
                    }
                    h1 { class: "text-base font-bold flex-1", "Chat" }
                }

                if let Some(err) = error() {
                    div { class: "alert alert-error mb-2",
                        span { "{err}" }
                    }
                }

                // Messages area
                div { class: "flex-1 overflow-y-auto space-y-2 p-2",
                    if messages.read().is_empty() {
                        div { class: "text-center text-base-content/50 py-8",
                            p { "No messages yet." }
                            p { class: "text-sm mt-1", "Send a message to start the conversation." }
                        }
                    } else {
                        for msg in messages.read().iter() {
                            {
                                let is_mine = identity_memo()
                                    .as_ref()
                                    .is_some_and(|(u, _, _)| u == &msg.sender_username);
                                let bubble_class = if is_mine {
                                    "chat chat-end"
                                } else {
                                    "chat chat-start"
                                };
                                let color_class = if is_mine {
                                    "chat-bubble chat-bubble-secondary"
                                } else {
                                    "chat-bubble chat-bubble-primary"
                                };
                                let time_str = format_timestamp(msg.timestamp);
                                let sender = &msg.sender_username;
                                let content = &msg.content;
                                let msg_id = &msg.id;

                                rsx! {
                                    div {
                                        key: "{msg_id}",
                                        class: "{bubble_class}",
                                        if !is_mine {
                                            div { class: "chat-header",
                                                "{sender}"
                                                time { class: "text-xs opacity-50 ml-1", "{time_str}" }
                                            }
                                        }
                                        div { class: "{color_class}", "{content}" }
                                        if is_mine {
                                            div { class: "chat-footer opacity-50",
                                                if msg.read_at > 0 {
                                                    "Read"
                                                } else if msg.delivered {
                                                    "Delivered"
                                                } else {
                                                    "Sending..."
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        // Typing indicator (reactive via CONVERSATION_META signal)
                        if typing_state().0 {
                            div { class: "chat chat-start",
                                div { class: "chat-bubble chat-bubble-primary opacity-50",
                                    span { class: "loading loading-dots loading-xs" }
                                }
                            }
                        }
                    }
                }

                // Input area
                div { class: "flex gap-2 mt-2",
                    textarea {
                        class: "textarea textarea-bordered flex-1 text-xs resize-none",
                        rows: "2",
                        placeholder: "Type a message...",
                        value: input_text,
                        oninput: move |ev| {
                            input_text.set(ev.value());
		// Send typing indicator
		let identity = identity_memo();
		let ck = key_memo();
		spawn(async move {
			if let Some((ref username, Some(ref kp), ref dht_str)) = identity
			&& !dht_str.is_empty()
			&& RecordKey::from_str(dht_str).is_ok()
			&& let Ok(conv_key) = RecordKey::from_str(&ck)
			&& let Some(secret) = user::dht_secret_for_username(username).await
			{
                                    // Best effort - ignore errors
                                    let _ = dht_sync::set_typing_indicator(
                                        conv_key,
                                        kp.clone(),
                                        &secret,
                                    ).await;
                                }
                            });
                        },
                        onkeypress: move |ev| {
                            if ev.key() == Key::Enter && !ev.modifiers().shift() {
                                ev.prevent_default();
                                let text = input_text.read().trim().to_string();
                                if !text.is_empty() {
                                    input_text.set(String::new());
                                    let identity = identity_memo();
                                    let ck = key_memo();
                                    spawn(async move {
                                        if let Some((ref username, keypair, ref dht_key_str)) = identity {
                                            let msg = ChatMessage::new_text(username, &text);
                                            let mut msg_list = ChatMessageList {
                                                messages: messages.read().clone(),
                                                ..Default::default()
                                            };
                                            msg_list.add_message(msg.clone());

                                            let dht_ctx = if let Some(ref kp) = keypair
                                                && !dht_key_str.is_empty()
                                                && let Ok(dht_key) = RecordKey::from_str(dht_key_str)
                                                && let Some(secret) = user::dht_secret_for_username(username).await
                                                && let Ok(conv_dht_key) = dht_sync::resolve_child_key_for::<ConversationIndex>(dht_key, &secret, kp).await
                                            {
                                                Some((conv_dht_key, kp.clone(), secret))
                                            } else {
                                                None
                                            };

                                            if let Some((conv_dht_key, kp, secret)) = dht_ctx {
                                                let _ = msg_list.save_local_then_sync(
                                                    ck.as_bytes(), username, conv_dht_key.clone(), kp.clone(), &secret,
                                                ).await;
                                                let _ = dht_sync::clear_typing_indicator(conv_dht_key, kp, &secret).await;
                                            } else {
                                                let _ = msg_list.save_local(ck.as_bytes()).await;
                                            }

                                            messages.set(msg_list.messages);
                                        }
                                    });
                                }
                            }
                        },
                    }
                    button {
                        class: "btn btn-primary btn-sm self-end",
                        disabled: input_text.read().trim().is_empty(),
                        onclick: send,
                        span { class: "icon-[heroicons--paper-airplane] size-4" }
                    }
                }
            }
        }
    }
}

fn format_timestamp(millis: u64) -> Cow<'static, str> {
    if millis == 0 {
        return Cow::Borrowed("");
    }
    let mins = millis / 60_000;
    let hours = mins / 60;
    let days = hours / 24;

    if days > 0 {
        Cow::Owned(format!("{days}d ago"))
    } else if hours > 0 {
        Cow::Owned(format!("{hours}h ago"))
    } else if mins > 0 {
        Cow::Owned(format!("{mins}m ago"))
    } else {
        Cow::Borrowed("Just now")
    }
}
