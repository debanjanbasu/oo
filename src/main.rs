#![recursion_limit = "256"]
#![feature(try_blocks)]

//! Application entry point. Boots the Dioxus runtime, hydrates user state from
//! Veilid's table store, and selects the appropriate router (auth / onboarding / main).

mod components;
mod compression;
mod helpers;
mod models;
mod queue;
mod router;
mod veilid;
use std::{
    collections::{HashMap, HashSet},
    sync::{LazyLock, Mutex},
};

use crate::{
    components::{CenteredPage, ErrorToast, GlitchText, PinGate},
    helpers::{auth::admit_user, network::NetworkStatus, spawn},
    models::{
        app_state::AppState,
        chat::conversation::ConversationMetaSnapshot,
        user,
        user::User,
    },
    router::{
        helpers::route_update_config,
        nav_item::{NavItemData, NAV_ITEMS},
        AuthRoute, OnboardingRoute, Route,
    },
    queue::pending_ops,
    veilid::core::{get_veilid_api, veilid_shutdown},
};
use dioxus::{core::use_drop, logger, logger::tracing::{self, Level}, prelude::*};

const FAVICON: Asset = asset!("/assets/favicon.ico");
const TAILWIND_CSS: Asset = asset!("/assets/tailwind.css");
const FONT_WOFF2: Asset = asset!("/assets/fonts/3270-Regular.woff2");

/// The currently authenticated user, or `None` if no session is active.
static USER: GlobalSignal<Option<User>> = Signal::global(|| None);
/// User-reordered navigation bar items.
static NAV_BAR_ITEMS: GlobalSignal<Vec<NavItemData>> = Signal::global(Vec::new);
/// Route the user was last viewing, restored on next session.
static LAST_ACTIVE_ROUTE: GlobalSignal<String> = Signal::global(String::new);
/// User authenticated by credentials but awaiting PIN verification.
static PENDING_USER: GlobalSignal<Option<User>> = Signal::global(|| None);
/// Network connectivity status for offline-first behavior.
static NETWORK_STATUS: GlobalSignal<NetworkStatus> = Signal::global(NetworkStatus::default);

/// Conversation record keys currently being watched for `ValueChange`.
/// `HashSet` for O(1) lookup on every DHT change event.
static WATCHED_CONVERSATIONS: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

/// Feed records actively watched for the currently viewed conversation.
/// Maps `feed_key` → `manifest_key`. Only populated while a conversation view is mounted.
static ACTIVE_FEED_WATCHES: LazyLock<Mutex<HashMap<String, String>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Latest conversation metadata snapshot for watched records.
/// Updated by `dht_watcher` when `ValueChange` fires for a watched record.
static CONVERSATION_META: GlobalSignal<HashMap<String, ConversationMetaSnapshot>> =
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
    
    launch(App);
}

/// Selects the appropriate router based on auth and onboarding state.
///
/// Routes to `PinGate` when a PIN-verified login is pending, `OnboardingRoute`
/// when the user has not completed post-registration, `Route` for authenticated
/// users, and `AuthRoute` as the default.
fn active_router() -> Element {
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
    let url = FONT_WOFF2;
    rsx! {
        document::Link {
            rel: "preload",
            href: FONT_WOFF2,
            r#as: "font",
            r#type: "font/woff2",
            crossorigin: "anonymous",
        }
        document::Style {
            "@font-face {{ font-family: 'IBM3270'; font-style: normal; font-weight: 400; font-display: swap; src: url('{url}') format('woff2'); }}"
        }
    }
}

#[component]
fn App() -> Element {
    // Spawn persistent background tasks inside the Dioxus runtime context.
    // use_hook runs during init (not after first paint), which is appropriate
    // for fire-and-forget tasks that don't depend on rendered state.
    use_hook(|| {
        models::app_state::init_persist_queue();
        compression::trainer::spawn_trainer();
        compression::recompression::spawn_recompressor();
    });

    // Auto-login: start Veilid, try to decrypt a remembered user's keypair,
    // and hydrate persisted UI state before rendering any router.
    let hydration = use_resource(|| async {
        get_veilid_api().await?;
        // Load dictionaries, indexes, and hydrate user sequentially
        // (sequential to avoid tokio::try_join! which panics on WASM)
        compression::codec::reload_from_tablestore().await?;
        pending_ops::init_indexes().await?;
        if let Some(user) = user::hydrate_remembered_user().await? {
            admit_user(user).await;
        }
        Ok::<(), anyhow::Error>(())
    });

    // Reactive: hydrate nav signals when user identity changes. Memo
    // deduplicates by username so field-only writes skip re-hydration.
    // Captures session epoch to discard stale hydrations after logout/login.
    let identity = use_memo(move || {
        USER.read().as_ref().map(crate::models::user::User::username_arc)
    });
    use_resource(move || async move {
        let username = identity();
        let epoch = helpers::session::current_epoch();
        if let Some(ref username) = username {
            let state = AppState::hydrate(username, &NAV_ITEMS).await?;
            if !helpers::session::is_current(epoch) {
                return Ok(());
            }
            *NAV_BAR_ITEMS.write() = state.nav_bar_items;
            // Only restore the persisted route if the router hasn't already
            // seeded `LAST_ACTIVE_ROUTE` from the browser URL (see NavLayout).
            // Without this guard, a stale persisted route (e.g. `/ai`) would
            // overwrite the current URL the user actually refreshed on.
            if LAST_ACTIVE_ROUTE.peek().is_empty() {
                *LAST_ACTIVE_ROUTE.write() = state.last_active_route;
            }
        }
        Ok::<(), anyhow::Error>(())
    });

    use_drop(|| {
        spawn(async {
            if let Err(e) = veilid_shutdown().await {
                tracing::warn!("Veilid shutdown failed: {:?}", e);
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
        ErrorBoundary {
            handle_error: move |error: ErrorContext| rsx! {
                ErrorToast { error }
            },
            match hydration.read().as_ref() {
                None => rsx! {
                    CenteredPage {
                        p { class: "text-base-content/40 text-sm tracking-widest",
                            GlitchText { text: "oo", delay_ms: 50, cycles: 4 }
                        }
                    }
                },
                Some(Err(err)) => {
                    let msg = err.to_string();
                    rsx! {
                        CenteredPage {
                            div { class: "alert alert-error max-w-md shadow-lg",
                                span {
                                    class: "icon-[line-md--alert-circle-twotone-loop]",
                                    "aria-hidden": "true",
                                }
                                span { "{msg}" }
                            }
                        }
                    }
                }
                Some(Ok(())) => active_router(),
            }
        }
    }
}
