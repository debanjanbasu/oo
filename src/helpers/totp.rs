//! TOTP (Time-based One-Time Password) helpers: QR code parsing, token generation,
//! and encryption/decryption utilities.

use anyhow::{bail, Context, Result};
use std::collections::HashMap;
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
        Ok(TOTP::new(
            self.algorithm,
            self.digits,
            0,
            self.period,
            secret.to_bytes()?,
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

    let path_segments: Vec<&str> = url.path().split(':').collect();
    if path_segments.len() < 2 {
        bail!("Invalid URI path format");
    }

    let issuer = path_segments[0].to_string();
    let account_name = path_segments[1].to_string();

    let mut params = HashMap::new();
    for (key, value) in url.query_pairs() {
        params.insert(key.to_string(), value.to_string());
    }

    let secret = params
        .get("secret")
        .context("Missing secret parameter")?
        .clone();

    let algorithm = match params.get("algorithm").map_or("SHA1", String::as_str) {
        "SHA256" => Algorithm::SHA256,
        "SHA512" => Algorithm::SHA512,
        _ => Algorithm::SHA1,
    };

    let digits = params
        .get("digits")
        .and_then(|d| d.parse().ok())
        .unwrap_or(6);

    let period = params
        .get("period")
        .and_then(|p| p.parse().ok())
        .unwrap_or(30);

    Ok(TotpToken {
        issuer,
        account_name,
        secret,
        algorithm,
        digits,
        period,
    })
}
