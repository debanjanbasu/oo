//! Activity modal: overview, queue, dead-letter queue, and background tasks.

use crate::{
    NETWORK_STATUS,
    components::overlays::activity_bar::read_activity_summary,
    storage::{
        background_errors::{report_nonfatal, BACKGROUND_ERRORS},
        hydration_status::{HydrationState, HYDRATION_STATUS},
        sync_status::SYNC_STATUS,
        training_status::TRAINING_STATUS,
        upgrade_status::UPGRADE_STATUS,
    },
    models::pending_operation::PendingOperation,
    sync::pending_ops,
};
use dioxus::prelude::*;

use super::{
    activity_modal_visible,
    activity_panels::{ActivityStats, BackgroundErrorsPanel, BackgroundTasks, EmptyActivityState},
    activity_timeline_row::{DeadLetterTimelineRow, PendingTimelineRow},
    hide_activity_modal,
};

#[component]
pub fn ActivityModal() -> Element {
    let mut queue_load_error = use_signal(|| None::<String>);
    let activity_data = use_resource(move || async move {
        if !activity_modal_visible() {
            return None;
        }
        let _phase = SYNC_STATUS();
        let (pending, dead_letter) =
            tokio::join!(pending_ops::list_pending(), pending_ops::list_dead_letter(),);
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
                let message =
                    format!("Failed to load queue data ({pending_msg}{separator}{dead_msg})");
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
    let hydration_state = *HYDRATION_STATUS.read();
    let is_hydrating = hydration_state.is_active();
    let hydration_progress = hydration_state.progress().map(|p| (p.completed, p.failed, p.total));
    let hydration_timed_out = match hydration_state {
        HydrationState::TimedOut { completed, total } => Some((completed, total)),
        _ => None,
    };

    let connection_text = summary.connection_text;

    let pending_count = u32::try_from(pending_items.len()).unwrap_or(u32::MAX);
    let dead_letter_count = u32::try_from(dl_items.len()).unwrap_or(u32::MAX);
    let has_background_activity = is_upgrading || is_training || is_hydrating || hydration_timed_out.is_some();
    let has_items = !pending_items.is_empty() || !dl_items.is_empty();
    let has_background_errors = !BACKGROUND_ERRORS.read().is_empty();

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
                            div { class: "flex items-center justify-between mb-2",
                                h5 { class: "uppercase text-error/80", "Failed (DLQ)" }
                                div { class: "flex gap-1",
                                    button {
                                        class: "btn btn-xs btn-secondary",
                                        onclick: move |_| {
                                            spawn(async move {
                                                if let Err(e) = pending_ops::retry_all_dead_letters().await {
                                                    report_nonfatal(
                                                        "components.activity_modal",
                                                        "Failed to retry all dead-letter ops",
                                                        &e,
                                                    );
                                                }
                                            });
                                        },
                                        "Retry all"
                                    }
                                    button {
                                        class: "btn btn-xs btn-ghost",
                                        onclick: move |_| {
                                            spawn(async move {
                                                if let Err(e) = pending_ops::dismiss_all_dead_letters().await {
                                                    report_nonfatal(
                                                        "components.activity_modal",
                                                        "Failed to dismiss all dead-letter ops",
                                                        &e,
                                                    );
                                                }
                                            });
                                        },
                                        "Dismiss all"
                                    }
                                }
                            }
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
                        hydrating: is_hydrating,
                        hydration_progress,
                        hydration_timed_out,
                    }
                }

                if has_background_errors {
                    BackgroundErrorsPanel {}
                }

                if loaded && !has_items && !has_background_activity && !has_background_errors {
                    EmptyActivityState {}
                }
            }
        }
    }
}
