//! Offline and sync status banner component.
//!
//! Displays network status and pending sync operations to the user.

use crate::{helpers::sync_status::SYNC_STATUS, NETWORK_STATUS};
use dioxus::prelude::*;

static SHOW_SYNC_MODAL: GlobalSignal<bool> = Signal::global(|| false);

pub fn show_sync_modal() {
    *SHOW_SYNC_MODAL.write() = true;
}

#[component]
pub fn OfflineBanner() -> Element {
    let network = NETWORK_STATUS.read();
    let sync = SYNC_STATUS.read();

    if !network.is_attached {
        let pending_text = if sync.pending_count > 0 {
            format!(" — {} changes pending sync", sync.pending_count)
        } else {
            String::new()
        };

        return rsx! {
            div {
                class: "alert alert-warning rounded-none flex justify-between",
                div {
                    class: "flex items-center gap-2",
                    span { class: "icon-[line-md--wifi-off]", "Offline" }
                    span { "{pending_text}" }
                }
                if sync.dead_letter_count > 0 {
                    button {
                        class: "btn btn-sm btn-ghost",
                        onclick: move |_| show_sync_modal(),
                        "{sync.dead_letter_count} failed"
                    }
                }
            }
        };
    }

    if sync.pending_count > 0 {
        return rsx! {
            div {
                class: "alert alert-info rounded-none",
                div {
                    class: "flex items-center gap-2",
                    if sync.in_progress {
                        span { class: "loading loading-spinner loading-sm" }
                    }
                    span { "Syncing {sync.pending_count} changes..." }
                }
            }
        };
    }

    if sync.dead_letter_count > 0 {
        let sync_word = if sync.dead_letter_count == 1 {
            "sync"
        } else {
            "syncs"
        };
        return rsx! {
            div {
                class: "alert alert-error rounded-none flex justify-between",
                div {
                    class: "flex items-center gap-2",
                    span { class: "icon-[line-md--alert-circle]" }
                    span { "{sync.dead_letter_count} {sync_word} failed" }
                }
                button {
                    class: "btn btn-sm btn-ghost",
                    onclick: move |_| show_sync_modal(),
                    "View"
                }
            }
        };
    }

    rsx! {}
}
