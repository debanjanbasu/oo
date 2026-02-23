//! TOTP (Time-based One-Time Password) page.

use dioxus::prelude::*;

/// TOTP management page.
#[component]
pub fn Totp() -> Element {
    rsx! {
        div { class: "grid min-h-dvh place-items-center p-4",
            div { class: "prose text-center",
                h2 { "TOTP" }
                p { "Coming soon..." }
            }
        }
    }
}
