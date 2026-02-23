//! Voice/video calls page placeholder.

use dioxus::prelude::*;

/// Placeholder page for the calls feature.
#[component]
pub fn Calls() -> Element {
    rsx! {
        div { class: "grid min-h-dvh place-items-center p-4",
            div { class: "prose text-center",
                h2 { "Calls" }
                p { "Coming soon..." }
            }
        }
    }
}
