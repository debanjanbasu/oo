//! User-domain validation helpers: credentials, onboarding, and device pairing.

use crate::helpers::async_utils::now_epoch_secs;
use crate::user::crypto::extract_pairing_payload;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};

// ── Credentials ──────────────────────────────────────────────────────

/// Returns `true` if `username` is 3-256 characters and contains only
/// printable non-whitespace ASCII: alphanumerics, underscores, hyphens,
/// and periods.  Rejects control characters, spaces, and empty-looking
/// names.
#[must_use]
pub fn validate_username(username: &str) -> bool {
    (3..=256).contains(&username.len())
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
    (8..=256).contains(&password.len())
        && !password.bytes().any(|b| b < 0x20) // reject control chars including NUL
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
    if value <= 0 {
        return String::new();
    }
    let year = value / 10_000;
    let month = (value / 100) % 100;
    let day = value % 100;
    format!("{year:04}-{month:02}-{day:02}")
}

/// Parse an HTML date input string (`YYYY-MM-DD`) into a YYYYMMDD integer.
/// Basic sanity check only — the HTML `<input type="date">` handles full
/// calendar validation on the browser side.
pub fn input_to_yyyymmdd(value: &str) -> Option<i32> {
    // Expected format: "YYYY-MM-DD" (exactly 10 chars)
    if value.len() != 10
        || value.as_bytes().get(4).copied() != Some(b'-')
        || value.as_bytes().get(7).copied() != Some(b'-')
    {
        return None;
    }
    let year: i32 = value.get(..4)?.parse().ok()?;
    let month: i32 = value.get(5..7)?.parse().ok()?;
    let day: i32 = value.get(8..10)?.parse().ok()?;
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    Some(year * 10_000 + month * 100 + day)
}

/// Returns the number of days in a given month, accounting for leap years.
const fn days_in_month(year: i32, month: i32) -> i32 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0) {
                29
            } else {
                28
            }
        }
        // 31-day months (1, 3, 5, 7, 8, 10, 12) and out-of-range safe fallback
        _ => 31,
    }
}

/// Validate that a DOB is not in the future and represents an age between
/// 1 and 150 years. Returns a human-readable error if invalid, `None` if ok.
pub fn validate_dob(yyyymmdd: i32) -> Option<&'static str> {
    if yyyymmdd <= 0 {
        return Some("Date of birth is required");
    }
    // Derive today's date from epoch seconds (cross-platform safe).
    #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
    let epoch_days = (now_epoch_secs() / 86400) as i64;
    // Approximate today as YYYYMMDD via civil date from epoch days.
    let (y, m, d) = civil_from_days(epoch_days);
    #[allow(clippy::cast_possible_truncation)]
    let today = y * 10_000 + i32::from(m) * 100 + i32::from(d);

    if yyyymmdd > today {
        return Some("Date of birth cannot be in the future");
    }
    // NOTE: YYYYMMDD integer subtraction is an approximation.
    // Edge case: DOB 2010-02-28 on 2011-02-27 gives age 0 instead of ~1.
    // Acceptable for our use case (13+ age gate with generous margin).
    let age = (today - yyyymmdd) / 10_000; // rough year diff
    if age < 1 {
        return Some("Must be at least 1 year old");
    }
    if age > 150 {
        return Some("Please enter a valid date of birth");
    }
    None
}

/// Convert days since Unix epoch to (year, month, day).
/// Algorithm from Howard Hinnant's `chrono`-compatible civil date conversion.
const fn civil_from_days(days: i64) -> (i32, u8, u8) {
    let z = days + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    #[allow(clippy::cast_possible_truncation)]
    let y = (yoe + era * 400) as i32;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let d = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let m = m as u8;
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

/// Validate that a PIN is 6 or more ASCII digits.
pub fn validate_pin(pin: &str) -> bool {
    pin.len() >= 6 && pin.chars().all(|c| c.is_ascii_digit())
}

// ── Pairing ──────────────────────────────────────────────────────────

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
    let Some(payload_only) = extract_pairing_payload(payload) else {
        return false;
    };
    if payload_only.len() < MIN_PAYLOAD_LENGTH {
        return false;
    }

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
