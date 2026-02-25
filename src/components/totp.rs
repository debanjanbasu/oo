//! TOTP (Time-based One-Time Password) page.

use super::placeholder::Placeholder;
use dioxus::prelude::*;

/// TOTP management page.
#[component]
pub fn Totp() -> Element {
    rsx! { Placeholder { title: "TOTP" } }
}
