//! Platform-aware sharing utilities (Web Share API, clipboard, download).

// FFI function names (shareText, copyText) use camelCase per their native language conventions.
#![allow(non_snake_case)]

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
use base64::engine::{Engine, general_purpose::STANDARD};
#[cfg(not(target_arch = "wasm32"))]
use dioxus::logger::tracing::warn;

#[cfg(not(target_arch = "wasm32"))]
use super::share_urls::json_string;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareResult {
    Shared,
    #[cfg(target_arch = "wasm32")]
    TextOnly,
    ClipboardFallback,
}

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
use crate::platform::ffi_boundary::parse_ffi_bool_result;

use crate::storage::background_errors::report_nonfatal;

#[cfg(target_arch = "wasm32")]
use {
    anyhow::Result,
    js_sys::{Array, Uint8Array},
    wasm_bindgen::JsCast,
    wasm_bindgen_futures::JsFuture,
    web_sys::{Blob, BlobPropertyBag, HtmlDocument, ShareData, Url},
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
            if let Some(html_doc) = doc.dyn_ref::<HtmlDocument>() {
                best_effort(html_doc.exec_command("copy"));
            }
            if let Some(body) = doc.body() {
                best_effort(body.remove_child(el));
            }
        }
    }
}

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
#[allow(clippy::unused_async)]
pub async fn copy_to_clipboard(text: &str) {
    if !native_copy_text(text) {
        report_nonfatal("platform.share", "Native clipboard copy failed", "copy_to_clipboard returned false");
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
pub fn download_bytes(_bytes: &[u8], filename: &str, _mime: &str) {
    warn!("download_bytes is not supported on this platform (requested: {filename})");
}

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
    let file_opts = web_sys::FilePropertyBag::new();
    file_opts.set_type("image/webp");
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
    Some(ShareResult::Shared)
}
