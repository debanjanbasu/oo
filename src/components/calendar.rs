//! Calendar page.

use dioxus::prelude::*;

/// Calendar page.
#[component]
pub fn Calendar() -> Element {
    rsx! {
        div { class: "grid min-h-dvh place-items-center p-4",
            div { class: "prose text-center",
                h2 { "Calendar" }
                p { "Coming soon..." }
            }
        }
    }
}
