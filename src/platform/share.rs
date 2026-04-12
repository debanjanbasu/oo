//! Platform-aware sharing utilities (Web Share API, clipboard, download).

// FFI function names (shareText, copyText) use camelCase per their native language conventions.
#![allow(non_snake_case)]

/// Base URL for sharable landing page links.
pub const SHARE_BASE_URL: &str = "https://oo-app.pages.dev";

/// Escapes a string value for embedding inside a JSON string (RFC 8259).
///
/// Handles backslash, double-quote, control characters (U+0000–U+001F),
/// and produces valid JSON when wrapped in `"…"`.
fn json_escape(s: &str) -> String {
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
                    use std::fmt::Write;
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
            c => out.push(c),
        }
    }
    out
}

/// Wraps a value in JSON double-quotes with proper escaping.
fn json_string(s: &str) -> String {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareResult {
    Shared,
    #[cfg(target_arch = "wasm32")]
    TextOnly,
    ClipboardFallback,
}

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
use crate::helpers::{
    ffi_boundary::parse_ffi_bool_result, sync::background_errors::report_nonfatal,
};

#[cfg(target_arch = "wasm32")]
use {
    crate::helpers::sync::background_errors::report_nonfatal,
    anyhow::Result,
    dioxus::document::eval,
    js_sys::{Array, Uint8Array},
    wasm_bindgen::JsCast,
    wasm_bindgen_futures::JsFuture,
    web_sys::{Blob, BlobPropertyBag, ShareData, Url},
};

#[cfg(any(target_os = "ios", target_os = "macos"))]
#[manganis::ffi("native/apple")]
extern "Swift" {
    pub type SharePlugin;
    pub fn shareText(this: &SharePlugin, text: String) -> String;
    pub fn copyText(this: &SharePlugin, text: String) -> String;
}

#[cfg(target_os = "android")]
#[manganis::ffi("native/android")]
extern "Kotlin" {
    pub type SharePlugin;
    pub fn shareText(this: &SharePlugin, text: String) -> String;
    pub fn copyText(this: &SharePlugin, text: String) -> String;
}

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
fn native_share_text_and_image(text: &str, image_bytes: &[u8]) -> bool {
    use base64::engine::{Engine, general_purpose::STANDARD};
    let Ok(plugin) = SharePlugin::new() else {
        report_nonfatal(
            "helpers.platform.share",
            "Native share plugin unavailable",
            "plugin init failed",
        );
        return false;
    };
    let b64 = STANDARD.encode(image_bytes);
    let payload = format!(
        "{{\"text\":{},\"image\":\"{}\"}}",
        json_string(text),
        b64
    );
    parse_ffi_bool_result(shareText(&plugin, payload))
}

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
fn native_copy_text(text: &str) -> bool {
    let Ok(plugin) = SharePlugin::new() else {
        report_nonfatal(
            "helpers.platform.share",
            "Native clipboard plugin unavailable",
            "plugin init failed",
        );
        return false;
    };
    parse_ffi_bool_result(copyText(&plugin, text.to_string()))
}

#[cfg(target_arch = "wasm32")]
fn best_effort<T, E>(_result: Result<T, E>) {
    // Browser capability hooks and cleanup calls are intentionally fire-and-forget.
    // Failures here should not block the primary flow or fallback behavior.
}

/// Copies text to clipboard via the async Clipboard API, falling back to
/// `document.execCommand("copy")` on insecure contexts (HTTP).
#[cfg(target_arch = "wasm32")]
pub async fn copy_to_clipboard(text: &str) {
    let Some(window) = web_sys::window() else {
        return;
    };
    if window.is_secure_context() {
        best_effort(JsFuture::from(window.navigator().clipboard().write_text(text)).await);
    } else if let Some(doc) = window.document() {
        let ta = doc.create_element("textarea").ok();
        if let Some(el) = ta
            .as_ref()
            .and_then(|e| e.dyn_ref::<web_sys::HtmlTextAreaElement>())
        {
            el.set_value(text);
            if let Some(html_el) = el.dyn_ref::<web_sys::HtmlElement>() {
                best_effort(html_el.style().set_property("position", "fixed"));
                best_effort(html_el.style().set_property("opacity", "0"));
            }
            if let Some(body) = doc.body() {
                best_effort(body.append_child(el));
            }
            el.select();
            eval("document.execCommand('copy')");
            if let Some(body) = doc.body() {
                best_effort(body.remove_child(el));
            }
        }
    }
}

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
#[allow(clippy::unused_async)]
pub async fn copy_to_clipboard(text: &str) {
    let _ = native_copy_text(text);
}

/// Native clipboard copy via webview `navigator.clipboard` on Linux/Windows.
#[cfg(all(
    not(target_arch = "wasm32"),
    not(any(target_os = "ios", target_os = "macos", target_os = "android"))
))]
pub async fn copy_to_clipboard(text: &str) {
    let escaped = json_string(text);
    dioxus::document::eval(&format!("navigator.clipboard.writeText({escaped})"));
}

