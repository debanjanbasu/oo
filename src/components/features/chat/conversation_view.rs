//! Conversation view with `DaisyUI` chat bubbles.

use std::str::FromStr;

use dioxus::prelude::*;
use veilid_core::RecordKey;

use crate::{
    components::shared::CenteredPage,
    helpers::async_utils::sleep_ms,
    models::{
        chat::{
            conversation::ConversationMeta,
            message::{ChatMessage, ChatMessageList},
        },
        user,
    },
    veilid::dht_sync,
    USER,
};

/// Conversation view showing messages with `DaisyUI` chat bubbles.
#[component]
pub fn ConversationView(conversation_key: String) -> Element {
    let mut messages = use_signal(Vec::<ChatMessage>::new);
    let mut input_text = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let title = use_signal(|| "Chat".to_string());
    let mut is_typing = use_signal(|| false);
    let mut read_up_to = use_signal(|| 0u64);

    // Store key in a memo so closures can clone from it
    let key_memo = use_memo(move || conversation_key.clone());

    let identity_memo = use_memo(move || {
        USER.read().as_ref().map(|u| {
            (
                u.username().to_string(),
                u.keypair.clone(),
                u.dht_key().to_string(),
            )
        })
    });

    // Load messages and metadata
    use_resource(move || async move {
        let Some((ref username, _, _)) = identity_memo() else {
            return;
        };

        let ck = key_memo();

        // Load local messages
        let mut msg_list = match ChatMessageList::load_local(&ck).await {
            Ok(list) => list,
            Err(e) => {
                error.set(Some(format!("Failed to load messages: {e}")));
                return;
            }
        };

        // Try to merge from DHT and load metadata
        if let (_, Some(ref keypair), ref dht_key_str) = identity_memo().unwrap_or_default()
            && !dht_key_str.is_empty()
            && let Ok(dht_key) = RecordKey::from_str(dht_key_str)
            && let Some(secret) = user::dht_secret_for_username(username).await
            && let Ok(conv_key) = dht_sync::resolve_conversations_child_key(dht_key, &secret, keypair).await
        {
            if let Ok(remote_msgs) = ChatMessageList::load_from_dht(conv_key.clone(), &secret).await {
                msg_list.merge(&remote_msgs);
            }

            // Load conversation metadata for typing indicator and read receipts
            if let Ok(meta) = ConversationMeta::load_from_dht(conv_key, &secret).await {
                is_typing.set(meta.is_typing());
                read_up_to.set(meta.read_up_to);
            }
        }

        messages.set(msg_list.messages);
    });

    // Periodically check for typing indicator changes
    use_future(move || async move {
        loop {
            sleep_ms(2000).await;
            let Some((ref username, Some(ref keypair), ref dht_key_str)) = identity_memo() else {
                continue;
            };
            let Ok(dht_key) = RecordKey::from_str(dht_key_str) else {
                continue;
            };
            let Some(secret) = user::dht_secret_for_username(username).await else {
                continue;
            };
            let Ok(conv_key) =
                dht_sync::resolve_conversations_child_key(dht_key, &secret, keypair).await
            else {
                continue;
            };
            if let Ok(meta) = ConversationMeta::load_from_dht(conv_key, &secret).await {
                is_typing.set(meta.is_typing());
                read_up_to.set(meta.read_up_to);
            }
        }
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
            let Some((ref username, keypair, ref dht_key_str)) = identity else {
                return;
            };

            let msg = ChatMessage::new_text(username, &text);
            let mut msg_list = ChatMessageList {
                messages: messages.read().clone(),
                ..Default::default()
            };
            msg_list.add_message(msg.clone());

            if let Err(e) = msg_list.save_local(&ck).await {
                error.set(Some(format!("Failed to save: {e}")));
                return;
            }

            if let Some(ref kp) = keypair
                && !dht_key_str.is_empty()
                && let Ok(dht_key) = RecordKey::from_str(dht_key_str)
                && let Some(secret) = user::dht_secret_for_username(username).await
                && let Ok(conv_dht_key) = dht_sync::resolve_conversations_child_key(
                    dht_key, &secret, kp,
                ).await
            {
                let _ = msg_list.sync_to_dht(conv_dht_key, kp.clone(), &secret).await;
            }

            messages.set(msg_list.messages);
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
                    h1 { class: "text-base font-bold flex-1", "{title}" }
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
                                    .is_some_and(|(u, _, _)| *u == msg.sender_username);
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
                                let sender = msg.sender_username.clone();
                                let content = msg.content.clone();
                                let msg_id = msg.id.clone();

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

                        // Typing indicator
                        if *is_typing.read() {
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
                                if let Some((_, Some(ref kp), ref dht_str)) = identity
                                    && !dht_str.is_empty()
                                    && let Ok(dht_key) = RecordKey::from_str(dht_str)
                                    && let Ok(conv_key) = RecordKey::from_str(&ck)
                                    && let Some(secret) = user::dht_secret_for_username("").await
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
                                            if msg_list.save_local(&ck).await.is_ok() {
                                                if let Some(ref kp) = keypair
                                                    && !dht_key_str.is_empty()
                                                    && let Ok(dht_key) = RecordKey::from_str(dht_key_str)
                                                    && let Some(secret) = user::dht_secret_for_username(username).await
                                                    && let Ok(conv_dht_key) = dht_sync::resolve_conversations_child_key(dht_key, &secret, kp).await
                                                {
                                                    let _ = msg_list.sync_to_dht(conv_dht_key, kp.clone(), &secret).await;
                                                }
                                                messages.set(msg_list.messages);
                                            }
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

fn format_timestamp(millis: u64) -> String {
    if millis == 0 {
        return String::new();
    }
    let secs = millis / 1000;
    let mins = secs / 60;
    let hours = mins / 60;
    let days = hours / 24;

    if days > 0 {
        format!("{days}d ago")
    } else if hours > 0 {
        format!("{hours}h ago")
    } else if mins > 0 {
        format!("{mins}m ago")
    } else {
        "Just now".to_string()
    }
}
