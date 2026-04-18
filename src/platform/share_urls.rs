//! Pure URL/deep-link builders, parsers, and shareable text formatters.
//!
//! No platform dependencies — only string manipulation.

use std::{borrow::Cow, fmt::Write};

use crate::config;
use base64::engine::{Engine, general_purpose::URL_SAFE_NO_PAD};

/// Base URL for sharable landing page links.
pub const SHARE_BASE_URL: &str = "https://oo-app.pages.dev";
const CONTACT_PATH_PREFIX: &str = "/c/";
const PAIR_PATH_PREFIX: &str = "/p/";
const CONTACT_SHARE_TOKEN_PREFIXES: &[&str] = &[
    config::deep_link::CHAT_SCHEME,
    "https://oo-app.pages.dev/c/",
    "https://oo-app.pages.dev/#c/",
    "oo:",
];
const PAIRING_SHARE_TOKEN_PREFIXES: &[&str] = &[
    config::deep_link::PAIR_SCHEME,
    "https://oo-app.pages.dev/p/",
    "https://oo-app.pages.dev/#p/",
];

/// Parsed share URL/deep-link payload.
///
/// Simple path/query parses borrow from the source input; decode-heavy paths
/// (for example percent-decoded segments or contact deep links that unpack a
/// base64url payload) return owned strings instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShareUrl<'a> {
    Contact {
        username: Cow<'a, str>,
        dht_key: Cow<'a, str>,
    },
    Pairing {
        payload: Cow<'a, str>,
    },
}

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
    /// When the provided link can be converted into a universal/app-link
    /// landing URL, the multiline bundle emits that path-based URL so it works
    /// in browsers and OS-level association files during rollout.
    #[must_use]
    pub fn to_multiline_text(&self) -> String {
        let mut parts = Vec::<String>::new();

        if let Some(title) = &self.title {
            parts.push(
                self.username
                    .as_ref()
                    .map_or_else(|| title.clone(), |name| format!("{title} — @{name}")),
            );
        }

        if let Some(link) = self
            .deep_link
            .as_deref()
            .and_then(canonical_share_url)
            .or_else(|| self.deep_link.clone())
        {
            parts.push(link);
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

fn canonical_share_url(link: &str) -> Option<String> {
    match parse_share_url(link)? {
        ShareUrl::Contact { username, dht_key } => {
            Some(contact_share_url(username.as_ref(), dht_key.as_ref()))
        }
        ShareUrl::Pairing { payload } => Some(pairing_share_url(payload.as_ref())),
    }
}

fn trim_token(token: &str) -> &str {
    token.trim_end_matches([',', ';', ')', ']', '}'])
}

/// Finds the first occurrence of a shareable URL/token in a pasted text block.
/// Returns the token up to the next whitespace boundary.
pub fn extract_share_token<'a>(text: &'a str, prefixes: &[&str]) -> Option<&'a str> {
    text.lines()
        .map(str::trim)
        .filter(|line| prefixes.iter().any(|prefix| line.contains(prefix)))
        .find_map(|line| {
            line.split_whitespace().find_map(|word| {
                prefixes
                    .iter()
                    .any(|prefix| word.contains(prefix))
                    .then(|| trim_token(word))
            })
        })
}

pub fn extract_contact_share_token(text: &str) -> Option<&str> {
    extract_share_token(text, CONTACT_SHARE_TOKEN_PREFIXES)
}

pub fn extract_pairing_share_token(text: &str) -> Option<&str> {
    extract_share_token(text, PAIRING_SHARE_TOKEN_PREFIXES)
}

const fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn percent_encode_path_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn percent_decode_path_segment(segment: &str) -> Option<String> {
    let bytes = segment.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hi = *bytes.get(index + 1)?;
            let lo = *bytes.get(index + 2)?;
            decoded.push((hex_value(hi)? << 4) | hex_value(lo)?);
            index += 3;
            continue;
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(decoded).ok()
}

fn maybe_percent_decode(segment: &str) -> Option<Cow<'_, str>> {
    if segment.contains('%') {
        percent_decode_path_segment(segment).map(Cow::Owned)
    } else {
        Some(Cow::Borrowed(segment))
    }
}

fn split_query_fragment(input: &str) -> &str {
    input
        .split('?')
        .next()
        .unwrap_or(input)
        .split('#')
        .next()
        .unwrap_or(input)
}

