//! User-domain validation helpers: credentials, onboarding, and device pairing.

use std::borrow::Cow;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};

use crate::{config, helpers::time, platform::share_urls};

/// Returns `true` if `username` is valid.
///
/// Valid usernames are 3-256 characters and contain only valid ASCII.
/// Valid characters include alphanumerics, underscores, hyphens, and periods.
/// Rejects control characters, spaces, and empty-looking names.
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
    let mut flags = 0_u8;
    (config::validation::PASSWORD_MIN_LEN..=config::validation::PASSWORD_MAX_LEN)
        .contains(&password.len())
        && !password.bytes().any(|b| b.is_ascii_control())
        && password.chars().any(|c| {
            flags |= match c {
                c if c.is_numeric() => 1,
                c if c.is_lowercase() => 2,
                c if c.is_uppercase() => 4,
                _ => 8,
            };
            flags == 0xF
        })
}

/// Convert a YYYYMMDD integer to an HTML date input string (`YYYY-MM-DD`).
#[must_use]
pub fn yyyymmdd_to_input(value: i32) -> String {
    time::yyyymmdd_to_date(value).map_or_else(String::new, time::date_to_input)
}

/// Parse an HTML date input string (`YYYY-MM-DD`) into a YYYYMMDD integer.
#[must_use]
pub fn input_to_yyyymmdd(value: &str) -> Option<i32> {
    time::input_to_date(value).and_then(time::date_to_yyyymmdd)
}

/// Validate that a DOB is not in the future and represents an age between
/// 13 and 150 years. Returns a human-readable error if invalid, `None` if ok.
#[must_use]
pub fn validate_dob(yyyymmdd: i32) -> Option<&'static str> {
    let Some(dob) = time::yyyymmdd_to_date(yyyymmdd) else {
        return Some("Date of birth is required");
    };
    let today = time::today_local_date();
    if dob > today {
        return Some("Date of birth cannot be in the future");
    }
    let age = time::age_years(dob, today);
    if age < config::validation::MIN_AGE_YEARS {
        return Some("Must be at least 13 years old");
    }
    if age > config::validation::MAX_AGE_YEARS {
        return Some("Please enter a valid date of birth");
    }
    None
}

/// Validate that a PIN is 6 or more ASCII digits.
#[must_use]
pub fn validate_pin(pin: &str) -> bool {
    pin.len() >= config::validation::PIN_MIN_LEN && pin.chars().all(|c| c.is_ascii_digit())
}

fn extract_pairing_payload(input: &str) -> Option<Cow<'_, str>> {
    let input = input.trim();
    if input.contains('\n')
        && let Some(token) = share_urls::extract_pairing_share_token(input)
    {
        return extract_pairing_payload(token);
    }
    if let Some(share_urls::ShareUrl::Pairing { payload }) = share_urls::parse_share_url(input) {
        return Some(payload);
    }
    (!input.contains("://") && !input.contains('\n')).then_some(Cow::Borrowed(input))
}

/// Returns `true` if `payload` appears to be a valid pairing payload format.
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
    URL_SAFE_NO_PAD.decode(payload_only.as_ref()).is_ok()
}

/// Returns `true` if `pin` is exactly 6 digits.
#[must_use]
pub fn validate_pairing_pin(pin: &str) -> bool {
    pin.len() == config::validation::PAIRING_PIN_EXACT_LEN
        && pin.bytes().all(|b| b.is_ascii_digit())
}

/// Returns `true` if `password` meets minimum requirements for pairing.
#[must_use]
pub fn validate_pairing_password(password: &str) -> bool {
    validate_password(password)
}
