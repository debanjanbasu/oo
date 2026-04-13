#![recursion_limit = "256"]
// try_blocks is used in wasm-only modules (e.g. qr_scanner_wasm.rs).
#![cfg_attr(target_arch = "wasm32", feature(try_blocks))]

//! Application entry point. Boots the Dioxus runtime, hydrates user state from
//! Veilid's table store, and selects the appropriate router (auth / onboarding / main).

mod chat;
mod components;
mod compression;
pub(crate) mod config;
mod helpers;
mod models;
pub(crate) mod platform;
mod router;
mod session;
mod storage;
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
    helpers::{network::NetworkStatus, spawn},
    session::phase::{SESSION, SessionPhase},
    storage::background_errors::report_nonfatal,
    platform::theme::sync_root_data_theme,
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
use dioxus_router::RouterConfig;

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
    let phase = SESSION.read();
    match &*phase {
        SessionPhase::AwaitingBiometric(_) => rsx! {
            CenteredPage {
                span { class: "icon-[line-md--loading-twotone-loop] size-6" }
            }
        },
        SessionPhase::PendingSecondFactor(_) => rsx! { PinGate {} },
        SessionPhase::Authenticated(user) if user.needs_onboarding() => rsx! {
            Router::<OnboardingRoute> {}
        },
        SessionPhase::Authenticated(_) => rsx! {
            Router::<Route> { config: route_update_config() }
        },
        SessionPhase::Anonymous => rsx! {
            Router::<AuthRoute> {
                config: |()| {
                    RouterConfig::default().on_update(|state| {
                        // Auto-route to /pair when a pair deep link is pending
                        if platform::deep_link::has_pair_action()
                            && state.current() != AuthRoute::Pairing
                        {
                            return NavigationTarget::Internal(AuthRoute::Pairing).into();
                        }
                        None
                    })
                }
            }
        },
    }
}

/// Loads `AppState` from local storage and writes to global signals.
///
/// Called inline during startup hydration so signals are populated
/// before `ActiveRouter` mounts (avoiding the route-persistence race).
async fn hydrate_app_state(account_id: &str) {
    let state = storage::store_trait::load_local::<AppState>(account_id.as_bytes())
        .await
        .unwrap_or_default();
    hydrate_app_state_signals(&state);
}

/// Writes hydrated `AppState` fields into the corresponding global signals.
fn hydrate_app_state_signals(state: &AppState) {
    let new_nav = state.reconcile_nav(&NAV_ITEMS);
    if *NAV_BAR_ITEMS.peek() != new_nav {
        *NAV_BAR_ITEMS.write() = new_nav;
    }
    if !state.theme.is_empty() && THEME.peek().as_str() != state.theme {
        THEME.write().clone_from(&state.theme);
    }
    // Only hydrate once: once LAST_ACTIVE_ROUTE is non-empty (set by router or
    // prior hydration), never overwrite it with persisted state.
    if !state.last_active_route.is_empty()
        && LAST_ACTIVE_ROUTE.peek().is_empty()
    {
        LAST_ACTIVE_ROUTE.write().clone_from(&state.last_active_route);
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
    // Respawn compression workers whenever the user authenticates (including
    // re-login after logout). `use_effect` re-runs when SESSION changes.
    use_effect(move || {
        if SESSION.read().user().is_some() {
            compression::trainer::spawn_trainer();
            compression::recompression::spawn_recompressor();
        }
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
    use_effect(move || sync_root_data_theme(data_theme()));

    // Auto-login: start Veilid, try to decrypt a remembered user's keypair,
    // and hydrate persisted UI state before rendering any router.
    //
    // AppState is loaded inline (before returning Ok) so that THEME,
    // NAV_BAR_ITEMS, and LAST_ACTIVE_ROUTE are populated before
    // ActiveRouter mounts — eliminating the race where route persistence
    // snapshots default signal values during startup.
    let hydration = use_resource(|| async {
        drop(get_veilid_api().await?);
        platform::deep_link::consume_pending_action();
        platform::device_id::device_id().await?;
        platform::device_id::ensure_device_label().await?;
        compression::codec::reload_from_tablestore().await?;
        pending_ops::init_indexes().await?;
        if let Some(theme) = user::load_guest_theme_opt().await? {
            *THEME.write() = theme;
        }
        if let Some(user) = user::hydrate_remembered_user().await? {
            hydrate_app_state(user.account_id()).await;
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

    // Reactive: re-hydrate AppState when user identity changes (login,
    // logout, PIN gate → admission). Memo deduplicates by username so
    // field-only writes skip re-hydration. Skips the initial hydration
    // (already done inline above) by capturing the startup epoch.
    let startup_epoch = use_hook(session::epoch::current_epoch);
    let identity = use_memo(move || {
        let phase = SESSION.read();
        phase.user().map(|u| (u.username_arc(), u.account_id_arc()))
    });
    use_resource(move || async move {
        let Some((_, account_id)) = identity() else {
            return Ok(());
        };
        let epoch = session::epoch::current_epoch();
        if epoch == startup_epoch {
            return Ok(());
        }
        let state = storage::store_trait::load_local::<AppState>(account_id.as_bytes())
            .await
            .unwrap_or_default();
        if !session::epoch::is_current(epoch) {
            return Ok(());
        }
        hydrate_app_state_signals(&state);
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
