//! Transparent layout for `/account/*` sub-routes.

use crate::router::Route;
use dioxus::prelude::*;

/// Pass-through layout for account sub-pages. Renders the matched child route.
#[component]
pub fn AccountLayout() -> Element {
    rsx! { Outlet::<Route> {} }
}
