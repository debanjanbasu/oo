//! Pairing payload generation and decryption.
//!
//! A pairing payload contains everything a new device needs to join an
//! existing identity: the DHT record key and the Veilid keypair, encrypted
//! with a one-time pairing PIN plus the account password. The payload is
//! transported via QR code or deep link URL (`oo://pair?data=<base64url>`).

use crate::helpers::{
    async_utils::now_epoch_secs,
    encryption::{app_pepper, crypto_system, hash_password_with_pepper},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use thiserror::Error;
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

#[derive(Debug, Error)]
pub enum PairingError {
    #[error("pairing PIN must be exactly 6 digits")]
    InvalidPin,
    #[error("pairing payload too large")]
    PayloadTooLarge,
    #[error("invalid base64url payload")]
    InvalidBase64Payload(#[source] base64::DecodeError),
    #[error("payload too short")]
    PayloadTooShort,
    #[error("incorrect pairing PIN or account password")]
    InvalidCredentials,
    #[error("pairing code expired")]
    Expired,
    #[error("pairing payload is empty")]
    EmptyPayload,
    #[error("unsupported pairing payload version {0}")]
    UnsupportedVersion(u8),
    #[error("pairing payload malformed (expected 108 bytes, got {0})")]
    MalformedPayload(usize),
    #[error("pairing payload contains invalid bytes")]
    InvalidPayloadBytes,
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

fn to_internal<E>(error: E) -> PairingError
where
    E: Into<anyhow::Error>,
{
    PairingError::Internal(error.into())
}

fn pairing_key_material(password_hash: &[u8], pin: &str) -> Vec<u8> {
    let mut material = Vec::with_capacity(b"oo:pair:v4:".len() + password_hash.len() + pin.len());
    material.extend_from_slice(b"oo:pair:v4:");
    material.extend_from_slice(password_hash);
    material.extend_from_slice(pin.as_bytes());
    material
}

fn validate_pairing_pin(pin: &str) -> bool {
    pin.len() == PAIRING_PIN_LEN && pin.bytes().all(|byte| byte.is_ascii_digit())
}

/// V4 binary layout: version(1) + expires(8) + kind(4) + dht(32) + pub(32) + sec(32) = 109 bytes.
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

fn decode_plaintext(data: &[u8]) -> Result<(RecordKey, KeyPair, u64), PairingError> {
    let Some((&version, payload)) = data.split_first() else {
        return Err(PairingError::EmptyPayload);
    };
    if version != PAIRING_VERSION {
        return Err(PairingError::UnsupportedVersion(version));
    }
    if payload.len() != 108 {
        return Err(PairingError::MalformedPayload(payload.len()));
    }

    let expires_at = u64::from_le_bytes(
        payload[0..8]
            .try_into()
            .map_err(|_| PairingError::InvalidPayloadBytes)?,
    );
    let kind = CryptoKind::new(
        payload[8..12]
            .try_into()
            .map_err(|_| PairingError::InvalidPayloadBytes)?,
    );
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
) -> Result<(String, String), PairingError> {
    crypto_system!(crypto);

    let pin: u32 = {
        let nonce_bytes = crypto.random_nonce().bytes();
        let random = u32::from_le_bytes([
            nonce_bytes[0],
            nonce_bytes[1],
            nonce_bytes[2],
            nonce_bytes[3],
        ]);
        random % 900_000 + 100_000
    };
    let pin_str = format!("{pin:06}");

    let pepper = app_pepper().map_err(to_internal)?;
    let password_hash = hash_password_with_pepper(password).await.map_err(to_internal)?;
    let mut material = pairing_key_material(password_hash.as_bytes(), &pin_str);
    let pin_secret = crypto
        .derive_shared_secret(&material, pepper)
        .map_err(to_internal)?;
    material.fill(0);

    let expires_at = now_epoch_secs().saturating_add(PAIRING_TTL_SECS);
    let mut plaintext = encode_plaintext(dht_key, keypair, expires_at);

    let nonce = crypto.random_nonce();
    let ciphertext = crypto
        .encrypt_aead(&plaintext, &nonce, &pin_secret, None)
        .map_err(to_internal)?;
    plaintext.fill(0);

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
) -> Result<(RecordKey, KeyPair), PairingError> {
    if !validate_pairing_pin(pin) {
        return Err(PairingError::InvalidPin);
    }

    // Pairing payload is 109 bytes plaintext + 24 nonce + 16 AEAD tag = ~149 bytes binary
    // Base64 expands ~33%, so ~200 chars. 1024 is generous.
    if base64_payload.len() > 1024 {
        return Err(PairingError::PayloadTooLarge);
    }
    let data = URL_SAFE_NO_PAD
        .decode(base64_payload)
        .map_err(PairingError::InvalidBase64Payload)?;

    crypto_system!(crypto);
    let nonce_len = crypto.nonce_length();
    if data.len() < nonce_len {
        return Err(PairingError::PayloadTooShort);
    }
    let nonce = Nonce::new(&data[..nonce_len]);

    let pepper = app_pepper().map_err(to_internal)?;
    let password_hash = hash_password_with_pepper(password).await.map_err(to_internal)?;
    let mut material = pairing_key_material(password_hash.as_bytes(), pin);
    let pin_secret = crypto
        .derive_shared_secret(&material, pepper)
        .map_err(to_internal)?;
    material.fill(0);
    let mut plaintext = crypto
        .decrypt_aead(&data[nonce_len..], &nonce, &pin_secret, None)
        .map_err(|_| PairingError::InvalidCredentials)?;

    let (dht_key, keypair, expires_at) = decode_plaintext(&plaintext)?;
    plaintext.fill(0);
    if now_epoch_secs() > expires_at {
        return Err(PairingError::Expired);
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
        .and_then(|query| query.split('&').find_map(|part| part.strip_prefix("data=")))
        .map(trim_extracted_payload)
        .or_else(|| {
            let (_, fragment) = input.split_once('#')?;
            fragment.strip_prefix("p/").map(trim_extracted_payload)
        })
        .or_else(|| (!input.contains("://")).then_some(input))
}

#[must_use]
pub fn parse_pairing_url(url: &str) -> Option<&str> {
    extract_pairing_payload(url)
}

#[cfg(test)]
mod tests {
    use super::*;
    use veilid_core::{
        BareKeyPair, BareOpaqueRecordKey, BarePublicKey, BareRecordKey, BareSecretKey,
        VALID_CRYPTO_KINDS,
    };

    fn sample_pairing_payload() -> Vec<u8> {
        let kind = VALID_CRYPTO_KINDS[0];
        let dht_key = RecordKey::new(
            kind,
            BareRecordKey::new(BareOpaqueRecordKey::new(&[0x11; 32]), None),
        );
        let keypair = KeyPair::new(
            kind,
            BareKeyPair::new(BarePublicKey::new(&[0x22; 32]), BareSecretKey::new(&[0x33; 32])),
        );
        encode_plaintext(&dht_key, &keypair, 1_700_000_000)
    }

    #[test]
    fn decode_plaintext_accepts_current_version_payload() -> Result<(), PairingError> {
        let payload = sample_pairing_payload();
        let (dht_key, keypair, expires_at) = decode_plaintext(&payload)?;
        assert_eq!(encode_plaintext(&dht_key, &keypair, expires_at), payload);
        Ok(())
    }

    #[test]
    fn decode_plaintext_rejects_v3_payload() {
        let mut payload = sample_pairing_payload();
        payload[0] = 3;

        let result = decode_plaintext(&payload);
        assert!(result.is_err());
        assert!(matches!(result, Err(PairingError::UnsupportedVersion(3))));
    }

    #[test]
    fn decode_plaintext_rejects_v2_compressed_payload() -> anyhow::Result<()> {
        let payload = sample_pairing_payload();
        let mut v2_payload = vec![2u8];
        v2_payload.extend(zstd::encode_all(&payload[1..], 0)?);

        let result = decode_plaintext(&v2_payload);
        assert!(result.is_err());
        assert!(matches!(result, Err(PairingError::UnsupportedVersion(2))));
        Ok(())
    }

    #[tokio::test]
    async fn decrypt_pairing_payload_rejects_invalid_pin_before_decode() {
        let err = decrypt_pairing_payload("not-a-payload", "12345", "Passw0rd!")
            .await
            .expect_err("invalid pin should fail fast");
        assert!(matches!(err, PairingError::InvalidPin));
    }

    #[tokio::test]
    async fn decrypt_pairing_payload_rejects_oversized_payload() {
        let oversized = "a".repeat(1025);
        let err = decrypt_pairing_payload(&oversized, "123456", "Passw0rd!")
            .await
            .expect_err("oversized payload should fail");
        assert!(matches!(err, PairingError::PayloadTooLarge));
    }
}
