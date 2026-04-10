#![recursion_limit = "256"]
#![feature(try_blocks)]

//! Application entry point. Boots the Dioxus runtime, hydrates user state from
//! Veilid's table store, and selects the appropriate router (auth / onboarding / main).

mod chat;
mod components;
mod compression;
mod helpers;
mod identity;
mod models;
mod router;
mod sync;
mod user;
mod veilid;
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
};

use crate::{
    chat::conversation::ConversationMetaSnapshot,
    components::{ActivityBar, ActivityModal, CenteredPage, ErrorToast, GlitchText, PinGate},
    helpers::{network::NetworkStatus, spawn, sync::background_errors::report_nonfatal},
    models::app_state::AppState,
    router::{
        AuthRoute, OnboardingRoute, Route,
        helpers::route_update_config,
        nav_item::{NAV_ITEMS, NavItemData},
    },
    sync::pending_ops,
    user::User,
    user::crypto::admit_user,
    veilid::core::{get_veilid_api, veilid_shutdown},
};
use dioxus::{
    core::use_drop,
    logger,
    logger::tracing::{self, Level},
    prelude::*,
};

const FAVICON: Asset = asset!("/assets/favicon.ico");
const TAILWIND_CSS: Asset = asset!("/assets/tailwind.css");
const FONT_WOFF2: Asset = asset!("/assets/fonts/3270-Regular.woff2");

/// The currently authenticated user, or `None` if no session is active.
static USER: GlobalSignal<Option<User>> = Signal::global(|| None);
/// User-reordered navigation bar items.
static NAV_BAR_ITEMS: GlobalSignal<Vec<NavItemData>> = Signal::global(Vec::new);
/// Route the user was last viewing, restored on next session.
static LAST_ACTIVE_ROUTE: GlobalSignal<String> = Signal::global(String::new);
/// UI theme preference: `"system"` (default), `"light"`, or `"dark"`.
static THEME: GlobalSignal<String> = Signal::global(|| "system".to_owned());
/// User authenticated by credentials but awaiting PIN verification.
static PENDING_USER: GlobalSignal<Option<User>> = Signal::global(|| None);
/// Network connectivity status for offline-first behavior.
static NETWORK_STATUS: GlobalSignal<NetworkStatus> = Signal::global(NetworkStatus::default);

/// Active conversations with cached state (roster, key, member index).
/// Replaces the previous `HashSet<String>` with richer per-conversation data.
static CONV_MANAGER: LazyLock<Mutex<chat::manager::ConversationManager>> =
    LazyLock::new(|| Mutex::new(chat::manager::ConversationManager::default()));

/// Latest conversation metadata snapshot for watched records.
/// Updated by `dht_watcher` when `ValueChange` fires for a watched record.
static CONVERSATION_META: GlobalSignal<HashMap<Arc<str>, ConversationMetaSnapshot>> =
    Signal::global(HashMap::new);

fn main() {
    if logger::init(Level::INFO).is_err() {
        // Logger may already be initialized by host/runtime.
    }

    // Initialize core subsystems
    if let Err(e) = veilid::startup::init() {
        tracing::error!("Failed to initialize Veilid: {:?}", e);
        return;
    }
    if let Err(e) = sync::init::register_all_handlers() {
        tracing::error!("Failed to register sync handlers: {:?}", e);
        return;
    }

    launch(App);
}

#[component]
fn ActiveRouter() -> Element {
    if PENDING_USER.read().is_some() {
        return rsx! {
            PinGate {}
        };
    }
    match USER.read().as_ref() {
        Some(user) if user.needs_onboarding() => rsx! {
            Router::<OnboardingRoute> {}
        },
        Some(_) => rsx! {
            Router::<Route> { config: route_update_config() }
        },
        None => rsx! {
            Router::<AuthRoute> {}
        },
    }
}

/// Isolated component so `document::Style` is only created once and never
/// receives "changed props" warnings when the parent `App` re-renders.
#[component]
fn FontFace() -> Element {
    rsx! {
        document::Link {
            rel: "preload",
            href: FONT_WOFF2,
            r#as: "font",
            r#type: "font/woff2",
            crossorigin: "anonymous",
        }
        document::Style {
            "@font-face {{ font-family: 'IBM3270'; font-display: swap; src: url('{FONT_WOFF2}') format('woff2'); }}"
        }
    }
}

