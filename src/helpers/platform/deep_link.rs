//! Deep link URL interception bridge.
//!
//! On iOS/macOS and Android, uses native FFI to retrieve the URL that opened
//! the app (via `oo://pair?data=...` scheme). On other platforms, always
//! returns an empty string.

#![allow(non_snake_case)]

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
use crate::helpers::ffi_boundary::normalize_ffi_result_string;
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
pub fn pending_url() -> String {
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
