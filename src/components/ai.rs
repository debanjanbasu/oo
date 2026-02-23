//! AI assistant page.

use dioxus::prelude::*;

/// AI assistant page.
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
