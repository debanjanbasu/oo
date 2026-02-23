//! Settings page.

use dioxus::prelude::*;

/// Settings page.
#[component]
pub fn Settings() -> Element {
    rsx! {
        div { class: "grid min-h-dvh place-items-center p-4",
            div { class: "prose text-center",
                h2 { "Settings" }
                p { "Coming soon..." }
            }
        }
    }
}
