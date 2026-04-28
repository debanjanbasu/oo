//! Platform-aware sharing utilities (Web Share API, clipboard, download).

// FFI function names (shareText, copyText) use camelCase per their native language conventions.
#![allow(non_snake_case)]

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
use base64::engine::{Engine, general_purpose::STANDARD};
#[cfg(all(
    not(target_arch = "wasm32"),
    not(any(target_os = "ios", target_os = "macos", target_os = "android"))
))]
use dioxus::logger::tracing::warn;

#[cfg(not(target_arch = "wasm32"))]
use super::share_urls::json_string;

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
use crate::platform::ffi_boundary::parse_ffi_bool_result;
use crate::storage::background_errors::report_nonfatal;

#[cfg(target_arch = "wasm32")]
#[path = "share_wasm.rs"]
mod wasm_impl;

#[cfg(target_arch = "wasm32")]
pub use wasm_impl::{copy_to_clipboard, download_bytes, share_text_and_image, share_with_title};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareResult {
    Shared,
    #[cfg(target_arch = "wasm32")]
    TextOnly,
    ClipboardFallback,
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
#[manganis::ffi("native/apple")]
extern "Swift" {
    pub type SharePlugin;
    pub fn shareText(this: &SharePlugin, text: String) -> String;
    pub fn copyText(this: &SharePlugin, text: String) -> String;
    pub fn shareFile(this: &SharePlugin, input: String) -> String;
}

#[cfg(target_os = "android")]
#[manganis::ffi("native/android")]
extern "Kotlin" {
    pub type SharePlugin;
    pub fn shareText(this: &SharePlugin, text: String) -> String;
    pub fn copyText(this: &SharePlugin, text: String) -> String;
    pub fn shareFile(this: &SharePlugin, input: String) -> String;
}

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
fn native_share_text_and_image(text: &str, image_bytes: &[u8]) -> bool {
    let Ok(plugin) = SharePlugin::new() else {
        report_nonfatal(
            "helpers.platform.share",
            "Native share plugin unavailable",
            "plugin init failed",
        );
        return false;
    };
    let b64 = STANDARD.encode(image_bytes);
    let payload = format!("{{\"text\":{},\"image\":\"{}\"}}", json_string(text), b64);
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

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
#[allow(clippy::unused_async)]
pub async fn copy_to_clipboard(text: &str) {
    if !native_copy_text(text) {
        report_nonfatal(
            "platform.share",
            "Native clipboard copy failed",
            "copy_to_clipboard returned false",
        );
    }
}

/// Clipboard copy via webview JS on desktop (Linux/Windows).
///
/// Tries `navigator.clipboard.writeText` first (requires a secure context),
/// then falls back to `document.execCommand("copy")` which works regardless
/// of URI scheme. Windows desktop uses `http://` (not secure), and Linux uses
/// a `dioxus://` custom scheme where secure-context support varies.
#[cfg(all(
    not(target_arch = "wasm32"),
    not(any(target_os = "ios", target_os = "macos", target_os = "android"))
))]
pub async fn copy_to_clipboard(text: &str) {
    let escaped = json_string(text);
    let js = format!(
        r#"(async () => {{
  try {{
    if (window.isSecureContext) {{
      await navigator.clipboard.writeText({escaped});
      return true;
    }}
  }} catch (_) {{}}
  try {{
    const ta = document.createElement("textarea");
    ta.value = {escaped};
    ta.style.position = "fixed";
    ta.style.opacity = "0";
    document.body.appendChild(ta);
    ta.select();
    const ok = document.execCommand("copy");
    document.body.removeChild(ta);
    return ok;
  }} catch (_) {{
    return false;
  }}
}})()"#
    );
    match dioxus::document::eval(&js).await {
        Ok(val) => {
            if val.to_string().contains("false") {
                warn!("Webview clipboard: both clipboard API and execCommand fallback failed");
                report_nonfatal(
                    "platform.share",
                    "Clipboard copy failed (both methods)",
                    "secure context unavailable and execCommand returned false",
                );
            }
        }
        Err(e) => {
            warn!("Webview clipboard eval error: {e:?}");
            report_nonfatal(
                "platform.share",
                "Clipboard copy failed via webview bridge",
                format!("{e:?}"),
            );
        }
    }
}

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
pub fn download_bytes(bytes: &[u8], filename: &str, _mime: &str) {
    let Ok(plugin) = SharePlugin::new() else {
        report_nonfatal(
            "platform.share",
            "Native share plugin unavailable for file export",
            "plugin init failed",
        );
        return;
    };
    let b64 = STANDARD.encode(bytes);
    let payload = format!(
        "{{\"filename\":{},\"data\":\"{}\"}}",
        json_string(filename),
        b64
    );
    if !parse_ffi_bool_result(shareFile(&plugin, payload)) {
        report_nonfatal(
            "platform.share",
            "Native file share failed",
            "shareFile returned false",
        );
    }
}

#[cfg(all(
    not(target_arch = "wasm32"),
    not(any(target_os = "ios", target_os = "macos", target_os = "android"))
))]
pub fn download_bytes(_bytes: &[u8], filename: &str, _mime: &str) {
    warn!("download_bytes is not supported on this platform (requested: {filename})");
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
