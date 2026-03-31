//! Activity bar component.
//!
//! Displays network and background activity status as a compact indicator in the top-right corner.
//! Click to open the activity modal for detailed information.

use crate::{
    helpers::{
        network::AttachmentQuality,
        sync::{SYNC_STATUS, TRAINING_STATUS, UPGRADE_STATUS},
    },
    NETWORK_STATUS,
};
use dioxus::prelude::*;

use super::show_activity_modal;

#[component]
pub fn ActivityBar() -> Element {
    let network = NETWORK_STATUS.read();
    let sync = SYNC_STATUS.read();
    let upgrade = UPGRADE_STATUS.read();
    let training = TRAINING_STATUS.read();

    let tooltip = match network.attachment_quality {
        AttachmentQuality::FullyAttached | AttachmentQuality::OverAttached => "Fully connected",
        AttachmentQuality::Strong | AttachmentQuality::Good => "Connected",
        AttachmentQuality::Weak => "Weak connection",
        AttachmentQuality::Unknown => "Offline",
    };

    // Network icon element - using static class names for Tailwind detection
    let network_icon = match network.attachment_quality {
        AttachmentQuality::FullyAttached | AttachmentQuality::OverAttached => rsx! {
            span { class: "icon-[heroicons--wifi] text-secondary" }
        },
        AttachmentQuality::Strong | AttachmentQuality::Good => rsx! {
            span { class: "icon-[heroicons--signal] text-secondary" }
        },
        AttachmentQuality::Weak => rsx! {
            span { class: "icon-[heroicons--signal] text-warning" }
        },
        AttachmentQuality::Unknown => rsx! {
            span { class: "icon-[heroicons--signal-slash] text-error" }
        },
    };

    let pending_count = sync.pending_count();
    let dead_letter_count = sync.dead_letter_count();

    // Activity icon element - priority: dead letters > recompression > training > syncing > pending
    let activity_icon = if dead_letter_count > 0 {
        Some(rsx! {
            span { class: "icon-[line-md--alert-circle] text-error" }
        })
    } else if upgrade.is_upgrading() {
        Some(rsx! {
            span { class: "icon-[heroicons--arrow-path] text-primary" }
        })
    } else if training.is_training() {
        Some(rsx! {
            span { class: "icon-[line-md--cog-loop] text-primary" }
        })
    } else if sync.is_processing() {
        Some(rsx! {
            span { class: "icon-[line-md--loading-twotone-loop] text-primary" }
        })
    } else if pending_count > 0 {
        Some(rsx! {
            span { class: "icon-[heroicons--cloud-arrow-up] text-primary" }
        })
    } else {
        None
    };

    rsx! {
        div {
            class: "fixed top-[max(0.5rem,env(safe-area-inset-top))] right-2 z-50 flex items-center gap-2 bg-base-100/80 backdrop-blur-sm rounded-full px-3 py-1 shadow-sm cursor-pointer",
            title: tooltip,
            onclick: move |_| show_activity_modal(),

            {network_icon}

            if let Some(icon) = activity_icon {
                {icon}
            }

            // Pending count badge
            if pending_count > 0 {
                span { class: "badge badge-xs badge-primary", "{pending_count}" }
            }
        }
    }
}
