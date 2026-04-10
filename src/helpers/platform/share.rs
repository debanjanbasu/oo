//! Platform-aware sharing utilities (Web Share API, clipboard, download).

/// Base URL for sharable landing page links.
pub const SHARE_BASE_URL: &str = "https://oo-app.pages.dev";

#[derive(Debug, Clone, Default)]
pub struct ShareBundle {
    pub title: Option<String>,
    pub deep_link: Option<String>,
    pub landing_url: Option<String>,
    pub raw_payload: Option<String>,
    pub pin: Option<String>,
    pub remaining_secs: Option<u64>,
    pub compact_identity: Option<String>,
    pub username: Option<String>,
}

impl ShareBundle {
    #[must_use]
    pub fn to_multiline_text(&self) -> String {
        let mut lines = Vec::<String>::new();
        if let Some(title) = &self.title {
            lines.push(title.clone());
        }
        if let Some(pin) = &self.pin {
            lines.push(format!("PIN: {pin}"));
        }
        if let Some(remaining) = self.remaining_secs {
            lines.push(format!("Time remaining: {remaining}s"));
        }
        if let Some(deep_link) = &self.deep_link {
            lines.push(format!("Deep link: {deep_link}"));
        }
        if let Some(landing_url) = &self.landing_url {
            lines.push(format!("Redirect link: {landing_url}"));
        }
        if let Some(raw_payload) = &self.raw_payload {
            lines.push(format!("Raw payload: {raw_payload}"));
        }
        if let Some(identity) = &self.compact_identity {
            lines.push(format!("Identity: {identity}"));
        }
        if let Some(username) = &self.username {
            lines.push(format!("Username: {username}"));
        }
        lines.join("\n")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareResult {
    #[cfg(target_arch = "wasm32")]
    ImageAndText,
    #[cfg(target_arch = "wasm32")]
    TextOnly,
    ClipboardFallback,
    #[cfg(target_arch = "wasm32")]
    Failed,
}

#[cfg(target_arch = "wasm32")]
use {
    crate::helpers::sync::background_errors::report_nonfatal,
    anyhow::{Context, Result},
    dioxus::document::eval,
    js_sys::{Array, Reflect, Uint8Array},
    wasm_bindgen::JsCast,
    wasm_bindgen_futures::JsFuture,
    web_sys::{Blob, BlobPropertyBag, FilePropertyBag, ShareData, Url},
};

#[cfg(target_arch = "wasm32")]
fn best_effort<T, E>(_result: Result<T, E>) {
    // Browser capability hooks and cleanup calls are intentionally fire-and-forget.
    // Failures here should not block the primary flow or fallback behavior.
}

#[cfg(target_arch = "wasm32")]
fn svg_blob(svg: &str) -> Result<Blob> {
    let bytes = svg.as_bytes();
    let len = u32::try_from(bytes.len()).context("SVG payload exceeds u32 length limit")?;
    let array = Uint8Array::new_with_length(len);
    array.copy_from(bytes);
    let parts = Array::of1(&array.buffer());
    let opts = BlobPropertyBag::new();
    opts.set_type("image/svg+xml");
    Blob::new_with_buffer_source_sequence_and_options(&parts, &opts)
        .map_err(|_| anyhow::anyhow!("failed to create SVG blob"))
}

#[cfg(target_arch = "wasm32")]
fn svg_file(blob: &Blob, filename: &str) -> Result<web_sys::File> {
    let file_bits = Array::of1(blob);
    let file_opts = FilePropertyBag::new();
    file_opts.set_type("image/svg+xml");
    web_sys::File::new_with_blob_sequence_and_options(&file_bits, filename, &file_opts)
        .map_err(|_| anyhow::anyhow!("failed to create SVG share file"))
}

#[cfg(target_arch = "wasm32")]
async fn share_data_with_files(
    navigator: &web_sys::Navigator,
    data: &ShareData,
    files: &Array,
) -> bool {
    best_effort(Reflect::set(data, &"files".into(), files));
    navigator.can_share_with_data(data)
        && JsFuture::from(navigator.share_with_data(data))
            .await
            .is_ok()
}

/// Attempts `navigator.share()` with a blob file, falling back to object-URL download.
/// Returns `true` if the native share dialog was used, `false` if it fell back to download.
#[cfg(target_arch = "wasm32")]
pub async fn share_image_svg(svg: &str, filename: &str) -> bool {
    let Some(window) = web_sys::window() else {
        report_nonfatal(
            "helpers.platform.share",
            "Web window unavailable for share_image_svg",
            "window is None",
        );
        return false;
    };

    let blob = match svg_blob(svg) {
        Ok(blob) => blob,
        Err(e) => {
            report_nonfatal("helpers.platform.share", "Failed to build SVG blob", e);
            return false;
        }
    };

    // Try native share with a File
    let navigator = window.navigator();
    let file = match svg_file(&blob, filename) {
        Ok(file) => Some(file),
        Err(e) => {
            report_nonfatal(
                "helpers.platform.share",
                "Failed to build SVG file for share",
                e,
            );
            None
        }
    };
    if let Some(file) = file {
        let files = Array::of1(&file);
        let data = ShareData::new();
        if share_data_with_files(&navigator, &data, &files).await {
            return true;
        }
    }

    // Fallback: trigger a download via object URL
    if let Err(e) = download_blob(&blob, filename, &window) {
        report_nonfatal(
            "helpers.platform.share",
            "Failed to trigger SVG download fallback",
            e,
        );
        return false;
    }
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

/// Native clipboard copy — no-op until a clipboard crate is added.
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::unused_async)]
pub async fn copy_to_clipboard(_text: &str) {}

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

// Native stubs — sharing is a web-only feature in this app.
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::unused_async)]
pub async fn share_image_svg(_svg: &str, _filename: &str) -> bool {
    false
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

#[cfg(target_arch = "wasm32")]
pub async fn share_image_with_text(
    svg: &str,
    image_filename: &str,
    text: &str,
    title: &str,
) -> ShareResult {
    let Some(window) = web_sys::window() else {
        report_nonfatal(
            "helpers.platform.share",
            "Web window unavailable for share_image_with_text",
            "window is None",
        );
        return ShareResult::Failed;
    };

    let blob = match svg_blob(svg) {
        Ok(blob) => Some(blob),
        Err(e) => {
            report_nonfatal(
                "helpers.platform.share",
                "Failed to create SVG blob for mixed share",
                e,
            );
            None
        }
    };
    if let Some(blob) = blob {
        let file = match svg_file(&blob, image_filename) {
            Ok(file) => Some(file),
            Err(e) => {
                report_nonfatal(
                    "helpers.platform.share",
                    "Failed to create SVG file for mixed share",
                    e,
                );
                None
            }
        };
        if let Some(file) = file {
            let files = Array::of1(&file);
            let data = ShareData::new();
            data.set_text(text);
            data.set_title(title);
            if share_data_with_files(&window.navigator(), &data, &files).await {
                return ShareResult::ImageAndText;
            }
        }
    }

    if share_with_title(text, title).await {
        return ShareResult::TextOnly;
    }

    copy_to_clipboard(text).await;
    ShareResult::ClipboardFallback
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::unused_async)]
pub async fn share_image_with_text(
    _svg: &str,
    _image_filename: &str,
    text: &str,
    _title: &str,
) -> ShareResult {
    copy_to_clipboard(text).await;
    ShareResult::ClipboardFallback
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

/// Builds the compact identity format: `oo:username#dht_key`
pub fn compact_identity(username: &str, dht_key: &str) -> String {
    format!("oo:{username}#{dht_key}")
}
