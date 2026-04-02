//! Client-side validation rules for device pairing input.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};

/// Minimum length for a valid pairing payload.
/// Payload contains: base64-encoded encrypted data with nonce.
const MIN_PAYLOAD_LENGTH: usize = 32;

/// Returns `true` if `payload` appears to be a valid pairing payload format.
///
/// Validates:
/// - Non-empty and meets minimum length
/// - Can be base64url decoded (no padding)
/// - Contains expected structure (encrypted data)
///
/// Note: This only validates format, not cryptographic validity.
/// Cryptographic validation happens server-side during actual pairing.
#[must_use]
pub fn validate_pairing_payload(payload: &str) -> bool {
    if payload.len() < MIN_PAYLOAD_LENGTH {
        return false;
    }

    // Check for deep link format and extract the `data` query parameter
    let payload_only = if let Some(query) = payload.strip_prefix("oo://pair?") {
        // Parse query parameters properly so `data=` is matched as a key, not a substring
        if let Some(value) = query.split('&').find_map(|p| p.strip_prefix("data=")) {
            value
        } else {
            return false;
        }
    } else {
        payload
    };

    // Must be able to decode as base64url (no padding)
    URL_SAFE_NO_PAD.decode(payload_only).is_ok()
}

/// Returns `true` if `pin` is exactly 6 digits.
#[must_use]
pub fn validate_pairing_pin(pin: &str) -> bool {
    pin.len() == 6 && pin.bytes().all(|b| b.is_ascii_digit())
}

/// Returns `true` if `password` meets minimum requirements for pairing.
/// Same rules as login password: 8-256 chars.
#[must_use]
pub fn validate_pairing_password(password: &str) -> bool {
    (8..=256).contains(&password.len())
}
