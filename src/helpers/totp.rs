//! TOTP (Time-based One-Time Password) helpers: QR code parsing, token generation,
//! and encryption/decryption utilities.

use std::str;

use anyhow::{bail, Context, Result};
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

/// Decodes percent-encoded (URL-encoded) strings.
///
/// Handles `%XX` hex sequences, `+` as space, and multi-byte UTF-8.
///
/// Custom implementation instead of `percent_encoding::percent_decode` because
/// otpauth URIs use form-style encoding where `+` represents a space. The
/// standard `percent_encoding` crate does NOT decode `+` as space — it only
/// handles `%20`. Using it here would corrupt issuer/account names that
/// contain `+`-encoded spaces.
fn percent_decode(s: &str) -> String {
    let mut bytes = Vec::with_capacity(s.len());
    let mut chars = s.as_bytes().iter();
    while let Some(&b) = chars.next() {
        if b == b'%' {
            if let (Some(&h), Some(&l)) = (chars.next(), chars.next()) {
                let hex = [h, l];
                if let Ok(hex_str) = str::from_utf8(&hex)
                    && let Ok(byte) = u8::from_str_radix(hex_str, 16)
                {
                    bytes.push(byte);
                    continue;
                }
                // Invalid hex sequence — push all consumed bytes
                bytes.push(b'%');
                bytes.push(h);
                bytes.push(l);
                continue;
            }
            bytes.push(b'%');
        } else if b == b'+' {
            bytes.push(b' ');
        } else {
            bytes.push(b);
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Parses a TOTP QR code URI (otpauth://) into a structured token.
///
/// Supports both `otpauth://totp/issuer:account` and `otpauth://totp/account?issuer=...` formats.
/// Percent-encoded characters in issuer and account name are decoded.
pub fn parse_totp_uri(uri: &str) -> Result<TotpToken> {
    let uri = uri
        .strip_prefix("otpauth://")
        .context("Not an otpauth URI")?;

    let (otp_type, rest) = uri
        .split_once('/')
        .context("Invalid URI format: missing path separator")?;

    if otp_type != "totp" {
        bail!("Only TOTP is supported (got \"{otp_type}\")");
    }

    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));

    // Parse path: either "issuer:account" or just "account"
    let (mut issuer, account_name) = if let Some((i, a)) = path.split_once(':') {
        (i.to_string(), a.to_string())
    } else {
        (String::new(), path.to_string())
    };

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
                    "SHA1" => Algorithm::SHA1,
                    "SHA256" => Algorithm::SHA256,
                    "SHA512" => Algorithm::SHA512,
                    other => bail!("Unsupported algorithm \"{other}\""),
                };
            }
            "digits" => {
                digits = value
                    .parse()
                    .context("Invalid digits value")?;
                if digits != 6 && digits != 8 {
                    bail!("Digits must be 6 or 8 (got {digits})");
                }
            }
            "period" => {
                period = value
                    .parse()
                    .context("Invalid period value")?;
                if period == 0 || period > 300 {
                    bail!("Period must be between 1 and 300 seconds (got {period})");
                }
            }
            "issuer"
                // Only use query issuer if path didn't provide one
                if issuer.is_empty() => {
                issuer = value.to_string();
            }
            _ => {}
        }
    }

    Ok(TotpToken {
        issuer: percent_decode(&issuer),
        account_name: percent_decode(&account_name),
        secret: secret.context("Missing secret parameter")?,
        algorithm,
        digits,
        period,
    })
}
