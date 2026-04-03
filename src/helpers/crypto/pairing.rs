//! Pairing payload generation and decryption.
//!
//! A pairing payload contains everything a new device needs to join an
//! existing identity: the DHT record key and the Veilid keypair, encrypted
//! with a one-time pairing PIN plus the account password. The payload is
//! transported via QR code or deep link URL (`oo://pair?data=<base64url>`).

use std::borrow::Cow;

use crate::helpers::{
    async_utils::now_epoch_secs,
    encryption::{app_pepper, crypto_system},
};
use anyhow::{Context, Result, bail};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use veilid_core::{
    BareKeyPair, BareOpaqueRecordKey, BarePublicKey, BareRecordKey, BareSecretKey, CryptoKind,
    KeyPair, Nonce, RecordKey,
};

const PAIRING_VERSION: u8 = 3;
const PAIRING_PIN_LEN: usize = 6;
/// How long a pairing payload stays valid (5 minutes).
///
/// Used both for the cryptographic expiry encoded in the binary payload and
/// for the UI countdown timer on the sharing device.
pub const PAIRING_TTL_SECS: u64 = 300;

fn pairing_key_material(password: &str, pin: &str) -> Vec<u8> {
    let mut material = Vec::with_capacity(password.len() + pin.len() + 1);
    material.extend_from_slice(password.as_bytes());
    material.push(0);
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
    if version != 2 && version != PAIRING_VERSION {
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

    // Derive encryption key from account password + pairing PIN.
    let pepper = app_pepper()?;
    let mut material = pairing_key_material(password, &pin_str);
    let pin_secret = crypto.derive_shared_secret(&material, pepper)?;
    material.fill(0);

    // Build plaintext with metadata (version + expiry + lengths + fields).
    let expires_at = now_epoch_secs().saturating_add(PAIRING_TTL_SECS);
    let plaintext = encode_plaintext(dht_key, keypair, expires_at);

    // Encrypt
    let nonce = crypto.random_nonce();
    let ciphertext = crypto.encrypt_aead(&plaintext, &nonce, &pin_secret, None)?;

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
    let mut material = pairing_key_material(password, pin);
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
