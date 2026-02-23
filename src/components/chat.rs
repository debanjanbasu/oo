//! Chat messaging page placeholder.

use dioxus::prelude::*;

/// Placeholder page for the chat messaging feature.
#[component]
pub fn Chat() -> Element {
    rsx! {
        div { class: "grid min-h-dvh place-items-center p-4",
            div { class: "prose text-center",
                h2 { "Chat" }
                p { "Coming soon..." }
            }
        }
    }
}
