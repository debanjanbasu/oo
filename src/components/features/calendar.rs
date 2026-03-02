//! Calendar page.

use crate::components::shared::placeholder::Placeholder;
use dioxus::prelude::*;

/// Calendar page.
#[component]
pub fn Calendar() -> Element {
    rsx! { Placeholder { title: "Calendar" } }
}
