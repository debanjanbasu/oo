//! CRDT snapshot browser — time-travel through data backups.
//!
//! Accessible from Account → Data & Backups. Users can browse, preview,
//! and restore items from archived CRDT snapshots.

use crate::{
    chat::{contact::ContactList, conversation::ConversationIndex},
    components::shared::CenteredPage,
    helpers::{
        async_utils::now_epoch_millis,
        sync::{
            background_errors::report_nonfatal,
            snapshots::{self, RetentionPolicy},
        },
    },
    models::totp::TotpTokenList,
    user::ctx::UserCtx,
};
use dioxus::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SnapshotTab {
    Totp,
    Contacts,
    Conversations,
}

/// Snapshot browser and retention settings page.
#[component]
pub fn Snapshots() -> Element {
    let mut active_tab = use_signal(|| SnapshotTab::Totp);
    let mut retention = use_signal(RetentionPolicy::default);
    let mut reload = use_signal(|| 0u32);

    let entries = use_resource(move || {
        let tab = active_tab();
        reload();
        async move {
            let Some(ctx) = UserCtx::try_current() else {
                return Vec::new();
            };
            let result = match tab {
                SnapshotTab::Totp => {
                    snapshots::list_snapshots::<TotpTokenList>(ctx.storage_key()).await
                }
                SnapshotTab::Contacts => {
                    snapshots::list_snapshots::<ContactList>(ctx.storage_key()).await
                }
                SnapshotTab::Conversations => {
                    snapshots::list_snapshots::<ConversationIndex>(ctx.storage_key()).await
                }
            };
            result.unwrap_or_default()
        }
    });

    let create_snapshot = move |_| async move {
        let Some(ctx) = UserCtx::try_current() else {
            return;
        };
        if let Err(e) = match active_tab() {
            SnapshotTab::Totp => {
                let Ok(v) = crate::helpers::sync::store_trait::load_local::<TotpTokenList>(
                    ctx.storage_key(),
                )
                .await
                else {
                    return;
                };
                snapshots::create_manual_snapshot::<TotpTokenList>(ctx.storage_key(), &v).await
            }
            SnapshotTab::Contacts => {
                let Ok(v) =
                    crate::helpers::sync::store_trait::load_local::<ContactList>(ctx.storage_key())
                        .await
                else {
                    return;
                };
                snapshots::create_manual_snapshot::<ContactList>(ctx.storage_key(), &v).await
            }
            SnapshotTab::Conversations => {
                let Ok(v) = crate::helpers::sync::store_trait::load_local::<ConversationIndex>(
                    ctx.storage_key(),
                )
                .await
                else {
                    return;
                };
                snapshots::create_manual_snapshot::<ConversationIndex>(ctx.storage_key(), &v).await
            }
        } {
            report_nonfatal("settings.snapshots", "Failed to create manual snapshot", e);
        }
        reload.with_mut(|r| *r = r.wrapping_add(1));
    };

    let snapshot_entries = entries().unwrap_or_default();
    let now = now_epoch_millis();

    rsx! {
        CenteredPage {
            div { class: "w-full max-w-sm space-y-4",
                h1 { class: "text-center mb-2", "Data & Backups" }
                p { class: "text-center text-base-content/60 mb-4",
                    "Browse and restore from automatic snapshots."
                }

                // ── Retention policy ──
                div { class: "card bg-base-200 shadow-sm",
                    div { class: "card-body p-4",
                        div { class: "flex items-center justify-between",
                            div {
                                div { "Snapshot Retention" }
                                div { class: "text-base-content/60",
                                    "How long to keep backups"
                                }
                            }
                            select {
                                class: "select select-sm w-32",
                                value: match retention() {
                                    RetentionPolicy::Days30 => "30",
                                    RetentionPolicy::Days90 => "90",
                                    RetentionPolicy::Forever => "forever",
                                },
                                onchange: move |e: Event<FormData>| {
                                    let policy = match e.value().as_str() {
                                        "90" => RetentionPolicy::Days90,
                                        "forever" => RetentionPolicy::Forever,
                                        _ => RetentionPolicy::Days30,
                                    };
                                    retention.set(policy);
                                },
                                option { value: "30", "30 days" }
                                option { value: "90", "90 days" }
                                option { value: "forever", "Forever" }
                            }
                        }
                    }
                }

                // ── Tabs ──
                div { class: "tabs tabs-box justify-center",
                    button {
                        class: if active_tab() == SnapshotTab::Totp { "tab tab-active" } else { "tab" },
                        onclick: move |_| active_tab.set(SnapshotTab::Totp),
                        "TOTP"
                    }
                    button {
                        class: if active_tab() == SnapshotTab::Contacts { "tab tab-active" } else { "tab" },
                        onclick: move |_| active_tab.set(SnapshotTab::Contacts),
                        "Contacts"
                    }
                    button {
                        class: if active_tab() == SnapshotTab::Conversations { "tab tab-active" } else { "tab" },
                        onclick: move |_| active_tab.set(SnapshotTab::Conversations),
                        "Chats"
                    }
                }

                // ── Snapshot list ──
                if snapshot_entries.is_empty() {
                    div { class: "text-center text-base-content/50 py-8",
                        span { class: "icon-[line-md--cloud-off-outline-loop] text-2xl block mb-2" }
                        "No snapshots yet. Created automatically when data compacts."
                    }
                } else {
                    ul { class: "list bg-base-200 rounded-box shadow-sm [font-size:0.75rem]",
                        for entry in snapshot_entries.iter().rev() {
                            li { class: "list-row",
                                div { class: "flex-1",
                                    div { "{format_timestamp(entry.timestamp)}" }
                                    div { class: "text-base-content/60",
                                        "{format_bytes(entry.size)} · {format_age(now, entry.timestamp)}"
                                    }
                                }
                                button {
                                    class: "btn btn-ghost btn-sm",
                                    title: "Preview",
                                    span { class: "icon-[line-md--watch-twotone]" }
                                }
                            }
                        }
                    }
                }

                // ── Manual snapshot ──
                button {
                    class: "btn btn-sm btn-outline btn-block",
                    onclick: create_snapshot,
                    span { class: "icon-[line-md--download-loop]", "aria-hidden": "true" }
                    "Create Backup Now"
                }
            }
        }
    }
}

fn format_timestamp(ms: u64) -> String {
    let secs = ms / 1000;
    let mins = (secs / 60) % 60;
    let hours = (secs / 3600) % 24;
    let days = secs / 86400;
    let year = 1970 + days / 365;
    let day_of_year = days % 365;
    let month = day_of_year / 30 + 1;
    let day = day_of_year % 30 + 1;
    format!("{year}-{month:02}-{day:02} {hours:02}:{mins:02}")
}

fn format_bytes(size: u32) -> String {
    if size < 1024 {
        format!("{size} B")
    } else {
        format!("{} KB", size / 1024)
    }
}

fn format_age(now: u64, timestamp: u64) -> String {
    let diff_ms = now.saturating_sub(timestamp);
    let hours = diff_ms / (1000 * 3600);
    if hours < 1 {
        "just now".to_string()
    } else if hours < 24 {
        format!("{hours}h ago")
    } else {
        let days = hours / 24;
        format!("{days}d ago")
    }
}
