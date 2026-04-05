//! Conversation view with `DaisyUI` chat bubbles.

use std::cell::Cell;

use dioxus::{document::eval, prelude::*};

use crate::{
    chat::hooks::use_chat_store,
    components::shared::CenteredPage,
    helpers::async_utils::{format_relative_time, now_epoch_millis},
    USER,
};

/// Conversation view showing messages with `DaisyUI` chat bubbles.
#[component]
pub fn ConversationView(conversation_key: String) -> Element {
    let mut input_text = use_signal(String::new);
    let mut send_error = use_signal(|| None::<String>);
    let last_typing_sent = use_hook(|| Cell::new(0u64));
    
    // Initialize chat store
    let chat_store = use_chat_store(conversation_key);
    let messages = chat_store.messages;
    let is_typing = chat_store.is_typing;
    let send_message = chat_store.send_message;
    let send_typing = chat_store.send_typing;
    let send_internal_error = chat_store.send_error;

    let identity_memo = use_memo(move || USER.read().as_ref().map(|u| u.username().to_string()));

    let do_send = Callback::new(move |()| {
        let text = input_text.read().trim().to_string();
        if text.is_empty() {
            return;
        }
        send_error.set(None);
        input_text.set(String::new());
        send_message.call(text);
    });

    use_effect(move || {
        send_error.set(send_internal_error());
    });

    use_effect(move || {
        let len = messages.read().len();
        if len > 0 {
            eval("
                let el = document.getElementById('chat-messages');
                if (el) el.scrollTop = el.scrollHeight;
            ");
        }
    });

    rsx! {
        CenteredPage {
            div { class: "w-full max-w-md flex flex-col h-[calc(100vh-5rem)]",
                // Header
                div { class: "flex items-center gap-3 mb-3",
                    a {
                        class: "btn btn-ghost btn-circle",
                        href: "/chat",
                        span { class: "icon-[heroicons--arrow-left]" }
                    }
                    h1 { class: "flex-1", "Chat" }
                }

                // Messages area
                div { id: "chat-messages", class: "flex-1 overflow-y-auto space-y-2 p-2",
                    {
                        let my_username = identity_memo();
                        let message_list = messages.read();
                        if message_list.is_empty() {
                            rsx! {
                                div { class: "text-center text-base-content/50 py-8",
                                    p { "No messages yet." }
                                    p { class: "mt-1", "Send a message to start the conversation." }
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
                                        rsx! {
                                            div { key: "{msg.sender_username}:{msg.seq}", class: "{bubble_class}",
                                                if !is_mine {
                                                    div { class: "chat-header",
                                                        "{msg.sender_username}"
                                                        time { class: "opacity-50 ml-1", "{time_str}" }
                                                    }
                                                }
                                                div { class: "{color_class}", "{msg.content}" }
                                            }
                                        }
                                    }
                                }

                                if *is_typing.read() {
                                    div { class: "chat chat-start",
                                        div { class: "chat-bubble opacity-50",
                                            span { class: "loading loading-dots" }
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
                        class: "textarea textarea-bordered flex-1 resize-none",
                        rows: "2",
                        placeholder: "Type a message...",
                        value: input_text,
                        oninput: move |ev| {
                            send_error.set(None);
                            input_text.set(ev.value());
                            let now = now_epoch_millis();
                            if now - last_typing_sent.get() > 3000 {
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
                        class: "btn btn-secondary self-end",
                        disabled: input_text.read().trim().is_empty(),
                        onclick: move |_| do_send.call(()),
                        span { class: "icon-[heroicons--paper-airplane]" }
                    }
                }
                if let Some(ref err) = *send_error.read() {
                    p { class: "validator-hint text-error mt-1", "{err}" }
                }
            }
        }
    }
}
