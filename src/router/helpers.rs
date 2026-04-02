//! Route handling helpers: URL reading, persistence, and `RouterConfig` creation.

use std::cell::RefCell;

use dioxus::prelude::*;
use dioxus_router::RouterConfig;

use crate::{models::app_state::AppState, router::Route, LAST_ACTIVE_ROUTE, NAV_BAR_ITEMS, USER};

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
    if let Some(username) = USER.peek().as_ref().map(|u| u.username().to_string()) {
        AppState {
            nav_bar_items: NAV_BAR_ITEMS.peek().clone(),
            last_active_route: LAST_ACTIVE_ROUTE.peek().clone(),
        }
        .enqueue_persist(username);
    }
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
        let mut borrow = c.borrow_mut();
        if borrow.is_none() {
            *borrow = Some(Callback::new(|(): ()| {
                RouterConfig::default().on_update(|ctx| {
                    let new_route: Route = ctx.current();
                    let path = new_route.to_string();
                    if path != "/" && *LAST_ACTIVE_ROUTE.peek() != path {
                        *LAST_ACTIVE_ROUTE.write() = path;
                        persist_nav_order();
                    }
                    None
                })
            }));
        }
        borrow
            .as_ref()
            .copied()
            .unwrap_or_else(|| unreachable!("route callback must be initialized before first use"))
    })
}
