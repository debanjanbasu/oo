//! Conversation view with `DaisyUI` chat bubbles.

use dioxus::prelude::*;

use crate::{
    components::shared::CenteredPage,
    helpers::{
        async_utils::{format_relative_time, now_epoch_millis},
        chat_hooks::use_chat_store,
    },
    CONVERSATION_META, USER,
};

/// Conversation view showing messages with `DaisyUI` chat bubbles.
#[component]
pub fn ConversationView(conversation_key: String) -> Element {
    let mut input_text = use_signal(String::new);
    let mut last_typing_sent = use_signal(|| 0u64);
    let watch_key = conversation_key.clone();

    // Initialize chat store
    let chat_store = use_chat_store(watch_key);
    let messages = chat_store.messages;
    let is_typing = chat_store.is_typing;
    let send_message = chat_store.send_message;
    let send_typing = chat_store.send_typing;

    let read_meta_memo = use_memo(move || {
        CONVERSATION_META
            .read()
            .get(&conversation_key)
            .map(|(_, read_up_to, read_at)| (*read_up_to, *read_at))
    });

    let identity_memo = use_memo(move || USER.read().as_ref().map(|u| u.username().to_string()));

    let do_send = Callback::new(move |()| {
        let text = input_text.read().trim().to_string();
        if text.is_empty() {
            return;
        }
        input_text.set(String::new());
        send_message.call(text);
    });

    rsx! {
                                CenteredPage {
                                    div { class: "w-full max-w-md text-xs flex flex-col h-[calc(100vh-5rem)]",
                                        // Header
                                        div { class: "flex items-center gap-3 mb-3",
                                            a {
                                                class: "btn btn-ghost btn-sm btn-circle",
                                                href: "/chat",
                                                span { class: "icon-[heroicons--arrow-left]" }
                                            }
                                            h1 { class: "text-base font-bold flex-1", "Chat" }
                                        }

                                        // Messages area
                                        div { class: "flex-1 overflow-y-auto space-y-2 p-2",
                                            {
                                                let my_username = identity_memo();
                                                let message_list = messages.read();
                                                if message_list.is_empty() {
                                                    rsx! {
                                                        div { class: "text-center text-base-content/50 py-8",
                                                            p { "No messages yet." }
                                                            p { class: "text-sm mt-1", "Send a message to start the conversation." }
                                                        }
                                                    }
                                                } else {
                                                    rsx! {
                                                        for msg in message_list.iter() {
                                                            {
                                                                let is_mine = my_username
                                                                    .as_ref()
                                                                    .is_some_and(|u| u == &msg.sender_username);
                                                                let (bubble_class, color_class) = if is_mine {
                                                                    ("chat chat-end", "chat-bubble chat-bubble-primary")
                                                                } else {
                                                                    ("chat chat-start", "chat-bubble")
                                                                };
                                                                let time_str = format_relative_time(msg.timestamp);
                                                                let read_footer = msg.delivery.read_at().map_or_else(
                                                                    || {
                                                                        if let Some((read_up_to, read_at)) = read_meta_memo()
                                                                            && read_up_to >= msg.timestamp
                                                                        {
                                                                            let observed = if read_at > 0 { read_at } else { read_up_to };
                                                                            format!("Read {}", format_relative_time(observed))
                                                                        } else if msg.delivery.is_delivered() {
                                                                            "Delivered".to_string()
                                                                        } else {
                                                                            "Sending...".to_string()
                                                                        }
                                                                    },
                                                                    |read_at| format!("Read {}", format_relative_time(read_at)),
                                                                );

                                                                rsx! {
                                                                    div {
                                                                        key: "{msg.id}",
                                                                        class: "{bubble_class}",
                                                                        if !is_mine {
                                                                            div { class: "chat-header",
                                                                                "{msg.sender_username}"
                                                                                time { class: "text-xs opacity-50 ml-1", "{time_str}" }
                                                                            }
                                                                        }
                                                                        div { class: "{color_class}", "{msg.content}" }
                                                                        if is_mine {
                                                                            div { class: "chat-footer opacity-50",
                                                                                "{read_footer}"
                                                                            }
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                        }

                                                        if *is_typing.read() {
                                                            div { class: "chat chat-start",
                                                                div { class: "chat-bubble opacity-50",
                                                                    span { class: "loading loading-dots loading-xs" }
                                                                }
                                                            }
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
                                                    let now = now_epoch_millis();
                                                    if now - last_typing_sent() > 3000 {
                                                        last_typing_sent.set(now);
                                                        send_typing.call(());
                                                    }
                                                },
                                                onkeydown: move |ev| {
                                                    if ev.key() == Key::Enter && !ev.modifiers().shift() {
                                                        ev.prevent_default();
                                                        do_send.call(());
                                                    }
                                                },
                                            }
        button {
        class: "btn btn-secondary btn-sm self-end",
                                                disabled: input_text.read().trim().is_empty(),
                                                onclick: move |_| do_send.call(()),
                                                span { class: "icon-[heroicons--paper-airplane]" }
                                            }
                                        }
                                    }
                                }
                            }
}
