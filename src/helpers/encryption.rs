use anyhow::{Result, bail};
use std::sync::OnceLock;

static APP_PEPPER: OnceLock<&'static [u8]> = OnceLock::new();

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

    let _ = APP_PEPPER.set(pepper.as_bytes());
    if let Some(pepper) = APP_PEPPER.get() {
        Ok(*pepper)
    } else {
        bail!("failed to initialize app pepper")
    }
}
