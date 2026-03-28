//! Conversation view with `DaisyUI` chat bubbles.

use dioxus::prelude::*;

use crate::{
    components::shared::CenteredPage,
    helpers::{
        async_utils::{format_relative_time, now_epoch_millis},
        chat_hooks::use_chat_store,
    },
    USER,
};

/// Conversation view showing messages with `DaisyUI` chat bubbles.
#[component]
pub fn ConversationView(conversation_key: String) -> Element {
    let mut input_text = use_signal(String::new);
    let mut last_typing_sent = use_signal(|| 0u64);

    // Initialize chat store
    let chat_store = use_chat_store(conversation_key);
    let messages = chat_store.messages;
    let is_typing = chat_store.is_typing;
    let send_message = chat_store.send_message;
    let send_typing = chat_store.send_typing;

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
                                            span { class: "icon-[heroicons--arrow-left] size-4" }
                                        }
                                        h1 { class: "text-base font-bold flex-1", "Chat" }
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
                                                        .is_some_and(|u| u == &msg.sender_username);
                                                    let bubble_class = if is_mine {
                                                        "chat chat-end"
                                                    } else {
                                                        "chat chat-start"
                                                    };
        let color_class = if is_mine {
        "chat-bubble chat-bubble-primary"
        } else {
        "chat-bubble"
        };
                                                    let time_str = format_relative_time(msg.timestamp);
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

                                            // Typing indicator
                                            if *is_typing.read() {
                div { class: "chat chat-start",
                div { class: "chat-bubble opacity-50",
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
                                            span { class: "icon-[heroicons--paper-airplane] size-4" }
                                        }
                                    }
                                }
                            }
                        }
}
