//! Pure URL/deep-link builders and shareable text formatters.
//!
//! No platform dependencies — only string manipulation.

use std::fmt::Write;

use base64::engine::{Engine, general_purpose::URL_SAFE_NO_PAD};

/// Base URL for sharable landing page links.
pub const SHARE_BASE_URL: &str = "https://oo-app.pages.dev";

/// Escapes a string value for embedding inside a JSON string (RFC 8259).
///
/// Handles backslash, double-quote, control characters (U+0000–U+001F),
/// and produces valid JSON when wrapped in `"…"`.
pub fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            c if c.is_control() => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
            c => out.push(c),
        }
    }
    out
}

/// Wraps a value in JSON double-quotes with proper escaping.
pub fn json_string(s: &str) -> String {
    format!("\"{}\"", json_escape(s))
}

#[derive(Debug, Clone, Default)]
pub struct ShareBundle {
    pub title: Option<String>,
    pub username: Option<String>,
    pub deep_link: Option<String>,
    pub pin: Option<String>,
    pub remaining_secs: Option<u64>,
}

impl ShareBundle {
    /// Builds a human-readable share message.
    ///
    /// The `oo://` deep link is the primary actionable element — it opens the
    /// app directly and contains all the data needed. Recipients can tap it
    /// or copy-paste it into the app manually.
    #[must_use]
    pub fn to_multiline_text(&self) -> String {
        let mut parts = Vec::<String>::new();

        if let Some(title) = &self.title {
            parts.push(self.username.as_ref().map_or_else(
                || title.clone(),
                |name| format!("{title} — @{name}"),
            ));
        }

        if let Some(deep_link) = &self.deep_link {
            parts.push(deep_link.clone());
        }

        // Pairing: PIN + expiry
        let mut pairing_lines = Vec::new();
        if let Some(pin) = &self.pin {
            pairing_lines.push(format!("PIN: {pin}"));
        }
        if let Some(remaining) = self.remaining_secs {
            pairing_lines.push(format!("Expires in {remaining}s"));
        }
        if !pairing_lines.is_empty() {
            parts.push(pairing_lines.join(" · "));
        }

        parts.join("\n\n")
    }
}

/// Builds a contact share URL: `https://oo-app.pages.dev/#c/{username}/{dht_key}`
pub fn contact_share_url(username: &str, dht_key: &str) -> String {
    format!("{SHARE_BASE_URL}/#c/{username}/{dht_key}")
}

/// Builds a pairing share URL: `https://oo-app.pages.dev/#p/{payload}`
pub fn pairing_share_url(payload: &str) -> String {
    format!("{SHARE_BASE_URL}/#p/{payload}")
}

#[must_use]
pub fn pairing_deep_link(payload: &str) -> String {
    format!("oo://pair?data={payload}")
}

/// Builds a contact deep link: `oo://chat?data=<base64url(username|dht_key)>`
#[must_use]
pub fn contact_deep_link(username: &str, dht_key: &str) -> String {
    let payload = format!("{username}|{dht_key}");
    format!("oo://chat?data={}", URL_SAFE_NO_PAD.encode(payload))
}

/// Builds the compact identity format: `oo:username#dht_key`
pub fn compact_identity(username: &str, dht_key: &str) -> String {
    format!("oo:{username}#{dht_key}")
}
