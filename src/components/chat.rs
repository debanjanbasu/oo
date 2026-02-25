//! Chat messaging page.

use super::placeholder::Placeholder;
use dioxus::prelude::*;

/// Chat messaging page.
#[component]
pub fn Chat() -> Element {
    rsx! { Placeholder { title: "Chat" } }
}
