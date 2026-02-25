//! Application-level pepper for password hashing, injected at compile time via
//! the `OO_APP_PEPPER` environment variable.

use anyhow::{Result, bail};
use std::sync::OnceLock;

/// Lazily initialized compile-time pepper for Veilid's `hash_password`.
static APP_PEPPER: OnceLock<Option<&'static [u8]>> = OnceLock::new();

/// Returns the application pepper bytes, or an error if `OO_APP_PEPPER` was not set at build time.
pub fn app_pepper() -> Result<&'static [u8]> {
    let pepper = APP_PEPPER.get_or_init(|| {
        option_env!("OO_APP_PEPPER")
            .filter(|s| !s.is_empty())
            .map(str::as_bytes)
    });
    match pepper {
        Some(p) => Ok(p),
        None => bail!("OO_APP_PEPPER must be set at build time and not be empty"),
    }
}
