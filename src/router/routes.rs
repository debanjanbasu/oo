use crate::{
    components::{
        Ai, Calendar, Calls, Chat, LoginSignup, PageNotFound, PostRegister, Settings, Totp,
    },
    router::nav_layout::NavLayout,
};
use dioxus::prelude::*;

#[derive(Routable, Clone, Default, PartialEq, Eq)]
#[rustfmt::skip]
pub enum AuthRoute {
    #[route("/")]
    #[default]
    LoginSignup,
}

#[derive(Routable, Clone, Default, PartialEq, Eq)]
#[rustfmt::skip]
pub enum OnboardingRoute {
    #[route("/")]
    #[default]
    PostRegister,
}

#[derive(Routable, Clone, Default, PartialEq, Eq)]
#[rustfmt::skip]
pub enum Route {
    #[layout(NavLayout)]
    #[redirect("/", ||Route::Totp)]
    #[route("/totp")]
    #[default]
    Totp,
    #[route("/settings")]
    Settings,
    #[route("/chat")]
    Chat,
    #[route("/ai")]
    Ai,
    #[route("/calendar")]
    Calendar,
    #[route("/calls")]
    Calls,
    #[end_layout]
    #[route("/:..route")]
    PageNotFound { route: Vec<String> },
}
