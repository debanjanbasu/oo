//! Pairing payload generation and decryption.
//!
//! A pairing payload contains everything a new device needs to join an
//! existing identity: the DHT record key and the Veilid keypair, encrypted
//! with a one-time pairing PIN. The payload is transported via QR code or
//! deep link URL (`oo://pair?data=<base64url>`).

use crate::helpers::encryption::crypto_system;
use anyhow::{Context, Result};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use veilid_core::{KeyPair, Nonce, RecordKey};

/// Generates an encrypted pairing payload from the user's identity.
///
/// The payload is encrypted with a one-time PIN (displayed to the user on the
/// old device). Returns `(base64url_payload, pairing_pin)`.
pub async fn generate_pairing_payload(
    dht_key: &RecordKey,
    keypair: &KeyPair,
) -> Result<(String, String)> {
    crypto_system!(crypto);

    // Generate a random 6-digit pairing PIN
    let pin: u32 = {
        let bytes = crypto.random_nonce();
        let n = u32::from_le_bytes([bytes.bytes()[0], bytes.bytes()[1], bytes.bytes()[2], bytes.bytes()[3]]);
        n % 900_000 + 100_000
    };
    let pin_str = pin.to_string();

    // Derive encryption key from the PIN
    let pepper = crate::helpers::encryption::app_pepper()?;
    let pin_secret = crypto.derive_shared_secret(pin_str.as_bytes(), pepper)?;

    // Build plaintext: dht_key_str + "\n" + keypair_str
    let mut plaintext = dht_key.to_string().into_bytes();
    plaintext.push(b'\n');
    plaintext.extend_from_slice(keypair.to_string().as_bytes());

    // Encrypt
    let nonce = crypto.random_nonce();
    crypto.encrypt_in_place_aead(&mut plaintext, &nonce, &pin_secret, None)?;

    // Encode: nonce + ciphertext → base64url
    let mut payload = Vec::with_capacity(nonce.bytes().len() + plaintext.len());
    payload.extend_from_slice(nonce.bytes());
    payload.extend_from_slice(&plaintext);

    Ok((URL_SAFE_NO_PAD.encode(&payload), pin_str))
}

/// Decrypts a pairing payload using the provided PIN.
/// Returns `(RecordKey, KeyPair)` on success.
pub async fn decrypt_pairing_payload(
    base64_payload: &str,
    pin: &str,
) -> Result<(RecordKey, KeyPair)> {
    let data = URL_SAFE_NO_PAD
        .decode(base64_payload)
        .context("invalid base64url payload")?;

    let nonce_len = Nonce::default().bytes().len();
    if data.len() < nonce_len {
        anyhow::bail!("payload too short");
    }
    let nonce = Nonce::new(&data[..nonce_len]);
    let mut ciphertext = data[nonce_len..].to_vec();

    crypto_system!(crypto);

    let pepper = crate::helpers::encryption::app_pepper()?;
    let pin_secret = crypto.derive_shared_secret(pin.as_bytes(), pepper)?;
    crypto
        .decrypt_in_place_aead(&mut ciphertext, &nonce, &pin_secret, None)
        .map_err(|_| anyhow::anyhow!("incorrect pairing PIN"))?;

    let plaintext = std::str::from_utf8(&ciphertext).context("invalid UTF-8 in payload")?;
    let mut parts = plaintext.splitn(2, '\n');
    let dht_key_str = parts.next().context("missing DHT key")?;
    let keypair_str = parts.next().context("missing keypair")?;

    let dht_key = RecordKey::from_str(dht_key_str)?;
    let keypair = KeyPair::from_str(keypair_str)?;

    Ok((dht_key, keypair))
}

/// Extracts the base64 payload from an `oo://pair?data=...` URL.
pub fn parse_pairing_url(url: &str) -> Option<&str> {
    url.strip_prefix("oo://pair?data=")
        .or_else(|| url.strip_prefix("oo://pair/?data="))
}

use std::str::FromStr;
