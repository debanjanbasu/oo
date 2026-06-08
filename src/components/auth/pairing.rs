//! Device pairing UI.
//!
//! - **Share** (logged in): generates a QR code + pairing PIN.
//! - **Pair** (not logged in): scan/paste data, enter PIN + password.

#[path = "pairing/pair_mode.rs"]
mod pair_mode;
#[path = "pairing/share_mode.rs"]
mod share_mode;
use crate::{
    USER,
    components::auth::LatestAttemptController,
    components::shared::{CenteredPage, OrDividerLink},
    platform::{
        qr::ShareableQrData,
        share_urls::{pairing_deep_link, pairing_share_url},
    },
    user::{
        self, NewDeviceLoginError, clear_pending_admission_effects,
        crypto::{
            PairingError, decrypt_pairing_payload, extract_pairing_payload,
            generate_pairing_payload,
        },
        sync_models::SyncAppState,
    },
    veilid::core::parse_record_key,
};
use anyhow::{Context, Result, anyhow};
use dioxus::prelude::{ReadableExt, *};
use std::borrow::Cow;

fn reset_pair_state(
    mut scan_error: Signal<Option<Cow<'static, str>>>,
    mut pair_error: Signal<Option<Cow<'static, str>>>,
    mut cooldown_remaining: Signal<u64>,
    pair_attempt: LatestAttemptController,
) {
    if scan_error.peek().is_some() {
        scan_error.set(None);
    }
    if pair_error.peek().is_some() {
        pair_error.set(None);
    }
    if *cooldown_remaining.peek() > 0 {
        cooldown_remaining.set(0);
    }
    if pair_attempt.is_busy() {
        pair_attempt.reset(clear_pending_admission_effects);
    }
}

fn pair_attempt_matches_current(
    attempt: &PairAttempt,
    payload: &str,
    pin: &str,
    password: &str,
    remember_me: bool,
) -> bool {
    attempt.payload == payload
        && attempt.pin == pin
        && attempt.password == password
        && attempt.remember_me == remember_me
}

/// Pairing page shown in the auth flow for new-device login,
/// or from the account page on an existing device.
#[component]
pub fn Pairing() -> Element {
    let is_logged_in = use_memo(move || USER.read().is_some());

    rsx! {
        if is_logged_in() {
            div { class: "w-full min-h-[calc(100dvh-4rem-env(safe-area-inset-top))] grid place-items-center px-4",
                PairingFields { is_logged_in: true }
            }
        } else {
            CenteredPage {
                PairingFields { is_logged_in: false }
            }
        }
    }
}

#[component]
fn PairingFields(is_logged_in: bool) -> Element {
    rsx! {
        fieldset {
            class: "fieldset w-full max-w-xs mx-auto gap-2",
            if is_logged_in {
                share_mode::ShareModeSection {}
            } else {
                pair_mode::PairModeSection {}
            }
            if is_logged_in {
                OrDividerLink { href: "/account", label: "Back to account" }
            } else {
                OrDividerLink { href: "/", label: "Back to login" }
            }
        }
    }
}