/// Downloads a blob as a file by creating a temporary object URL and clicking a link.
#[cfg(target_arch = "wasm32")]
fn download_blob(blob: &Blob, filename: &str, window: &web_sys::Window) -> Result<()> {
    let url = Url::create_object_url_with_blob(blob)
        .map_err(|_| anyhow::anyhow!("failed to create object URL for blob"))?;
    let document = match window.document() {
        Some(document) => document,
        None => {
            best_effort(Url::revoke_object_url(&url));
            return Err(anyhow::anyhow!("window.document is unavailable"));
        }
    };
    let el = document
        .create_element("a")
        .map_err(|_| anyhow::anyhow!("failed to create anchor element"))?;
    let anchor = el
        .dyn_into::<web_sys::HtmlElement>()
        .map_err(|_| anyhow::anyhow!("anchor element is not HtmlElement"))?;
    anchor
        .set_attribute("href", &url)
        .map_err(|_| anyhow::anyhow!("failed to set download href"))?;
    anchor
        .set_attribute("download", filename)
        .map_err(|_| anyhow::anyhow!("failed to set download filename"))?;
    anchor.click();
    let closure = wasm_bindgen::closure::Closure::once(move || {
        best_effort(Url::revoke_object_url(&url));
    });
    if let Some(w) = web_sys::window() {
        best_effort(w.set_timeout_with_callback_and_timeout_and_arguments_0(
            closure.as_ref().unchecked_ref(),
            100,
        ));
    }
    closure.forget();
    Ok(())
}

/// Downloads raw bytes as a file directly (no share dialog).
#[cfg(target_arch = "wasm32")]
pub fn download_bytes(bytes: &[u8], filename: &str, mime: &str) {
    let Some(window) = web_sys::window() else {
        report_nonfatal(
            "helpers.platform.share",
            "Web window unavailable for download_bytes",
            "window is None",
        );
        return;
    };
    let len = match u32::try_from(bytes.len()) {
        Ok(len) => len,
        Err(e) => {
            report_nonfatal(
                "helpers.platform.share",
                "Byte payload length exceeds u32 for download",
                format!("{e}"),
            );
            return;
        }
    };
    let array = Uint8Array::new_with_length(len);
    array.copy_from(bytes);
    let parts = Array::of1(&array.buffer());
    let opts = BlobPropertyBag::new();
    opts.set_type(mime);
    let blob = match Blob::new_with_buffer_source_sequence_and_options(&parts, &opts) {
        Ok(blob) => blob,
        Err(_) => {
            report_nonfatal(
                "helpers.platform.share",
                "Failed to create blob for byte download",
                format!("mime={mime}"),
            );
            return;
        }
    };
    if let Err(e) = download_blob(&blob, filename, &window) {
        report_nonfatal(
            "helpers.platform.share",
            "Failed to trigger byte download",
            e,
        );
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub const fn download_bytes(_bytes: &[u8], _filename: &str, _mime: &str) {}

/// Attempts `navigator.share()` with text + title.
/// Returns `true` only when the share promise resolves successfully.
#[cfg(target_arch = "wasm32")]
pub async fn share_with_title(text: &str, title: &str) -> bool {
    let Some(window) = web_sys::window() else {
        return false;
    };
    let navigator = window.navigator();

    let data = ShareData::new();
    data.set_text(text);
    data.set_title(title);

    navigator.can_share_with_data(&data)
        && JsFuture::from(navigator.share_with_data(&data))
            .await
            .is_ok()
}

/// Shares text + image via the platform share sheet.
///
/// On iOS/macOS, uses `UIActivityViewController` with both text and image.
/// On other platforms, falls back to text-only clipboard copy.
#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
#[allow(clippy::unused_async)]
pub async fn share_text_and_image(text: &str, image_bytes: &[u8]) -> ShareResult {
    if native_share_text_and_image(text, image_bytes) {
        return ShareResult::Shared;
    }
    copy_to_clipboard(text).await;
    ShareResult::ClipboardFallback
}

#[cfg(all(
    not(target_arch = "wasm32"),
    not(any(target_os = "ios", target_os = "macos", target_os = "android"))
))]
#[allow(clippy::unused_async)]
pub async fn share_text_and_image(text: &str, _image_bytes: &[u8]) -> ShareResult {
    copy_to_clipboard(text).await;
    ShareResult::ClipboardFallback
}

#[cfg(target_arch = "wasm32")]
pub async fn share_text_and_image(text: &str, image_bytes: &[u8]) -> ShareResult {
    if let Some(result) = try_share_with_image(text, image_bytes).await {
        return result;
    }
    if share_with_title(text, "oo").await {
        return ShareResult::TextOnly;
    }
    copy_to_clipboard(text).await;
    ShareResult::ClipboardFallback
}

#[cfg(target_arch = "wasm32")]
async fn try_share_with_image(text: &str, image_bytes: &[u8]) -> Option<ShareResult> {
    let len = u32::try_from(image_bytes.len()).ok()?;
    let uint8 = Uint8Array::new_with_length(len);
    uint8.copy_from(image_bytes);

    let parts = Array::of1(&uint8.buffer());
    let opts = BlobPropertyBag::new();
    opts.set_type("image/webp");
    let blob = Blob::new_with_buffer_source_sequence_and_options(&parts, &opts).ok()?;

    let file_parts = Array::of1(&blob);
    let mut file_opts = web_sys::FilePropertyBag::new();
    file_opts.type_("image/webp");
    let file =
        web_sys::File::new_with_blob_sequence_and_options(&file_parts, "oo-qr.webp", &file_opts)
            .ok()?;

    let files = Array::of1(&file);
    let data = ShareData::new();
    data.set_text(text);
    data.set_title("oo");
    data.set_files(&files);

    let navigator = web_sys::window()?.navigator();
    if !navigator.can_share_with_data(&data) {
        return None;
    }
    JsFuture::from(navigator.share_with_data(&data))
        .await
        .ok()?;
    Some(ShareResult::TextOnly)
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
    use base64::engine::{Engine, general_purpose::URL_SAFE_NO_PAD};
    let payload = format!("{username}|{dht_key}");
    format!("oo://chat?data={}", URL_SAFE_NO_PAD.encode(payload))
}

/// Builds the compact identity format: `oo:username#dht_key`
pub fn compact_identity(username: &str, dht_key: &str) -> String {
    format!("oo:{username}#{dht_key}")
}
