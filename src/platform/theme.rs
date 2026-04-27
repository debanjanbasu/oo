//! Cross-platform theme attribute synchronization.

#[cfg(not(target_arch = "wasm32"))]
use dioxus::prelude::*;

/// Applies `DaisyUI` `data-theme` onto the document root when supported.
///
/// On WASM, this uses typed `web_sys` APIs for `document.documentElement`.
/// On native targets, it falls back to `document::eval` (webview JS bridge).
pub fn sync_root_data_theme(data_theme: Option<&str>) {
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(window) = web_sys::window()
            && let Some(document) = window.document()
            && let Some(root) = document.document_element()
        {
            if let Some(theme) = data_theme {
                let _ = root.set_attribute("data-theme", theme);
            } else {
                let _ = root.remove_attribute("data-theme");
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        let js = data_theme.map_or_else(
            || "document.documentElement.removeAttribute('data-theme')".to_string(),
            |theme| format!("document.documentElement.setAttribute('data-theme','{theme}')"),
        );
        document::eval(&js);
    }
}
