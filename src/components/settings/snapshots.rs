//! CRDT snapshot browser — time-travel through data backups.
//!
//! Accessible from Account → Data & Backups. Users can browse, preview,
//! and restore items from archived CRDT snapshots.

use crate::{
    chat::{contact::ContactList, conversation::ConversationIndex},
    helpers::{
        async_utils::now_epoch_millis,
        spawn,
        sync::{
            background_errors::report_nonfatal,
            snapshots::{self, RetentionPolicy},
            store_trait::load_local,
        },
        time::format_local_ymdhm_from_millis,
    },
    models::{app_state::AppState, totp::TotpTokenList},
    user::ctx::UserCtx,
};
use dioxus::prelude::*;

/// Returns a numeric rank for retention strictness (lower = stricter).
const fn retention_rank(p: RetentionPolicy) -> u8 {
    match p {
        RetentionPolicy::Days30 => 0,
        RetentionPolicy::Days90 => 1,
        RetentionPolicy::Forever => 2,
    }
}

/// True when the new policy is stricter (shorter) than the current one.
const fn is_downgrade(from: RetentionPolicy, to: RetentionPolicy) -> bool {
    retention_rank(to) < retention_rank(from)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SnapshotTab {
    Totp,
    Contacts,
    Conversations,
}

/// Persists the new policy, prunes snapshots, and refreshes the list.
fn apply_retention_policy(
    policy: RetentionPolicy,
    retention: &mut Signal<RetentionPolicy>,
    mut reload: Signal<u32>,
) {
    retention.set(policy);
    spawn(async move {
        let Some(ctx) = UserCtx::try_current() else {
            return;
        };
        let mut state = load_local::<AppState>(ctx.storage_key())
            .await
            .unwrap_or_default();
        state.retention_policy = policy;
        if let Err(e) = state.persist_and_sync(&ctx).await {
            report_nonfatal("settings.snapshots", "Failed to persist retention policy", e);
        }
        let key = ctx.storage_key();
        snapshots::apply_retention::<TotpTokenList>(key, policy).await;
        snapshots::apply_retention::<ContactList>(key, policy).await;
        snapshots::apply_retention::<ConversationIndex>(key, policy).await;
        snapshots::apply_retention::<AppState>(key, policy).await;
        reload.with_mut(|r| *r = r.wrapping_add(1));
    });
}

/// Snapshot browser and retention settings page.
#[component]
pub fn Snapshots() -> Element {
    let mut active_tab = use_signal(|| SnapshotTab::Totp);
    let mut retention = use_signal(RetentionPolicy::default);
    let mut reload = use_signal(|| 0u32);
    let mut pending_policy = use_signal(|| None::<RetentionPolicy>);

    use_resource(move || async move {
        let Some(ctx) = UserCtx::try_current() else {
            return;
        };
        if let Ok(state) = load_local::<AppState>(ctx.storage_key()).await {
            retention.set(state.retention_policy);
        }
    });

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
        div { class: "mx-auto max-w-sm p-4 pb-20 space-y-6",
            // ── Header ──
            ul { class: "list bg-base-200 rounded-box shadow-md [font-size:0.75rem]",
                li { class: "list-row",
                    span { class: "icon-[line-md--cloud-down-twotone]", "aria-hidden": "true" }
                    div {
                        div { "Data & Backups" }
                        div { "Browse and restore from automatic snapshots" }
                    }
                }
            }

            // ── Retention policy ──
            ul { class: "list bg-base-200 rounded-box shadow-md [font-size:0.75rem]",
                li { class: "list-row items-center",
                    div { class: "flex-1",
                        div { "Snapshot Retention" }
                        div { "Automatic backups are created when data compacts. Shorter retention frees storage but limits how far back you can restore." }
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
                            if is_downgrade(retention(), policy) {
                                pending_policy.set(Some(policy));
                            } else {
                                apply_retention_policy(policy, &mut retention, reload);
                            }
                        },
                        option { value: "30", "30 days" }
                        option { value: "90", "90 days" }
                        option { value: "forever", "Forever" }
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
                    span { class: "icon-[line-md--cloud-off-outline-loop] block mb-2" }
                    "No snapshots yet. Created automatically when data compacts."
                }
            } else {
                ul { class: "list bg-base-200 rounded-box shadow-md [font-size:0.75rem]",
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
                                span { class: "icon-[line-md--watch-loop]" }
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

        // ── Retention downgrade confirmation ──
        if pending_policy().is_some() {
            dialog { open: true, class: "modal modal-open",
                div { class: "modal-box",
                    h3 { class: "text-warning", "Reduce backup retention?" }
                    p { class: "py-4",
                        "Snapshots older than the new limit will be permanently deleted. You won't be able to restore data from those backups."
                    }
                    div { class: "modal-action flex gap-2",
                        button {
                            class: "btn btn-sm",
                            onclick: move |_| pending_policy.set(None),
                            "Cancel"
                        }
                        button {
                            class: "btn btn-sm btn-warning",
                            onclick: move |_| {
                                if let Some(policy) = pending_policy.take() {
                                    apply_retention_policy(policy, &mut retention, reload);
                                }
                            },
                            "Delete old backups"
                        }
                    }
                }
                div {
                    class: "modal-backdrop",
                    onclick: move |_| pending_policy.set(None),
                }
            }
        }
    }
}

fn format_timestamp(ms: u64) -> String {
    format_local_ymdhm_from_millis(ms)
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
