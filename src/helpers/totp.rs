//! TOTP (Time-based One-Time Password) helpers: QR code parsing and token generation.

use anyhow::Result;
use totp_rs::{Algorithm, Secret, TOTP};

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

/// Parses a TOTP QR code URI (`otpauth://totp/...`) into a structured token.
///
/// Delegates to `totp_rs::TOTP::from_url` for standards-compliant URI parsing
/// (percent-decoding, query parameter extraction, issuer resolution).
///
/// # Errors
///
/// Returns an error when the URI is malformed, not an `otpauth://totp/...`
/// URI, or contains an invalid/unsupported TOTP payload.
pub fn parse_totp_uri(uri: &str) -> Result<TotpToken> {
    let totp = TOTP::from_url(uri).map_err(|e| anyhow::anyhow!("{e}"))?;
    let secret_encoded = Secret::Raw(totp.secret.clone()).to_encoded().to_string();
    Ok(TotpToken {
        issuer: totp.issuer.unwrap_or_default(),
        account_name: totp.account_name,
        secret: secret_encoded,
        algorithm: totp.algorithm,
        digits: totp.digits,
        period: totp.step,
    })
}
