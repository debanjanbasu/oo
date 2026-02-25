//! Account page — profile overview, settings sections, and logout.

use crate::{helpers::{auth::log_out, biometric}, router::Route, USER};
use dioxus::prelude::*;

/// Account & settings page.
#[component]
pub fn Account() -> Element {
    let user = USER.read();
    let Some(user) = user.as_ref() else {
        return rsx! {};
    };
    let username = user.username();
    let dht_key = user.dht_key();

    rsx! {
        div { class: "mx-auto max-w-lg p-4 pb-20 space-y-6",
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
                        div { class: "text-xs font-mono opacity-60 truncate max-w-56",
                            "{dht_key}"
                        }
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
                        div { class: "text-xs opacity-60", "Date of Birth" }
                    }
                }
                Link { to: Route::Security, class: "list-row",
                    span {
                        class: "icon-[line-md--security-twotone]",
                        "aria-hidden": "true",
                    }
                    div {
                        div { "Security" }
                        div { class: "text-xs opacity-60",
                            if biometric::can_check() {
                                "PIN · Password · Biometrics"
                            } else {
                                "PIN · Password"
                            }
                        }
                    }
                }
                li { class: "list-row",
                    span {
                        class: "icon-[line-md--paint-drop-twotone]",
                        "aria-hidden": "true",
                    }
                    div {
                        div { "Appearance" }
                        div { class: "text-xs opacity-60", "Theme" }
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
            button { class: "btn btn-error btn-block", onclick: move |_| log_out(),
                span { class: "icon-[line-md--log-out]", "aria-hidden": "true" }
                "Log out"
            }
        }
    }
}
