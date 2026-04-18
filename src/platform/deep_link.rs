//! Deep link URL interception and dispatch.
//!
//! On iOS/macOS and Android, native FFI surfaces the URL that opened the app
//! (either `oo://...` or `https://oo-app.pages.dev/...`). Startup captures at
//! most one pending launch URL, route-level consumers may peek at the pending
//! route target, and only the designated screen owner may consume the typed
//! action payload.

#![allow(non_snake_case)]

use std::sync::{Arc, Mutex, MutexGuard};

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
use crate::platform::ffi_boundary::normalize_ffi_result_string;
use crate::platform::share_urls::{self, ShareUrl};
use crate::storage::background_errors::report_nonfatal;
use dioxus::{logger::tracing::warn, prelude::*};

// ---------------------------------------------------------------------------
// iOS / macOS – Swift via ObjC runtime
// ---------------------------------------------------------------------------
#[cfg(any(target_os = "ios", target_os = "macos"))]
#[manganis::ffi("native/apple")]
extern "Swift" {
    pub type DeepLinkPlugin;
    pub fn pendingUrl(this: &DeepLinkPlugin) -> String;
}

// ---------------------------------------------------------------------------
// Android – Kotlin via JNI
// ---------------------------------------------------------------------------
#[cfg(target_os = "android")]
#[manganis::ffi("native/android")]
extern "Kotlin" {
    pub type DeepLinkPlugin;
    pub fn pendingUrl(this: &DeepLinkPlugin) -> String;
}

// ---------------------------------------------------------------------------
// Fallback (web / desktop)
// ---------------------------------------------------------------------------
#[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "android")))]
mod fallback {
    pub struct DeepLinkPlugin;
    impl DeepLinkPlugin {
        pub fn new() -> Result<Self, &'static str> {
            Ok(Self)
        }
    }
    pub fn pendingUrl(_: &DeepLinkPlugin) -> String {
        String::new()
    }
}

#[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "android")))]
use fallback::*;

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
fn plugin_pending_url(plugin: &DeepLinkPlugin) -> String {
    normalize_ffi_result_string(pendingUrl(plugin))
}

#[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "android")))]
fn plugin_pending_url(plugin: &DeepLinkPlugin) -> String {
    pendingUrl(plugin)
}

/// Returns the URL that opened the app, or an empty string if none.
/// Consumes the pending URL (subsequent calls return empty until a new one arrives).
fn pending_url() -> String {
    let Ok(plugin) = DeepLinkPlugin::new() else {
        report_nonfatal(
            "helpers.platform.deep_link",
            "Deep-link plugin unavailable",
            "plugin init failed",
        );
        return String::new();
    };
    plugin_pending_url(&plugin)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeepLinkOwner {
    NavLayout,
    Pairing,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeepLinkRoute {
    Pairing,
}

/// Parsed deep-link action retained until the owning screen consumes it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DeepLinkAction {
    AddContact {
        username: Arc<str>,
        dht_key: Arc<str>,
    },
    Pair {
        payload: Arc<str>,
    },
}

impl DeepLinkAction {
    const fn owner(&self) -> DeepLinkOwner {
        match self {
            Self::AddContact { .. } => DeepLinkOwner::NavLayout,
            Self::Pair { .. } => DeepLinkOwner::Pairing,
        }
    }

    const fn route(&self) -> Option<DeepLinkRoute> {
        match self {
            Self::Pair { .. } => Some(DeepLinkRoute::Pairing),
            Self::AddContact { .. } => None,
        }
    }
}

static PENDING_ACTION: Mutex<Option<DeepLinkAction>> = Mutex::new(None);

fn pending_action_guard() -> MutexGuard<'static, Option<DeepLinkAction>> {
    match PENDING_ACTION.lock() {
        Ok(guard) => guard,
        Err(error) => {
            warn!("PENDING_ACTION lock poisoned, recovering: {error}");
            error.into_inner()
        }
    }
}

/// Reads `pending_url()` once, parses it into a [`DeepLinkAction`], and stores
/// the result. Call this during startup hydration before any component can
/// consume the URL.
pub fn consume_pending_action() {
    let url = pending_url();
    if url.is_empty() {
        return;
    }
    *pending_action_guard() = parse_action(&url);
}

/// Refreshes pending deep-link action from the platform only when no parsed
/// action is currently queued.
pub fn refresh_pending_action_if_empty() {
    if pending_action_guard().is_some() {
        return;
    }
    consume_pending_action();
}

/// Returns whether any parsed deep-link action is still queued for its owning
/// screen.
pub fn has_pending_action() -> bool {
    pending_action_guard().is_some()
}

/// Returns the route that should win over default/startup navigation while the
/// pending deep link waits for its owning screen to consume it.
///
/// Route-less actions (for example add-contact deep links) still count as
/// pending via [`has_pending_action`].
pub fn pending_route() -> Option<DeepLinkRoute> {
    pending_action_guard()
        .as_ref()
        .and_then(DeepLinkAction::route)
}

/// Consumes the queued deep-link action only if `owner` is its designated
/// screen owner. Mismatched owners leave the action pending.
pub fn take_pending_action(owner: DeepLinkOwner) -> Option<DeepLinkAction> {
    let mut slot = pending_action_guard();
    if slot.as_ref().is_some_and(|action| action.owner() == owner) {
        slot.take()
    } else {
        None
    }
}

/// Dioxus hook that claims the queued deep link for exactly one screen owner.
///
/// The hook refreshes from the platform once on mount, then consumes the
/// action only when `owner` matches the action's designated owner.
pub fn use_claimed_action(owner: DeepLinkOwner) -> Signal<Option<DeepLinkAction>> {
    let mut claimed_action = use_signal(|| None::<DeepLinkAction>);
    use_effect(move || {
        refresh_pending_action_if_empty();
        claimed_action.set(take_pending_action(owner));
    });
    claimed_action
}

/// Compatibility wrapper for older pair-route checks.
pub fn has_pair_action() -> bool {
    pending_route() == Some(DeepLinkRoute::Pairing)
}

fn parse_action(url: &str) -> Option<DeepLinkAction> {
    match share_urls::parse_share_url(url)? {
        ShareUrl::Contact { username, dht_key } => Some(DeepLinkAction::AddContact {
            username: Arc::<str>::from(username.as_ref()),
            dht_key: Arc::<str>::from(dht_key.as_ref()),
        }),
        ShareUrl::Pairing { payload } => Some(DeepLinkAction::Pair {
            payload: Arc::<str>::from(payload.as_ref()),
        }),
    }
}
