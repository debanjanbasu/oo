//! TOTP (Time-based One-Time Password) helpers: QR code parsing, token generation,
//! and encryption/decryption utilities.

use anyhow::{bail, Context, Result};
use totp_rs::{Algorithm, Secret, TOTP};
use url::Url;

use crate::helpers::async_utils::now_epoch_secs;

/// Parsed TOTP token from a QR code URI.
#[derive(Debug, Clone)]
pub struct TotpToken {
    pub issuer: String,
    pub account_name: String,
    pub secret: String,
    pub algorithm: Algorithm,
    pub digits: usize,
    pub period: u64,
}

impl TotpToken {
    /// Builds the underlying `TOTP` struct once for reuse.
    fn to_totp(&self) -> Result<TOTP> {
        let secret = Secret::Encoded(self.secret.clone());
        let bytes = secret.to_bytes()?;
        Ok(TOTP::new(
            self.algorithm,
            self.digits,
            0,
            self.period,
            bytes,
        )?)
    }

    /// Generates the current TOTP code for this token.
    ///
    /// Uses [`now_epoch_secs`] instead of `generate_current()` to avoid
    /// `SystemTime::now()` which panics on WASM.
    pub fn generate_current(&self) -> Result<String> {
        Ok(self.to_totp()?.generate(now_epoch_secs()))
    }

    /// Returns the time remaining until the current code expires.
    pub fn seconds_remaining(&self) -> u64 {
        let now = now_epoch_secs();
        self.period - (now % self.period)
    }

    /// Generates the current code and seconds remaining in a single pass.
    ///
    /// Shares a single [`now_epoch_secs`] call for both the code and the
    /// remaining-seconds calculation.
    pub fn generate_code_and_remaining(&self) -> Result<(String, u64)> {
        let now = now_epoch_secs();
        let code = self.to_totp()?.generate(now);
        Ok((code, self.period - (now % self.period)))
    }
}

/// Parses a TOTP QR code URI (otpauth://) into a structured token.
pub fn parse_totp_uri(uri: &str) -> Result<TotpToken> {
    let url = Url::parse(uri).context("Invalid URI format")?;

    if url.scheme() != "otpauth" {
        bail!("Not an otpauth URI");
    }

    let path = url.path().trim_start_matches('/');
    let (issuer, account_name) = path.split_once(':').context("Invalid URI path format")?;

    let pairs: Vec<_> = url.query_pairs().collect();

    let secret = pairs
        .iter()
        .find(|(k, _)| k == "secret")
        .context("Missing secret parameter")?
        .1
        .clone()
        .into_owned();

    let algorithm =
        pairs
            .iter()
            .find(|(k, _)| k == "algorithm")
            .map_or(Algorithm::SHA1, |(_, v)| match v.as_ref() {
                "SHA256" => Algorithm::SHA256,
                "SHA512" => Algorithm::SHA512,
                _ => Algorithm::SHA1,
            });

    let digits = pairs
        .iter()
        .find(|(k, _)| k == "digits")
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(6);

    let period = pairs
        .iter()
        .find(|(k, _)| k == "period")
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(30);

    Ok(TotpToken {
        issuer: issuer.to_string(),
        account_name: account_name.to_string(),
        secret,
        algorithm,
        digits,
        period,
    })
}
