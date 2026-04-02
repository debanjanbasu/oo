//! Date and PIN helpers for the post-registration onboarding wizard.

use crate::helpers::async_utils::now_epoch_secs;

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
