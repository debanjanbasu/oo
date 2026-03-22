//! Sync status modal for viewing dead-letter queue and retrying/dismissing failed operations.

use crate::{
    helpers::async_utils::now_epoch_millis,
    models::pending_operation::OpType,
    veilid::pending_ops,
};
use dioxus::prelude::{spawn as dioxus_spawn, *};

use super::{hide_sync_modal, SHOW_SYNC_MODAL};

#[component]
pub fn SyncStatusModal() -> Element {
    let dead_letter = use_resource(move || async move {
        if !*SHOW_SYNC_MODAL.read() {
            return vec![];
        }
        pending_ops::list_dead_letter().await.unwrap_or_default()
    });

    if !*SHOW_SYNC_MODAL.read() {
        return rsx! {};
    }

    let dl_items = dead_letter.read().as_ref().map_or_else(Vec::new, Clone::clone);

    rsx! {
        div { class: "modal modal-open", onclick: move |_| hide_sync_modal(),

            div { class: "modal-box", onclick: |e| e.stop_propagation(),

                button {
                    class: "btn btn-sm btn-circle btn-ghost absolute right-2 top-2",
                    onclick: move |_| hide_sync_modal(),
                    "\u{2715}"
                }

                h3 { class: "font-bold text-sm mb-4", "Failed Sync Operations" }

                if dl_items.is_empty() {
                    div { class: "text-center py-4 text-xs text-base-content/60",
                        span { class: "icon-[line-md--check-circle] text-base" }
                        p { class: "mt-1", "No failed operations" }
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
                                        if !op.last_error.is_empty() {
                                            p { class: "text-sm text-error mt-1",
                                                "Error: {&op.last_error}"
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
                                                    dioxus_spawn(async move {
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
                                                    dioxus_spawn(async move {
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
    }
}

fn format_time(timestamp: i64) -> String {
    #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
    let now = now_epoch_millis() as i64;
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
