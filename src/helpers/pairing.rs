//! Pairing payload generation and decryption.
//!
//! A pairing payload contains everything a new device needs to join an
//! existing identity: the DHT record key and the Veilid keypair, encrypted
//! with a one-time pairing PIN plus the account password. The payload is
//! transported via QR code or deep link URL (`oo://pair?data=<base64url>`).

use crate::helpers::encryption::crypto_system;
use anyhow::{Context, Result, bail};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use std::str::{self, FromStr};
use veilid_core::{
    BareKeyPair, BareOpaqueRecordKey, BarePublicKey, BareRecordKey, BareSecretKey, CryptoKind,
    KeyPair, Nonce, RecordKey,
};

const PAIRING_VERSION: u8 = 2;
const PAIRING_V1: u8 = 1;
const PAIRING_PIN_LEN: usize = 6;
const PAIRING_TTL_SECS: u64 = 300;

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

fn unix_now_secs() -> Result<u64> {
    #[cfg(target_arch = "wasm32")]
    {
        Ok((js_sys::Date::now() / 1000.0) as u64)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::time::{SystemTime, UNIX_EPOCH};
        Ok(SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .context("system clock before unix epoch")?
            .as_secs())
    }
}

fn read_u32_le(bytes: &[u8], cursor: &mut usize, what: &str) -> Result<u32> {
    let end = cursor
        .checked_add(4)
        .context("pairing payload cursor overflow")?;
    let chunk: [u8; 4] = bytes
        .get(*cursor..end)
        .with_context(|| format!("pairing payload missing {what}"))?
        .try_into()
        .with_context(|| format!("invalid {what} length"))?;
    *cursor = end;
    Ok(u32::from_le_bytes(chunk))
}

fn read_u64_le(bytes: &[u8], cursor: &mut usize, what: &str) -> Result<u64> {
    let end = cursor
        .checked_add(8)
        .context("pairing payload cursor overflow")?;
    let chunk: [u8; 8] = bytes
        .get(*cursor..end)
        .with_context(|| format!("pairing payload missing {what}"))?
        .try_into()
        .with_context(|| format!("invalid {what} length"))?;
    *cursor = end;
    Ok(u64::from_le_bytes(chunk))
}

/// V2 binary layout: version(1) + expires(8) + kind(4) + dht(32) + pub(32) + sec(32) = 109 bytes.
/// Zstd-compressed before encryption.
fn encode_plaintext(dht_key: &RecordKey, keypair: &KeyPair, expires_at: u64) -> Result<Vec<u8>> {
    let mut raw = Vec::with_capacity(109);
    raw.push(PAIRING_VERSION);
    raw.extend_from_slice(&expires_at.to_le_bytes());
    raw.extend_from_slice(dht_key.kind().bytes());
    raw.extend_from_slice(dht_key.ref_value().key().bytes());
    raw.extend_from_slice(keypair.ref_value().key().bytes());
    raw.extend_from_slice(keypair.ref_value().secret().bytes());
    Ok(zstd::encode_all(raw.as_slice(), 22)?)
}

fn decode_plaintext(bytes: &[u8]) -> Result<(RecordKey, KeyPair, u64)> {
    let Some(&version) = bytes.first() else {
        bail!("pairing payload missing version");
    };
    match version {
        PAIRING_V1 => decode_plaintext_v1(bytes),
        PAIRING_VERSION => decode_plaintext_v2(bytes),
        _ => bail!("unsupported pairing payload version {version}"),
    }
}

fn decode_plaintext_v2(compressed: &[u8]) -> Result<(RecordKey, KeyPair, u64)> {
    let bytes = zstd::decode_all(compressed)?;
    if bytes.len() != 109 {
        bail!("pairing v2 payload malformed (expected 109 bytes, got {})", bytes.len());
    }
    let expires_at = u64::from_le_bytes(bytes[1..9].try_into()?);
    let kind = CryptoKind::new(bytes[9..13].try_into()?);
    let dht_bare = BareRecordKey::new(BareOpaqueRecordKey::new(&bytes[13..45]), None);
    let bare_kp = BareKeyPair::new(
        BarePublicKey::new(&bytes[45..77]),
        BareSecretKey::new(&bytes[77..109]),
    );
    Ok((RecordKey::new(kind, dht_bare), KeyPair::new(kind, bare_kp), expires_at))
}

/// Legacy v1 decoder: string-based encoding.
fn decode_plaintext_v1(bytes: &[u8]) -> Result<(RecordKey, KeyPair, u64)> {
    let mut cursor = 1;
    let expires_at = read_u64_le(bytes, &mut cursor, "expiry")?;
    let dht_len = usize::try_from(read_u32_le(bytes, &mut cursor, "DHT key length")?)
        .context("DHT key length overflow")?;
    let keypair_len = usize::try_from(read_u32_le(bytes, &mut cursor, "keypair length")?)
        .context("keypair length overflow")?;
    let total = cursor
        .checked_add(dht_len)
        .and_then(|n| n.checked_add(keypair_len))
        .context("pairing payload length overflow")?;
    if bytes.len() != total {
        bail!("pairing payload malformed");
    }

    let dht_slice = bytes
        .get(cursor..cursor + dht_len)
        .context("pairing payload missing DHT key")?;
    cursor += dht_len;
    let keypair_slice = bytes
        .get(cursor..cursor + keypair_len)
        .context("pairing payload missing keypair")?;

    let dht_key = RecordKey::from_str(str::from_utf8(dht_slice).context("invalid DHT key")?)?;
    let keypair = KeyPair::from_str(str::from_utf8(keypair_slice).context("invalid keypair")?)?;
    Ok((dht_key, keypair, expires_at))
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
        let bytes = crypto.random_nonce();
        let n = u32::from_le_bytes([bytes.bytes()[0], bytes.bytes()[1], bytes.bytes()[2], bytes.bytes()[3]]);
        n % 900_000 + 100_000
    };
    let pin_str = format!("{pin:0>6}");

    // Derive encryption key from account password + pairing PIN.
    let pepper = crate::helpers::encryption::app_pepper()?;
    let pin_secret = crypto.derive_shared_secret(&pairing_key_material(password, &pin_str), pepper)?;

    // Build plaintext with metadata (version + expiry + lengths + fields).
    let expires_at = unix_now_secs()?.saturating_add(PAIRING_TTL_SECS);
    let mut plaintext = encode_plaintext(dht_key, keypair, expires_at)?;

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
    password: &str,
) -> Result<(RecordKey, KeyPair)> {
    if !validate_pairing_pin(pin) {
        bail!("pairing PIN must be exactly 6 digits");
    }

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
    let pin_secret = crypto.derive_shared_secret(&pairing_key_material(password, pin), pepper)?;
    crypto
        .decrypt_in_place_aead(&mut ciphertext, &nonce, &pin_secret, None)
        .map_err(|_| anyhow::anyhow!("incorrect pairing PIN or account password"))?;

    let (dht_key, keypair, expires_at) = decode_plaintext(&ciphertext)?;
    if unix_now_secs()? > expires_at {
        bail!("pairing code expired");
    }

    Ok((dht_key, keypair))
}

/// Extracts the base64 payload from an `oo://pair?data=...` URL.
pub fn parse_pairing_url(url: &str) -> Option<&str> {
    url.strip_prefix("oo://pair?data=")
        .or_else(|| url.strip_prefix("oo://pair/?data="))
}
