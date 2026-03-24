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

    let offline = !is_connected(network.attachment_quality);
    let is_active = !offline || sync.in_progress || sync.pending_count > 0 || upgrade.is_upgrading;

    let progress = if upgrade.is_upgrading && upgrade.items_total > 0 {
        Some((upgrade.items_completed, upgrade.items_total))
    } else {
        None
    };

    rsx! {
        if offline {
            div {
                class: "fixed bottom-16 landscape:bottom-0 landscape:left-16 left-0 right-0 z-40 flex items-center justify-center gap-1 bg-warning/90 text-warning-content text-xs py-0.5",
                role: "status",
                "aria-live": "polite",
                span { class: "icon-[heroicons--signal-slash] size-3", "aria-hidden": "true" }
                "Offline"
            }
        } else if is_active {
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
}
