use crate::{
    helpers::{
        qr::ShareableQrData,
        share::{self, pairing_share_url},
    },
    user,
    user::crypto::{
        admit_user, decrypt_pairing_payload, extract_pairing_payload, generate_pairing_payload,
        parse_pairing_url,
    },
    veilid::core::parse_record_key,
    USER,
};
use anyhow::{Context, Result, anyhow};
use dioxus::prelude::ReadableExt;

/// Generated pairing payload ready to share with the other device.
#[derive(Clone)]
pub(super) struct PairingShare {
    pub qr: ShareableQrData,
    pub pin: String,
    pub payload: String,
    pub deep_link: String,
    pub landing_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PairAttempt {
    pub payload: String,
    pub pin: String,
    pub password: String,
}

impl PairAttempt {
    pub(super) const fn new(payload: String, pin: String, password: String) -> Self {
        Self {
            payload,
            pin,
            password,
        }
    }
}

pub(super) enum ShareGenerationResult {
    WrongPassword,
    Ready(PairingShare),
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
    let deep_link = share::pairing_deep_link(&payload);
    let landing_url = pairing_share_url(&payload);
    let qr = ShareableQrData::generate(&payload, landing_url.clone()).await?;

    Ok(ShareGenerationResult::Ready(PairingShare {
        qr,
        pin,
        payload,
        deep_link,
        landing_url,
    }))
}

pub(super) async fn pair_device(attempt: &PairAttempt) -> Result<()> {
    let payload_data = extract_pairing_payload(&attempt.payload).unwrap_or(&attempt.payload);
    let (dht_key, keypair) =
        decrypt_pairing_payload(payload_data, &attempt.pin, &attempt.password).await?;
    let user = user::new_device_login(dht_key, keypair, &attempt.password, true).await?;
    admit_user(user).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_auto_generate_share_for_first_valid_password() {
        assert!(should_auto_generate_share(
            true,
            "Passw0rd!",
            false,
            false,
            None,
        ));
    }

    #[test]
    fn should_not_auto_generate_share_for_duplicate_password() {
        assert!(!should_auto_generate_share(
            true,
            "Passw0rd!",
            false,
            false,
            Some("Passw0rd!"),
        ));
    }

    #[test]
    fn should_auto_pair_for_new_valid_attempt() {
        let attempt = PairAttempt::new(
            "payload".to_string(),
            "123456".to_string(),
            "Passw0rd!".to_string(),
        );
        assert!(should_auto_pair(true, false, None, &attempt));
    }

    #[test]
    fn should_not_auto_pair_for_duplicate_attempt() {
        let attempt = PairAttempt::new(
            "payload".to_string(),
            "123456".to_string(),
            "Passw0rd!".to_string(),
        );
        assert!(!should_auto_pair(true, false, Some(&attempt), &attempt));
    }

    #[test]
    fn normalize_pairing_input_extracts_deep_link_payload() {
        let input = "oo://pair?data=abc123";
        assert_eq!(normalize_pairing_input(input), "abc123");
    }

    #[test]
    fn normalize_pairing_input_returns_raw_payload() {
        assert_eq!(normalize_pairing_input("abc123"), "abc123");
    }
}
