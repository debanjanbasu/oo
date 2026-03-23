//! TOTP (Time-based One-Time Password) helpers: QR code parsing, token generation,
//! and encryption/decryption utilities.

use anyhow::{Context, Result};
use totp_rs::Algorithm;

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

/// Parses a TOTP QR code URI (otpauth://) into a structured token.
///
/// Format: `otpauth://totp/issuer:account_name?secret=...&algorithm=...&digits=...&period=...`
pub fn parse_totp_uri(uri: &str) -> Result<TotpToken> {
    let uri = uri
        .strip_prefix("otpauth://")
        .context("Not an otpauth URI")?;

    let (_, rest) = uri
        .split_once('/')
        .context("Invalid URI format: missing path separator")?;

    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));

    let (issuer, account_name) = path
        .split_once(':')
        .context("Invalid URI path format: expected 'issuer:account_name'")?;

    let mut secret = None;
    let mut algorithm = Algorithm::SHA1;
    let mut digits = 6;
    let mut period = 30;

    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));

        match key {
            "secret" => {
                secret = Some(value.to_string());
            }
            "algorithm" => {
                algorithm = match value {
                    "SHA256" => Algorithm::SHA256,
                    "SHA512" => Algorithm::SHA512,
                    _ => Algorithm::SHA1,
                };
            }
            "digits" => {
                digits = value.parse().unwrap_or(6);
            }
            "period" => {
                period = value.parse().unwrap_or(30);
            }
            _ => {}
        }
    }

    Ok(TotpToken {
        issuer: issuer.to_string(),
        account_name: account_name.to_string(),
        secret: secret.context("Missing secret parameter")?,
        algorithm,
        digits,
        period,
    })
}
