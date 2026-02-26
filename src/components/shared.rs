//! Reusable UI primitives shared across pages.

use dioxus::prelude::*;

/// Full-screen centered container used by login, pairing, PIN gate, etc.
///
/// Uses a fixed-height scroll container (`h-dvh overflow-y-auto`) so content
/// that exceeds the viewport (e.g. expanded ToS) scrolls instead of being
/// clipped. Safe-area insets keep content clear of the Dynamic Island / notch.
#[component]
pub fn CenteredPage(children: Element) -> Element {
    rsx! {
        div { class: "h-dvh overflow-y-auto overscroll-none grid place-items-center px-4 pt-[max(1rem,env(safe-area-inset-top))] pb-[max(1rem,env(safe-area-inset-bottom))]",
            {children}
        }
    }
}

/// "OR" divider followed by a ghost link (e.g. "Pair from another device").
#[component]
pub fn OrDividerLink(href: String, label: String, #[props(default)] icon_class: String) -> Element {
    rsx! {
        div { class: "divider opacity-60", "OR" }
        Link {
            class: "btn btn-ghost btn-sm w-full",
            to: href,
            if !icon_class.is_empty() {
                span {
                    class: "{icon_class} size-4",
                    "aria-hidden": "true",
                }
            }
            "{label}"
        }
    }
}
