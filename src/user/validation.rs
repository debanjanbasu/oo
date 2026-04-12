//! User-domain validation helpers: credentials, onboarding, and device pairing.

use crate::config;
use crate::helpers::time::{
    age_years, date_to_input, date_to_yyyymmdd, input_to_date, today_local_date, yyyymmdd_to_date,
};
use crate::user::crypto::extract_pairing_payload;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};

// ── Credentials ──────────────────────────────────────────────────────

/// Returns `true` if `username` is 3-256 characters and contains only
/// printable non-whitespace ASCII: alphanumerics, underscores, hyphens,
/// and periods.  Rejects control characters, spaces, and empty-looking
/// names.
#[must_use]
pub fn validate_username(username: &str) -> bool {
    (config::validation::USERNAME_MIN_LEN..=config::validation::USERNAME_MAX_LEN)
        .contains(&username.len())
        && username
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
}

/// Returns `true` if `password` is 8-256 chars and contains at least one
/// digit, lowercase, uppercase, and special character.
#[must_use]
pub fn validate_password(password: &str) -> bool {
    // Accumulate a bitmask: 1=digit, 2=lower, 4=upper, 8=special.
    // Short-circuits as soon as all four categories are seen (flags == 0xF).
    let mut flags = 0u8;
    (config::validation::PASSWORD_MIN_LEN..=config::validation::PASSWORD_MAX_LEN)
        .contains(&password.len())
        && !password.bytes().any(|b| b.is_ascii_control())
        && password.chars().any(|c| {
            flags |= match c {
                c if c.is_numeric() => 1,
                c if c.is_lowercase() => 2,
                c if c.is_uppercase() => 4,
                _ => 8, // Everything else (including non-alphanumeric Unicode) is special
            };
            flags == 0xF
        })
}

// ── Onboarding ───────────────────────────────────────────────────────

/// Convert a YYYYMMDD integer to an HTML date input string (`YYYY-MM-DD`).
pub fn yyyymmdd_to_input(value: i32) -> String {
    yyyymmdd_to_date(value).map_or_else(String::new, date_to_input)
}

/// Parse an HTML date input string (`YYYY-MM-DD`) into a YYYYMMDD integer.
/// Basic sanity check only — the HTML `<input type="date">` handles full
/// calendar validation on the browser side.
pub fn input_to_yyyymmdd(value: &str) -> Option<i32> {
    input_to_date(value).and_then(date_to_yyyymmdd)
}

/// Validate that a DOB is not in the future and represents an age between
/// 1 and 150 years. Returns a human-readable error if invalid, `None` if ok.
pub fn validate_dob(yyyymmdd: i32) -> Option<&'static str> {
    let Some(dob) = yyyymmdd_to_date(yyyymmdd) else {
        return Some("Date of birth is required");
    };
    let today = today_local_date();
    if dob > today {
        return Some("Date of birth cannot be in the future");
    }
    let age = age_years(dob, today);
    if age < config::validation::MIN_AGE_YEARS {
        return Some("Must be at least 1 year old");
    }
    if age > config::validation::MAX_AGE_YEARS {
        return Some("Please enter a valid date of birth");
    }
    None
}

/// Validate that a PIN is 6 or more ASCII digits.
pub fn validate_pin(pin: &str) -> bool {
    pin.len() >= config::validation::PIN_MIN_LEN && pin.chars().all(|c| c.is_ascii_digit())
}

// ── Pairing ──────────────────────────────────────────────────────────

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
    let trimmed = payload.trim();
    if trimmed.len() > config::pairing::MAX_BASE64_PAYLOAD_LEN {
        return false;
    }
    let Some(payload_only) = extract_pairing_payload(trimmed) else {
        return false;
    };
    if payload_only.len() < config::pairing::MIN_PAYLOAD_LEN {
        return false;
    }

    // Must be able to decode as base64url (no padding)
    URL_SAFE_NO_PAD.decode(payload_only).is_ok()
}

/// Returns `true` if `pin` is exactly 6 digits.
#[must_use]
pub fn validate_pairing_pin(pin: &str) -> bool {
    pin.len() == config::validation::PAIRING_PIN_EXACT_LEN
        && pin.bytes().all(|b| b.is_ascii_digit())
}

/// Returns `true` if `password` meets minimum requirements for pairing.
/// Same rules as login password: 8-256 chars.
#[must_use]
pub fn validate_pairing_password(password: &str) -> bool {
    (config::validation::PASSWORD_MIN_LEN..=config::validation::PASSWORD_MAX_LEN)
        .contains(&password.len())
}
