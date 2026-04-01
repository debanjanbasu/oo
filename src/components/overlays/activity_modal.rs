//! Activity modal: overview, queue, dead-letter queue, and background tasks.

use std::borrow::Cow;

use crate::{
    helpers::{
        async_utils::now_epoch_millis,
        network::AttachmentQuality,
        sync::{UPGRADE_STATUS, SYNC_STATUS, TRAINING_STATUS},
    },
    veilid::pending_ops,
    NETWORK_STATUS,
};
use dioxus::prelude::*;

use super::{
    activity_timeline_row::{DeadLetterTimelineRow, PendingTimelineRow},
    hide_activity_modal,
    SHOW_ACTIVITY_MODAL,
};

#[component]
pub fn ActivityModal() -> Element {
    let activity_data = use_resource(move || async move {
        if !*SHOW_ACTIVITY_MODAL.read() {
            return (vec![], vec![]);
        }
        let pending = pending_ops::list_pending().await.unwrap_or_default();
        let dead_letter = pending_ops::list_dead_letter().await.unwrap_or_default();
        (pending, dead_letter)
    });

    if !*SHOW_ACTIVITY_MODAL.read() {
        return rsx! {};
    }

    let (pending_items, dl_items) = activity_data
        .read()
        .as_ref()
        .cloned()
        .unwrap_or((vec![], vec![]));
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

    let pending_count = sync.pending_count();
    let dead_letter_count = sync.dead_letter_count();
    let has_background_activity = upgrade.is_upgrading() || training.is_training();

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

                // ── Stat Blocks ──────────────────────────────────────
                div { class: "stats stats-vertical sm:stats-horizontal shadow mb-4 w-full",
                    div { class: "stat px-4 py-2",
                        div { class: "stat-title text-[10px]",
                            div { class: "flex items-center gap-1",
                                span {
                                    class: "inline-block w-2 h-2 rounded-full",
                                    class: if network.is_attached { "bg-secondary" } else { "bg-error" },
                                }
                                "Network"
                            }
                        }
                        div { class: "stat-value text-sm", "{connection_text}" }
                    }
                    div { class: "stat px-4 py-2",
                        div { class: "stat-title text-[10px]", "Queue" }
                        div { class: "stat-value text-sm", "{pending_count}" }
                        if sync.is_processing() {
                            div { class: "stat-desc text-primary", "Syncing…" }
                        } else {
                            div { class: "stat-desc", "Up to date" }
                        }
                    }
                    if dead_letter_count > 0 {
                        div { class: "stat px-4 py-2",
                            div { class: "stat-title text-[10px]", "Failed" }
                            div { class: "stat-value text-sm text-error", "{dead_letter_count}" }
                            div { class: "stat-desc text-error", "Needs attention" }
                        }
                    }
                }

                // ── Timeline ──────────────────────────────────────────
                if !pending_items.is_empty() || !dl_items.is_empty() {
                    div { class: "mb-4",
                        h4 { class: "text-xs font-semibold mb-3 text-base-content/70", "Timeline" }
                        ul { class: "timeline timeline-vertical timeline-compact timeline-snap-icon",
                            for op in &pending_items {
                                PendingTimelineRow { op: op.clone() }
                            }
                            for op in &dl_items {
                                DeadLetterTimelineRow { op: op.clone() }
                            }
                        }
                    }
                }

                // ── Background Tasks ───────────────────────────────
                if has_background_activity {
                    div { class: "mb-4",
                        h4 { class: "text-xs font-semibold mb-2 text-base-content/70", "Background" }
                        ul { class: "space-y-2",
                            if training.is_training() {
                                li {
                                    class: "flex items-center gap-2 bg-base-200 rounded-field px-3 py-2 text-xs",
                                    span { class: "icon-[line-md--cog-loop] text-primary size-3" }
                                    span { class: "font-medium", "Training dictionary…" }
                                }
                            }
                            if upgrade.is_upgrading() {
                                {
                                    let (total, completed) = upgrade.progress();
                                    rsx! {
                                        li {
                                            class: "flex items-center gap-2 bg-base-200 rounded-field px-3 py-2 text-xs",
                                            span { class: "icon-[heroicons--arrow-path] text-primary size-3" }
                                            span { class: "font-medium",
                                                "Migrating storage ({completed}/{total})…"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // ── Idle Training Status ────────────────────────────
                {
                    let last_trained = training.last_trained();
                    if !training.is_training() && last_trained.is_some() {
                        rsx! {
                            div { class: "mb-4",
                                h4 { class: "text-xs font-semibold mb-2 text-base-content/70", "Background" }
                                ul { class: "space-y-2",
                                    li {
                                        class: "flex items-center gap-2 bg-base-200 rounded-field px-3 py-2 text-xs",
                                        span { class: "icon-[heroicons--clock] size-3 text-base-content/40" }
                                        span { class: "text-base-content/60",
                                            "Last trained {format_training_time(last_trained.unwrap_or(0))}"
                                        }
                                    }
                                }
                            }
                        }
                    } else {
                        rsx! {}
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
