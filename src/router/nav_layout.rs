use dioxus::prelude::*;

use crate::router::Route;

#[component]
pub fn NavLayout() -> Element {
    // Render the nested routes
    rsx! {
        Outlet::<Route> {}
    }
}
