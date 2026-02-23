//! Application-level pepper for password hashing, injected at compile time via
//! the `OO_APP_PEPPER` environment variable.

use anyhow::{Result, bail};
use std::sync::OnceLock;

/// Lazily initialized compile-time pepper for Veilid's `hash_password`.
static APP_PEPPER: OnceLock<&'static [u8]> = OnceLock::new();

/// Returns the application pepper bytes, or an error if `OO_APP_PEPPER` was not set at build time.
pub fn app_pepper() -> Result<&'static [u8]> {
    if let Some(pepper) = APP_PEPPER.get() {
        return Ok(*pepper);
    }
    let Some(pepper) = option_env!("OO_APP_PEPPER") else {
        bail!("OO_APP_PEPPER must be set at build time")
    };
    if pepper.is_empty() {
        bail!("OO_APP_PEPPER must not be empty")
    }
    Ok(APP_PEPPER.get_or_init(|| pepper.as_bytes()))
}
