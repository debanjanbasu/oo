//! Deep link URL interception and dispatch.
//!
//! On iOS/macOS and Android, uses native FFI to retrieve the URL that opened
//! the app (via `oo://pair?data=...` or `oo://chat?data=...` scheme).
//! On other platforms, always returns an empty string.
//!
//! [`consume_pending_action`] is called once at startup to capture the deep
//! link before any component reads it. The result is stored and dispatched
//! by [`NavLayout`] (authenticated) or [`ActiveRouter`] (pre-auth pairing).

#![allow(non_snake_case)]

use std::sync::Mutex;

use crate::config;
#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
use crate::platform::ffi_boundary::normalize_ffi_result_string;
use crate::storage::background_errors::report_nonfatal;
use dioxus::logger::tracing::warn;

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

// ── Deep link action dispatch ───────────────────────────────────────────

/// Parsed deep link action (internal to this module).
#[derive(Clone, Debug)]
enum DeepLinkAction {
    /// `oo://chat?data=...` or `#c/username/dht_key` — add as contact.
    AddContact(String),
    /// `oo://pair?data=...` or `#p/payload` — open pairing flow.
    Pair(String),
}

static PENDING_ACTION: Mutex<Option<DeepLinkAction>> = Mutex::new(None);

/// Reads `pending_url()` once, parses it into a [`DeepLinkAction`], and
/// stores the result. Call this during startup hydration before any
/// component can consume the URL.
///
/// The action is retained until explicitly consumed by [`take_pair_action`]
/// or [`take_add_contact_action`]. The non-consuming [`has_pair_action`]
/// check allows router `on_update` hooks to auto-route to the pairing
/// screen before the component mounts and calls `take_pair_action`,
/// preventing early-consume races.
pub fn consume_pending_action() {
    let url = pending_url();
    if url.is_empty() {
        return;
    }
    let mut slot = PENDING_ACTION.lock().unwrap_or_else(|e| {
        warn!("PENDING_ACTION lock poisoned, recovering: {e}");
        e.into_inner()
    });
    *slot = parse_action(&url);
}

/// Refreshes pending deep-link action from the platform only when no parsed
/// action is currently queued.
pub fn refresh_pending_action_if_empty() {
    let has_action = {
        let slot = PENDING_ACTION.lock().unwrap_or_else(|e| {
            warn!("PENDING_ACTION lock poisoned, recovering: {e}");
            e.into_inner()
        });
        slot.is_some()
    };
    if !has_action {
        consume_pending_action();
    }
}

/// Takes a [`DeepLinkAction::Pair`] if one is pending, leaving other types.
pub fn take_pair_action() -> Option<String> {
    let mut slot = match PENDING_ACTION.lock() {
        Ok(guard) => guard,
        Err(e) => {
            warn!("PENDING_ACTION lock poisoned, recovering: {e}");
            e.into_inner()
        }
    };
    if matches!(slot.as_ref(), Some(DeepLinkAction::Pair(_))) {
        slot.take().and_then(|action| {
            if let DeepLinkAction::Pair(data) = action { Some(data) } else { None }
        })
    } else {
        None
    }
}

/// Takes a [`DeepLinkAction::AddContact`] if one is pending, leaving other types.
pub fn take_add_contact_action() -> Option<String> {
    let mut slot = match PENDING_ACTION.lock() {
        Ok(guard) => guard,
        Err(e) => {
            warn!("PENDING_ACTION lock poisoned, recovering: {e}");
            e.into_inner()
        }
    };
    if matches!(slot.as_ref(), Some(DeepLinkAction::AddContact(_))) {
        slot.take().and_then(|action| {
            if let DeepLinkAction::AddContact(data) = action { Some(data) } else { None }
        })
    } else {
        None
    }
}

/// Returns `true` if a [`DeepLinkAction::Pair`] action is pending.
pub fn has_pair_action() -> bool {
    let guard = match PENDING_ACTION.lock() {
        Ok(guard) => guard,
        Err(e) => {
            warn!("PENDING_ACTION lock poisoned, recovering: {e}");
            e.into_inner()
        }
    };
    matches!(guard.as_ref(), Some(DeepLinkAction::Pair(_)))
}

fn parse_action(url: &str) -> Option<DeepLinkAction> {
    // oo://chat?data=... — pass the full URL so parse_contact_input can decode
    if url.starts_with(config::deep_link::CHAT_SCHEME)
        || url.starts_with(config::deep_link::CHAT_SCHEME_SLASH)
    {
        return Some(DeepLinkAction::AddContact(url.to_string()));
    }

    // oo://pair?data=... — pass the full URL so extract_pairing_payload can parse
    if url.starts_with(config::deep_link::PAIR_SCHEME)
        || url.starts_with(config::deep_link::PAIR_SCHEME_SLASH)
    {
        return Some(DeepLinkAction::Pair(url.to_string()));
    }

    // Landing page URLs: ...#c/username/dht_key or ...#p/payload
    if let Some((_, fragment)) = url.split_once('#') {
        if fragment.starts_with(config::deep_link::CONTACT_FRAGMENT) {
            return Some(DeepLinkAction::AddContact(url.to_string()));
        }
        if fragment.starts_with(config::deep_link::PAIR_FRAGMENT) {
            return Some(DeepLinkAction::Pair(url.to_string()));
        }
    }

    None
}
