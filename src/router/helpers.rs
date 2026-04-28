//! Route handling helpers: URL reading, persistence, and `RouterConfig` creation.

use std::{
    cell::RefCell,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
};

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

/// Set to `true` by the `NavLayout` restore effect once it has run.
/// Until then, `on_update` skips writes to avoid clobbering the
/// hydrated route during startup redirects/hot-reload.
static ROUTE_RESTORE_DONE: AtomicBool = AtomicBool::new(false);

/// Called by the `NavLayout` restore effect after it has consumed the stored
/// route (whether or not it actually navigated). Unblocks `on_update` writes.
pub fn mark_route_restored() {
    ROUTE_RESTORE_DONE.store(true, Relaxed);
}

/// Reactive effect hook that persists `LAST_ACTIVE_ROUTE`, `NAV_BAR_ITEMS`,
/// and `THEME` to local storage whenever any of them changes.
///
/// Must be called from a stable component scope (e.g. `NavLayout`) so the
/// spawned async task has a valid runtime context for polling.
///
/// NOTE: Signal reads happen before the `ROUTE_RESTORE_DONE` gate so that
/// Dioxus always registers reactive subscriptions regardless of gate state.
pub fn use_persist_app_state() {
    use_effect(move || {
        // Read signals FIRST to always register reactive dependencies,
        // even when the gate blocks the persist (otherwise the effect
        // would have zero subscriptions and never wake up).
        let last_active_route = LAST_ACTIVE_ROUTE.read().clone();
        let nav_order: Vec<String> = NAV_BAR_ITEMS
            .read()
            .iter()
            .map(|i| i.id.as_str().to_string())
            .collect();
        let theme = THEME.read().clone();

        if !ROUTE_RESTORE_DONE.load(Relaxed) {
            return;
        }

        if last_active_route.is_empty() || last_active_route == "/" {
            return;
        }

        let Some(ctx) = UserCtx::try_current() else {
            return;
        };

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
    });
}

/// Returns a [`RouterConfig`] whose `on_update` callback writes the
/// active route to `LAST_ACTIVE_ROUTE`. Actual storage persistence is
/// handled reactively by [`use_persist_app_state`] in `NavLayout`.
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
                    if path == "/" || !ROUTE_RESTORE_DONE.load(Relaxed) {
                        return None;
                    }
                    if *LAST_ACTIVE_ROUTE.peek() != path {
                        LAST_ACTIVE_ROUTE.write().clone_from(&path);
                    }
                    None
                })
            })
        })
    })
}
