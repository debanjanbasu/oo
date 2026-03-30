//! Activity modal: overview, queue, dead-letter queue, and background tasks.

use std::borrow::Cow;

use crate::{
    helpers::{
        async_utils::{format_relative_time, now_epoch_millis},
        network::AttachmentQuality,
        sync::{upgrade_status::UPGRADE_STATUS, SYNC_STATUS, TRAINING_STATUS},
    },
    models::pending_operation::OpType,
    veilid::pending_ops,
    NETWORK_STATUS,
};
use dioxus::prelude::*;

use super::{hide_activity_modal, SHOW_ACTIVITY_MODAL};

#[component]
pub fn ActivityModal() -> Element {
    let pending = use_resource(move || async move {
        if !*SHOW_ACTIVITY_MODAL.read() {
            return vec![];
        }
        pending_ops::list_pending().await.unwrap_or_default()
    });

    let dead_letter = use_resource(move || async move {
        if !*SHOW_ACTIVITY_MODAL.read() {
            return vec![];
        }
        pending_ops::list_dead_letter().await.unwrap_or_default()
    });

    if !*SHOW_ACTIVITY_MODAL.read() {
        return rsx! {};
    }

    let pending_items = pending.read().as_ref().map_or_else(Vec::new, Clone::clone);
    let dl_items = dead_letter.read().as_ref().map_or_else(Vec::new, Clone::clone);
    let sync = SYNC_STATUS.read();
    let network = NETWORK_STATUS.read();
    let upgrade = UPGRADE_STATUS.read();
    let training = TRAINING_STATUS.read();

    let connection_text = match network.attachment_quality {
        AttachmentQuality::FullyAttached | AttachmentQuality::OverAttached => "Fully connected",
        AttachmentQuality::Strong | AttachmentQuality::Good => "Connected",
        AttachmentQuality::Weak => "Weak",
        AttachmentQuality::Unknown => "Offline",
    };

    let has_background_activity = upgrade.is_upgrading || training.is_training;

    rsx! {
        div {
            class: "modal modal-open",
            onclick: move |_| hide_activity_modal(),
            onkeydown: move |e: KeyboardEvent| {
                if e.key() == Key::Escape {
                    hide_activity_modal();
                }
            },
            tabindex: "0",

            div {
                class: "modal-box max-w-lg",
                onclick: |e| e.stop_propagation(),
                role: "dialog",
                "aria-modal": "true",
                "aria-label": "Activity status",

                button {
                    class: "btn btn-sm btn-circle btn-ghost absolute right-2 top-2",
                    onclick: move |_| hide_activity_modal(),
                    "\u{2715}"
                }

                h3 { class: "font-bold text-sm mb-3", "Activity" }

                // ── Summary ────────────────────────────────────────
                div { class: "flex items-center gap-3 mb-4 text-xs",
                    // Network
                    div { class: "flex items-center gap-1",
                        if network.is_attached {
                            span { class: "icon-[heroicons--wifi] text-secondary size-3" }
                        } else {
                            span { class: "icon-[heroicons--signal-slash] text-error size-3" }
                        }
                        span { class: "text-base-content/60", "{connection_text}" }
                    }
                    div { class: "text-base-content/30", "|" }
                    // Sync state
                    if sync.in_progress {
                        span { class: "icon-[line-md--loading-twotone-loop] text-primary size-3" }
                        span { class: "text-base-content/60", "Syncing…" }
                    } else if sync.pending_count > 0 {
                        span { class: "icon-[heroicons--cloud-arrow-up] text-primary size-3" }
                        span { class: "text-base-content/60",
                            "{sync.pending_count} pending"
                        }
                    } else {
                        span { class: "icon-[line-md--check-circle] text-secondary size-3" }
                        span { class: "text-base-content/60", "Up to date" }
                    }
                    if sync.dead_letter_count > 0 {
                        div { class: "text-base-content/30", "|" }
                        span { class: "icon-[line-md--alert-circle] text-error size-3" }
                        span { class: "text-error",
                            "{sync.dead_letter_count} failed"
                        }
                    }
                }

                // ── Pending Queue ──────────────────────────────────
                if !pending_items.is_empty() {
                    div { class: "mb-4",
                        h4 { class: "text-xs font-semibold mb-2 text-base-content/70", "Queue" }
                        ul { class: "space-y-2",
                            for op in &pending_items {
                                li {
                                    key: "{op.id}",
                                    class: "flex items-center justify-between bg-base-200 rounded-field px-3 py-2 text-xs",
                                    div { class: "flex items-center gap-2",
                                        span { class: "icon-[heroicons--clock] size-3 text-base-content/40" }
                                        span { class: "font-medium", "{op_type_name(op.op_type)}" }
                                        if op.attempts > 0 {
                                            span { class: "badge badge-xs badge-warning", "attempt {op.attempts}" }
                                        }
                                    }
                                    div { class: "text-base-content/40",
                                        if op.scheduled_at > 0 {
                                            "{format_scheduled(op.scheduled_at)}"
                                        } else {
                                            "queued"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // ── Dead Letter Queue ──────────────────────────────
                if !dl_items.is_empty() {
                    div { class: "mb-4",
                        h4 { class: "text-xs font-semibold mb-2 text-error", "Failed" }
                        ul { class: "space-y-2",
                            for op in &dl_items {
                                li {
                                    key: "{op.id}",
                                    class: "bg-error/5 border border-error/20 rounded-field px-3 py-2 text-xs",
                                    div { class: "flex justify-between items-start",
                                        div { class: "flex-1 min-w-0",
                                            div { class: "flex items-center gap-2",
                                                span { class: "font-medium", "{op_type_name(op.op_type)}" }
                                                span { class: "text-base-content/40",
                                                    "{format_time(op.created_at)}"
                                                }
                                            }
                                            if !op.last_error.is_empty() {
                                                p { class: "text-error mt-1 truncate",
                                                    "{&op.last_error}"
                                                }
                                            }
                                        }
                                        div { class: "flex gap-1 ml-2 shrink-0",
                                            button {
                                                class: "btn btn-secondary btn-xs",
                                                onclick: {
                                                    let id = op.id;
                                                    move |_| {
                                                        spawn(async move {
                                                            let _ = pending_ops::retry_from_dead_letter(id).await;
                                                        });
                                                        hide_activity_modal();
                                                    }
                                                },
                                                "Retry"
                                            }
                                            button {
                                                class: "btn btn-xs btn-ghost",
                                                onclick: {
                                                    let id = op.id;
                                                    move |_| {
                                                        spawn(async move {
                                                            let _ = pending_ops::dismiss_from_dead_letter(id).await;
                                                        });
                                                        hide_activity_modal();
                                                    }
                                                },
                                                "Dismiss"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // ── Background Tasks ───────────────────────────────
                if has_background_activity {
                    div { class: "mb-4",
                        h4 { class: "text-xs font-semibold mb-2 text-base-content/70", "Background" }
                        ul { class: "space-y-2",
                            if training.is_training {
                                li {
                                    class: "flex items-center gap-2 bg-base-200 rounded-field px-3 py-2 text-xs",
                                    span { class: "icon-[line-md--cog-loop] text-primary size-3" }
                                    span { class: "font-medium", "Training dictionary…" }
                                }
                            }
                            if upgrade.is_upgrading {
                                li {
                                    class: "flex items-center gap-2 bg-base-200 rounded-field px-3 py-2 text-xs",
                                    span { class: "icon-[heroicons--arrow-path] text-primary size-3" }
                                    span { class: "font-medium",
                                        "Migrating storage ({upgrade.items_completed}/{upgrade.items_total})…"
                                    }
                                }
                            }
                        }
                    }
                }

                // ── Idle Training Status ────────────────────────────
                if !training.is_training && training.last_trained_epoch_ms.is_some() {
                    div { class: "mb-4",
                        h4 { class: "text-xs font-semibold mb-2 text-base-content/70", "Background" }
                        ul { class: "space-y-2",
                            li {
                                class: "flex items-center gap-2 bg-base-200 rounded-field px-3 py-2 text-xs",
                                span { class: "icon-[heroicons--clock] size-3 text-base-content/40" }
                                span { class: "text-base-content/60",
                                    "Last trained {format_training_time(training.last_trained_epoch_ms.unwrap())}"
                                }
                            }
                        }
                    }
                }

                // ── Empty state ────────────────────────────────────
                if pending_items.is_empty() && dl_items.is_empty() && !has_background_activity {
                    div { class: "text-center py-6 text-xs text-base-content/60",
                        span { class: "icon-[line-md--check-circle] text-2xl text-secondary" }
                        p { class: "mt-2", "All clear — nothing in the queue" }
                    }
                }
            }
        }
    }
}

const fn op_type_name(op_type: OpType) -> &'static str {
    match op_type {
        OpType::Profile => "Profile",
        OpType::Security => "Security",
        OpType::AppState => "App State",
        OpType::Directory => "Directory",
        OpType::Totp => "TOTP",
        OpType::Pointers => "Pointers",
        OpType::Chat => "Chat",
        OpType::ChatContacts => "Contacts",
        OpType::CreateIdentity => "Identity",
        OpType::Keypair => "Keypair",
        OpType::ReencryptSubkeys => "Re-encrypt",
        OpType::DictPublish => "Dictionary sync",
    }
}

fn format_time(timestamp: i64) -> Cow<'static, str> {
    #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
    format_relative_time(timestamp.max(0) as u64)
}

fn format_scheduled(scheduled_at: u64) -> Cow<'static, str> {
    let now = now_epoch_millis();
    if scheduled_at <= now {
        return Cow::Borrowed("ready");
    }
    let diff_ms = scheduled_at - now;
    let diff_secs = diff_ms / 1000;
    if diff_secs < 60 {
        Cow::Owned(format!("retry in {diff_secs}s"))
    } else {
        let diff_mins = diff_secs / 60;
        Cow::Owned(format!("retry in {diff_mins}m"))
    }
}

fn format_training_time(epoch_ms: u64) -> Cow<'static, str> {
    let now = now_epoch_millis();
    let diff_ms = now.saturating_sub(epoch_ms);
    let diff_secs = diff_ms / 1000;
    if diff_secs < 60 {
        Cow::Borrowed("just now")
    } else if diff_secs < 3600 {
        let diff_mins = diff_secs / 60;
        Cow::Owned(format!("{diff_mins}m ago"))
    } else {
        let diff_hours = diff_secs / 3600;
        Cow::Owned(format!("{diff_hours}h ago"))
    }
}
