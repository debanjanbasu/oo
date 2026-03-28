//! 404 page shown for unrecognised routes, with a glitch-text animation.

use crate::components::shared::{glitch_text::GlitchText, CenteredPage};
use dioxus::prelude::*;

const NOT_FOUND_IMAGE: Asset = asset!("/assets/orig-content/vector-404-not-found.svg");

/// Displays a glitch-animated 404 message with the attempted route path.
#[component]
pub fn PageNotFound(route: Vec<String>) -> Element {
    rsx! {
        CenteredPage {
            div { class: "prose text-center w-full max-w-md text-xs",
                h1 { class: "text-base!",
                    GlitchText { text: "Oops! 404" }
                }
                p {
                    "Looks like you've wandered into the void! I couldn't find what you were looking for. Attempted to navigate to: "
                    strong {
                        GlitchText { text: route.join("/"), class: "text-error" }
                    }
                }
                img {
                    class: "max-w-sm w-full rounded-sm mt-4 mx-auto",
                    src: NOT_FOUND_IMAGE,
                    alt: "404 Not Found",
                }
            }
        }
    }
}
