//! Client-side validation rules for TOTP token input.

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
pub fn validate_totp_uri_full(uri: &str) -> Result<(), TotpUriValidationError> {
    if !uri.starts_with("otpauth://totp/") {
        return Err(TotpUriValidationError::InvalidUri(anyhow::anyhow!(
            "URI must start with otpauth://totp/"
        )));
    }
    let token =
        crate::helpers::totp::parse_totp_uri(uri).map_err(TotpUriValidationError::InvalidUri)?;
    let data = crate::models::totp::TotpTokenData::from(token);
    data.calculate_token()
        .map_err(TotpUriValidationError::InvalidSecret)?;
    Ok(())
}
