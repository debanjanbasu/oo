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
    use windows::{
        Security::Credentials::UI::{
            UserConsentVerificationResult, UserConsentVerifier, UserConsentVerifierAvailability,
        },
        core::HSTRING,
    };

    pub struct BiometricPlugin;
    impl BiometricPlugin {
        pub fn new() -> Result<Self, &'static str> { Ok(Self) }
    }

    /// Runs a WinRT async operation on a lightweight current-thread runtime.
    /// Safe to call from any context (blocking thread, main thread, etc.).
    fn block_on_winrt<F: std::future::Future>(f: F) -> Option<F::Output> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()?;
        Some(rt.block_on(f))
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

/// Returns `true` from the FFI string result.
const fn is_true(s: &str) -> bool {
    s.eq_ignore_ascii_case("true")
}

/// Synchronous availability check — safe to call in component render functions.
pub fn can_check() -> bool {
    let Ok(plugin) = BiometricPlugin::new() else {
        return false;
    };
    #[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
    {
        canCheck(&plugin).ok().as_deref().is_some_and(is_true)
    }
    #[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "android")))]
    {
        is_true(&canCheck(&plugin))
    }
}

/// Synchronous biometric authentication (blocking FFI call).
/// Prefer `authenticate_async` from async contexts.
fn authenticate_sync(reason: &str) -> bool {
    let Ok(plugin) = BiometricPlugin::new() else {
        return false;
    };
    #[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
    {
        authenticate(&plugin, reason.to_owned())
            .ok()
            .as_deref()
            .is_some_and(is_true)
    }
    #[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "android")))]
    {
        is_true(&authenticate(&plugin, reason.to_owned()))
    }
}

/// Async biometric authentication. On native platforms, runs the blocking FFI
/// call via `spawn_blocking`; on WASM, calls synchronously (single-threaded).
pub async fn authenticate_async(reason: &str) -> bool {
    let reason = reason.to_owned();
    #[cfg(not(target_arch = "wasm32"))]
    {
        tokio::task::spawn_blocking(move || authenticate_sync(&reason))
            .await
            .unwrap_or(false)
    }
    #[cfg(target_arch = "wasm32")]
    {
        authenticate_sync(&reason)
    }
}
