use dioxus::prelude::*;

use crate::router::Route;

#[component]
pub fn AuthGuard() -> Element {
    // Render the nested routes
    rsx! {
        Outlet::<Route> {}
    }
}
