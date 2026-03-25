//! Client-side validation rules for the login/signup form.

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
