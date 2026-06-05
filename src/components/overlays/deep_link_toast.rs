//! Auto-dismiss success toast with undo for deep-link add-contact actions.

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use dioxus::prelude::*;

use crate::{
    chat::chat_helpers::undo_add_contact,
    helpers::{async_utils::sleep_ms, spawn},
    storage::background_errors::report_nonfatal,
};

/// Duration before auto-dismiss (ms).
const AUTO_DISMISS_MS: u64 = 5000;

/// Payload for the deep-link success toast.
#[derive(Clone)]
pub struct DeepLinkToastData {
    pub message: String,
    pub undo_input: Arc<str>,
    generation: u64,
}

pub static DEEP_LINK_TOAST: GlobalSignal<Option<DeepLinkToastData>> = Signal::global(|| None);
static DEEP_LINK_TOAST_GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn clear_deep_link_toast() {
    *DEEP_LINK_TOAST.write() = None;
}

/// Show a deep-link success toast with auto-dismiss.
pub fn show_deep_link_toast(message: String, undo_input: Arc<str>) {
    let generation = DEEP_LINK_TOAST_GENERATION
        .fetch_add(1, Ordering::Relaxed)
        .wrapping_add(1);
    *DEEP_LINK_TOAST.write() = Some(DeepLinkToastData {
        message,
        undo_input,
        generation,
    });
    spawn(async move {
        sleep_ms(AUTO_DISMISS_MS).await;
        let should_clear = DEEP_LINK_TOAST
            .read()
            .as_ref()
            .is_some_and(|toast| toast.generation == generation);
        if should_clear {
            clear_deep_link_toast();
        }
    });
}

/// Renders the deep-link success toast with an undo button.
#[component]
pub fn DeepLinkToast() -> Element {
    let data = DEEP_LINK_TOAST.read();
    let Some(toast) = data.as_ref() else {
        return rsx! {};
    };
    let msg = toast.message.clone();
    let undo_input = toast.undo_input.clone();

    rsx! {
        div {
            class: "toast toast-top toast-center sm:toast-end z-1100 max-w-md p-4",
            role: "status",
            "aria-live": "polite",
            div { class: "alert alert-success alert-horizontal shadow-lg",
                span {
                    class: "icon-[line-md--confirm-circle-twotone]",
                    "aria-hidden": "true",
                }
                span { "{msg.to_string()}" }
                div { class: "flex gap-1",
                    button {
                        class: "btn btn-sm btn-ghost",
                        "aria-label": "Undo adding contact",
                        onclick: move |_| {
                            let input = undo_input.clone();
                            clear_deep_link_toast();
                            spawn(async move {
                                if let Err(e) = undo_add_contact(&input).await {
                                    report_nonfatal(
                                        "deep_link_toast.undo",
                                        "Failed to undo contact add",
                                        &e,
                                    );
                                }
                            });
                        },
                        "Undo"
                    }
                    button {
                        class: "btn btn-sm btn-ghost btn-circle",
                        "aria-label": "Dismiss",
                        onclick: move |_| {
                            clear_deep_link_toast();
                        },
                        span {
                            class: "icon-[line-md--close-square-twotone]",
                            "aria-hidden": "true",
                        }
                    }
                }
            }
        }
    }
}
