//! Client-side validation rules for TOTP token input.

/// Fully validates a TOTP URI by parsing, decoding the secret, and generating a code.
///
/// Returns `Ok(())` if the URI is valid and can produce a TOTP code,
/// or `Err(message)` describing the first problem found.
pub fn validate_totp_uri_full(uri: &str) -> Result<(), String> {
    let token = crate::helpers::totp::parse_totp_uri(uri).map_err(|e| e.to_string())?;
    let data = crate::models::totp::TotpTokenData::from(token);
    data.calculate_token().map_err(|e| e.to_string())?;
    Ok(())
}
