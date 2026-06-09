use std::{
    sync::{LazyLock, Mutex, PoisonError},
    time::Duration,
};

use anyhow::Context;
use dioxus::logger::tracing::{info, warn};
use dioxus::prelude::ReadableExt;

use crate::{
    LAST_ACTIVE_ROUTE, NAV_BAR_ITEMS, THEME,
    helpers::{async_utils::timeout, spawn},
    models::app_state::AppState,
    platform::{deep_link, device_id},
    router::nav_item::NAV_ITEMS,
    storage::store_trait::load_local,
    sync::{init::register_all_handlers, pending_ops, APP_ACTIVITY_CHANGED, NETWORK_CHANGED},
    user::{self, crypto::admit_user},
    veilid::core::{attach_network, ensure_local_api},
    compression,
};

const STARTUP_RETRY_FAST_ATTEMPTS: u32 = 3;
const STARTUP_RETRY_FAST_DELAY_MS: u64 = 50;
const STARTUP_RETRY_BASE_DELAY_MS: u64 = 100;
const STARTUP_RETRY_MAX_DELAY_MS: u64 = 5_000;
const STARTUP_RETRY_LOG_INTERVAL: u32 = 8;

#[derive(Default)]
struct AppBootstrapState {
    codec_ready: bool,
    handlers_ready: bool,
}

static APP_BOOTSTRAP: LazyLock<Mutex<AppBootstrapState>> =
    LazyLock::new(|| Mutex::new(AppBootstrapState::default()));

fn startup_retry_delay_ms(attempt: u32) -> u64 {
    if attempt <= STARTUP_RETRY_FAST_ATTEMPTS {
        return STARTUP_RETRY_FAST_DELAY_MS;
    }
    let exp = attempt
        .saturating_sub(STARTUP_RETRY_FAST_ATTEMPTS + 1)
        .min(10);
    STARTUP_RETRY_BASE_DELAY_MS
        .saturating_mul(1_u64 << exp)
        .min(STARTUP_RETRY_MAX_DELAY_MS)
}

async fn sleep_before_startup_retry(
    attempt: u32,
    previous_delay_ms: &mut u64,
    failure_scope: &str,
    err: &impl std::fmt::Display,
) {
    let delay_ms = startup_retry_delay_ms(attempt);
    let delay_changed = delay_ms != *previous_delay_ms;
    *previous_delay_ms = delay_ms;
    if delay_changed
        || attempt <= STARTUP_RETRY_FAST_ATTEMPTS
        || attempt.is_multiple_of(STARTUP_RETRY_LOG_INTERVAL)
    {
        warn!("{failure_scope} startup attempt {attempt} failed: {err}; retrying in {delay_ms}ms");
    }
    let nudged = timeout(Duration::from_millis(delay_ms), async {
        tokio::select! {
            () = NETWORK_CHANGED.notified() => {}
            () = APP_ACTIVITY_CHANGED.notified() => {}
        }
    })
    .await
    .is_ok();
    if nudged
        && (attempt <= STARTUP_RETRY_FAST_ATTEMPTS
            || attempt.is_multiple_of(STARTUP_RETRY_LOG_INTERVAL))
    {
        warn!(
            "{failure_scope} startup retry nudged by network/lifecycle event (attempt {attempt})"
        );
    }
}

fn bootstrap_app() -> anyhow::Result<()> {
    let mut state = APP_BOOTSTRAP.lock().unwrap_or_else(PoisonError::into_inner);
    if !state.codec_ready {
        compression::codec::init();
        compression::samples::init()?;
        state.codec_ready = true;
    }
    if !state.handlers_ready {
        register_all_handlers()?;
        state.handlers_ready = true;
    }
    drop(state);
    Ok(())
}

/// Phase 1: Local-first initialization. Requires only `api_startup()` (no
/// network). Provides `TableDB`, `Crypto`, session hydration, theme, etc.
async fn run_local_init() -> anyhow::Result<()> {
    drop(ensure_local_api().await.context("Initialize Veilid local API")?);
    deep_link::consume_pending_action();
    device_id::device_id().await.context("Load device id")?;
    device_id::ensure_device_label()
        .await
        .context("Ensure device label")?;
    let ((), (), guest_theme) = tokio::try_join!(
        async {
            crate::compression::codec::reload_from_tablestore()
                .await
                .context("Reload compression dictionaries from table store")
        },
        async { pending_ops::init_indexes().await.context("Initialize pending-op indexes") },
        async { user::load_guest_theme_opt().await.context("Load guest theme") },
    )?;
    if let Some(theme) = guest_theme {
        *THEME.write() = theme;
    }
    if let Some(user) = user::hydrate_remembered_user()
        .await
        .context("Hydrate remembered user")?
    {
        let state =
            load_local::<AppState>(user.account_id().as_bytes())
                .await
                .unwrap_or_default();
        hydrate_app_state_signals(&state);
        admit_user(user).await;
    }
    Ok(())
}

/// Phase 2: Network attachment. Runs in the background — can fail and retry
/// without blocking local-first operations or session restoration.
async fn run_network_attach() {
    let mut attempt = 0_u32;
    let mut previous_delay_ms = 0_u64;
    loop {
        attempt = attempt.saturating_add(1);
        match attach_network().await {
            Ok(()) => {
                info!("Veilid network attached successfully");
                return;
            }
            Err(err) => {
                sleep_before_startup_retry(
                    attempt,
                    &mut previous_delay_ms,
                    "Network attach",
                    &err,
                )
                .await;
            }
        }
    }
}

pub fn hydrate_app_state_signals(state: &AppState) {
    let new_nav = state.reconcile_nav(&NAV_ITEMS);
    if *NAV_BAR_ITEMS.peek() != new_nav {
        *NAV_BAR_ITEMS.write() = new_nav;
    }
    if !state.theme.is_empty() && THEME.peek().as_str() != state.theme {
        THEME.write().clone_from(&state.theme);
    }
    // Only hydrate once: once LAST_ACTIVE_ROUTE is non-empty (set by router or
    // prior hydration), never overwrite it with persisted state.
    if !state.last_active_route.is_empty() && LAST_ACTIVE_ROUTE.peek().is_empty() {
        LAST_ACTIVE_ROUTE
            .write()
            .clone_from(&state.last_active_route);
    }
}

pub async fn run_app_init() {
    // Phase 1: Local-first initialization (retries until local API is available)
    let mut attempt = 0_u32;
    let mut previous_delay_ms = 0_u64;
    loop {
        attempt = attempt.saturating_add(1);
        if let Err(err) = bootstrap_app().context("Bootstrap app") {
            sleep_before_startup_retry(attempt, &mut previous_delay_ms, "Bootstrap", &err).await;
            continue;
        }
        if let Err(err) = run_local_init().await {
            sleep_before_startup_retry(attempt, &mut previous_delay_ms, "Local init", &err).await;
            continue;
        }
        break;
    }

    // Phase 2: Network attachment (background, non-blocking)
    spawn(async {
        run_network_attach().await;
    });
}
