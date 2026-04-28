//! Main app navigation layout with a bottom dock, drag-and-drop reorder,
//! and a hidden-checkbox popup for overflow items.

use dioxus::prelude::*;

use crate::{
    LAST_ACTIVE_ROUTE,
    chat::chat_helpers::{ChatInputError, add_contact},
    components::overlays::deep_link_toast::{DeepLinkToast, show_deep_link_toast},
    components::{ErrorToast, report_overlay_error},
    helpers::spawn,
    platform::{deep_link, share_urls},
    router::{Route, helpers::use_persist_app_state},
    storage::background_errors::report_nonfatal,
};

#[path = "nav_layout_dock.rs"]
mod dock;

use dock::DockSection;

/// Root layout wrapping all authenticated routes with a responsive dock nav.
#[component]
pub fn NavLayout() -> Element {
    let nav = use_navigator();
    let current_route: Route = use_route();
    let current_path = current_route.to_string();
    let refresh_signal = deep_link::use_runtime_refresh_signal();

    // Persist AppState (route, nav order, theme) reactively from this stable scope.
    use_persist_app_state();

    let mut restored = use_signal(|| false);
    use_effect(move || {
        if restored() || deep_link::has_pending_action() {
            return;
        }
        restored.set(true);
        crate::router::helpers::mark_route_restored();
        let last = LAST_ACTIVE_ROUTE.read().clone();
        if last.is_empty() || last == current_path {
            return;
        }
        match last.parse::<Route>() {
            Ok(route) if !matches!(route, Route::PageNotFound { .. }) => {
                nav.replace(route);
            }
            _ => {}
        }
    });

    let mut claimed_action = deep_link::use_claimed_action(deep_link::DeepLinkOwner::NavLayout);
    use_effect(move || {
        let _ = refresh_signal();
        if deep_link::pending_route() == Some(deep_link::DeepLinkRoute::Pairing) {
            let _ = deep_link::take_pending_action(deep_link::DeepLinkOwner::Pairing);
        }
        let Some(deep_link::DeepLinkAction::AddContact { username, dht_key }) = claimed_action()
        else {
            return;
        };
        claimed_action.set(None);
        spawn(async move {
            match add_contact(username.as_ref(), dht_key.as_ref()).await {
                Err(ChatInputError::ContactExists) => {
                    nav.replace(Route::Chat);
                }
                Err(e) => {
                    report_nonfatal(
                        "nav_layout.deep_link",
                        "Failed to add contact from deep link",
                        &e,
                    );
                    report_overlay_error(
                        "nav_layout.deep_link",
                        format!("Failed to add contact: {e}"),
                    );
                }
                Ok(()) => {
                    show_deep_link_toast(
                        format!("{} added", username.as_ref()),
                        share_urls::compact_identity(username.as_ref(), dht_key.as_ref()).into(),
                    );
                    nav.replace(Route::Chat);
                }
            }
        });
    });

    rsx! {
        DeepLinkToast {}
        div {
            class: "flex flex-col h-dvh overflow-hidden landscape:flex-row",
            DockSection {}
            div { class: "flex-1 overflow-y-auto landscape:pl-16 pt-[env(safe-area-inset-top)] pb-16 landscape:pb-0",
                main {
                    ErrorBoundary {
                        handle_error: move |error: ErrorContext| rsx! {
                            ErrorToast { error }
                        },
                        Outlet::<Route> {}
                    }
                }
            }
        }
    }
}
