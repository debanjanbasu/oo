//! Route handling helpers: URL reading, persistence, and `RouterConfig` creation.

use std::cell::RefCell;

use dioxus::prelude::*;
use dioxus_router::RouterConfig;

use crate::{
    LAST_ACTIVE_ROUTE, NAV_BAR_ITEMS, THEME,
    helpers::{spawn, sync::background_errors::report_nonfatal},
    models::app_state::AppState,
    router::Route,
    user::ctx::UserCtx,
};

/// Returns the current URL pathname without subscribing to any signal.
///
/// On **web** this reads `window.location.pathname`.
/// On **native** (desktop/mobile) there is no URL bar, so we peek at
/// `LAST_ACTIVE_ROUTE` which the router `on_update` callback keeps current.
pub fn current_path() -> String {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()
            .and_then(|w| w.location().pathname().ok())
            .unwrap_or_default()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        LAST_ACTIVE_ROUTE.peek().clone()
    }
}

/// Persists the current nav state (items + last active route) to storage.
pub fn persist_nav_order() {
    persist_with_route(LAST_ACTIVE_ROUTE.peek().clone());
}

/// Inner persistence helper that accepts a pre-computed route string,
/// avoiding a redundant `LAST_ACTIVE_ROUTE` read when the caller already
/// holds the value.
fn persist_with_route(last_active_route: String) {
    let Some(ctx) = UserCtx::try_current() else {
        return;
    };
    let state = AppState {
        nav_order: NAV_BAR_ITEMS
            .peek()
            .iter()
            .map(|i| i.id.as_str().to_string())
            .collect(),
        last_active_route,
        theme: THEME.peek().clone(),
    };
    spawn(async move {
        if let Err(e) = state.persist_and_sync(&ctx).await {
            report_nonfatal("router.helpers", "Failed to persist AppState", e);
        }
    });
}

fn should_persist_route(path: &str, last_active_route: &str) -> bool {
    if path == "/" {
        return false;
    }
    if last_active_route.is_empty() && path == "/ai" {
        return false;
    }
    path != last_active_route
}

/// Returns a [`RouterConfig`] whose `on_update` callback persists the
/// active route to `LAST_ACTIVE_ROUTE` and enqueues background storage.
///
/// Created once via `thread_local!` to satisfy `Callback`'s `Clone` bound.
pub fn route_update_config() -> Callback<(), RouterConfig<Route>> {
    thread_local! {
        static CONFIG: RefCell<Option<Callback<(), RouterConfig<Route>>>> = const { RefCell::new(None) };
    }
    CONFIG.with(|c| {
        *c.borrow_mut().get_or_insert_with(|| {
            Callback::new(|(): ()| {
                RouterConfig::default().on_update(|ctx| {
                    let route: Route = ctx.current();
                    let path = route.to_string();
                    if should_persist_route(&path, LAST_ACTIVE_ROUTE.peek().as_str()) {
                        LAST_ACTIVE_ROUTE.write().clone_from(&path);
                        persist_with_route(path);
                    }
                    None
                })
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn does_not_persist_root_route() {
        assert!(!should_persist_route("/", ""));
    }

    #[test]
    fn does_not_persist_default_ai_when_saved_route_missing() {
        assert!(!should_persist_route("/ai", ""));
    }

    #[test]
    fn persists_non_default_route_when_saved_route_missing() {
        assert!(should_persist_route("/chat", ""));
    }

    #[test]
    fn does_not_persist_unchanged_route() {
        assert!(!should_persist_route("/chat", "/chat"));
    }
}
