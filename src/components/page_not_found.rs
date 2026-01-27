use dioxus::prelude::*;

use crate::components::GlitchText;

const NOT_FOUND_IMAGE: Asset = asset!("/assets/orig-content/vector-404-not-found.svg");

#[component]
pub fn PageNotFound(route: Vec<String>) -> Element {
    rsx! {
        div { class: "min-h-screen flex items-center justify-center p-4",
            div { class: "prose text-center",
                h1 {
                    GlitchText { text: "Oops! 404" }
                }
                p {
                    "Looks like you've wandered into the void! I couldn't find what you were looking for. Attempted to navigate to: "
                    strong {
                        GlitchText {
                            text: route.join("/"),
                            class: "font-bold text-primary",
                        }
                    }
                }
                img {
                    class: "mx-auto h-auto rounded-sm mt-4 max-w-full max-h-[40vh] md:max-h-80",
                    src: NOT_FOUND_IMAGE,
                    alt: "404 Not Found",
                }
            }
        }
    }
}
