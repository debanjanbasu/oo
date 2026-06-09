//! Activity modal: overview, queue, dead-letter queue, and background tasks.

use crate::{
    components::{
        overlays::activity_bar::read_activity_summary,
        shared::{ModalDialog, use_modal_dialog_id},
    },
    helpers::async_utils::now_epoch_millis,
    models::pending_operation::PendingOperation,
    storage::{
        background_errors::report_nonfatal,
        hydration_status::{HYDRATION_STATUS, HydrationState},
        sync_status::SYNC_STATUS,
        training_status::TRAINING_STATUS,
        upgrade_status::UPGRADE_STATUS,
    },
    sync::pending_ops,
    NETWORK_STATUS,
};
use dioxus::prelude::*;

use super::{
    activity_modal_visible,
    activity_panels::{ActivityStats, BackgroundErrorsPanel, BackgroundTasks, EmptyActivityState},
    activity_timeline_row::{DeadLetterTimelineRow, PendingTimelineRow},
    hide_activity_modal,
};

#[derive(Debug, Default)]
struct ActivityQueueData {
    pending: Vec<PendingOperation>,
    dead_letter: Vec<PendingOperation>,
}

#[derive(Debug)]
enum ActivityQueueState {
    Ready(ActivityQueueData),
    Error(String),
}

#[derive(Clone, Copy)]
enum ActivityQueueView<'a> {
    Loading,
    Ready {
        pending: &'a [PendingOperation],
        dead_letter: &'a [PendingOperation],
    },
    Error(&'a str),
}

impl<'a> From<Option<&'a ActivityQueueState>> for ActivityQueueView<'a> {
    fn from(state: Option<&'a ActivityQueueState>) -> Self {
        match state {
            Some(ActivityQueueState::Ready(data)) => Self::Ready {
                pending: data.pending.as_slice(),
                dead_letter: data.dead_letter.as_slice(),
            },
            Some(ActivityQueueState::Error(message)) => Self::Error(message),
            None => Self::Loading,
        }
    }
}

#[component]
pub fn ActivityModal() -> Element {
    let dialog_id = use_modal_dialog_id("activity-modal");
    let activity_data = use_resource(move || async move {
        if !activity_modal_visible() {
            return None;
        }
        let _phase = SYNC_STATUS();
        let (pending, dead_letter) =
            tokio::join!(pending_ops::list_pending(), pending_ops::list_dead_letter(),);
        Some(match (pending, dead_letter) {
            (Ok(pending_items), Ok(dead_letter_items)) => {
                ActivityQueueState::Ready(ActivityQueueData {
                    pending: pending_items,
                    dead_letter: dead_letter_items,
                })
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
                ActivityQueueState::Error(format!(
                    "Failed to load queue data ({pending_msg}{separator}{dead_msg})"
                ))
            }
        })
    });

    if !activity_modal_visible() {
        return rsx! {};
    }

    let data = activity_data.read();
    let queue_state = ActivityQueueView::from(data.as_ref().and_then(Option::as_ref));
    let loaded = !matches!(queue_state, ActivityQueueView::Loading);
    let (pending_items, dl_items): (&[PendingOperation], &[PendingOperation]) = match queue_state {
        ActivityQueueView::Ready {
            pending,
            dead_letter,
        } => (pending, dead_letter),
        ActivityQueueView::Loading | ActivityQueueView::Error(_) => (&[], &[]),
    };

    let sync_processing = {
        let sync = SYNC_STATUS.read();
        sync.is_processing()
    };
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
    let hydration_progress = hydration_state
        .progress()
        .map(|p| (p.completed, p.failed, p.total));
    let hydration_timed_out = match hydration_state {
        HydrationState::TimedOut { completed, total } => Some((completed, total)),
        _ => None,
    };

    let connection_text = summary.connection_text;

    let pending_count = u32::try_from(pending_items.len()).unwrap_or(u32::MAX);
    let dead_letter_count = u32::try_from(dl_items.len()).unwrap_or(u32::MAX);
    let has_background_activity =
        is_upgrading || is_training || is_hydrating || hydration_timed_out.is_some();
    let has_items = !pending_items.is_empty() || !dl_items.is_empty();
    let has_background_errors = summary.has_errors;

    rsx! {
        ModalDialog {
            dialog_id,
            title: "Activity",
            panel_class: "max-w-lg",
            show_close_button: true,
            close_button_autofocus: true,
            close_button_label: "Close activity status",
            on_close: move |()| hide_activity_modal(),

            ActivityStats {
                network_icon: summary.network_icon,
                connection_text,
                pending_count,
                processing: sync_processing && pending_count > 0,
                dead_letter_count,
                network_detail: NETWORK_STATUS.read().attached_detail(),
            }

            if matches!(queue_state, ActivityQueueView::Loading) {
                div { class: "mb-4 text-sm text-base-content/60", "Loading queue activity…" }
            }

            if let ActivityQueueView::Error(err) = queue_state {
                div { class: "alert alert-error mb-4",
                    span { class: "icon-[line-md--alert-circle-twotone-loop]" }
                    span { "{err.to_string()}" }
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
                            {
                                let now_ms = now_epoch_millis();
                                rsx! {
                                    for op in dl_items {
                                        DeadLetterTimelineRow {
                                            key: "{op.id}",
                                            id: op.id,
                                            op_type: op.op_type,
                                            created_at: op.created_at,
                                            last_error: op.last_error.clone(),
                                            now_ms,
                                        }
                                    }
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
