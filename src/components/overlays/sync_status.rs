//! Sync status modal for viewing dead-letter queue and retrying/dismissing failed operations.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::{
    models::pending_operation::OpType,
    veilid::pending_ops,
};
use dioxus::prelude::*;

static SHOW_SYNC_MODAL: GlobalSignal<bool> = Signal::global(|| false);

pub fn show_sync_modal() {
    *SHOW_SYNC_MODAL.write() = true;
}

pub fn hide_sync_modal() {
    *SHOW_SYNC_MODAL.write() = false;
}

#[component]
pub fn SyncStatusModal() -> Element {
    let dead_letter = use_resource(|| async {
        pending_ops::list_dead_letter().await.unwrap_or_default()
    });

    if !*SHOW_SYNC_MODAL.read() {
        return rsx! {};
    }

    let dl_items = dead_letter.read().as_ref().map_or_else(Vec::new, Clone::clone);

    rsx! {
        div { class: "modal modal-open", onclick: move |_| hide_sync_modal(),

            div { class: "modal-box", onclick: |e| e.stop_propagation(),

                h3 { class: "font-bold text-lg mb-4", "Failed Sync Operations" }

                if dl_items.is_empty() {
                    div { class: "text-center py-8 text-base-content/60",
                        span { class: "icon-[line-md--check-circle] text-4xl" }
                        p { class: "mt-2", "No failed operations" }
                    }
                } else {
                    ul { class: "space-y-4",
                        for op in dl_items {
                            li { class: "card bg-base-200 p-4",
                                div { class: "flex justify-between items-start",
                                    div {
                                        p { class: "font-semibold", "{op_type_name(op.op_type)} sync" }
                                        p { class: "text-sm text-base-content/60",
                                            "{format_time(op.created_at)}"
                                        }
                                        if let Some(ref err) = op.last_error {
                                            p { class: "text-sm text-error mt-1",
                                                "Error: {err}"
                                            }
                                        }
                                    }
                                    div { class: "flex gap-2",
                                        button {
                                            class: "btn btn-sm btn-primary",
                                            onclick: {
                                                let id = op.id;
                                                move |_| {
                                                    let id = id;
                                                    spawn(async move {
                                                        let _ = pending_ops::retry_from_dead_letter(id).await;
                                                    });
                                                    hide_sync_modal();
                                                }
                                            },
                                            "Retry"
                                        }
                                        button {
                                            class: "btn btn-sm btn-ghost",
                                            onclick: {
                                                let id = op.id;
                                                move |_| {
                                                    let id = id;
                                                    spawn(async move {
                                                        let _ = pending_ops::dismiss_from_dead_letter(id).await;
                                                    });
                                                    hide_sync_modal();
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

                div { class: "modal-action",
                    button { class: "btn", onclick: move |_| hide_sync_modal(), "Close" }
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
    }
}

fn format_time(timestamp: i64) -> String {
    #[allow(clippy::cast_possible_truncation)]
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    let diff_ms = now - timestamp;
    let diff_secs = diff_ms / 1000;
    let diff_mins = diff_secs / 60;
    let diff_hours = diff_mins / 60;
    let diff_days = diff_hours / 24;

    if diff_days > 0 {
        format!("{} day{} ago", diff_days, if diff_days == 1 { "" } else { "s" })
    } else if diff_hours > 0 {
        format!("{} hour{} ago", diff_hours, if diff_hours == 1 { "" } else { "s" })
    } else if diff_mins > 0 {
        format!("{} min{} ago", diff_mins, if diff_mins == 1 { "" } else { "s" })
    } else {
        "just now".to_string()
    }
}
