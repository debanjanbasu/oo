//! Biometric authentication bridge.
//!
//! On iOS/macOS and Android the `#[manganis::ffi]` macro generates real FFI
//! bindings to native `BiometricPlugin` classes. On Windows, we use the
//! native Windows Hello API via `windows-rs`.
//!
//! ## Platform behaviour differences
//!
//! - **iOS/macOS**: Uses `deviceOwnerAuthentication` which accepts biometrics
//!   **or** device passcode as fallback.
//! - **Android**: Uses `BIOMETRIC_STRONG` which requires enrolled biometrics
//!   (fingerprint/face) — no passcode fallback.
//! - **Windows**: Uses Windows Hello (`UserConsentVerifier`).
//! - **Web/Linux**: Always returns `false` (no biometric hardware access).

// FFI function names (canCheck, authenticate) use camelCase per their native language conventions.
#![allow(non_snake_case)]

use crate::helpers::spawn_blocking;
use crate::helpers::sync::background_errors::report_nonfatal;
#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
use crate::helpers::ffi_boundary::parse_ffi_bool_result;
#[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "android")))]
use crate::helpers::ffi_boundary::parse_ffi_bool;
#[cfg(target_os = "windows")]
use crate::helpers::async_utils::block_on_winrt;
#[cfg(target_os = "windows")]
use windows::{
    Security::Credentials::UI::{
        UserConsentVerificationResult, UserConsentVerifier, UserConsentVerifierAvailability,
    },
    core::HSTRING,
};

// ---------------------------------------------------------------------------
// iOS / macOS – Swift via ObjC runtime
// ---------------------------------------------------------------------------
#[cfg(any(target_os = "ios", target_os = "macos"))]
#[manganis::ffi("native/apple")]
extern "Swift" {
    pub type BiometricPlugin;
    pub fn canCheck(this: &BiometricPlugin) -> String;
    pub fn authenticate(this: &BiometricPlugin, reason: String) -> String;
}

// ---------------------------------------------------------------------------
// Android – Kotlin via JNI
// ---------------------------------------------------------------------------
#[cfg(target_os = "android")]
#[manganis::ffi("native/android")]
extern "Kotlin" {
    pub type BiometricPlugin;
    pub fn canCheck(this: &BiometricPlugin) -> String;
    pub fn authenticate(this: &BiometricPlugin, reason: String) -> String;
}

// ---------------------------------------------------------------------------
// Windows – Windows Hello via windows-rs
// ---------------------------------------------------------------------------
#[cfg(target_os = "windows")]
mod windows_impl {
    use super::*;

    pub struct BiometricPlugin;
    impl BiometricPlugin {
        pub fn new() -> Result<Self, &'static str> { Ok(Self) }
    }

    pub fn canCheck(_: &BiometricPlugin) -> String {
        let available = block_on_winrt(async {
            UserConsentVerifier::CheckAvailabilityAsync().ok()?.await.ok()
        })
        .flatten();
        match available {
            Some(UserConsentVerifierAvailability::Available) => "true",
            _ => "false",
        }
        .to_string()
    }

    pub fn authenticate(_: &BiometricPlugin, reason: String) -> String {
        let result = block_on_winrt(async {
            UserConsentVerifier::RequestVerificationAsync(&HSTRING::from(reason))
                .ok()?
                .await
                .ok()
        })
        .flatten();
        match result {
            Some(UserConsentVerificationResult::Verified) => "true",
            _ => "false",
        }
        .to_string()
    }
}

// ---------------------------------------------------------------------------
// Fallback (web / Linux desktop)
// ---------------------------------------------------------------------------
#[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "android", target_os = "windows")))]
mod fallback {
    pub struct BiometricPlugin;
    impl BiometricPlugin {
        pub fn new() -> Result<Self, &'static str> { Ok(Self) }
    }
    pub fn canCheck(_: &BiometricPlugin) -> String { "false".to_string() }
    pub fn authenticate(_: &BiometricPlugin, _: String) -> String { "false".to_string() }
}

// ---------------------------------------------------------------------------
// Unified internal imports
// ---------------------------------------------------------------------------
#[cfg(target_os = "windows")]
use windows_impl::*;
#[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "android", target_os = "windows")))]
use fallback::*;

// ---------------------------------------------------------------------------
// Public API — parses string booleans at the FFI boundary
// ---------------------------------------------------------------------------

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
fn plugin_can_check(plugin: &BiometricPlugin) -> bool {
    parse_ffi_bool_result(canCheck(plugin))
}

#[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "android")))]
fn plugin_can_check(plugin: &BiometricPlugin) -> bool {
    parse_ffi_bool(&canCheck(plugin))
}

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
fn plugin_authenticate(plugin: &BiometricPlugin, reason: String) -> bool {
    parse_ffi_bool_result(authenticate(plugin, reason))
}

#[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "android")))]
fn plugin_authenticate(plugin: &BiometricPlugin, reason: String) -> bool {
    parse_ffi_bool(&authenticate(plugin, reason))
}

/// Synchronous availability check — safe to call in component render functions.
pub fn can_check() -> bool {
    let Ok(plugin) = BiometricPlugin::new() else {
        return false;
    };
    plugin_can_check(&plugin)
}

/// Synchronous biometric authentication (blocking FFI call).
/// Prefer `authenticate_async` from async contexts.
fn authenticate_sync(reason: &str) -> bool {
    let Ok(plugin) = BiometricPlugin::new() else {
        report_nonfatal(
            "helpers.crypto.biometric",
            "Biometric plugin unavailable",
            "plugin init failed",
        );
        return false;
    };
    plugin_authenticate(&plugin, reason.to_owned())
}

/// Async biometric authentication. Runs the blocking FFI call via the
/// project's `spawn_blocking` helper (background thread on native, inline on
/// WASM). Join/panic errors are logged, not silently discarded.
pub async fn authenticate_async(reason: &str) -> bool {
    let reason = reason.to_owned();
    match spawn_blocking(move || authenticate_sync(&reason)).await {
        Ok(result) => result,
        Err(e) => {
            report_nonfatal(
                "helpers.crypto.biometric",
                "Biometric authentication failed",
                e,
            );
            false
        }
    }
}
