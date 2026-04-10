#![allow(non_snake_case)]

use crate::helpers::ffi_boundary::{normalize_ffi_result_string, parse_ffi_bool_result};

#[cfg(any(target_os = "ios", target_os = "macos"))]
#[manganis::ffi("native/apple")]
extern "Swift" {
    pub type QRScannerPlugin;
    pub fn canScan(this: &QRScannerPlugin) -> String;
    pub async fn scan(this: &QRScannerPlugin) -> String;
    pub async fn scanImage(this: &QRScannerPlugin) -> String;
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
    normalize_ffi_result_string(scan(plugin))
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
pub(super) fn plugin_scan_image(plugin: &QRScannerPlugin) -> String {
    normalize_ffi_result_string(scanImage(plugin))
}

#[cfg(target_os = "android")]
pub(super) fn plugin_scan_image(_: &QRScannerPlugin) -> String {
    String::new()
}
