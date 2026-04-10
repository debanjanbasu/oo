//! User-domain crypto helpers: session admission, biometrics, and device pairing.

// ── Session admission ────────────────────────────────────────────────

mod session_admission {
    use std::sync::Arc;

    use crate::{
        CONVERSATION_META, LAST_ACTIVE_ROUTE, NAV_BAR_ITEMS, NETWORK_STATUS, PENDING_USER, USER,
        chat::{manager::cancel_all_watches, signal as peer_signal},
        helpers::{
            session,
            sync::{
                sync_status::{SYNC_STATUS, SyncPhase},
                upgrade_status::clear_upgrade_status,
            },
        },
        sync::queue::get_sync_queue,
        user::crypto::biometric,
        user::{self, User, session_crypto::set_session_crypto},
    };
    use dioxus::prelude::*;

    /// Attempts biometric verification if enabled and available.
    /// Returns `true` (user verified) or `false` (needs PIN gate).
    /// Users without security fields or still onboarding skip second-factor entirely.
    async fn try_biometric(user: &User) -> bool {
        let has_pin = user.has_pin();
        let has_bio = user.biometrics_enabled();

        if (!has_pin && !has_bio) || user.needs_onboarding() {
            return true;
        }

        if !has_bio || !biometric::can_check() {
            return false;
        }
        biometric::authenticate_async("Verify your identity").await
    }

    /// Routes a credential-verified user through second-factor (biometric or PIN gate).
    /// Also triggers processing of any pending sync operations.
    pub async fn admit_user(user: User) {
        if try_biometric(&user).await {
            finalize_admission(user);
        } else {
            // Entering PIN gate is a session transition; invalidate stale tasks.
            session::advance_epoch();
            PENDING_USER.with_mut(|p| *p = Some(user));
        }
    }

    /// Completes admission after second-factor verification (biometric or PIN).
    ///
    /// Called by `admit_user` on biometric success and by `PinGate` after PIN
    /// verification. Advances the session epoch, installs session crypto (deferred
    /// from `do_login` until second-factor passes), sets the `USER` signal,
    /// clears `PENDING_USER`, and triggers the sync queue.
    pub fn finalize_admission(user: User) {
        session::advance_epoch();

        // Install session crypto now that second-factor is complete.
        if let (Some(keypair), Some(secret)) = (&user.runtime.keypair, &user.runtime.dht_secret) {
            set_session_crypto(user.username(), keypair.clone(), secret.clone());
        }

        PENDING_USER.with_mut(|p| *p = None);
        USER.with_mut(|state| *state = Some(user));

        let should_sync = {
            let status = NETWORK_STATUS.peek();
            status.is_attached && status.public_internet_ready
        };
        if should_sync {
            get_sync_queue().notify_enqueue();
        }
    }

    /// Clears all global UI signals, returning the previous user's username (if any).
    ///
    /// Call this **after** async cleanup so the scope that spawned the work
    /// stays mounted until the cleanup finishes.
    fn clear_signals() -> Option<Arc<str>> {
        session::advance_epoch();

        let username = USER.with_mut(Option::take).as_ref().map(User::username_arc);
        PENDING_USER.with_mut(|p| *p = None);
        NAV_BAR_ITEMS.write().clear();
        *LAST_ACTIVE_ROUTE.write() = String::new();
        CONVERSATION_META.write().clear();
        *SYNC_STATUS.write() = SyncPhase::default();
        clear_upgrade_status();
        username
    }

    /// Extracts the username from whichever auth signal is populated.
    fn active_username() -> Option<Arc<str>> {
        if let Some(u) = USER.read().as_ref() {
            return Some(u.username_arc());
        }
        PENDING_USER.read().as_ref().map(User::username_arc)
    }

    /// Extracts both username and account ID from whichever auth signal is populated.
    fn active_identity() -> (Option<Arc<str>>, Option<Arc<str>>) {
        if let Some(u) = USER.read().as_ref() {
            return (Some(u.username_arc()), Some(u.account_id_arc()));
        }
        if let Some(u) = PENDING_USER.read().as_ref() {
            return (Some(u.username_arc()), Some(u.account_id_arc()));
        }
        (None, None)
    }

    /// Logs out the current user: cancels DHT watches, releases routes,
    /// removes the remembered session, then clears all global signals.
    /// Bug #13: reads both `USER` and `PENDING_USER` so logout works from PIN gate.
    pub async fn log_out() {
        let username = active_username();
        cancel_all_watches().await;
        peer_signal::release_local_route().await;
        peer_signal::clear_route_cache().await;
        if let Some(ref name) = username {
            user::logout(name).await;
        }
        clear_signals();
    }

    /// Permanently deletes the current user's account and all local data.
    /// Cancels DHT watches, deletes all local data, then clears global signals.
    pub async fn delete_current_account() {
        let (username, account_id) = active_identity();
        cancel_all_watches().await;
        if let (Some(ref name), Some(ref aid)) = (username, account_id) {
            user::delete_account(name, aid).await;
        }
        clear_signals();
    }
}

pub use session_admission::{admit_user, delete_current_account, finalize_admission, log_out};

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
    #[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "android")))]
    use crate::helpers::ffi_boundary::parse_ffi_bool;
    #[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
    use crate::helpers::ffi_boundary::parse_ffi_bool_result;
    use crate::helpers::spawn_blocking;
    use crate::helpers::sync::background_errors::report_nonfatal;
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
    generate_pairing_payload, parse_pairing_url,
};
