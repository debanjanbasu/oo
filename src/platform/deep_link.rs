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

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
use crate::platform::ffi_boundary::normalize_ffi_result_string;
use crate::helpers::sync::background_errors::report_nonfatal;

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
pub fn consume_pending_action() {
    let url = pending_url();
    if url.is_empty() {
        return;
    }
    if let Ok(mut slot) = PENDING_ACTION.lock() {
        *slot = parse_action(&url);
    }
}

/// Takes a [`DeepLinkAction::Pair`] if one is pending, leaving other types.
pub fn take_pair_action() -> Option<String> {
    let mut slot = PENDING_ACTION.lock().ok()?;
    if matches!(slot.as_ref(), Some(DeepLinkAction::Pair(_))) {
        match slot.take() {
            Some(DeepLinkAction::Pair(data)) => Some(data),
            _ => None,
        }
    } else {
        None
    }
}

/// Takes a [`DeepLinkAction::AddContact`] if one is pending, leaving other types.
pub fn take_add_contact_action() -> Option<String> {
    let mut slot = PENDING_ACTION.lock().ok()?;
    if matches!(slot.as_ref(), Some(DeepLinkAction::AddContact(_))) {
        match slot.take() {
            Some(DeepLinkAction::AddContact(data)) => Some(data),
            _ => None,
        }
    } else {
        None
    }
}

/// Returns `true` if a [`DeepLinkAction::Pair`] action is pending.
pub fn has_pair_action() -> bool {
    PENDING_ACTION
        .lock()
        .ok()
        .is_some_and(|slot| matches!(slot.as_ref(), Some(DeepLinkAction::Pair(_))))
}

fn parse_action(url: &str) -> Option<DeepLinkAction> {
    // oo://chat?data=... — pass the full URL so parse_contact_input can decode
    if url.starts_with("oo://chat?") || url.starts_with("oo://chat/?") {
        return Some(DeepLinkAction::AddContact(url.to_string()));
    }

    // oo://pair?data=... — pass the full URL so extract_pairing_payload can parse
    if url.starts_with("oo://pair?") || url.starts_with("oo://pair/?") {
        return Some(DeepLinkAction::Pair(url.to_string()));
    }

    // Landing page URLs: ...#c/username/dht_key or ...#p/payload
    if let Some((_, fragment)) = url.split_once('#') {
        if fragment.starts_with("c/") {
            return Some(DeepLinkAction::AddContact(url.to_string()));
        }
        if fragment.starts_with("p/") {
            return Some(DeepLinkAction::Pair(url.to_string()));
        }
    }

    None
}
