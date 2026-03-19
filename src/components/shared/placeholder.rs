//! Reusable "coming soon" placeholder for pages under development.

use crate::components::shared::CenteredPage;
use dioxus::prelude::*;

/// A centered "Coming soon…" page with a title.
#[component]
pub fn Placeholder(title: &'static str) -> Element {
    rsx! {
        CenteredPage {
            div { class: "prose text-center w-full max-w-md text-xs",
                h2 { class: "text-sm! font-semibold!", "{title}" }
                p { "Coming soon..." }
            }
        }
    }
}
