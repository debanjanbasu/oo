//! Conversation view with `DaisyUI` chat bubbles.
//!
//! Message rendering is split into a separate [`MessageBubble`] component so
//! Dioxus can skip re-diffing messages whose props have not changed (props
//! derive `PartialEq`). This turns a full O(n) diff on every new message into
//! O(1) for the existing messages plus one new `VNode`.

use std::{cell::Cell, rc::Rc, sync::Arc};

use dioxus::html::{MountedData, ScrollBehavior, geometry::PixelsVector2D};
use dioxus::prelude::*;

use crate::{
    NETWORK_STATUS, USER,
    chat::hooks::use_chat_store,
    components::shared::CenteredPage,
    helpers::async_utils::{format_relative_time_at, now_epoch_millis},
    router::Route,
};

fn scroll_messages_to_bottom(element: Option<Rc<MountedData>>) {
    let Some(element) = element else {
        return;
    };
    spawn(async move {
        let Ok(size) = element.get_scroll_size().await else {
            return;
        };
        let _ = element
            .scroll(
                PixelsVector2D::new(0.0, size.height),
                ScrollBehavior::Instant,
            )
            .await;
    });
}

// ── Memoized message bubble ───────────────────────────────────────────────

/// A single chat bubble. Because all props are `PartialEq`, Dioxus skips
/// re-rendering this component when the underlying message data has not changed.
#[component]
fn MessageBubble(
    sender_username: Arc<str>,
    content: Arc<str>,
    timestamp: u64,
    is_mine: bool,
) -> Element {
    let (bubble_class, color_class) = if is_mine {
        ("chat chat-end", "chat-bubble chat-bubble-primary")
    } else {
        ("chat chat-start", "chat-bubble")
    };
    let time_str = format_relative_time_at(now_epoch_millis(), timestamp);

    rsx! {
        div { class: bubble_class,
            if !is_mine {
                div { class: "chat-header",
                    "{sender_username}"
                    time { class: "opacity-50 ml-1", "{time_str}" }
                }
            }
            div { class: color_class, "{content}" }
        }
    }
}

#[component]
pub fn ConversationView(conversation_key: String) -> Element {
    let mut input_text = use_signal(String::new);
    let mut last_draft = use_signal(String::new);
    let last_typing_sent = use_hook(|| Cell::new(0u64));
    let mut messages_element: Signal<Option<Rc<MountedData>>> = use_signal(|| None);

    // Initialize chat store
    let chat_store = use_chat_store(conversation_key);
    let messages = chat_store.messages;
    let is_typing = chat_store.is_typing;
    let send_message = chat_store.send_message;
    let send_typing = chat_store.send_typing;
    let mut send_internal_error = chat_store.send_error;
    let history_loading = use_memo(move || chat_store.load_state.read().loading_history);
    let load_error = use_memo(move || chat_store.load_state.read().error.clone());

    let identity_memo = use_memo(move || USER.read().as_ref().map(|u| u.username().to_string()));

    let do_send = Callback::new(move |()| {
        // C-P5: trim-check before allocating the owned String.
        let guard = input_text.read();
        let trimmed = guard.trim();
        if trimmed.is_empty() {
            return;
        }
        let text = trimmed.to_string();
        drop(guard);
        send_internal_error.set(None);
        last_draft.set(text.clone());
        input_text.set(String::new());
        send_message.call(text);
    });

    use_effect(move || {
        if send_internal_error().is_some() {
            let draft = last_draft.peek().clone();
            if !draft.is_empty() && input_text.peek().is_empty() {
                input_text.set(draft);
                last_draft.set(String::new());
            }
        }
    });

    // Scroll to bottom whenever message count changes
    let msg_count = use_memo(move || messages.read().len());
    use_effect(move || {
        let _count = msg_count();
        scroll_messages_to_bottom(messages_element.cloned());
    });

    rsx! {
        CenteredPage {
            div { class: "w-full max-w-sm flex flex-col h-[calc(100vh-5rem)]",
                // Header
                div { class: "flex items-center gap-3 mb-3",
                    Link {
                        class: "btn btn-sm btn-ghost btn-circle",
                        to: Route::Chat,
                        span { class: "icon-[heroicons--arrow-left]" }
                    }
                    h1 { class: "flex-1", "Chat" }
                }

                // Messages area — scroll to bottom on new messages
                div {
                    id: "chat-messages",
                    class: "flex-1 overflow-y-auto flex flex-col space-y-2 p-2",
                    onmounted: move |event| {
                        messages_element.set(Some(event.data()));
                        scroll_messages_to_bottom(messages_element.cloned());
                    },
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
                                    MessageBubble {
                                        key: "{msg.sender_username}:{msg.seq}",
                                        sender_username: Arc::clone(&msg.sender_username),
                                        content: Arc::clone(&msg.content),
                                        timestamp: msg.timestamp,
                                        is_mine: my_username.as_ref().is_some_and(|u| u == &*msg.sender_username),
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

                if history_loading() {
                    p { class: "text-xs text-base-content/40 mt-2",
                        "Syncing older messages…"
                    }
                }
                if let Some(ref err) = load_error() {
                    p { class: "validator-hint text-error mt-1", "{err.to_string()}" }
                }

                // Input area
                div { class: "flex gap-2 mt-2",
                    textarea {
                        class: "textarea textarea-bordered flex-1 resize-none",
                        rows: "2",
                        placeholder: "Type a message...",
                        value: input_text,
                        oninput: move |ev| {
                            send_internal_error.set(None);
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
                        class: "btn btn-sm btn-secondary self-end",
                        disabled: input_text.read().trim().is_empty(),
                        onclick: move |_| do_send.call(()),
                        span { class: "icon-[heroicons--paper-airplane]" }
                    }
                }
                if let Some(ref err) = *send_internal_error.read() {
                    p { class: "validator-hint text-error mt-1", "{err.to_string()}" }
                }
                if !NETWORK_STATUS.read().is_attached {
                    p { class: "text-warning text-xs mt-1 flex items-center gap-1",
                        span { class: "icon-[heroicons--cloud-arrow-up] text-sm" }
                        "Offline — messages will be queued for delivery"
                    }
                }
            }
        }
    }
}
