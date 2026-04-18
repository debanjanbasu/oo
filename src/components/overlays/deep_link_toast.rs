//! Auto-dismiss success toast with undo for deep-link add-contact actions.

use std::sync::Arc;

use dioxus::prelude::*;

use crate::helpers::{async_utils::sleep_ms, spawn};

/// Duration before auto-dismiss (ms).
const AUTO_DISMISS_MS: u64 = 5000;

/// Payload for the deep-link success toast.
#[derive(Clone)]
pub struct DeepLinkToastData {
    pub message: String,
    pub undo_input: Arc<str>,
}

pub static DEEP_LINK_TOAST: GlobalSignal<Option<DeepLinkToastData>> = Signal::global(|| None);

pub fn clear_deep_link_toast() {
    *DEEP_LINK_TOAST.write() = None;
}

/// Show a deep-link success toast with auto-dismiss.
pub fn show_deep_link_toast(message: String, undo_input: Arc<str>) {
    *DEEP_LINK_TOAST.write() = Some(DeepLinkToastData {
        message,
        undo_input,
    });
    spawn(async move {
        sleep_ms(AUTO_DISMISS_MS).await;
        clear_deep_link_toast();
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
                span { "{msg}" }
                div { class: "flex gap-1",
                    button {
                        class: "btn btn-sm btn-ghost",
                        "aria-label": "Undo adding contact",
                        onclick: move |_| {
                            let input = undo_input.clone();
                            clear_deep_link_toast();
                            spawn(async move {
                                if let Err(e) = crate::chat::chat_helpers::undo_add_contact(&input).await {
                                    crate::storage::background_errors::report_nonfatal(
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