/// Generated pairing payload ready to share with the other device.
#[derive(Clone)]
pub(super) struct PairingShare {
    pub(super) qr: ShareableQrData,
    pub(super) pin: String,
    pub(super) deep_link: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PairAttempt {
    pub(super) payload: String,
    pub(super) pin: String,
    pub(super) password: String,
    pub(super) remember_me: bool,
}

impl PairAttempt {
    pub(super) const fn new(
        payload: String,
        pin: String,
        password: String,
        remember_me: bool,
    ) -> Self {
        Self {
            payload,
            pin,
            password,
            remember_me,
        }
    }
}

pub(super) struct PreparedPairing {
    pub(super) user: user::User,
    pub(super) dht_key: veilid_core::RecordKey,
    pub(super) app_state: SyncAppState,
}

pub(super) enum ShareGenerationResult {
    WrongPassword,
    NotOnboarded,
    Ready(PairingShare),
}

#[derive(Debug, thiserror::Error)]
pub(super) enum PairDeviceError {
    #[error(transparent)]
    Pairing(#[from] PairingError),
    #[error(transparent)]
    DeviceLogin(#[from] NewDeviceLoginError),
}

impl PairDeviceError {
    pub(super) const fn cooldown_remaining_secs(&self) -> Option<u64> {
        match self {
            Self::Pairing(PairingError::Cooldown { remaining_secs, .. }) => Some(*remaining_secs),
            _ => None,
        }
    }
}

pub(super) fn normalize_pairing_input(input: &str) -> String {
    extract_pairing_payload(input)
        .unwrap_or(Cow::Borrowed(input))
        .into_owned()
}

pub(super) async fn generate_share(password: &str) -> Result<ShareGenerationResult> {
    let (dht_key, keypair, username) = {
        let user_guard = USER.read();
        let current_user = user_guard.as_ref().context("Not logged in")?;
        let dht_key_str = current_user.dht_key();
        if dht_key_str.is_empty() {
            return Ok(ShareGenerationResult::NotOnboarded);
        }
        let dht_key = parse_record_key(dht_key_str).map_err(|_| anyhow!("Invalid DHT key"))?;
        let keypair = current_user
            .runtime
            .keypair
            .as_ref()
            .context("Keypair not decrypted")?
            .clone();
        (dht_key, keypair, current_user.username().to_owned())
    };

    if !user::verify_password(&username, password).await? {
        return Ok(ShareGenerationResult::WrongPassword);
    }

    let (payload, pin) = generate_pairing_payload(&dht_key, &keypair, password).await?;
    let deep_link = pairing_deep_link(&payload);
    let qr_link = pairing_share_url(&payload);
    let qr = ShareableQrData::generate(&payload, qr_link).await?;

    Ok(ShareGenerationResult::Ready(PairingShare {
        qr,
        pin,
        deep_link,
    }))
}

pub(super) fn pair_error_message(error: &PairDeviceError) -> Cow<'static, str> {
    match error {
        PairDeviceError::Pairing(PairingError::Expired) => {
            "This pairing code has expired. Generate a new one and try again.".into()
        }
        PairDeviceError::Pairing(PairingError::InvalidCredentials) => {
            "Incorrect pairing PIN or account password.".into()
        }
        PairDeviceError::Pairing(PairingError::Cooldown {
            attempts,
            remaining_secs,
        }) => format!(
            "Too many failed pairing attempts ({attempts}). Wait {remaining_secs}s before trying again."
        )
        .into(),
        PairDeviceError::Pairing(
            PairingError::InvalidBase64Payload(_)
            | PairingError::PayloadTooShort
            | PairingError::EmptyPayload
            | PairingError::UnsupportedVersion(_)
            | PairingError::MalformedPayload(_)
            | PairingError::InvalidPayloadBytes
            | PairingError::PayloadTooLarge,
        ) => "Invalid pairing data. Re-scan or paste a fresh pairing code.".into(),
        PairDeviceError::Pairing(PairingError::InvalidPin) => {
            "PIN must be exactly 6 digits.".into()
        }
        PairDeviceError::Pairing(PairingError::Internal(_))
        | PairDeviceError::DeviceLogin(NewDeviceLoginError::Internal(_)) => {
            "Unable to pair with that data right now. Please verify the details and try again."
                .into()
        }
        PairDeviceError::DeviceLogin(NewDeviceLoginError::ConflictingLocalUser(username)) => {
            format!(
                "This device already has a different local account named '{username}'. Remove that local account from Settings → Account, then try pairing again."
            )
            .into()
        }
    }
}

pub(super) async fn pair_device(
    attempt: &PairAttempt,
) -> std::result::Result<PreparedPairing, PairDeviceError> {
    let (dht_key, keypair) =
        decrypt_pairing_payload(&attempt.payload, &attempt.pin, &attempt.password).await?;
    let (user, dht_key, app_state) =
        user::new_device_login(dht_key, keypair, &attempt.password).await?;
    Ok(PreparedPairing {
        user,
        dht_key,
        app_state,
    })
}
