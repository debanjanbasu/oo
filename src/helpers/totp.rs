//! TOTP (Time-based One-Time Password) helpers: QR code parsing, token generation,
//! and encryption/decryption utilities.

use anyhow::{bail, Context, Result};
use std::{
    collections::HashMap,
    time::{SystemTime, UNIX_EPOCH},
};
use totp_rs::{Algorithm, Secret, TOTP};
use url::Url;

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
    /// Generates the current TOTP code for this token.
    pub fn generate_current(&self) -> Result<String> {
        let secret = Secret::Encoded(self.secret.clone());
        let totp = TOTP::new(
            self.algorithm,
            self.digits,
            0, // SHA variant doesn't use this
            self.period,
            secret.to_bytes()?,
        )?;
        Ok(totp.generate_current()?)
    }

    /// Returns the time remaining until the current code expires.
    pub fn seconds_remaining(&self) -> Result<u64> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .context("System time before Unix epoch")?
            .as_secs();
        Ok(self.period - (now % self.period))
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
