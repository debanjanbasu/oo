//! Biometric authentication bridge.
//!
//! On iOS/macOS and Android the `#[manganis::ffi]` macro generates real FFI
//! bindings to native `BiometricPlugin` classes. On all other targets (web,
//! Linux desktop) a fallback module provides no-op stubs so the rest of the
//! crate compiles unconditionally.

#![allow(non_snake_case)]

// ---------------------------------------------------------------------------
// iOS / macOS – Swift via ObjC runtime
// ---------------------------------------------------------------------------
#[cfg(any(target_os = "ios", target_os = "macos"))]
#[manganis::ffi("native/apple")]
extern "Swift" {
    pub type BiometricPlugin;

    /// Returns `"true"` if any biometric is enrolled, else `"false"`.
    pub fn canCheck(this: &BiometricPlugin) -> String;

    /// Prompts for biometric auth; returns `"true"` on success.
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
// Fallback (web / Linux desktop / anything else)
// ---------------------------------------------------------------------------
#[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "android")))]
mod fallback {
    #![allow(non_snake_case)]

    pub struct BiometricPlugin;

    impl BiometricPlugin {
        pub fn new() -> Result<Self, &'static str> {
            Ok(Self)
        }
    }

    pub fn canCheck(_: &BiometricPlugin) -> Result<String, &'static str> {
        Ok("false".to_owned())
    }

    pub fn authenticate(_: &BiometricPlugin, _: String) -> Result<String, &'static str> {
        Ok("false".to_owned())
    }
}

#[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "android")))]
use fallback::*;

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Returns `true` when the device has enrolled biometrics.
pub fn can_check() -> bool {
    let Ok(plugin) = BiometricPlugin::new() else {
        return false;
    };
    canCheck(&plugin).ok().as_deref() == Some("true")
}

/// Prompt the user for biometric authentication (blocking on native, no-op on web).
pub fn authenticate_user(reason: &str) -> bool {
    let Ok(plugin) = BiometricPlugin::new() else {
        return false;
    };
    authenticate(&plugin, reason.to_owned()).ok().as_deref() == Some("true")
}
