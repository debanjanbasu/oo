//! AI assistant page.

use crate::components::shared::CenteredPage;
use dioxus::prelude::*;

/// AI assistant page.
#[component]
pub fn Ai() -> Element {
    rsx! {
        CenteredPage {
            div {
                class: "w-full max-w-sm",
                h1 {
                    class: "text-center mb-6",
                    id: "ai-heading",
                    "AI Assistant"
                }

                div { class: "opacity-70",
                    h2 { "Welcome to your Decentralized Assistant" }
                    p {
                        "This AI is running with local-first principles. Your data stays on your devices, "
                        "synced securely via the Veilid DHT."
                    }
                    ul {
                        li { "Strict chronological synchronization" }
                        li { "Zero-copy data handling" }
                        li { "Zstd level 22 compression" }
                    }
                }
            }
        }
    }
}
