//! Network status indicator (legacy component - replaced by `NetworkStatusBar`).
//!
//! This component no longer renders banners. Use `NetworkStatusBar` for the compact
//! status indicator in the top-right corner instead.

use dioxus::prelude::*;

#[component]
pub fn OfflineBanner() -> Element {
    rsx! { div {} }
}
