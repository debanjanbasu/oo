use dioxus::prelude::*;

use crate::components::{PageNotFound, Totp};
use crate::router::auth_guard::AuthGuard;

#[derive(Routable, Clone)]
// Skipping formatting allows you to indent nests
#[rustfmt::skip]
pub enum Route {
    #[layout(AuthGuard)]
        #[route("/totp")]
        Totp,
    #[end_layout]
    #[route("/:..route")]
    PageNotFound { route: Vec<String> },
}
