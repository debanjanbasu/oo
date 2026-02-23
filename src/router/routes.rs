//! Route enum definitions for auth, onboarding, and main app flows.

use crate::{
    components::{
        Ai, Calendar, Calls, Chat, LoginSignup, LoginSignupCatchAll, PageNotFound, PostRegister,
        PostRegisterCatchAll, Settings, Totp,
    },
    router::nav_layout::NavLayout,
};
use dioxus::prelude::*;

/// Routes available before the user is authenticated.
/// Any stale URL (e.g. `/totp` from a previous session) also shows login.
#[derive(Routable, Clone, Default, PartialEq, Eq)]
#[rustfmt::skip]
pub enum AuthRoute {
    #[route("/")]
    #[default]
    LoginSignup,
    #[route("/:..route")]
    LoginSignupCatchAll { route: Vec<String> },
}

/// Routes shown during post-registration onboarding.
/// Any stale URL also shows the onboarding page.
#[derive(Routable, Clone, Default, PartialEq, Eq)]
#[rustfmt::skip]
pub enum OnboardingRoute {
    #[route("/")]
    #[default]
    PostRegister,
    #[route("/:..route")]
    PostRegisterCatchAll { route: Vec<String> },
}

/// Main application routes, wrapped in `NavLayout` for the dock navigation.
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
