//! Activity modal: overview, queue, dead-letter queue, and background tasks.

use crate::{
    components::overlays::activity_bar::read_activity_summary,
    helpers::{
        async_utils::format_relative_time,
        sync::{
            background_errors::{clear_background_errors, dismiss_background_error},
            BACKGROUND_ERRORS,
            SYNC_STATUS,
            TRAINING_STATUS,
            UPGRADE_STATUS,
        },
    },
    models::pending_operation::PendingOperation,
    sync::pending_ops,
    NETWORK_STATUS,
};
use dioxus::prelude::*;

use super::{
    activity_timeline_row::{DeadLetterTimelineRow, PendingTimelineRow},
    activity_modal_visible, hide_activity_modal,
};

#[component]
pub fn ActivityModal() -> Element {
    let mut queue_load_error = use_signal(|| None::<String>);
    let activity_data = use_resource(move || async move {
        if !activity_modal_visible() {
            return None;
        }
        let _phase = SYNC_STATUS();
        let (pending, dead_letter) = tokio::join!(
            pending_ops::list_pending(),
            pending_ops::list_dead_letter(),
        );
        match (pending, dead_letter) {
            (Ok(pending_items), Ok(dead_letter_items)) => {
                queue_load_error.set(None);
                Some((pending_items, dead_letter_items))
            }
            (pending_res, dead_letter_res) => {
                let pending_msg = pending_res
                    .err()
                    .map_or_else(String::new, |e| format!("pending: {e}"));
                let dead_msg = dead_letter_res
                    .err()
                    .map_or_else(String::new, |e| format!("dead-letter: {e}"));
                let separator = if !pending_msg.is_empty() && !dead_msg.is_empty() {
                    "; "
                } else {
                    ""
                };
                let message = format!("Failed to load queue data ({pending_msg}{separator}{dead_msg})");
                queue_load_error.set(Some(message));
                Some((Vec::new(), Vec::new()))
            }
        }
    });

    if !activity_modal_visible() {
        return rsx! {};
    }

    let data = activity_data.read();
    let loaded = data.as_ref().is_some();
    let (pending_items, dl_items): (&[PendingOperation], &[PendingOperation]) = data
        .as_ref()
        .and_then(Option::as_ref)
        .map_or((&[], &[]), |(p, d)| (p.as_slice(), d.as_slice()));

    let sync_processing = {
        let sync = SYNC_STATUS.read();
        sync.is_processing()
    };
    let net_attached = NETWORK_STATUS.read().is_attached;
    let summary = read_activity_summary();
    let (is_upgrading, upgrade_progress) = {
        let upgrade = UPGRADE_STATUS.read();
        (upgrade.is_upgrading(), upgrade.progress())
    };
    let (is_training, last_trained) = {
        let training = TRAINING_STATUS.read();
        (training.is_training(), training.last_trained())
    };

    let connection_text = summary.connection_text;

    let pending_count = u32::try_from(pending_items.len()).unwrap_or(u32::MAX);
    let dead_letter_count = u32::try_from(dl_items.len()).unwrap_or(u32::MAX);
    let has_background_activity = is_upgrading || is_training;
    let has_items = !pending_items.is_empty() || !dl_items.is_empty();
    let background_errors = BACKGROUND_ERRORS.read().clone();
    let has_background_errors = !background_errors.is_empty();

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

                h3 { class: "mb-3", "Activity" }
                ActivityStats {
                    network_attached: net_attached,
                    connection_text,
                    pending_count,
                    processing: sync_processing && pending_count > 0,
                    dead_letter_count,
                }

                if let Some(err) = queue_load_error() {
                    div { class: "alert alert-error mb-4",
                        span { class: "icon-[line-md--alert-circle-twotone-loop]" }
                        span { "{err}" }
                    }
                }

                if has_items {
                    div { class: "mb-4",
                        h4 { class: "mb-3 text-base-content/70", "Timeline" }
                        if !pending_items.is_empty() {
                            h5 { class: "uppercase text-base-content/50 mb-2", "Queued" }
                            ul { class: "timeline timeline-vertical timeline-compact timeline-snap-icon mb-3",
                                for op in pending_items {
                                    PendingTimelineRow {
                                        key: "{op.id}",
                                        op_type: op.op_type,
                                        attempts: op.attempts,
                                        scheduled_at: op.scheduled_at,
                                    }
                                }
                            }
                        }
                        if !dl_items.is_empty() {
                            h5 { class: "uppercase text-error/80 mb-2", "Failed (DLQ)" }
                            ul { class: "timeline timeline-vertical timeline-compact timeline-snap-icon",
                                for op in dl_items {
                                    DeadLetterTimelineRow {
                                        key: "{op.id}",
                                        id: op.id,
                                        op_type: op.op_type,
                                        created_at: op.created_at,
                                        last_error: op.last_error.clone(),
                                    }
                                }
                            }
                        }
                    }
                }

                if has_background_activity || last_trained.is_some_and(|_| !is_training) {
                    BackgroundTasks {
                        training_active: is_training,
                        upgrading: is_upgrading,
                        upgrade_progress,
                        last_trained: last_trained.filter(|_| !is_training),
                    }
                }

                if has_background_errors {
                    BackgroundErrorsPanel { errors: background_errors }
                }

                if loaded && !has_items && !has_background_activity && !has_background_errors {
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
        div { class: "stats stats-vertical sm:stats-horizontal shadow mb-4 w-full bg-base-200",
            div { class: "stat px-4 py-2",
                div { class: "stat-title",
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
                div { class: "stat-title", "Queue" }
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
                    div { class: "stat-title", "Failed (DLQ)" }
                    div { class: "stat-value text-sm text-error", "{dead_letter_count}" }
                    div { class: "stat-desc text-error", "Needs attention" }
                }
            }
        }
    }
}

