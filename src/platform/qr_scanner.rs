//! QR code scanner bridge.
//!
//! Platform implementations are split by target:
//! - iOS/macOS/Android: native FFI plugins
//! - Linux: V4L2 camera capture + `rqrr`
//! - Windows: `MediaCapture` + `rqrr`
//! - WASM: file-picker/camera + canvas decode + `rqrr`
//! - Other native targets: explicit compile failure

#![allow(non_snake_case)]

#[cfg(not(target_arch = "wasm32"))]
use crate::storage::background_errors::report_nonfatal;
#[cfg(not(target_arch = "wasm32"))]
use tokio::task::spawn_blocking;

#[cfg(target_os = "linux")]
#[path = "qr_scanner_linux.rs"]
mod linux_impl;
#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
#[path = "qr_scanner_mobile.rs"]
mod mobile_impl;
#[cfg(target_arch = "wasm32")]
#[path = "qr_scanner_wasm.rs"]
mod wasm_impl;
#[cfg(target_os = "windows")]
#[path = "qr_scanner_windows.rs"]
mod windows_impl;

#[cfg(target_os = "linux")]
use linux_impl::QRScannerPlugin;
#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
use mobile_impl::QRScannerPlugin;
#[cfg(target_os = "windows")]
use windows_impl::QRScannerPlugin;

#[cfg(not(any(
    target_os = "ios",
    target_os = "macos",
    target_os = "android",
    target_os = "linux",
    target_os = "windows",
    target_arch = "wasm32",
)))]
compile_error!(
    "Unsupported target for QR scanner: implement a platform plugin module before building."
);

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
fn plugin_can_scan(plugin: &QRScannerPlugin) -> bool {
    mobile_impl::plugin_can_scan(plugin)
}

#[cfg(target_os = "linux")]
fn plugin_can_scan(plugin: &QRScannerPlugin) -> bool {
    linux_impl::plugin_can_scan(plugin)
}

#[cfg(target_os = "windows")]
fn plugin_can_scan(plugin: &QRScannerPlugin) -> bool {
    windows_impl::plugin_can_scan(plugin)
}

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
fn plugin_scan(plugin: &QRScannerPlugin) -> String {
    mobile_impl::plugin_scan(plugin)
}

#[cfg(target_os = "linux")]
fn plugin_scan(plugin: &QRScannerPlugin) -> String {
    linux_impl::plugin_scan(plugin)
}

#[cfg(target_os = "windows")]
fn plugin_scan(plugin: &QRScannerPlugin) -> String {
    windows_impl::plugin_scan(plugin)
}

#[cfg(not(target_arch = "wasm32"))]
async fn run_native_scan(task: fn() -> String, context: &'static str) -> String {
    match spawn_blocking(task).await {
        Ok(value) => value,
        Err(e) => {
            report_nonfatal("helpers.platform.qr_scanner", context, e);
            String::new()
        }
    }
}

/// Returns `true` if the device has a camera capable of QR scanning.
pub fn can_scan() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()
            .and_then(|w| w.navigator().media_devices().ok())
            .is_some()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let Ok(plugin) = QRScannerPlugin::new() else {
            return false;
        };
        plugin_can_scan(&plugin)
    }
}

/// Synchronous QR scan (blocking FFI call). Not used on WASM.
#[cfg(not(target_arch = "wasm32"))]
fn scan_sync() -> String {
    let Ok(plugin) = QRScannerPlugin::new() else {
        report_nonfatal(
            "helpers.platform.qr_scanner",
            "QR scanner plugin unavailable",
            "plugin init failed",
        );
        return String::new();
    };
    plugin_scan(&plugin)
}

/// Async QR scan.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub async fn scan_async() -> String {
    #[cfg(not(target_arch = "wasm32"))]
    {
        run_native_scan(scan_sync, "QR scan failed").await
    }
    #[cfg(target_arch = "wasm32")]
    {
        wasm_impl::pick_file_and_decode(true)
            .await
            .unwrap_or_default()
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) use wasm_impl::decode_rgba;

/// Decode a QR code from any common image format (PNG, JPEG, GIF, WebP).
/// Uses the `image` crate for auto-detection and decoding.
pub fn decode_image_bytes(data: &[u8]) -> Option<String> {
    let img = image::load_from_memory(data).ok()?;
    let grey = img.to_luma8();
    let (w, h) = grey.dimensions();
    let raw = grey.into_raw();
    let w = w as usize;
    let h = h as usize;
    let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| {
        raw.get(y * w + x).copied().unwrap_or(0)
    });
    prepared
        .detect_grids()
        .into_iter()
        .find_map(|g| g.decode().ok().map(|(_, content)| content))
}