#[component]
fn App() -> Element {
    // Spawn persistent background tasks inside the Dioxus runtime context.
    // use_hook runs during init (not after first paint), which is appropriate
    // for fire-and-forget tasks that don't depend on rendered state.
    use_hook(|| {
        compression::trainer::spawn_trainer();
        compression::recompression::spawn_recompressor();
    });

    // Derive the DaisyUI data-theme value from the THEME signal.
    // "system" → no attribute (CSS prefers-color-scheme handles it).
    let data_theme = use_memo(move || match THEME.read().as_str() {
        "light" => Some("bumblebee"),
        "dark" => Some("bumblebee-dark"),
        _ => None,
    });

    // Sync data-theme onto <html> so fixed-position elements (modals, dialogs)
    // that escape the root div still inherit the correct DaisyUI theme.
    use_effect(move || {
        let js = data_theme().map_or_else(
            || "document.documentElement.removeAttribute('data-theme')".to_string(),
            |theme| format!("document.documentElement.setAttribute('data-theme','{theme}')"),
        );
        document::eval(&js);
    });

    // Auto-login: start Veilid, try to decrypt a remembered user's keypair,
    // and hydrate persisted UI state before rendering any router.
    let hydration = use_resource(|| async {
        drop(get_veilid_api().await?);
        // Load dictionaries, indexes, and hydrate user sequentially
        // (sequential to avoid tokio::try_join! which panics on WASM)
        compression::codec::reload_from_tablestore().await?;
        pending_ops::init_indexes().await?;
        if let Some(theme) = user::load_guest_theme_opt().await? {
            *THEME.write() = theme;
        }
        if let Some(user) = user::hydrate_remembered_user().await? {
            admit_user(user).await;
        }
        Ok::<(), anyhow::Error>(())
    });

    let hydration_ready = use_memo(move || hydration.read().is_some());

    // Persist theme globally so it survives refresh before login/registration.
    // Gate writes until startup hydration has completed to avoid clobbering
    // persisted theme with the default "system" value during boot.
    use_effect(move || {
        if !hydration_ready() {
            return;
        }
        let theme = THEME.read().clone();
        spawn(async move {
            if let Err(e) = user::store_guest_theme(&theme).await {
                report_nonfatal("main", "Failed to persist guest theme", e);
            }
        });
    });

    // Reactive: hydrate nav signals when user identity changes. Memo
    // deduplicates by username so field-only writes skip re-hydration.
    // Also reacts to PENDING_USER so theme/nav restore before PIN gate.
    // Captures session epoch to discard stale hydrations after logout/login.
    let identity = use_memo(move || {
        let user = USER.read();
        let pending = PENDING_USER.read();
        user.as_ref()
            .or(pending.as_ref())
            .map(crate::user::User::username_arc)
    });
    use_resource(move || async move {
        let username = identity();
        let epoch = helpers::session::current_epoch();
        if username.is_some() {
            let account_id: Option<String> = try {
                USER.with(|u| u.as_ref().map(|u| u.account_id().to_string()))
                    .or_else(|| {
                        PENDING_USER.with(|u| u.as_ref().map(|u| u.account_id().to_string()))
                    })?
            };
            let Some(account_id) = account_id else {
                return Ok(());
            };
            let state = helpers::sync::store_trait::load_local::<AppState>(account_id.as_bytes())
                .await
                .unwrap_or_default();
            if !helpers::session::is_current(epoch) {
                return Ok(());
            }
            *NAV_BAR_ITEMS.write() = state.reconcile_nav(&NAV_ITEMS);
            if !state.theme.is_empty() {
                *THEME.write() = state.theme;
            }
            if LAST_ACTIVE_ROUTE.peek().is_empty() && !state.last_active_route.is_empty() {
                *LAST_ACTIVE_ROUTE.write() = state.last_active_route;
            }
        }
        Ok::<(), anyhow::Error>(())
    });

    use_drop(|| {
        spawn(async {
            if let Err(e) = veilid_shutdown().await {
                report_nonfatal("main", "Veilid shutdown failed", e);
            }
        });
    });

    rsx! {
        meta {
            name: "viewport",
            content: "width=device-width, initial-scale=1.0, maximum-scale=1.0, user-scalable=no, shrink-to-fit=no, viewport-fit=cover",
        }
        document::Link { rel: "icon", href: FAVICON }
        document::Stylesheet { href: TAILWIND_CSS }
        FontFace {}
        div {
            class: "text-xs",
            "data-theme": data_theme,
            ErrorBoundary {
                handle_error: move |error: ErrorContext| rsx! {
                    ErrorToast { error }
                },
                match hydration.read().as_ref() {
                    None => rsx! {
                        CenteredPage {
                            p { class: "text-base-content/40",
                                GlitchText { text: "oo", delay_ms: 50, cycles: 4 }
                            }
                        }
                    },
                    Some(Err(err)) => {
                        let msg = err.to_string();
                        rsx! {
                            CenteredPage {
                                div { class: "alert alert-error max-w-sm shadow-lg",
                                    span {
                                        class: "icon-[line-md--alert-circle-twotone-loop]",
                                        "aria-hidden": "true",
                                    }
                                    span { "{msg}" }
                                }
                            }
                        }
                    }
                    Some(Ok(())) => rsx! { ActiveRouter {} },
                }
            }
            ActivityBar {}
            ActivityModal {}
        }
    }
}
