//! Account page — profile overview, settings sections, logout, and account deletion.

use crate::{
    USER,
    components::shared::{ModalDialog, ThemeDropdown, close_modal_dialog, use_modal_dialog_id},
    helpers::about,
    router::Route,
    user::crypto::{biometric, delete_current_account, log_out},
};
use dioxus::prelude::*;

/// Account & settings page.
#[component]
pub fn Account() -> Element {
    let (username, dht_key) = {
        let guard = USER.read();
        let Some(user) = guard.as_ref() else {
            return rsx! { div { class: "flex items-center justify-center h-full", "Redirecting…" } };
        };
        (user.username().to_owned(), user.dht_key().to_owned())
    };
    let delete_dialog_id = use_modal_dialog_id("delete-account-dialog");
    let mut logging_out = use_signal(|| false);
    let mut deleting = use_signal(|| false);
    let mut delete_modal_open = use_signal(|| false);
    let busy = logging_out() || deleting();

    rsx! {
        div { class: "mx-auto max-w-sm p-4 pb-20 space-y-6",
            // ── Profile header ──
            ul { class: "list bg-base-200 rounded-box shadow-md text-[0.75rem]",
                li { class: "list-row items-center",
                    div { class: "avatar avatar-placeholder",
                        div { class: "bg-neutral text-neutral-content w-10 rounded-full",
                            span { "{username.chars().next().unwrap_or('?').to_uppercase()}" }
                        }
                    }
                    div {
                        div { "{username.to_string()}" }
                        div { class: "truncate max-w-56", "{dht_key.to_string()}" }
                    }
                }
            }

            // ── Settings sections ──
            ul { class: "list bg-base-200 rounded-box shadow-md text-xs text-[0.75rem]",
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
                Link { to: Route::Snapshots, class: "list-row",
                    span {
                        class: "icon-[line-md--cloud-down-twotone]",
                        "aria-hidden": "true",
                    }
                    div {
                        div { "Data & Backups" }
                        div { "Export · Restore · Snapshots" }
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
                li { class: "list-row items-center",
                    span {
                        class: "icon-[line-md--paint-drop-twotone]",
                        "aria-hidden": "true",
                    }
                    div { class: "flex-1",
                        div { "Appearance" }
                        div { "Theme" }
                    }
                    ThemeDropdown {}
                }
                li { class: "list-row opacity-50",
                    span {
                        class: "icon-[line-md--bell-twotone-loop]",
                        "aria-hidden": "true",
                    }
                    div {
                        div { "Notifications" }
                        div { "Coming soon" }
                    }
                }
            }

            // ── About (collapsible) ──
            div { class: "collapse collapse-arrow bg-base-200 rounded-box shadow-md",
                input { r#type: "checkbox", class: "peer" }
                div { class: "collapse-title flex items-center gap-3",
                    span {
                        class: "icon-[line-md--question-circle-twotone]",
                        "aria-hidden": "true",
                    }
                    div {
                        div { "About" }
                        div { "v{env!(\"CARGO_PKG_VERSION\")}" }
                    }
                }
                div { class: "collapse-content text-base-content/70",
                    p { class: "text-base-content mb-2", "oo — {about::TAGLINE}" }
                    ul { class: "space-y-2",
                        {about::FEATURES.iter().map(|f| rsx! {
                            li { class: "flex items-start gap-2",
                                span { class: "{f.icon} shrink-0 mt-0.5" }
                                "{f.short}"
                            }
                        })}
                    }
                    div { class: "flex flex-wrap gap-2 pt-3",
                        // C-S5: iterate a const array instead of repeating identical link blocks.
                        {
                            const LINKS: &[(&str, &str)] = &[
                                (about::VEILID_URL, "Veilid"),
                                (about::AUTOMERGE_URL, "Automerge"),
                                (about::DIOXUS_URL, "Dioxus"),
                                (about::ZSTD_URL, "Zstd"),
                            ];
                            LINKS.iter().map(|&(href, label)| rsx! {
                                a {
                                    class: "btn btn-sm btn-ghost",
                                    href,
                                    target: "_blank",
                                    span { class: "icon-[line-md--external-link-rounded]" }
                                    "{label.to_string()}"
                                }
                            })
                        }
                    }
                }
            }

            // ── Logout ──
            button {
                class: "btn btn-sm btn-error btn-block",
                disabled: busy,
                onclick: move |_| async move {
                    logging_out.set(true);
                    log_out().await;
                    logging_out.set(false);
                },
                span { class: "icon-[line-md--log-out]", "aria-hidden": "true" }
                "Log out"
            }

            // ── Danger zone: Delete account ──
            div { class: "collapse collapse-arrow border border-error/30 bg-base-200 rounded-box",
                input { r#type: "checkbox", class: "peer" }
                div { class: "collapse-title text-error", "Danger Zone" }
                div { class: "collapse-content space-y-3",
                    p { class: "text-base-content/70",
                        "Permanently delete your account and all local device data. "
                        "This cannot be undone."
                    }
                    button {
                        class: "btn btn-sm btn-error btn-outline btn-block",
                        disabled: busy,
                        onclick: move |_| delete_modal_open.set(true),
                        span {
                            class: "icon-[line-md--close-circle-twotone]",
                            "aria-hidden": "true",
                        }
                        "Delete Account"
                    }
                }
            }
        }

        if delete_modal_open() {
            ModalDialog {
                dialog_id: delete_dialog_id.clone(),
                title: "Delete your account?",
                title_class: "text-error",
                close_disabled: deleting(),
                on_close: move |()| {
                    if !deleting() {
                        delete_modal_open.set(false);
                    }
                },

                p { class: "py-1",
                    "All local data will be permanently erased. "
                    "Your identity on the network will remain but you will lose access to it from this device."
                }
                div { class: "modal-action flex gap-2",
                    button {
                        class: "btn btn-sm",
                        disabled: deleting(),
                        autofocus: true,
                        onclick: {
                            let dialog_id = delete_dialog_id.clone();
                            move |_| {
                                close_modal_dialog(&dialog_id);
                                delete_modal_open.set(false);
                            }
                        },
                        "Cancel"
                    }
                    button {
                        r#type: "button",
                        class: "btn btn-sm btn-error",
                        disabled: deleting(),
                        onclick: move |_| {
                            let dialog_id = delete_dialog_id.clone();
                            async move {
                                close_modal_dialog(&dialog_id);
                                delete_modal_open.set(false);
                                deleting.set(true);
                                delete_current_account().await;
                            }
                        },
                        "Delete permanently"
                    }
                }
            }
        }
    }
}
