//! AI assistant page.

use crate::components::shared::placeholder::Placeholder;
use dioxus::prelude::*;

/// AI assistant page.
#[component]
pub fn Ai() -> Element {
    rsx! { Placeholder { title: "AI" } }
}
