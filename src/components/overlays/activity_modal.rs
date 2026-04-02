//! Activity modal: overview, queue, dead-letter queue, and background tasks.

use std::borrow::Cow;

use crate::{
    helpers::{
        async_utils::now_epoch_millis,
        network::AttachmentQuality,
        sync::{UPGRADE_STATUS, SYNC_STATUS, TRAINING_STATUS},
    },
    models::pending_operation::PendingOperation,
    veilid::pending_ops,
    NETWORK_STATUS,
};
use dioxus::prelude::*;

use super::{
    activity_timeline_row::{DeadLetterTimelineRow, PendingTimelineRow},
    activity_modal_visible, hide_activity_modal,
};

#[component]
pub fn ActivityModal() -> Element {
    let activity_data = use_resource(move || async move {
        if !activity_modal_visible() {
            return (vec![], vec![]);
        }
        let pending = pending_ops::list_pending().await.unwrap_or_default();
        let dead_letter = pending_ops::list_dead_letter().await.unwrap_or_default();
        (pending, dead_letter)
    });

    if !activity_modal_visible() {
        return rsx! {};
    }

    let (pending_items, dl_items) = activity_data.read().as_ref().cloned().unwrap_or((vec![], vec![]));
    let sync_processing = {
        let sync = SYNC_STATUS.read();
        sync.is_processing()
    };
    let (net_attached, attachment_quality) = {
        let network = NETWORK_STATUS.read();
        (network.is_attached, network.attachment_quality)
    };
    let (is_upgrading, upgrade_progress) = {
        let upgrade = UPGRADE_STATUS.read();
        (upgrade.is_upgrading(), upgrade.progress())
    };
    let (is_training, last_trained) = {
        let training = TRAINING_STATUS.read();
        (training.is_training(), training.last_trained())
    };

    let connection_text = match attachment_quality {
        AttachmentQuality::FullyAttached | AttachmentQuality::OverAttached => "Fully connected",
        AttachmentQuality::Strong | AttachmentQuality::Good => "Connected",
        AttachmentQuality::Weak => "Weak",
        AttachmentQuality::Unknown => "Offline",
    };

    let pending_count = u32::try_from(pending_items.len()).unwrap_or(u32::MAX);
    let dead_letter_count = u32::try_from(dl_items.len()).unwrap_or(u32::MAX);
    let has_background_activity = is_upgrading || is_training;
    let has_timeline_items = !pending_items.is_empty() || !dl_items.is_empty();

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
                ActivityStats {
                    network_attached: net_attached,
                    connection_text,
                    pending_count,
                    processing: sync_processing && pending_count > 0,
                    dead_letter_count,
                }

                ActivityTimeline { pending_items, dl_items }

                if has_background_activity {
                    BackgroundTasks {
                        training_active: is_training,
                        upgrading: is_upgrading,
                        upgrade_progress,
                    }
                }

                if !is_training && last_trained.is_some() {
                    IdleTrainingStatus { last_trained: last_trained.unwrap_or(0) }
                }

                if !has_timeline_items && !has_background_activity {
                    EmptyActivityState {}
                }
            }
        }
    }
}

#[component]
fn ActivityStats(
    network_attached: bool,
    connection_text: &'static str,
    pending_count: u32,
    processing: bool,
    dead_letter_count: u32,
) -> Element {
    rsx! {
        div { class: "stats stats-vertical sm:stats-horizontal shadow mb-4 w-full",
            div { class: "stat px-4 py-2",
                div { class: "stat-title text-[10px]",
                    div { class: "flex items-center gap-1",
                        span {
                            class: "inline-block w-2 h-2 rounded-full",
                            class: if network_attached { "bg-secondary" } else { "bg-error" },
                        }
                        "Network"
                    }
                }
                div { class: "stat-value text-sm", "{connection_text}" }
            }
            div { class: "stat px-4 py-2",
                div { class: "stat-title text-[10px]", "Queue" }
                div { class: "stat-value text-sm", "{pending_count}" }
                if pending_count > 0 && processing {
                    div { class: "stat-desc text-primary", "Syncing…" }
                } else if pending_count > 0 {
                    div { class: "stat-desc", "Queued" }
                } else {
                    div { class: "stat-desc", "Up to date" }
                }
            }
            if dead_letter_count > 0 {
                div { class: "stat px-4 py-2",
                    div { class: "stat-title text-[10px]", "Failed (DLQ)" }
                    div { class: "stat-value text-sm text-error", "{dead_letter_count}" }
                    div { class: "stat-desc text-error", "Needs attention" }
                }
            }
        }
    }
}

#[component]
fn ActivityTimeline(pending_items: Vec<PendingOperation>, dl_items: Vec<PendingOperation>) -> Element {
    if pending_items.is_empty() && dl_items.is_empty() {
        return rsx! {};
    }

    rsx! {
        div { class: "mb-4",
            h4 { class: "text-xs font-semibold mb-3 text-base-content/70", "Timeline" }
            if !pending_items.is_empty() {
                h5 { class: "text-[10px] uppercase tracking-wide text-base-content/50 mb-2", "Queued" }
                ul { class: "timeline timeline-vertical timeline-compact timeline-snap-icon mb-3",
                    for op in pending_items {
                        PendingTimelineRow { key: "{op.id}", op }
                    }
                }
            }
            if !dl_items.is_empty() {
                h5 { class: "text-[10px] uppercase tracking-wide text-error/80 mb-2", "Failed (DLQ)" }
                ul { class: "timeline timeline-vertical timeline-compact timeline-snap-icon",
                    for op in dl_items {
                        DeadLetterTimelineRow { key: "{op.id}", op }
                    }
                }
            }
        }
    }
}

#[component]
fn BackgroundTasks(training_active: bool, upgrading: bool, upgrade_progress: (u64, u64)) -> Element {
    let (total, completed) = upgrade_progress;

    rsx! {
        div { class: "mb-4",
            h4 { class: "text-xs font-semibold mb-2 text-base-content/70", "Background" }
            ul { class: "space-y-2",
                if training_active {
                    li {
                        class: "flex items-center gap-2 bg-base-200 rounded-field px-3 py-2 text-xs",
                        span { class: "icon-[line-md--cog-loop] text-primary size-3" }
                        span { class: "font-medium", "Training dictionary…" }
                    }
                }
                if upgrading {
                    li {
                        class: "flex items-center gap-2 bg-base-200 rounded-field px-3 py-2 text-xs",
                        span { class: "icon-[heroicons--arrow-path] text-primary size-3" }
                        span { class: "font-medium", "Migrating storage ({completed}/{total})…" }
                    }
                }
            }
        }
    }
}

#[component]
fn IdleTrainingStatus(last_trained: u64) -> Element {
    rsx! {
        div { class: "mb-4",
            h4 { class: "text-xs font-semibold mb-2 text-base-content/70", "Background" }
            ul { class: "space-y-2",
                li {
                    class: "flex items-center gap-2 bg-base-200 rounded-field px-3 py-2 text-xs",
                    span { class: "icon-[heroicons--clock] size-3 text-base-content/40" }
                    span { class: "text-base-content/60", "Last trained {format_training_time(last_trained)}" }
                }
            }
        }
    }
}

#[component]
fn EmptyActivityState() -> Element {
    rsx! {
        div { class: "text-center py-6 text-xs text-base-content/60",
            span { class: "icon-[line-md--check-circle] text-2xl text-secondary" }
            p { class: "mt-2", "All clear — nothing in the queue" }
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
