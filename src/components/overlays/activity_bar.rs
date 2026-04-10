//! Activity bar component.
//!
//! Displays network and background activity status as a compact indicator in the top-right corner.
//! Click to open the activity modal for detailed information.

use crate::{
    NETWORK_STATUS, THEME,
    helpers::{
        network::AttachmentQuality,
        sync::{SYNC_STATUS, TRAINING_STATUS, UPGRADE_STATUS},
    },
    router::helpers::persist_nav_order,
};
use dioxus::prelude::*;

use super::show_activity_modal;

pub(super) struct ActivitySummary {
    pub tooltip: &'static str,
    pub connection_text: &'static str,
    pub network_icon: NetworkIcon,
    pub activity_icon: ActivityIcon,
    pub pending_count: u32,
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
    let is_upgrading = UPGRADE_STATUS.read().is_upgrading();
    let is_training = TRAINING_STATUS.read().is_training();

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

    let activity_icon = if dead_letter_count > 0 {
        ActivityIcon::DeadLetter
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
    }
}

#[component]
pub fn ActivityBar() -> Element {
    let summary = read_activity_summary();
    let network_icon = match summary.network_icon {
        NetworkIcon::WifiStrong => rsx! {
            span { class: "icon-[heroicons--wifi] text-secondary" }
        },
        NetworkIcon::SignalStrong => rsx! {
            span { class: "icon-[heroicons--signal] text-secondary" }
        },
        NetworkIcon::SignalWeak => rsx! {
            span { class: "icon-[heroicons--signal] text-warning" }
        },
        NetworkIcon::SignalOffline => rsx! {
            span { class: "icon-[heroicons--signal-slash] text-error" }
        },
    };
    let activity_icon = match summary.activity_icon {
        ActivityIcon::DeadLetter => Some(rsx! {
            span { class: "icon-[line-md--alert-circle] text-error" }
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

    let current_theme = THEME.read();
    let theme_icon = match current_theme.as_str() {
        "light" => "icon-[line-md--sunny-twotone] text-warning",
        "dark" => "icon-[line-md--moon-twotone] text-secondary",
        _ => "icon-[line-md--laptop-twotone] text-base-content/60",
    };

    rsx! {
        div { class: "fixed top-[max(0.5rem,env(safe-area-inset-top))] right-2 z-50 flex items-center gap-1",
            div { class: "dropdown dropdown-end",
                div {
                    tabindex: "0",
                    role: "button",
                    class: "flex items-center bg-base-200/80 backdrop-blur-sm rounded-full p-1.5 shadow-sm cursor-pointer border border-base-300",
                    "aria-label": "Theme",
                    span { class: "{theme_icon}" }
                }
                ul {
                    tabindex: "0",
                    class: "dropdown-content bg-base-300 rounded-box z-1 mt-2 w-36 p-2 shadow-2xl",
                    li {
                        button {
                            class: "btn btn-sm btn-ghost w-full justify-start gap-2",
                            class: if *current_theme == "system" { "btn-active" },
                            onclick: move |_| {
                                "system".clone_into(&mut THEME.write());
                                persist_nav_order();
                            },
                            span { class: "icon-[line-md--laptop-twotone]" }
                            "System"
                        }
                    }
                    li {
                        button {
                            class: "btn btn-sm btn-ghost w-full justify-start gap-2",
                            class: if *current_theme == "light" { "btn-active" },
                            onclick: move |_| {
                                "light".clone_into(&mut THEME.write());
                                persist_nav_order();
                            },
                            span { class: "icon-[line-md--sunny-twotone]" }
                            "Light"
                        }
                    }
                    li {
                        button {
                            class: "btn btn-sm btn-ghost w-full justify-start gap-2",
                            class: if *current_theme == "dark" { "btn-active" },
                            onclick: move |_| {
                                "dark".clone_into(&mut THEME.write());
                                persist_nav_order();
                            },
                            span { class: "icon-[line-md--moon-twotone]" }
                            "Dark"
                        }
                    }
                }
            }
            button {
                class: "flex items-center gap-2 bg-base-200/80 backdrop-blur-sm rounded-full px-3 py-1 shadow-sm cursor-pointer border border-base-300",
                title: summary.tooltip,
                "aria-label": "Show activity status",
                onclick: move |_| show_activity_modal(),

                {network_icon}

                if let Some(icon) = activity_icon {
                    {icon}
                }

                if summary.pending_count > 0 {
                    span { class: "badge badge-xs badge-secondary", "{summary.pending_count}" }
                }
            }
        }
    }
}
