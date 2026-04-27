use anyhow::Result;
use js_sys::{Array, Uint8Array};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, BlobPropertyBag, HtmlDocument, ShareData, Url};

use crate::storage::background_errors::report_nonfatal;

use super::ShareResult;

fn best_effort<T, E>(_result: Result<T, E>) {
    // Browser capability hooks and cleanup calls are intentionally fire-and-forget.
    // Failures here should not block the primary flow or fallback behavior.
}

/// Copies text to clipboard via the async Clipboard API, falling back to
/// `document.execCommand("copy")` on insecure contexts (HTTP).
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

/// Downloads a blob as a file by creating a temporary object URL and clicking a link.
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
    crate::nonfatal!("helpers.platform.share", "Failed to trigger byte download", download_blob(&blob, filename, &window));
}

/// Attempts `navigator.share()` with text + title.
/// Returns `true` only when the share promise resolves successfully.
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

pub async fn share_text_and_image(text: &str, image_bytes: &[u8]) -> ShareResult {
    if let Some(result) = try_share_with_image(text, image_bytes).await {
        return result;
    }
    report_nonfatal(
        "platform.share",
        "Share with image failed (browser API rejected), falling back to text-only",
        "Image file construction or Web Share API call was rejected by the browser",
    );
    if share_with_title(text, "oo").await {
        return ShareResult::TextOnly;
    }
    copy_to_clipboard(text).await;
    ShareResult::ClipboardFallback
}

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
