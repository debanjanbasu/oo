//! Activity bar component.
//!
//! Displays network and background activity status as a compact indicator in the top-right corner.
//! Click to open the activity modal for detailed information.

use crate::{
    NETWORK_STATUS,
    components::shared::ThemeDropdown,
    helpers::network::AttachmentQuality,
    storage::{
        background_errors::BACKGROUND_ERRORS, hydration_status::HYDRATION_STATUS,
        sync_status::SYNC_STATUS, training_status::TRAINING_STATUS,
        upgrade_status::UPGRADE_STATUS,
    },
};
use dioxus::prelude::*;

use super::show_activity_modal;

pub(super) struct ActivitySummary {
    pub tooltip: &'static str,
    pub connection_text: &'static str,
    pub network_icon: NetworkIcon,
    pub activity_icon: ActivityIcon,
    pub pending_count: u32,
    pub error_count: u32,
    /// `(completed, total)` from the hydration progress report; `None` when not hydrating.
    pub hydration_progress: Option<(u32, u32)>,
}

#[derive(Clone, Copy)]
pub(super) enum NetworkIcon {
    WifiStrong,
    SignalStrong,
    SignalWeak,
    SignalOffline,
}

#[derive(Clone, Copy)]
pub(super) enum ActivityIcon {
    DeadLetter,
    Hydrating,
    Upgrading,
    Training,
    Processing,
    Pending,
    None,
}

pub(super) fn read_activity_summary() -> ActivitySummary {
    let attachment_quality = NETWORK_STATUS.read().attachment_quality;
    let (pending_count, dead_letter_count, is_processing) = {
        let sync = SYNC_STATUS.read();
        (
            sync.pending_count(),
            sync.dead_letter_count(),
            sync.is_processing(),
        )
    };
    let is_hydrating = HYDRATION_STATUS.read().is_active();
    // C-M3: read HYDRATION_STATUS once and capture progress here so ActivityBar
    // doesn't need a second read for the banner.
    let hydration_progress = if is_hydrating {
        HYDRATION_STATUS.read().progress().map(|p| (p.completed, p.total))
    } else {
        None
    };
    let is_upgrading = UPGRADE_STATUS.read().is_upgrading();
    let is_training = TRAINING_STATUS.read().is_training();
    // SAFETY: Background error count is a small diagnostic collection; well under u32::MAX.
    #[allow(clippy::cast_possible_truncation)]
    let error_count = BACKGROUND_ERRORS.read().len() as u32;

    let (tooltip, connection_text, network_icon) = match attachment_quality {
        AttachmentQuality::FullyAttached | AttachmentQuality::OverAttached => (
            "Fully connected",
            "Fully connected",
            NetworkIcon::WifiStrong,
        ),
        AttachmentQuality::Strong | AttachmentQuality::Good => {
            ("Connected", "Connected", NetworkIcon::SignalStrong)
        }
        AttachmentQuality::Weak => ("Weak connection", "Weak", NetworkIcon::SignalWeak),
        AttachmentQuality::Unknown => ("Offline", "Offline", NetworkIcon::SignalOffline),
    };

    let activity_icon = if dead_letter_count > 0 || error_count > 0 {
        ActivityIcon::DeadLetter
    } else if is_hydrating {
        ActivityIcon::Hydrating
    } else if is_upgrading {
        ActivityIcon::Upgrading
    } else if is_training {
        ActivityIcon::Training
    } else if is_processing {
        ActivityIcon::Processing
    } else if pending_count > 0 {
        ActivityIcon::Pending
    } else {
        ActivityIcon::None
    };

    ActivitySummary {
        tooltip,
        connection_text,
        network_icon,
        activity_icon,
        pending_count,
        error_count,
        hydration_progress,
    }
}

/// C-M4: CSS class string for the network status icon.
const fn network_icon_class(icon: NetworkIcon) -> &'static str {
    match icon {
        NetworkIcon::WifiStrong => "icon-[heroicons--wifi] text-secondary",
        NetworkIcon::SignalStrong => "icon-[heroicons--signal] text-secondary",
        NetworkIcon::SignalWeak => "icon-[heroicons--signal] text-warning",
        NetworkIcon::SignalOffline => "icon-[heroicons--signal-slash] text-error",
    }
}

#[component]
pub fn ActivityBar() -> Element {
    let summary = read_activity_summary();
    let network_icon = rsx! {
        span { class: network_icon_class(summary.network_icon) }
    };
    let activity_icon = match summary.activity_icon {
        ActivityIcon::DeadLetter => Some(rsx! {
            span { class: "icon-[line-md--alert-circle] text-error" }
        }),
        ActivityIcon::Hydrating => Some(rsx! {
            span { class: "icon-[line-md--downloading-loop] text-secondary" }
        }),
        ActivityIcon::Upgrading => Some(rsx! {
            span { class: "icon-[heroicons--arrow-path] text-secondary" }
        }),
        ActivityIcon::Training => Some(rsx! {
            span { class: "icon-[line-md--cog-loop] text-secondary" }
        }),
        ActivityIcon::Processing => Some(rsx! {
            span { class: "icon-[line-md--loading-twotone-loop] text-secondary" }
        }),
        ActivityIcon::Pending => Some(rsx! {
            span { class: "icon-[heroicons--cloud-arrow-up] text-secondary" }
        }),
        ActivityIcon::None => None,
    };

    // C-M3: use pre-computed summary.hydration_progress — no second HYDRATION_STATUS read.
    let hydration_banner = summary.hydration_progress.map(|(completed, total)| {
        let label = if total > 0 {
            format!("Syncing history ({completed}/{total})\u{2026}")
        } else {
            "Syncing history\u{2026}".to_owned()
        };
        rsx! {
            div {
                class: "fixed top-[max(0.5rem,env(safe-area-inset-top))] left-1/2 -translate-x-1/2 z-50",
                div {
                    class: "flex items-center gap-2 bg-secondary/90 text-secondary-content backdrop-blur-sm rounded-full px-4 py-1 shadow-md",
                    span { class: "icon-[line-md--downloading-loop] size-4" }
                    span { "{label}" }
                }
            }
        }
    });

    rsx! {
        if let Some(banner) = hydration_banner {
            {banner}
        }
        div { class: "fixed top-[max(0.5rem,env(safe-area-inset-top))] right-2 z-50 flex items-center gap-1",
            ThemeDropdown { compact: true }
            button {
                class: "flex items-center gap-2 bg-base-200/80 backdrop-blur-sm rounded-full px-3 py-1 shadow-sm cursor-pointer border border-base-300",
                title: summary.tooltip,
                "aria-label": "Show activity status",
                onclick: move |_| show_activity_modal(),

                {network_icon}

                if let Some(icon) = activity_icon {
                    {icon}
                }

                if summary.pending_count > 0 || summary.error_count > 0 {
                    span { class: if summary.error_count > 0 { "badge badge-xs badge-error" } else { "badge badge-xs badge-secondary" },
                        "{summary.pending_count + summary.error_count}"
                    }
                }
            }
        }
    }
}