fn parse_contact_path(path: &str) -> Option<(Cow<'_, str>, Cow<'_, str>)> {
    let mut parts = split_query_fragment(path)
        .split('/')
        .filter(|segment| !segment.is_empty());
    let username = maybe_percent_decode(parts.next()?)?;
    let dht_key = maybe_percent_decode(parts.next()?)?;
    parts.next().is_none().then_some((username, dht_key))
}

fn parse_pairing_path(path: &str) -> Option<Cow<'_, str>> {
    let mut parts = split_query_fragment(path)
        .split('/')
        .filter(|segment| !segment.is_empty());
    let payload = maybe_percent_decode(parts.next()?)?;
    parts.next().is_none().then_some(payload)
}

fn parse_contact_deep_link(input: &str) -> Option<(String, String)> {
    let encoded = input
        .strip_prefix(config::deep_link::CHAT_SCHEME)?
        .split('&')
        .find_map(|part| part.strip_prefix("data="))?;
    let decoded = URL_SAFE_NO_PAD.decode(encoded).ok()?;
    let payload = String::from_utf8(decoded).ok()?;
    let (username, dht_key) = payload.split_once('|')?;
    Some((username.trim().to_string(), dht_key.trim().to_string()))
}

fn parse_pairing_deep_link(input: &str) -> Option<Cow<'_, str>> {
    input
        .strip_prefix(config::deep_link::PAIR_SCHEME)?
        .split('&')
        .find_map(|part| part.strip_prefix("data="))
        .map(trim_token)
        .and_then(maybe_percent_decode)
}

/// Parses a contact or pairing share URL/deep link.
///
/// Accepts canonical universal/app-link paths, legacy fragment links during
/// rollout, and the existing `oo://` scheme URLs.
pub fn parse_share_url(input: &str) -> Option<ShareUrl<'_>> {
    let trimmed = trim_token(input.trim());

    if let Some((username, dht_key)) = parse_contact_deep_link(trimmed) {
        return Some(ShareUrl::Contact {
            username: Cow::Owned(username),
            dht_key: Cow::Owned(dht_key),
        });
    }
    if let Some(payload) = parse_pairing_deep_link(trimmed) {
        return Some(ShareUrl::Pairing { payload });
    }

    let rest = trimmed.strip_prefix(SHARE_BASE_URL)?;
    if let Some(path) = rest.strip_prefix(CONTACT_PATH_PREFIX)
        && let Some((username, dht_key)) = parse_contact_path(path)
    {
        return Some(ShareUrl::Contact { username, dht_key });
    }
    if let Some(path) = rest.strip_prefix(PAIR_PATH_PREFIX)
        && let Some(payload) = parse_pairing_path(path)
    {
        return Some(ShareUrl::Pairing { payload });
    }
    if let Some(fragment) = rest.split_once('#').map(|(_, value)| value) {
        if let Some(path) = fragment.strip_prefix(config::deep_link::CONTACT_FRAGMENT)
            && let Some((username, dht_key)) = parse_contact_path(path)
        {
            return Some(ShareUrl::Contact { username, dht_key });
        }
        if let Some(path) = fragment.strip_prefix(config::deep_link::PAIR_FRAGMENT)
            && let Some(payload) = parse_pairing_path(path)
        {
            return Some(ShareUrl::Pairing { payload });
        }
    }

    None
}

/// Builds a contact share URL: `https://oo-app.pages.dev/c/{username}/{dht_key}`
pub fn contact_share_url(username: &str, dht_key: &str) -> String {
    format!(
        "{SHARE_BASE_URL}{CONTACT_PATH_PREFIX}{}/{}",
        percent_encode_path_segment(username),
        percent_encode_path_segment(dht_key),
    )
}

/// Builds a pairing share URL: `https://oo-app.pages.dev/p/{payload}`
pub fn pairing_share_url(payload: &str) -> String {
    format!(
        "{SHARE_BASE_URL}{PAIR_PATH_PREFIX}{}",
        percent_encode_path_segment(payload),
    )
}

#[must_use]
pub fn pairing_deep_link(payload: &str) -> String {
    format!("{}data={payload}", config::deep_link::PAIR_SCHEME)
}

/// Builds a contact deep link: `oo://chat?data=<base64url(username|dht_key)>`
#[must_use]
pub fn contact_deep_link(username: &str, dht_key: &str) -> String {
    let payload = format!("{username}|{dht_key}");
    format!(
        "{}data={}",
        config::deep_link::CHAT_SCHEME,
        URL_SAFE_NO_PAD.encode(payload)
    )
}

/// Builds the compact identity format: `oo:username#dht_key`
pub fn compact_identity(username: &str, dht_key: &str) -> String {
    format!("oo:{username}#{dht_key}")
}
