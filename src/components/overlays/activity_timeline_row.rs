use std::borrow::Cow;

use dioxus::prelude::*;

use crate::{
    helpers::async_utils::{format_relative_time, now_epoch_millis},
    storage::background_errors::report_nonfatal,
    models::pending_operation::OpType,
    sync::pending_ops,
};

use super::report_overlay_error;

#[component]
pub fn PendingTimelineRow(op_type: OpType, attempts: u32, scheduled_at: u64) -> Element {
    let status_text = if scheduled_at > 0 {
        format_scheduled(scheduled_at)
    } else {
        Cow::Borrowed("queued")
    };

    rsx! {
        li {
            div { class: "timeline-middle",
                span { class: "icon-[heroicons--clock] size-3 text-primary" }
            }
            div { class: "timeline-end bg-base-200 rounded-field px-3 py-2 ms-4",
                div { class: "flex items-center gap-2",
                    span { "{op_type.display_name()}" }
                    if attempts > 0 {
                        span { class: "badge badge-warning", "attempt {attempts}" }
                    }
                }
                div { class: "text-base-content/40", "{status_text}" }
            }
            hr {}
        }
    }
}

#[component]
pub fn DeadLetterTimelineRow(
    id: u64,
    op_type: OpType,
    created_at: i64,
    last_error: String,
) -> Element {
    rsx! {
        li {
            div { class: "timeline-middle",
                span { class: "icon-[line-md--alert-circle] size-3 text-error" }
            }
            div { class: "timeline-end bg-error/5 border border-error/20 rounded-field px-3 py-2 ms-4",
                div { class: "flex justify-between items-start",
                    div { class: "flex-1 min-w-0",
                        div { class: "flex items-center gap-2",
                            span { "{op_type.display_name()}" }
                            span { class: "text-base-content/40", "{format_time(created_at)}" }
                        }
                        if !last_error.is_empty() {
                            details { class: "mt-1",
                                summary { class: "text-error cursor-pointer truncate", "{last_error}" }
                                div { class: "mt-1 p-2 bg-base-200 rounded text-base-content/80 break-all text-xs select-all",
                                    "{last_error}"
                                }
                            }
                        }
                    }
                    DeadLetterActions { id }
                }
            }
            hr {}
        }
    }
}

#[component]
fn DeadLetterActions(id: u64) -> Element {
    rsx! {
        div { class: "flex gap-1 ml-2 shrink-0",
            button {
                class: "btn btn-sm btn-secondary",
                onclick: move |_| {
                    spawn(async move {
                        if let Err(e) = pending_ops::retry_from_dead_letter(id).await {
                            report_nonfatal(
                                "components.activity_timeline_row",
                                "Failed to retry dead-letter operation",
                                &e,
                            );
                            report_overlay_error(
                                "sync.dead_letter",
                                "Failed to retry operation. See logs for details.",
                            );
                        }
                    });
                },
                "Retry"
            }
            button {
                class: "btn btn-sm btn-ghost",
                onclick: move |_| {
                    spawn(async move {
                        if let Err(e) = pending_ops::dismiss_from_dead_letter(id).await {
                            report_nonfatal(
                                "components.activity_timeline_row",
                                "Failed to dismiss dead-letter operation",
                                &e,
                            );
                            report_overlay_error(
                                "sync.dead_letter",
                                "Failed to dismiss operation. See logs for details.",
                            );
                        }
                    });
                },
                "Dismiss"
            }
        }
    }
}

fn format_time(timestamp: i64) -> Cow<'static, str> {
    // SAFETY: `.max(0)` guarantees the value is non-negative, so no sign loss; timestamps fit in u64.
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
