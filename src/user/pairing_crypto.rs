//! Pairing payload generation and decryption.
//!
//! A pairing payload contains everything a new device needs to join an
//! existing identity: the DHT record key and the Veilid keypair, encrypted
//! with a one-time pairing PIN plus the account password. The payload is
//! transported via QR code or deep link URL (`oo://pair?data=<base64url>`).

use crate::config;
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

const PAIRING_VERSION: u8 = 1;
/// How long a pairing payload stays valid (5 minutes).
///
/// Used both for the cryptographic expiry encoded in the binary payload and
/// for the UI countdown timer on the sharing device.
pub use crate::config::pairing::TTL_SECS as PAIRING_TTL_SECS;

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
    #[error("pairing payload malformed (expected {V1_PAYLOAD_LEN} bytes, got {0})", V1_PAYLOAD_LEN = crate::config::pairing::V1_PAYLOAD_LEN)]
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
    let mut material = Vec::with_capacity(b"oo:pair:v1:".len() + password_hash.len() + pin.len());
    material.extend_from_slice(b"oo:pair:v1:");
    material.extend_from_slice(password_hash);
    material.extend_from_slice(pin.as_bytes());
    material
}

fn validate_pairing_pin(pin: &str) -> bool {
    crate::user::validation::validate_pairing_pin(pin)
}

/// V1 binary layout: version(1) + expires(8) + kind(4) + dht(32) + pub(32) + sec(32) = 109 bytes.
/// Raw bytes (no compression, as keys are random and incompressible).
fn encode_plaintext(dht_key: &RecordKey, keypair: &KeyPair, expires_at: u64) -> Vec<u8> {
    let mut raw = Vec::with_capacity(config::pairing::V1_PLAINTEXT_LEN);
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
    if payload.len() != config::pairing::V1_PAYLOAD_LEN {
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
    Ok((
        RecordKey::new(kind, dht_bare),
        KeyPair::new(kind, bare_kp),
        expires_at,
    ))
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
        // Modulo bias: u32::MAX % 900_000 = 767_295, so PINs 100_000..167_294 appear
        // with ~0.015% higher probability. Acceptable given the 5-minute TTL.
        random % 900_000 + 100_000
    };
    let pin_str = format!("{pin:06}");

    let pepper = app_pepper().map_err(to_internal)?;
    let password_hash = hash_password_with_pepper(password)
        .await
        .map_err(to_internal)?;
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
    if base64_payload.len() > config::pairing::MAX_BASE64_PAYLOAD_LEN {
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
    let password_hash = hash_password_with_pepper(password)
        .await
        .map_err(to_internal)?;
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

/// Finds the first occurrence of a URL/token starting with `prefix` in a
/// multi-line text block (e.g. a pasted share message). Returns the token
/// up to the next whitespace boundary.
fn extract_token_from_text<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    text.lines()
        .map(str::trim)
        .filter(|line| line.contains(prefix))
        .find_map(|line| line.split_whitespace().find(|word| word.contains(prefix)))
}

#[must_use]
pub fn extract_pairing_payload(input: &str) -> Option<&str> {
    let input = input.trim();

    // Multi-line paste: extract a known pairing URL from a share message block
    if input.contains('\n') {
        for prefix in [
            "oo://pair?",
            "oo://pair/?",
            "https://oo-app.pages.dev/#p/",
        ] {
            if let Some(token) = extract_token_from_text(input, prefix) {
                return extract_pairing_payload(token);
            }
        }
    }

    input
        .strip_prefix("oo://pair?")
        .or_else(|| input.strip_prefix("oo://pair/?"))
        .and_then(|query| query.split('&').find_map(|part| part.strip_prefix("data=")))
        .map(trim_extracted_payload)
        .or_else(|| {
            let (_, fragment) = input.split_once('#')?;
            fragment.strip_prefix("p/").map(trim_extracted_payload)
        })
        .or_else(|| (!input.contains("://") && !input.contains('\n')).then_some(input))
}
