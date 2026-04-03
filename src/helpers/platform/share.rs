//! Platform-aware sharing utilities (Web Share API, clipboard, download).

/// Base URL for sharable landing page links.
pub const SHARE_BASE_URL: &str = "https://oo-app.pages.dev";

#[cfg(target_arch = "wasm32")]
use {
    js_sys::{Array, Reflect, Uint8Array},
    wasm_bindgen::JsCast,
    wasm_bindgen_futures::JsFuture,
    web_sys::{Blob, BlobPropertyBag, FilePropertyBag, ShareData, Url},
};

/// Attempts `navigator.share()` with the given text, falling back to clipboard copy.
/// Returns `true` if the native share dialog was used, `false` if it fell back to clipboard.
#[cfg(target_arch = "wasm32")]
pub async fn share_text(text: &str) -> bool {
    let Some(window) = web_sys::window() else {
        return false;
    };
    let navigator = window.navigator();

    let data = ShareData::new();
    data.set_text(text);

    if navigator.can_share_with_data(&data) {
        let promise = navigator.share_with_data(&data);
        let _ = JsFuture::from(promise).await;
        return true;
    }

    copy_to_clipboard(text).await;
    false
}

/// Attempts `navigator.share()` with a blob file, falling back to object-URL download.
/// Returns `true` if the native share dialog was used, `false` if it fell back to download.
#[cfg(target_arch = "wasm32")]
pub async fn share_image_svg(svg: &str, filename: &str) -> bool {
    let Some(window) = web_sys::window() else {
        return false;
    };

    let bytes = svg.as_bytes();
    let array = Uint8Array::new_with_length(bytes.len().try_into().unwrap_or(0));
    array.copy_from(bytes);
    let parts = Array::of1(&array.buffer());
    let mut opts = BlobPropertyBag::new();
    opts.set_type("image/svg+xml");
    let Ok(blob) = Blob::new_with_buffer_source_sequence_and_options(&parts, &opts) else {
        return false;
    };

    // Try native share with a File
    let navigator = window.navigator();
    let file_bits = Array::of1(&blob);
    let mut file_opts = FilePropertyBag::new();
    file_opts.set_type("image/svg+xml");
    if let Ok(file) = web_sys::File::new_with_blob_sequence_and_options(
        &file_bits,
        filename,
        &file_opts,
    ) {
        let files = Array::of1(&file);
        let data = ShareData::new();
        let _ = Reflect::set(&data, &"files".into(), &files);
        if navigator.can_share_with_data(&data) {
            let promise = navigator.share_with_data(&data);
            let _ = JsFuture::from(promise).await;
            return true;
        }
    }

    // Fallback: trigger a download via object URL
    download_blob(&blob, filename, &window);
    false
}

/// Copies text to clipboard via the async Clipboard API, falling back to
/// `document.execCommand("copy")` on insecure contexts (HTTP).
#[cfg(target_arch = "wasm32")]
pub async fn copy_to_clipboard(text: &str) {
    let Some(window) = web_sys::window() else {
        return;
    };
    if window.is_secure_context() {
        let _ = JsFuture::from(window.navigator().clipboard().write_text(text)).await;
    } else if let Some(doc) = window.document() {
        let ta = doc.create_element("textarea").ok();
        if let Some(el) = ta.as_ref().and_then(|e| e.dyn_ref::<web_sys::HtmlTextAreaElement>()) {
            el.set_value(text);
            if let Some(html_el) = el.dyn_ref::<web_sys::HtmlElement>() {
                html_el.style().set_property("position", "fixed").ok();
                html_el.style().set_property("opacity", "0").ok();
            }
            doc.body().map(|b| b.append_child(el));
            el.select();
            let _ = doc.exec_command_with_show_ui("copy", false);
            doc.body().map(|b| b.remove_child(el));
        }
    }
}

/// Native clipboard copy — no-op until a clipboard crate is added.
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::unused_async)]
pub async fn copy_to_clipboard(_text: &str) {}

/// Downloads a blob as a file by creating a temporary object URL and clicking a link.
#[cfg(target_arch = "wasm32")]
fn download_blob(blob: &Blob, filename: &str, window: &web_sys::Window) {
    let Ok(url) = Url::create_object_url_with_blob(blob) else {
        return;
    };
    let Some(document) = window.document() else {
        let _ = Url::revoke_object_url(&url);
        return;
    };
    if let Ok(el) = document.create_element("a") {
        let anchor = el.unchecked_ref::<web_sys::HtmlElement>();
        let _ = anchor.set_attribute("href", &url);
        let _ = anchor.set_attribute("download", filename);
        anchor.click();
        let closure = wasm_bindgen::closure::Closure::once(move || {
            let _ = Url::revoke_object_url(&url);
        });
        if let Some(w) = web_sys::window() {
            let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(
                closure.as_ref().unchecked_ref(),
                100,
            );
        }
        closure.forget();
    } else {
        let _ = Url::revoke_object_url(&url);
    }
}

/// Downloads raw bytes as a file directly (no share dialog).
#[cfg(target_arch = "wasm32")]
pub fn download_bytes(bytes: &[u8], filename: &str, mime: &str) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let array = Uint8Array::new_with_length(bytes.len().try_into().unwrap_or(0));
    array.copy_from(bytes);
    let parts = Array::of1(&array.buffer());
    let mut opts = BlobPropertyBag::new();
    opts.set_type(mime);
    let Ok(blob) = Blob::new_with_buffer_source_sequence_and_options(&parts, &opts) else {
        return;
    };
    download_blob(&blob, filename, &window);
}

#[cfg(not(target_arch = "wasm32"))]
pub const fn download_bytes(_bytes: &[u8], _filename: &str, _mime: &str) {}

// Native stubs — sharing is a web-only feature in this app.
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::unused_async)]
pub async fn share_text(_text: &str) -> bool {
    false
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::unused_async)]
pub async fn share_image_svg(_svg: &str, _filename: &str) -> bool {
    false
}

/// Attempts `navigator.share()` with text + title, falling back to clipboard copy.
#[cfg(target_arch = "wasm32")]
pub async fn share_with_title(text: &str, title: &str) -> bool {
    let Some(window) = web_sys::window() else {
        return false;
    };
    let navigator = window.navigator();

    let data = ShareData::new();
    data.set_text(text);
    data.set_title(title);

    if navigator.can_share_with_data(&data) {
        let promise = navigator.share_with_data(&data);
        let _ = JsFuture::from(promise).await;
        return true;
    }

    copy_to_clipboard(text).await;
    false
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::unused_async)]
pub async fn share_with_title(_text: &str, _title: &str) -> bool {
    false
}

/// Builds a contact share URL: `https://oo-app.pages.dev/#c/{username}/{dht_key}`
pub fn contact_share_url(username: &str, dht_key: &str) -> String {
    format!("{SHARE_BASE_URL}/#c/{username}/{dht_key}")
}

/// Builds a pairing share URL: `https://oo-app.pages.dev/#p/{payload}`
pub fn pairing_share_url(payload: &str) -> String {
    format!("{SHARE_BASE_URL}/#p/{payload}")
}

/// Builds the compact identity format: `oo:username#dht_key`
pub fn compact_identity(username: &str, dht_key: &str) -> String {
    format!("oo:{username}#{dht_key}")
}
