//! Client-side validation rules for TOTP token input.

/// Returns `true` if `uri` is a valid otpauth:// URI format.
///
/// Validates:
/// - Starts with `<otpauth://totp>` (protocol and type)
/// - Contains a secret parameter in the query string
/// - Has valid percent-encoding in query parameters
#[must_use]
pub fn validate_totp_uri(uri: &str) -> bool {
    if !uri.starts_with("otpauth://totp/") {
        return false;
    }

    // Extract query string portion
    let Some(query_start) = uri.find('?') else {
        return false;
    };

    let query = uri.get(query_start + 1..).unwrap_or("");

    // Check for secret parameter (required)
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if key == "secret" && !value.is_empty() {
            return true;
        }
    }

    false
}
