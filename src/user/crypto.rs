//! User-domain crypto helpers: session admission, biometrics, and device pairing.

// ── Session admission ────────────────────────────────────────────────

mod session_admission {
    use std::sync::Arc;

    use dioxus::prelude::*;

    use crate::{
        chat::{manager::cancel_all_watches, signal as peer_signal},
        session::{
            epoch as session_epoch,
            phase::{self as session_phase, SESSION},
        },
        storage::background_errors::report_nonfatal,
        sync::queue::mark_account_deleted,
        user::crypto::biometric,
        user::{self, User},
        veilid::{core::parse_record_key, store::close_record},
    };

    /// Determines the second-factor path for a user.
    enum SecondFactor {
        /// No second-factor needed (no PIN/biometrics or still onboarding).
        None,
        /// Biometrics enabled and hardware available — attempt Face ID / Touch ID.
        Biometric,
        /// Fall through to PIN gate.
        Pin,
    }

    fn classify_second_factor(user: &User) -> SecondFactor {
        let has_pin = user.has_pin();
        let has_bio = user.biometrics_enabled();

        if (!has_pin && !has_bio) || user.needs_onboarding() {
            return SecondFactor::None;
        }
        if has_bio && biometric::can_check() {
            return SecondFactor::Biometric;
        }
        SecondFactor::Pin
    }

    /// Routes a credential-verified user through second-factor (biometric or PIN gate).
    /// Also triggers processing of any pending sync operations.
    pub async fn admit_user(user: User) {
        match classify_second_factor(&user) {
            SecondFactor::None => session_phase::complete_admission(user).await,
            SecondFactor::Pin => session_phase::enter_second_factor(user),
            SecondFactor::Biometric => {
                if biometric::authenticate_async("Verify your identity").await {
                    session_phase::complete_admission(user).await;
                } else {
                    session_phase::enter_second_factor(user);
                }
            }
        }
    }

    /// Extracts the username from whichever auth phase is populated.
    fn active_username() -> Option<Arc<str>> {
        SESSION.peek().user().map(User::username_arc)
    }

    /// Extracts both username and account ID from whichever auth phase is populated.
    fn active_identity() -> (Option<Arc<str>>, Option<Arc<str>>) {
        SESSION.peek().user().map_or((None, None), |u| {
            (Some(u.username_arc()), Some(u.account_id_arc()))
        })
    }

    /// Logs out the current user: bumps epoch to cancel in-flight sync,
    /// cancels DHT watches, releases routes, removes the remembered
    /// session, then clears all global signals.
    pub async fn log_out() {
        let username = active_username();
        // Bump epoch first so in-flight sync tasks see stale epoch and stop.
        session_epoch::advance_epoch();
        // NOTE: No explicit drain-wait exists for the sync queue. The epoch
        // bump above ensures in-flight tasks detect staleness and bail out.
        // A cooperative drain-notify could be added here if we observe
        // data-loss on logout, but the current epoch guard is sufficient.
        cancel_all_watches().await;
        peer_signal::release_local_route().await;
        peer_signal::clear_route_cache().await;
        if let Some(ref name) = username {
            user::logout(name).await;
        }
        session_phase::clear_session();
    }

    /// Permanently deletes the current user's account and all local data.
    /// Bumps epoch to cancel in-flight sync, installs a deleted-account queue
    /// tombstone so already-loaded ops cannot dispatch after local wipe, closes
    /// the identity DHT record, cancels DHT watches, deletes local data, then
    /// clears global signals.
    pub async fn delete_current_account() {
        let (username, account_id) = active_identity();
        let dht_key = SESSION.peek().user().map(User::dht_key_arc);
        // Bump epoch first so in-flight sync tasks see stale epoch and stop.
        session_epoch::advance_epoch();
        if let Some(ref aid) = account_id {
            mark_account_deleted(aid);
        }
        cancel_all_watches().await;
        peer_signal::release_local_route().await;
        peer_signal::clear_route_cache().await;
        // Close the identity DHT record before wiping local data.
        if let Some(ref key_str) = dht_key
            && let Ok(key) = parse_record_key(key_str)
            && let Err(e) = close_record(key).await
        {
            report_nonfatal("user.crypto", "Failed to close identity DHT record", e);
        }
        if let (Some(ref name), Some(ref aid)) = (username, account_id) {
            user::delete_account(name, aid).await;
        }
        session_phase::clear_session();
    }
}

pub use crate::session::phase::complete_admission as finalize_admission;
pub use session_admission::{admit_user, delete_current_account, log_out};

// ── Biometric ────────────────────────────────────────────────────────

pub mod biometric {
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

    #[cfg(target_os = "windows")]
    use crate::helpers::async_utils::block_on_winrt;
    use crate::helpers::spawn_blocking;
    #[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "android")))]
    use crate::platform::ffi_boundary::parse_ffi_bool;
    #[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
    use crate::platform::ffi_boundary::parse_ffi_bool_result;
    use crate::storage::background_errors::report_nonfatal;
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
            pub fn new() -> Result<Self, &'static str> {
                Ok(Self)
            }
        }

        pub fn canCheck(_: &BiometricPlugin) -> String {
            let available = block_on_winrt(async {
                UserConsentVerifier::CheckAvailabilityAsync()
                    .ok()?
                    .await
                    .ok()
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
    #[cfg(not(any(
        target_os = "ios",
        target_os = "macos",
        target_os = "android",
        target_os = "windows"
    )))]
    mod fallback {
        pub struct BiometricPlugin;
        impl BiometricPlugin {
            pub fn new() -> Result<Self, &'static str> {
                Ok(Self)
            }
        }
        pub fn canCheck(_: &BiometricPlugin) -> String {
            "false".to_string()
        }
        pub fn authenticate(_: &BiometricPlugin, _: String) -> String {
            "false".to_string()
        }
    }

    // ---------------------------------------------------------------------------
    // Unified internal imports
    // ---------------------------------------------------------------------------
    #[cfg(not(any(
        target_os = "ios",
        target_os = "macos",
        target_os = "android",
        target_os = "windows"
    )))]
    use fallback::*;
    #[cfg(target_os = "windows")]
    use windows_impl::*;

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
                "user.crypto.biometric",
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
                    "user.crypto.biometric",
                    "Biometric authentication failed",
                    e,
                );
                false
            }
        }
    }
}

// ── Pairing ──────────────────────────────────────────────────────────

#[path = "pairing_crypto.rs"]
mod pairing_crypto;

pub use pairing_crypto::{
    PAIRING_TTL_SECS, PairingError, decrypt_pairing_payload, extract_pairing_payload,
    generate_pairing_payload,
};
