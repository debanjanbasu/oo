//! Route handling helpers: URL reading, persistence, and `RouterConfig` creation.

use std::cell::RefCell;

use dioxus::prelude::*;
use dioxus_router::RouterConfig;

use crate::{
    LAST_ACTIVE_ROUTE, NAV_BAR_ITEMS, THEME,
    helpers::spawn,
    models::app_state::AppState,
    router::Route,
    storage::background_errors::report_nonfatal,
    sync::mutate::{MutationResult, mutate},
    user::ctx::UserCtx,
};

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
    let nav_order: Vec<String> = NAV_BAR_ITEMS
        .peek()
        .iter()
        .map(|i| i.id.as_str().to_string())
        .collect();
    let theme = THEME.peek().clone();
    spawn(async move {
        if let Err(e) = mutate::<AppState, ()>(&ctx, |state| {
            let changed = state.nav_order != nav_order
                || state.last_active_route != last_active_route
                || state.theme != theme;
            if !changed {
                return Ok(MutationResult::unchanged(()));
            }
            state.nav_order = nav_order;
            state.last_active_route = last_active_route;
            state.theme = theme;
            Ok(MutationResult::modified(()))
        })
        .await
        {
            report_nonfatal("router.helpers", "Failed to persist AppState", e);
        }
    });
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
                    if path != "/" && *LAST_ACTIVE_ROUTE.peek() != path {
                        LAST_ACTIVE_ROUTE.write().clone_from(&path);
                        persist_with_route(path);
                    }
                    None
                })
            })
        })
    })
}
