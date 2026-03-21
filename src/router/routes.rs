//! Route enum definitions for auth, onboarding, and main app flows.

use crate::{
    components::{
        Account, Ai, Calendar, Calls, Chat, ChatConversation, LoginSignup, LoginSignupCatchAll,
        PageNotFound, Pairing, PostRegister, PostRegisterCatchAll, Profile, Security, Totp,
    },
    router::{account_layout::AccountLayout, nav_layout::NavLayout},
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
    #[route("/pair")]
    Pairing,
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
        #[redirect("/pair", || Route::Pairing)]
        #[redirect("/login", || Route::Totp)]
        #[route("/totp")]
        #[default]
        Totp,
        #[nest("/account")]
        #[layout(AccountLayout)]
            #[route("/")]
            Account,
            #[route("/profile")]
            Profile,
            #[route("/security")]
            Security,
            #[route("/pair")]
            Pairing,
        #[end_layout]
        #[end_nest]
        #[route("/chat")]
        Chat,
        #[route("/chat/:conversation_key")]
        ChatConversation { conversation_key: String },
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
