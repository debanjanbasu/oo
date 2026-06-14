//! TOTP (Time-based One-Time Password) helpers: QR code parsing, token generation, and validation.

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

/// Typed validation errors for full TOTP URI verification.
#[derive(Debug, thiserror::Error)]
pub enum TotpUriValidationError {
    #[error("Invalid TOTP URI")]
    InvalidUri(#[source] anyhow::Error),
    #[error("Invalid TOTP secret")]
    InvalidSecret(#[source] anyhow::Error),
}

/// Fully validates a TOTP URI by parsing, decoding the secret, and generating a code.
///
/// Returns `Ok(())` if the URI is valid and can produce a TOTP code,
/// or a typed error describing the first problem found.
///
/// # Errors
///
/// Returns [`TotpUriValidationError`] if the URI is malformed, the secret
/// cannot be decoded, or TOTP code generation fails.
pub fn validate_totp_uri_full(uri: &str) -> Result<(), TotpUriValidationError> {
    if !uri.starts_with("otpauth://totp/") {
        return Err(TotpUriValidationError::InvalidUri(anyhow::anyhow!(
            "URI must start with otpauth://totp/"
        )));
    }
    let token = parse_totp_uri(uri).map_err(TotpUriValidationError::InvalidUri)?;
    let secret = Secret::Encoded(token.secret);
    let bytes = secret
        .to_bytes()
        .map_err(|e| TotpUriValidationError::InvalidSecret(anyhow::anyhow!("{e}")))?;
    let totp = TOTP::new(token.algorithm, token.digits, 0, token.period, bytes, None, String::new())
        .map_err(|e| TotpUriValidationError::InvalidSecret(anyhow::anyhow!("{e}")))?;
    // Generate a code to confirm the secret is fully functional.
    let _code = totp.generate_current()
        .map_err(|e| TotpUriValidationError::InvalidSecret(anyhow::anyhow!("{e}")))?;
    Ok(())
}
