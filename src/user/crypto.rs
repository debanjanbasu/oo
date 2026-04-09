//! User-domain crypto helpers: session admission, biometrics, and device pairing.

// ── Session admission ────────────────────────────────────────────────

mod session_admission {
    use std::sync::Arc;

    use crate::{
        chat::{manager::cancel_all_watches, signal as peer_signal},
        helpers::{
            session,
            sync::{sync_status::{SyncPhase, SYNC_STATUS}, upgrade_status::clear_upgrade_status},
        },
        user::{self, User, session_crypto::set_session_crypto},
        sync::queue::get_sync_queue,
        user::crypto::biometric,
        CONVERSATION_META, LAST_ACTIVE_ROUTE, NAV_BAR_ITEMS, NETWORK_STATUS,
        PENDING_USER, USER,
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
            let status = NETWORK_STATUS.read();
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

        let username = USER
            .with_mut(Option::take)
            .as_ref()
            .map(User::username_arc);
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
        PENDING_USER
            .read()
            .as_ref()
            .map(User::username_arc)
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

pub use session_admission::{admit_user, finalize_admission, log_out, delete_current_account};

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

mod pairing_crypto {
    //! Pairing payload generation and decryption.
    //!
    //! A pairing payload contains everything a new device needs to join an
    //! existing identity: the DHT record key and the Veilid keypair, encrypted
    //! with a one-time pairing PIN plus the account password. The payload is
    //! transported via QR code or deep link URL (`oo://pair?data=<base64url>`).

    use std::borrow::Cow;

    use crate::helpers::{
        async_utils::now_epoch_secs,
        encryption::{app_pepper, crypto_system, hash_password_with_pepper},
    };
    use anyhow::{Context, Result, bail};
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use veilid_core::{
        BareKeyPair, BareOpaqueRecordKey, BarePublicKey, BareRecordKey, BareSecretKey, CryptoKind,
        KeyPair, Nonce, RecordKey,
    };

    const PAIRING_VERSION: u8 = 4;
    const PAIRING_PIN_LEN: usize = 6;
    /// How long a pairing payload stays valid (5 minutes).
    ///
    /// Used both for the cryptographic expiry encoded in the binary payload and
    /// for the UI countdown timer on the sharing device.
    pub const PAIRING_TTL_SECS: u64 = 300;

    fn pairing_key_material(password_hash: &[u8], pin: &str) -> Vec<u8> {
        let mut material = Vec::with_capacity(b"oo:pair:v4:".len() + password_hash.len() + pin.len());
        material.extend_from_slice(b"oo:pair:v4:");
        material.extend_from_slice(password_hash);
        material.extend_from_slice(pin.as_bytes());
        material
    }

    fn validate_pairing_pin(pin: &str) -> bool {
        pin.len() == PAIRING_PIN_LEN && pin.bytes().all(|b| b.is_ascii_digit())
    }

    /// V3 binary layout: version(1) + expires(8) + kind(4) + dht(32) + pub(32) + sec(32) = 109 bytes.
    /// Raw bytes (no compression, as keys are random and incompressible).
    fn encode_plaintext(dht_key: &RecordKey, keypair: &KeyPair, expires_at: u64) -> Vec<u8> {
        let mut raw = Vec::with_capacity(109);
        raw.push(PAIRING_VERSION);
        raw.extend_from_slice(&expires_at.to_le_bytes());
        raw.extend_from_slice(dht_key.kind().bytes());
        raw.extend_from_slice(&dht_key.ref_value().key().bytes());
        raw.extend_from_slice(&keypair.ref_value().key().bytes());
        raw.extend_from_slice(&keypair.ref_value().secret().bytes());
        raw
    }

    fn decode_plaintext(data: &[u8]) -> Result<(RecordKey, KeyPair, u64)> {
        // Check version byte first, then decide on compression
        let version = *data.first().context("pairing payload is empty")?;
        if version != 2 && version != 3 && version != PAIRING_VERSION {
            bail!("unsupported pairing payload version {version}");
        }
        // v2 was always zstd-compressed after the version byte; v3+ is raw
        let payload: Cow<'_, [u8]> = if version == 2 {
            Cow::Owned(zstd::decode_all(&data[1..])?)
        } else {
            Cow::Borrowed(&data[1..])
        };
        if payload.len() != 108 {
            bail!(
                "pairing payload malformed (expected 108 bytes, got {})",
                payload.len()
            );
        }
        let expires_at = u64::from_le_bytes(payload[0..8].try_into()?);
        let kind = CryptoKind::new(payload[8..12].try_into()?);
        let dht_bare = BareRecordKey::new(BareOpaqueRecordKey::new(&payload[12..44]), None);
        let bare_kp = BareKeyPair::new(
            BarePublicKey::new(&payload[44..76]),
            BareSecretKey::new(&payload[76..108]),
        );
        Ok((RecordKey::new(kind, dht_bare), KeyPair::new(kind, bare_kp), expires_at))
    }

    /// Generates an encrypted pairing payload from the user's identity.
    ///
    /// The payload is encrypted with a one-time PIN (displayed to the user on the
    /// old device) plus the account password. Returns `(base64url_payload, pairing_pin)`.
    pub async fn generate_pairing_payload(
        dht_key: &RecordKey,
        keypair: &KeyPair,
        password: &str,
    ) -> Result<(String, String)> {
        crypto_system!(crypto);

        // Generate a random 6-digit pairing PIN
        let pin: u32 = {
            let nonce_bytes = crypto.random_nonce().bytes();
            let n = u32::from_le_bytes([nonce_bytes[0], nonce_bytes[1], nonce_bytes[2], nonce_bytes[3]]);
            n % 900_000 + 100_000
        };
        let pin_str = format!("{pin:0>6}");

        // Derive encryption key from Argon2-hashed password + pairing PIN.
        let pepper = app_pepper()?;
        let password_hash = hash_password_with_pepper(password).await?;
        let mut material = pairing_key_material(password_hash.as_bytes(), &pin_str);
        let pin_secret = crypto.derive_shared_secret(&material, pepper)?;
        material.fill(0);

        // Build plaintext with metadata (version + expiry + lengths + fields).
        let expires_at = now_epoch_secs().saturating_add(PAIRING_TTL_SECS);
        let mut plaintext = encode_plaintext(dht_key, keypair, expires_at);

        // Encrypt
        let nonce = crypto.random_nonce();
        let ciphertext = crypto.encrypt_aead(&plaintext, &nonce, &pin_secret, None)?;
        plaintext.fill(0);

        // Encode: nonce + ciphertext → base64url
        let nonce_bytes = nonce.bytes();
        let mut payload = Vec::with_capacity(nonce_bytes.len() + ciphertext.len());
        payload.extend_from_slice(&nonce_bytes);
        payload.extend(ciphertext);

        Ok((URL_SAFE_NO_PAD.encode(&payload), pin_str))
    }

    /// Decrypts a pairing payload using the provided PIN.
    /// Returns `(RecordKey, KeyPair)` on success.
    pub async fn decrypt_pairing_payload(
        base64_payload: &str,
        pin: &str,
        password: &str,
    ) -> Result<(RecordKey, KeyPair)> {
        if !validate_pairing_pin(pin) {
            bail!("pairing PIN must be exactly 6 digits");
        }

        // Pairing payload is 109 bytes plaintext + 24 nonce + 16 AEAD tag = ~149 bytes binary
        // Base64 expands ~33%, so ~200 chars. 1024 is generous.
        if base64_payload.len() > 1024 {
            bail!("pairing payload too large");
        }
        let data = URL_SAFE_NO_PAD
            .decode(base64_payload)
            .context("invalid base64url payload")?;

        crypto_system!(crypto);
        let nonce_len = crypto.nonce_length();
        if data.len() < nonce_len {
            bail!("payload too short");
        }
        let nonce = Nonce::new(&data[..nonce_len]);

        let pepper = app_pepper()?;
        let password_hash = hash_password_with_pepper(password).await?;
        let mut material = pairing_key_material(password_hash.as_bytes(), pin);
        let pin_secret = crypto.derive_shared_secret(&material, pepper)?;
        material.fill(0);
        let mut plaintext = crypto
            .decrypt_aead(&data[nonce_len..], &nonce, &pin_secret, None)
            .map_err(|_| anyhow::anyhow!("incorrect pairing PIN or account password"))?;

        let (dht_key, keypair, expires_at) = decode_plaintext(&plaintext)?;
        plaintext.fill(0);
        if now_epoch_secs() > expires_at {
            bail!("pairing code expired");
        }

        Ok((dht_key, keypair))
    }

    /// Extracts the base64 payload from a pairing URL.
    ///
    /// Accepts both `oo://pair?data=...` deep links and
    /// `https://oo-app.pages.dev/#p/...` landing page URLs.
    fn trim_extracted_payload(payload: &str) -> &str {
        payload.split(['?', '&']).next().unwrap_or(payload)
    }

    #[must_use]
    pub fn extract_pairing_payload(input: &str) -> Option<&str> {
        input
            .strip_prefix("oo://pair?")
            .or_else(|| input.strip_prefix("oo://pair/?"))
            .and_then(|query| query.split('&').find_map(|p| p.strip_prefix("data=")))
            .map(trim_extracted_payload)
            .or_else(|| {
                let (_, fragment) = input.split_once('#')?;
                fragment.strip_prefix("p/").map(trim_extracted_payload)
            })
            .or_else(|| (!input.contains("://")).then_some(input))
    }

    pub fn parse_pairing_url(url: &str) -> Option<&str> {
        extract_pairing_payload(url)
    }
}

pub use pairing_crypto::{
    decrypt_pairing_payload, extract_pairing_payload, generate_pairing_payload,
    parse_pairing_url, PAIRING_TTL_SECS,
};
