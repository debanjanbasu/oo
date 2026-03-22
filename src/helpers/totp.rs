//! TOTP (Time-based One-Time Password) helpers: QR code parsing, token generation,
//! and encryption/decryption utilities.

use anyhow::{bail, Context, Result};
use totp_rs::Algorithm;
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
