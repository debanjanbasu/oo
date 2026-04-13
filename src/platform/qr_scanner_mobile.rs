#![allow(non_snake_case)]

use crate::platform::ffi_boundary::{normalize_ffi_result_string, parse_ffi_bool_result};

#[cfg(any(target_os = "ios", target_os = "macos"))]
#[manganis::ffi("native/apple")]
extern "Swift" {
    pub type QRScannerPlugin;
    pub fn canScan(this: &QRScannerPlugin) -> String;
    pub fn scanSync(this: &QRScannerPlugin) -> String;
}

#[cfg(target_os = "android")]
#[manganis::ffi("native/android")]
extern "Kotlin" {
    pub type QRScannerPlugin;
    pub fn canScan(this: &QRScannerPlugin) -> String;
    pub fn scan(this: &QRScannerPlugin) -> String;
}

pub(super) fn plugin_can_scan(plugin: &QRScannerPlugin) -> bool {
    parse_ffi_bool_result(canScan(plugin))
}

pub(super) fn plugin_scan(plugin: &QRScannerPlugin) -> String {
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    {
        normalize_ffi_result_string(scanSync(plugin))
    }
    #[cfg(target_os = "android")]
    {
        normalize_ffi_result_string(scan(plugin))
    }
}