#[component]
fn BackgroundTasks(
    training_active: bool,
    upgrading: bool,
    upgrade_progress: (u64, u64),
    last_trained: Option<u64>,
) -> Element {
    let (total, completed) = upgrade_progress;

    rsx! {
        div { class: "mb-4",
            h4 { class: "mb-2 text-base-content/70", "Background" }
            ul { class: "space-y-2",
                if training_active {
                    li {
                        class: "flex items-center gap-2 bg-base-200 rounded-field px-3 py-2",
                        span { class: "icon-[line-md--cog-loop] text-primary size-3" }
                        span { "Training dictionary…" }
                    }
                }
                if upgrading {
                    li {
                        class: "flex items-center gap-2 bg-base-200 rounded-field px-3 py-2",
                        span { class: "icon-[heroicons--arrow-path] text-primary size-3" }
                        span { "Migrating storage ({completed}/{total})…" }
                    }
                }
                if let Some(ts) = last_trained {
                    li {
                        class: "flex items-center gap-2 bg-base-200 rounded-field px-3 py-2",
                        span { class: "icon-[heroicons--clock] size-3 text-base-content/40" }
                        span { class: "text-base-content/60", "Last trained {format_relative_time(ts)}" }
                    }
                }
            }
        }
    }
}

#[component]
fn EmptyActivityState() -> Element {
    rsx! {
        div { class: "text-center py-6 text-base-content/60",
            span { class: "icon-[line-md--confirm-circle-twotone] size-5 text-secondary" }
            p { class: "mt-2", "All clear — nothing in the queue" }
        }
    }
}

#[component]
fn BackgroundErrorsPanel(errors: Vec<crate::helpers::sync::background_errors::BackgroundError>) -> Element {
    rsx! {
        div { class: "mb-4",
            div { class: "mb-2 flex items-center justify-between",
                h4 { class: "text-base-content/70", "Background Errors" }
                button {
                    class: "btn btn-ghost btn-xs",
                    onclick: move |_| clear_background_errors(),
                    "Clear all"
                }
            }
            ul { class: "space-y-2",
                for (idx, err) in errors.iter().enumerate() {
                    li {
                        key: "{idx}",
                        class: "rounded-field border border-error/30 bg-error/10 px-3 py-2",
                        div { class: "flex items-start justify-between gap-2",
                            div {
                                p { class: "text-error", "{err.domain}" }
                                p { class: "text-base-content/80 break-all", "{err.message}" }
                            }
                            button {
                                class: "btn btn-ghost btn-xs",
                                onclick: move |_| dismiss_background_error(idx),
                                "Dismiss"
                            }
                        }
                    }
                }
            }
        }
    }
}
