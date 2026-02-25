//! Reusable UI primitives shared across pages.

use dioxus::prelude::*;

/// Full-screen centered container used by login, pairing, PIN gate, etc.
#[component]
pub fn CenteredPage(children: Element) -> Element {
    rsx! {
        div { class: "grid min-h-dvh place-items-center p-4",
            {children}
        }
    }
}

/// "OR" divider followed by a ghost link (e.g. "Pair from another device").
#[component]
pub fn OrDividerLink(href: String, label: String, #[props(default)] icon_class: String) -> Element {
    rsx! {
        div { class: "divider text-xs opacity-50", "OR" }
        Link {
            class: "btn btn-ghost w-full",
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
