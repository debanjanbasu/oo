//! Voice/video calls page.

use super::placeholder::Placeholder;
use dioxus::prelude::*;

/// Calls page.
#[component]
pub fn Calls() -> Element {
    rsx! { Placeholder { title: "Calls" } }
}
