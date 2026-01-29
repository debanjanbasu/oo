use dioxus::prelude::*;

use crate::components::{PageNotFound, Totp, LoginSignup};
use crate::router::nav_layout::NavLayout;

#[derive(Routable, Clone, Default)]
// Skipping formatting allows you to indent nests
#[rustfmt::skip]
pub enum Route {
    #[layout(NavLayout)]
        #[redirect("/", || { Route::default() })]
        #[default]
        #[route("/totp")]
        Totp,
    #[end_layout]
    #[route("/:..route")]
    PageNotFound { route: Vec<String> },
}

#[derive(Routable, Clone, Default)]
// Skipping formatting allows you to indent nests
#[rustfmt::skip]
pub enum AuthRoute {
    #[redirect("/", || { AuthRoute::default() })]
    #[default]
    #[route("/login-signup")]
    LoginSignup,
    #[route("/:..route")]
    PageNotFound { route: Vec<String> },
}
