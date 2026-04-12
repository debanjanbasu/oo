//! Calendar and wall-clock helpers backed by chrono.

use chrono::{DateTime, Datelike, Local, NaiveDate, Utc};

/// Returns local calendar date for current clock time.
#[must_use]
pub fn today_local_date() -> NaiveDate {
    Local::now().date_naive()
}

/// Parses an HTML `<input type="date">` value (`YYYY-MM-DD`).
#[must_use]
pub fn input_to_date(value: &str) -> Option<NaiveDate> {
    if value.len() != 10 {
        return None;
    }
    NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()
}

/// Formats a date for an HTML `<input type="date">` value (`YYYY-MM-DD`).
#[must_use]
pub fn date_to_input(date: NaiveDate) -> String {
    date.format("%Y-%m-%d").to_string()
}

/// Converts `YYYYMMDD` integer encoding to a date.
#[must_use]
pub fn yyyymmdd_to_date(value: i32) -> Option<NaiveDate> {
    if value <= 0 {
        return None;
    }
    let year = value.div_euclid(10_000);
    let month = u32::try_from(value.div_euclid(100).rem_euclid(100)).ok()?;
    let day = u32::try_from(value.rem_euclid(100)).ok()?;
    NaiveDate::from_ymd_opt(year, month, day)
}

/// Converts a date to `YYYYMMDD` integer encoding.
#[must_use]
pub fn date_to_yyyymmdd(date: NaiveDate) -> Option<i32> {
    let month = i32::try_from(date.month()).ok()?;
    let day = i32::try_from(date.day()).ok()?;
    date.year()
        .checked_mul(10_000)?
        .checked_add(month.checked_mul(100)?)?
        .checked_add(day)
}

/// Exact full-year age between two calendar dates.
#[must_use]
pub fn age_years(dob: NaiveDate, today: NaiveDate) -> i32 {
    let mut years = today.year() - dob.year();
    if (today.month(), today.day()) < (dob.month(), dob.day()) {
        years -= 1;
    }
    years
}

/// Formats epoch millis as local `YYYY-MM-DD HH:MM`.
#[must_use]
pub fn format_local_ymdhm_from_millis(ms: u64) -> String {
    i64::try_from(ms)
        .ok()
        .and_then(DateTime::<Utc>::from_timestamp_millis)
        .map(|utc| utc.with_timezone(&Local))
        .map(|local| local.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}
