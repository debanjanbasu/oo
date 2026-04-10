//! Account page — profile overview, settings sections, logout, and account deletion.

use crate::{
    components::settings::modal::use_modal_controller,
    helpers::about,
    user::crypto::{biometric, delete_current_account, log_out},
    router::{helpers::persist_nav_order, Route},
    THEME, USER,
};
use dioxus::prelude::*;

/// Account & settings page.
#[component]
pub fn Account() -> Element {
    let (username, dht_key) = {
        let guard = USER.read();
        let Some(user) = guard.as_ref() else {
            return rsx! {};
        };
        (user.username().to_owned(), user.dht_key().to_owned())
    };
    let mut logging_out = use_signal(|| false);
    let mut deleting = use_signal(|| false);
    let busy = logging_out() || deleting();
    let delete_modal = use_modal_controller("delete-confirm-modal");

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
                        div { "{username}" }
                        div { class: "truncate max-w-56", "{dht_key}" }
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
                        div { "Snapshots · Retention · Time Travel" }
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
                    select {
                        class: "select select-sm w-28",
                        value: "{THEME}",
                        onchange: move |e: Event<FormData>| {
                            let val = e.value();
                            *THEME.write() = val;
                            persist_nav_order();
                        },
                        option { value: "system", "🖥 System" }
                        option { value: "light", "☀ Light" }
                        option { value: "dark", "🌙 Dark" }
                    }
                }
                li { class: "list-row",
                    span {
                        class: "icon-[line-md--bell-twotone-loop]",
                        "aria-hidden": "true",
                    }
                    div { "Notifications" }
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
                        a {
                            class: "btn btn-sm btn-ghost",
                            href: about::VEILID_URL,
                            target: "_blank",
                            span { class: "icon-[line-md--external-link-rounded]" }
                            "Veilid"
                        }
                        a {
                            class: "btn btn-sm btn-ghost",
                            href: about::AUTOMERGE_URL,
                            target: "_blank",
                            span { class: "icon-[line-md--external-link-rounded]" }
                            "Automerge"
                        }
                        a {
                            class: "btn btn-sm btn-ghost",
                            href: about::DIOXUS_URL,
                            target: "_blank",
                            span { class: "icon-[line-md--external-link-rounded]" }
                            "Dioxus"
                        }
                        a {
                            class: "btn btn-sm btn-ghost",
                            href: about::ZSTD_URL,
                            target: "_blank",
                            span { class: "icon-[line-md--external-link-rounded]" }
                            "Zstd"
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
                        "Permanently delete your account and all local data. "
                        "This cannot be undone."
                    }
                    // Use a DaisyUI modal for confirmation
                    button {
                        class: "btn btn-sm btn-error btn-outline btn-block",
                        disabled: busy,
                        onclick: delete_modal.open_click,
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
            div { class: "modal-box",
                h3 { class: "text-error", "Delete your account?" }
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
                        class: "btn btn-sm btn-error",
                        disabled: deleting(),
                        onclick: move |_| async move {
                            deleting.set(true);
                            delete_modal.close_now.call(());
                            delete_current_account().await;
                        },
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
