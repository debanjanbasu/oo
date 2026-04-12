use std::borrow::Cow;

use crate::{
    USER,
    platform::{
        qr::ShareableQrData,
        share_urls::{pairing_deep_link, pairing_share_url},
    },
    user,
    user::crypto::{
        PairingError, admit_user, decrypt_pairing_payload, extract_pairing_payload,
        generate_pairing_payload, parse_pairing_url,
    },
    veilid::core::parse_record_key,
};
use anyhow::{Context, Result, anyhow};
use dioxus::prelude::ReadableExt;

/// Generated pairing payload ready to share with the other device.
#[derive(Clone)]
pub(super) struct PairingShare {
    pub qr: ShareableQrData,
    pub pin: String,
    pub deep_link: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PairAttempt {
    pub payload: String,
    pub pin: String,
    pub password: String,
    pub remember_me: bool,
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

pub(super) enum ShareGenerationResult {
    WrongPassword,
    Ready(PairingShare),
}

#[derive(Debug, thiserror::Error)]
pub(super) enum PairDeviceError {
    #[error(transparent)]
    Pairing(#[from] PairingError),
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

pub(super) fn should_auto_generate_share(
    is_logged_in: bool,
    password: &str,
    has_share_data: bool,
    is_generating: bool,
    last_attempt: Option<&str>,
) -> bool {
    is_logged_in
        && password.len() >= 8
        && !has_share_data
        && !is_generating
        && last_attempt != Some(password)
}

pub(super) fn should_auto_pair(
    is_valid: bool,
    is_pairing: bool,
    last_attempt: Option<&PairAttempt>,
    current_attempt: &PairAttempt,
) -> bool {
    is_valid && !is_pairing && last_attempt != Some(current_attempt)
}

pub(super) fn normalize_pairing_input(input: &str) -> String {
    parse_pairing_url(input).unwrap_or(input).to_owned()
}

pub(super) async fn generate_share(password: &str) -> Result<ShareGenerationResult> {
    let (dht_key, keypair, username) = {
        let user_guard = USER.read();
        let current_user = user_guard.as_ref().context("Not logged in")?;
        let dht_key_str = current_user.dht_key();
        anyhow::ensure!(
            !dht_key_str.is_empty(),
            "No DHT identity — complete onboarding first"
        );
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
        PairDeviceError::Pairing(PairingError::Internal(_)) | PairDeviceError::Internal(_) => {
            "Unable to pair with that data right now. Please verify the details and try again."
                .into()
        }
    }
}

pub(super) async fn pair_device(attempt: &PairAttempt) -> std::result::Result<(), PairDeviceError> {
    let payload_data = extract_pairing_payload(&attempt.payload).unwrap_or(&attempt.payload);
    let (dht_key, keypair) =
        decrypt_pairing_payload(payload_data, &attempt.pin, &attempt.password).await?;
    let user =
        user::new_device_login(dht_key, keypair, &attempt.password, attempt.remember_me).await?;
    admit_user(user).await;
    Ok(())
}
