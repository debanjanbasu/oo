use dioxus::prelude::*;

use super::GlitchText;

const NOT_FOUND_IMAGE: Asset = asset!("/assets/orig-content/vector-404-not-found.svg");

#[component]
pub fn PageNotFound(route: Vec<String>) -> Element {
    let route_display = route.join("/");

    rsx! {
        div { class: "min-h-screen flex items-center justify-center p-4",
            div { class: "prose text-center",
                h1 {
                    GlitchText { text: "Oops! 404".to_string() }
                }
                p {
                    GlitchText {
                        text: "Looks like you've wandered into the void!".to_string(),
                        delay_ms: 30,
                    }
                }
                p { class: "opacity-70", "/{route_display}" }
                img {
                    class: "mt-4 max-w-full max-h-80",
                    src: NOT_FOUND_IMAGE,
                    alt: "404 Not Found",
                }
            }
        }
    }
}
