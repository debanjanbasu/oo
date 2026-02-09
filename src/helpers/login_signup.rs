use anyhow::{Result, ensure};
use dioxus::prelude::*;

#[must_use]
pub fn validate_username(username: &str) -> bool {
    (3..=256).contains(&username.len())
}

#[must_use]
pub fn validate_password(password: &str) -> bool {
    let mut flags = 0u8;
    (8..=256).contains(&password.len())
        && password.chars().any(|c| {
            // Use bitflags to track if we've seen each required character type
            flags |= match c {
                '0'..='9' => 1,
                'a'..='z' => 2,
                'A'..='Z' => 4,
                '!' | '@' | '#' | '$' | '%' | '^' | '&' | '*' | '(' | ')' | '_' | '+' | '-' => 8,
                _ => 0,
            };
            // any() short-circuits and returns true as soon as all 4 bits are set (0xF)
            flags == 0xF
        })
}

/// # Errors
/// Returns an error if validation fails or signup process encounters an issue
pub async fn signup(username: &str, password: &str) -> Result<()> {
    ensure!(validate_username(username), "Invalid username format");
    ensure!(validate_password(password), "Invalid password format");

    info!("Mock signup successful for user: {username}");

    Ok(())
}
