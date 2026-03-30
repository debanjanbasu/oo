//! Account page — profile overview, settings sections, logout, and account deletion.

use crate::{
    helpers::{
        auth::{delete_current_account, log_out},
        biometric,
    },
    router::Route,
    USER,
};
use dioxus::{document::eval, prelude::*};

/// Account & settings page.
#[component]
pub fn Account() -> Element {
    let user = USER.read();
    let Some(user) = user.as_ref() else {
        return rsx! {};
    };
    let username = user.username();
    let dht_key = user.dht_key();
    let mut logging_out = use_signal(|| false);
    let mut deleting = use_signal(|| false);
    let busy = logging_out() || deleting();

    rsx! {
        div { class: "mx-auto max-w-md p-4 pb-20 space-y-6 text-xs",
            // ── Profile header ──
            ul { class: "list bg-base-100 rounded-box shadow-md",
                li { class: "list-row items-center",
                    div { class: "avatar avatar-placeholder",
                        div { class: "bg-neutral text-neutral-content w-10 rounded-full",
                            span { "{username.chars().next().unwrap_or('?').to_uppercase()}" }
                        }
                    }
                    div {
                        div { "{username}" }
                        div { class: "truncate max-w-56", "{dht_key}" }
                    }
                }
            }

            // ── Settings sections ──
            ul { class: "list bg-base-100 rounded-box shadow-md",
                Link { to: Route::Profile, class: "list-row",
                    span {
                        class: "icon-[line-md--person-twotone]",
                        "aria-hidden": "true",
                    }
                    div {
                        div { "Profile" }
                        div { "Date of Birth" }
                    }
                }
                Link { to: Route::Security, class: "list-row",
                    span {
                        class: "icon-[line-md--security-twotone]",
                        "aria-hidden": "true",
                    }
                    div {
                        div { "Security" }
                        div {
                            if biometric::can_check() {
                                "PIN · Password · Biometrics"
                            } else {
                                "PIN · Password"
                            }
                        }
                    }
                }
                Link { to: Route::Pairing, class: "list-row",
                    span {
                        class: "icon-[line-md--laptop-twotone]",
                        "aria-hidden": "true",
                    }
                    div {
                        div { "Pair New Device" }
                        div { "Link another device to this identity" }
                    }
                }
                li { class: "list-row",
                    span {
                        class: "icon-[line-md--paint-drop-twotone]",
                        "aria-hidden": "true",
                    }
                    div {
                        div { "Appearance" }
                        div { "Theme" }
                    }
                }
                li { class: "list-row",
                    span {
                        class: "icon-[line-md--bell-twotone-loop]",
                        "aria-hidden": "true",
                    }
                    div { "Notifications" }
                }
                li { class: "list-row",
                    span {
                        class: "icon-[line-md--question-circle-twotone]",
                        "aria-hidden": "true",
                    }
                    div { "About" }
                }
            }

            // ── Logout ──
            button {
                class: "btn btn-error btn-sm btn-block",
                disabled: busy,
                onclick: move |_| async move {
                    logging_out.set(true);
                    log_out().await;
                },
                if logging_out() {
                    span { class: "loading loading-spinner loading-xs" }
                } else {
                    span { class: "icon-[line-md--log-out]", "aria-hidden": "true" }
                }
                "Log out"
            }

            // ── Danger zone: Delete account ──
            div { class: "collapse collapse-arrow border border-error/30 bg-base-100 rounded-box",
                input { r#type: "checkbox", class: "peer" }
                div { class: "collapse-title text-error font-semibold", "Danger Zone" }
                div { class: "collapse-content space-y-3",
                    p { class: "text-base-content/70",
                        "Permanently delete your account and all local data. "
                        "This cannot be undone."
                    }
                    // Use a DaisyUI modal for confirmation
                    button {
                        class: "btn btn-error btn-sm btn-outline btn-block",
                        disabled: busy,
                        onclick: move |_| {
                            eval(r"document.getElementById('delete-confirm-modal')?.showModal()");
                        },
                        span {
                            class: "icon-[line-md--close-circle-twotone]",
                            "aria-hidden": "true",
                        }
                        "Delete Account"
                    }
                }
            }
        }

        // ── Delete confirmation modal (CSS dialog) ──
        dialog { id: "delete-confirm-modal", class: "modal",
            div { class: "modal-box text-xs",
                h3 { class: "text-base font-bold text-error", "Delete your account?" }
                p { class: "py-4",
                    "All local data will be permanently erased. "
                    "Your identity on the network will remain but you will lose access to it from this device."
                }
                div { class: "modal-action flex gap-2",
                    form { method: "dialog",
                        button { class: "btn btn-sm", disabled: deleting(), "Cancel" }
                    }
                    button {
                        r#type: "button",
                        class: "btn btn-error btn-sm",
                        disabled: deleting(),
                        onclick: move |_| async move {
                            deleting.set(true);
                            delete_current_account().await;
                        },
                        if deleting() {
                            span { class: "loading loading-spinner loading-xs" }
                        }
                        "Delete permanently"
                    }
                }
            }
            form { method: "dialog", class: "modal-backdrop",
                button { "close" }
            }
        }
    }
}
