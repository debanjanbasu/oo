//! Sync notification toast for conflict notifications.
//!
//! Shows a temporary notification when data is synced from another device.

use dioxus::prelude::*;

static SYNC_TOAST: GlobalSignal<Option<String>> = Signal::global(|| None);

pub fn show_sync_toast(message: &str) {
    SYNC_TOAST.write().replace(message.to_string());
}

pub fn clear_sync_toast() {
    SYNC_TOAST.write().take();
}

#[component]
pub fn SyncToast() -> Element {
    let toast = SYNC_TOAST.read();

    let Some(message) = toast.as_ref() else {
        return rsx! {};
    };

    rsx! {
        div {
            class: "toast toast-top toast-center sm:toast-end z-100 max-w-md p-4 motion-preset-slide-down motion-duration-500",
            role: "status",
            "aria-live": "polite",
            div { class: "alert alert-info alert-horizontal shadow-lg",
                span { class: "icon-[line-md--cloud-done-loop]", "aria-hidden": "true" }
                div {
                    h3 { class: "font-bold", "Synced" }
                    div { class: "wrap-break-word", "{message}" }
                }
                button {
                    class: "btn btn-ghost btn-sm btn-circle",
                    "aria-label": "Dismiss",
                    onclick: move |_| clear_sync_toast(),
                    span { class: "icon-[line-md--close-square-twotone]", "aria-hidden": "true" }
                }
            }
        }
    }
}
