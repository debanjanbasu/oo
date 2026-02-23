//! AI assistant page placeholder.

use dioxus::prelude::*;

/// Placeholder page for the AI assistant feature.
#[component]
pub fn Ai() -> Element {
    rsx! {
        div { class: "grid min-h-dvh place-items-center p-4",
            div { class: "prose text-center",
                h2 { "AI" }
                p { "Coming soon..." }
            }
        }
    }
}
