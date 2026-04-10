//! QR code scanner bridge.
//!
//! Platform implementations are split by target:
//! - iOS/macOS/Android: native FFI plugins
//! - Windows: `MediaCapture` + `rqrr`
//! - WASM: file-picker/camera + canvas decode + `rqrr`
//! - Other native targets: explicit compile failure

#![allow(non_snake_case)]

#[cfg(not(target_arch = "wasm32"))]
use crate::helpers::sync::background_errors::report_nonfatal;
#[cfg(not(target_arch = "wasm32"))]
use tokio::task::spawn_blocking;

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
#[path = "qr_scanner_mobile.rs"]
mod mobile_impl;
#[cfg(target_arch = "wasm32")]
#[path = "qr_scanner_wasm.rs"]
mod wasm_impl;
#[cfg(target_os = "windows")]
#[path = "qr_scanner_windows.rs"]
mod windows_impl;

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
use mobile_impl::QRScannerPlugin;
#[cfg(target_os = "windows")]
use windows_impl::QRScannerPlugin;

#[cfg(not(any(
    target_os = "ios",
    target_os = "macos",
    target_os = "android",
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

#[cfg(target_os = "windows")]
fn plugin_can_scan(plugin: &QRScannerPlugin) -> bool {
    windows_impl::plugin_can_scan(plugin)
}

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
fn plugin_scan(plugin: &QRScannerPlugin) -> String {
    mobile_impl::plugin_scan(plugin)
}

#[cfg(target_os = "windows")]
fn plugin_scan(plugin: &QRScannerPlugin) -> String {
    windows_impl::plugin_scan(plugin)
}

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
fn plugin_scan_image(plugin: &QRScannerPlugin) -> String {
    mobile_impl::plugin_scan_image(plugin)
}

#[cfg(target_os = "windows")]
fn plugin_scan_image(plugin: &QRScannerPlugin) -> String {
    windows_impl::plugin_scan_image(plugin)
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
        wasm_impl::pick_and_decode_qr(true).await
    }
}

/// Synchronous image-file QR decode (blocking FFI call). Not used on WASM.
#[cfg(not(target_arch = "wasm32"))]
fn scan_image_sync() -> String {
    let Ok(plugin) = QRScannerPlugin::new() else {
        report_nonfatal(
            "helpers.platform.qr_scanner",
            "QR image decode plugin unavailable",
            "plugin init failed",
        );
        return String::new();
    };
    plugin_scan_image(&plugin)
}

/// Async image-file QR decode.
pub async fn scan_image_file_async() -> String {
    #[cfg(not(target_arch = "wasm32"))]
    {
        run_native_scan(scan_image_sync, "QR image decode failed").await
    }
    #[cfg(target_arch = "wasm32")]
    {
        wasm_impl::pick_and_decode_qr(false).await
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) use wasm_impl::decode_rgba;

#[cfg(any(target_arch = "wasm32", target_os = "macos"))]
pub const fn can_decode_image_file() -> bool {
    true
}

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "macos")))]
pub const fn can_decode_image_file() -> bool {
    false
}
