use anyhow::{Result, ensure};
use dioxus::prelude::*;

#[must_use]
pub fn validate_username(username: &str) -> bool {
    (3..=256).contains(&username.len())
}

#[must_use]
pub fn validate_password(password: &str) -> bool {
    (8..=256).contains(&password.len())
        && password.chars().any(|c| c.is_ascii_digit())
        && password.chars().any(|c| c.is_ascii_lowercase())
        && password.chars().any(|c| c.is_ascii_uppercase())
        && password.chars().any(|c| "!@#$%^&*()_+-".contains(c))
}

/// # Errors
/// Returns an error if validation fails or signup process encounters an issue
pub async fn signup(username: String, password: String) -> Result<()> {
    ensure!(validate_username(&username), "Invalid username format");
    ensure!(validate_password(&password), "Invalid password format");

    info!("Mock signup successful for user: {username}");

    Ok(())
}
