//! Client-side validation rules for the login/signup form.

/// Returns `true` if `username` is between 3 and 256 characters.
#[must_use]
pub fn validate_username(username: &str) -> bool {
    (3..=256).contains(&username.len())
}

/// Returns `true` if `password` is 8-256 chars and contains at least one
/// digit, lowercase, uppercase, and special character.
#[must_use]
pub fn validate_password(password: &str) -> bool {
    // Accumulate a bitmask: 1=digit, 2=lower, 4=upper, 8=special.
    // Short-circuits as soon as all four categories are seen (flags == 0xF).
    let mut flags = 0u8;
    (8..=256).contains(&password.len())
        && password.chars().any(|c| {
            flags |= match c {
                '0'..='9' => 1,
                'a'..='z' => 2,
                'A'..='Z' => 4,
                '!' | '@' | '#' | '$' | '%' | '^' | '&' | '*' | '(' | ')' | '_' | '+' | '-' => 8,
                _ => 0,
            };
            flags == 0xF
        })
}
