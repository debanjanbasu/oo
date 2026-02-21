use crate::{
    components::{LoginSignup, PageNotFound, PostRegister, PostRegisterCatchAll, Totp},
    router::nav_layout::NavLayout,
};
use dioxus::prelude::*;

#[derive(Routable, Clone, Default, PartialEq, Eq)]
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

#[derive(Routable, Clone, Default, PartialEq, Eq)]
// Skipping formatting allows you to indent nests
#[rustfmt::skip]
pub enum GateRoute {
    #[redirect("/", || { GateRoute::default() })]
    #[default]
    #[route("/login-signup")]
    LoginSignup,
    #[route("/post-register")]
    PostRegister,
    #[route("/:..route")]
    PostRegisterCatchAll { route: Vec<String> },
}
