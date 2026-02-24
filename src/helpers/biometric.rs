//! Biometric authentication bridge.
//!
//! On iOS/macOS and Android the `#[manganis::ffi]` macro generates real FFI
//! bindings to native `BiometricPlugin` classes. On Windows, we use the
//! native Windows Hello API via `windows-rs`.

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
    use windows::Security::Credentials::UI::{UserConsentVerifier, UserConsentVerifierAvailability};

    pub struct BiometricPlugin;
    impl BiometricPlugin {
        pub fn new() -> Result<Self, &'static str> { Ok(Self) }
    }

    pub fn canCheck(_: &BiometricPlugin) -> String {
        let result = tokio::task::block_in_place(|| {
            tokio::runtime::Handle::current().block_on(async {
                UserConsentVerifier::CheckAvailabilityAsync().map_err(|_| ())?.await
            })
        });
        match result {
            Ok(UserConsentVerifierAvailability::Available) => "true".to_string(),
            _ => "false".to_string(),
        }
    }

    pub fn authenticate(_: &BiometricPlugin, reason: String) -> String {
        let result = tokio::task::block_in_place(|| {
            tokio::runtime::Handle::current().block_on(async {
                UserConsentVerifier::RequestVerificationAsync(&windows::core::HSTRING::from(reason))
                    .map_err(|_| ())?.await
            })
        });
        match result {
            Ok(windows::Security::Credentials::UI::UserConsentVerificationResult::Verified) => "true".to_string(),
            _ => "false".to_string(),
        }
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
// Public API
// ---------------------------------------------------------------------------

pub fn can_check() -> bool {
    let plugin = match BiometricPlugin::new() {
        Ok(p) => p,
        Err(_) => {
            return false;
        }
    };
    #[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
    {
        canCheck(&plugin).ok().as_deref() == Some("true")
    }
    #[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "android")))]
    {
        canCheck(&plugin) == "true"
    }
}

pub fn authenticate_user(reason: &str) -> bool {
    let plugin = match BiometricPlugin::new() {
        Ok(p) => p,
        Err(_) => {
            return false;
        }
    };
    #[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
    {
        authenticate(&plugin, reason.to_owned()).ok().as_deref() == Some("true")
    }
    #[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "android")))]
    {
        authenticate(&plugin, reason.to_owned()) == "true"
    }
}
