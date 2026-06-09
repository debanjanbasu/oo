//! Reusable panels rendered inside the activity modal: stats, background tasks,
//! empty state, and background errors.

use crate::{
    helpers::{
        async_utils::{format_relative_time, format_uptime},
        network::NetworkDetailLine,
    },
    storage::background_errors::{
        BACKGROUND_ERRORS, clear_background_errors, dismiss_background_error,
    },
};
use dioxus::prelude::*;

use super::activity_bar::NetworkIcon;

const fn network_indicator_class(network_icon: NetworkIcon) -> &'static str {
    match network_icon {
        NetworkIcon::WifiStrong => "inline-block w-2 h-2 rounded-full bg-secondary",
        NetworkIcon::SignalPartial | NetworkIcon::SignalWeak => {
            "inline-block w-2 h-2 rounded-full bg-warning"
        }
        NetworkIcon::SignalChecking => "inline-block w-2 h-2 rounded-full bg-base-content/40",
        NetworkIcon::SignalOffline => "inline-block w-2 h-2 rounded-full bg-error",
    }
}

const fn network_value_class(network_icon: NetworkIcon) -> &'static str {
    match network_icon {
        NetworkIcon::WifiStrong => "stat-value text-sm",
        NetworkIcon::SignalPartial | NetworkIcon::SignalWeak => "stat-value text-sm text-warning",
        NetworkIcon::SignalChecking => "stat-value text-sm text-base-content/70",
        NetworkIcon::SignalOffline => "stat-value text-sm text-error",
    }
}

fn format_network_size(size: u32) -> String {
    const THOUSAND: u32 = 1_000;
    if size < THOUSAND {
        "<1k".to_string()
    } else {
        let tenths = size / 100;
        format!("~{}.{}k", tenths / 10, tenths % 10)
    }
}

#[component]
pub(super) fn ActivityStats(
    network_icon: NetworkIcon,
    connection_text: &'static str,
    pending_count: u32,
    processing: bool,
    dead_letter_count: u32,
    network_detail: Option<NetworkDetailLine>,
) -> Element {
    let detail_line = network_detail.map(|detail| {
        let mut parts: Vec<String> = Vec::new();
        parts.push(format!(
            "{} reliable / {} live",
            detail.reliable_peer_count, detail.live_peer_count
        ));
        if let Some(size) = detail.estimated_network_size {
            parts.push(format!("net {}", format_network_size(size)));
        }
        if let Some(latency) = detail.median_latency_ms {
            parts.push(format!("{latency}ms"));
        }
        if let Some(secs) = detail.attached_uptime_secs {
            parts.push(format!("up {}", format_uptime(secs)));
        }
        parts.join(" \u{00b7} ")
    });
    rsx! {
        div { class: "stats stats-vertical sm:stats-horizontal shadow mb-4 w-full bg-base-200",
            div { class: "stat px-4 py-2",
                div { class: "stat-title",
                    div { class: "flex items-center gap-1",
                        span { class: network_indicator_class(network_icon) }
                        "Network"
                    }
                }
                div { class: network_value_class(network_icon), "{connection_text.to_string()}" }
                if let Some(line) = detail_line {
                    div { class: "stat-desc text-base-content/60", "{line.to_string()}" }
                }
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
pub(super) fn BackgroundTasks(
    training_active: bool,
    upgrading: bool,
    /// `(total, completed)` — total migration items and how many have finished.
    upgrade_progress: (u64, u64),
    last_trained: Option<u64>,
    hydrating: bool,
    /// `(completed, failed, total)` — hydration progress counters.
    hydration_progress: Option<(u32, u32, u32)>,
    /// `(completed, total)` — counts at the time hydration timed out.
    hydration_timed_out: Option<(u32, u32)>,
) -> Element {
    let (total, completed) = upgrade_progress;

    rsx! {
        div { class: "mb-4",
            h4 { class: "mb-2 text-base-content/70", "Background" }
            ul { class: "space-y-2",
                if hydrating {
                    if let Some((h_completed, h_failed, h_total)) = hydration_progress {
                        li {
                            class: "flex items-center gap-2 bg-base-200 rounded-field px-3 py-2",
                            span { class: "icon-[line-md--downloading-loop] text-primary size-3" }
                            span { "Syncing history ({h_completed}/{h_total})…" }
                            if h_failed > 0 {
                                span { class: "badge badge-xs badge-error", "{h_failed} failed" }
                            }
                        }
                    }
                }
                if let Some((h_completed, h_total)) = hydration_timed_out {
                    li {
                        class: "flex items-center gap-2 bg-warning/10 border border-warning/30 rounded-field px-3 py-2",
                        span { class: "icon-[heroicons--exclamation-triangle] text-warning size-3" }
                        span { "History sync timed out ({h_completed}/{h_total} synced)" }
                    }
                }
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
pub(super) fn EmptyActivityState() -> Element {
    rsx! {
        div { class: "text-center py-6 text-base-content/60",
            span { class: "icon-[line-md--confirm-circle-twotone] size-5 text-secondary" }
            p { class: "mt-2", "All clear — nothing in the queue" }
        }
    }
}

#[component]
pub(super) fn BackgroundErrorsPanel() -> Element {
    let errors = BACKGROUND_ERRORS.read();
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
                        key: "{err.epoch_ms}-{err.domain}",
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
