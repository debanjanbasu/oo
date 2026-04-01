use std::borrow::Cow;

use dioxus::{logger::tracing::warn, prelude::*};

use crate::{
    helpers::async_utils::{format_relative_time, now_epoch_millis},
    models::pending_operation::{OpType, PendingOperation},
    veilid::pending_ops,
};

use super::hide_activity_modal;

#[component]
pub fn PendingTimelineRow(op: PendingOperation) -> Element {
    rsx! {
        li { key: "p-{op.id}",
            div { class: "timeline-middle",
                span { class: "icon-[heroicons--clock] size-3 text-primary" }
            }
            div { class: "timeline-end bg-base-200 rounded-field px-3 py-2 text-xs ms-4",
                div { class: "flex items-center gap-2",
                    span { class: "font-medium", "{op_type_name(op.op_type)}" }
                    if op.attempts > 0 {
                        span { class: "badge badge-xs badge-warning", "attempt {op.attempts}" }
                    }
                }
                div { class: "text-base-content/40 text-[10px]",
                    if op.scheduled_at > 0 {
                        "{format_scheduled(op.scheduled_at)}"
                    } else {
                        "queued"
                    }
                }
            }
            hr {}
        }
    }
}

#[component]
pub fn DeadLetterTimelineRow(op: PendingOperation) -> Element {
    rsx! {
        li { key: "d-{op.id}",
            div { class: "timeline-middle",
                span { class: "icon-[line-md--alert-circle] size-3 text-error" }
            }
            div { class: "timeline-end bg-error/5 border border-error/20 rounded-field px-3 py-2 text-xs ms-4",
                div { class: "flex justify-between items-start",
                    div { class: "flex-1 min-w-0",
                        div { class: "flex items-center gap-2",
                            span { class: "font-medium", "{op_type_name(op.op_type)}" }
                            span { class: "text-base-content/40", "{format_time(op.created_at)}" }
                        }
                        if !op.last_error.is_empty() {
                            p { class: "text-error mt-1 truncate text-[10px]", "{&op.last_error}" }
                        }
                    }
                    div { class: "flex gap-1 ml-2 shrink-0",
                        button {
                            class: "btn btn-secondary btn-xs",
                            onclick: {
                                let id = op.id;
                                move |_| {
                                    spawn(async move {
                                        if let Err(e) = pending_ops::retry_from_dead_letter(id).await {
                                            warn!("Failed to retry dead-letter op: {e}");
                                        }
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
                                        if let Err(e) = pending_ops::dismiss_from_dead_letter(id).await {
                                            warn!("Failed to dismiss dead-letter op: {e}");
                                        }
                                    });
                                    hide_activity_modal();
                                }
                            },
                            "Dismiss"
                        }
                    }
                }
            }
            hr {}
        }
    }
}

const fn op_type_name(op_type: OpType) -> &'static str {
    match op_type {
        OpType::Profile => "Profile",
        OpType::Security => "Security",
        OpType::ProfileAndSecurity => "Profile+Security",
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
