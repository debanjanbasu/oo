//! Reusable "coming soon" placeholder for pages under development.

use dioxus::prelude::*;

/// A centered "Coming soon…" page with a title.
#[component]
pub fn Placeholder(title: &'static str) -> Element {
    rsx! {
        div { class: "grid min-h-dvh place-items-center p-4",
            div { class: "prose text-center",
                h2 { "{title}" }
                p { "Coming soon..." }
            }
        }
    }
}
