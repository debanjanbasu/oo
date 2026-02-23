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
    Ok(APP_PEPPER.get_or_init(|| pepper.as_bytes()))
}
