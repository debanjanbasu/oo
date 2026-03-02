//! Date and PIN helpers for the post-registration onboarding wizard.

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
    let digits: String = value.chars().filter(|c| *c != '-').collect();
    if digits.len() != 8 || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let n = digits.parse::<i32>().ok()?;
    let month = (n / 100) % 100;
    let day = n % 100;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some(n)
}

/// Validate that a PIN is 6 or more ASCII digits.
pub fn validate_pin(pin: &str) -> bool {
    pin.len() >= 6 && pin.chars().all(|c| c.is_ascii_digit())
}
