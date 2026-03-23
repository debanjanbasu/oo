use crate::{
    helpers::{
        network::AttachmentQuality,
        sync::{sync_status::SYNC_STATUS, upgrade_status::UPGRADE_STATUS},
    },
    NETWORK_STATUS,
};
use dioxus::prelude::*;

const fn is_connected(quality: AttachmentQuality) -> bool {
    matches!(
        quality,
        AttachmentQuality::FullyAttached
            | AttachmentQuality::OverAttached
            | AttachmentQuality::Strong
            | AttachmentQuality::Good
    )
}

#[component]
pub fn ActivityLine() -> Element {
    let network = NETWORK_STATUS.read();
    let sync = SYNC_STATUS.read();
    let upgrade = UPGRADE_STATUS.read();

    let is_active = is_connected(network.attachment_quality)
        || sync.in_progress
        || sync.pending_count > 0
        || upgrade.is_upgrading;

    if !is_active {
        return VNode::empty();
    }

    let progress = if upgrade.is_upgrading && upgrade.items_total > 0 {
        Some((upgrade.items_completed, upgrade.items_total))
    } else {
        None
    };

    rsx! {
        div {
            class: "fixed bottom-16 landscape:bottom-0 landscape:left-16 left-0 right-0 h-1 bg-base-200 z-40 overflow-hidden",

            if let Some((completed, total)) = progress {
                div {
                    class: "h-full bg-primary transition-all duration-300",
                    style: "width: {((completed as f64 / total as f64) * 100.0).clamp(0.0, 100.0):.0}%",
                }
            } else if sync.in_progress {
                div {
                    class: "h-full bg-primary animate-pulse",
                    style: "width: 100%",
                }
            }
        }
    }
}
