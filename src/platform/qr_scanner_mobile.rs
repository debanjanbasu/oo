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
mod android_metadata {
    #[manganis::ffi("native/android")]
    extern "Kotlin" {
        pub type QRScannerPlugin;
        pub fn canScan(this: &QRScannerPlugin) -> String;
        pub fn scan(this: &QRScannerPlugin) -> String;
    }

    const _: () = {
        let _ = canScan as fn(&QRScannerPlugin) -> String;
        let _ = scan as fn(&QRScannerPlugin) -> String;
    };
}

#[cfg(target_os = "android")]
mod android_impl {
    use manganis::jni::objects::GlobalRef;

    use crate::platform::android_plugin::{call_string_no_args, load_activity_plugin};

    pub struct QRScannerPlugin {
        inner: GlobalRef,
    }

    impl QRScannerPlugin {
        pub fn new() -> Result<Self, String> {
            load_activity_plugin("com.oo.QRScannerPlugin", "QRScannerPlugin")
                .map(|inner| Self { inner })
        }
    }

    pub fn plugin_can_scan(plugin: &QRScannerPlugin) -> bool {
        call_string_no_args(&plugin.inner, "QRScannerPlugin", "canScan")
            .is_ok_and(|value| value.eq_ignore_ascii_case("true"))
    }

    pub fn plugin_scan(plugin: &QRScannerPlugin) -> String {
        call_string_no_args(&plugin.inner, "QRScannerPlugin", "scan").unwrap_or_default()
    }
}

#[cfg(target_os = "android")]
pub(super) use android_impl::QRScannerPlugin;

pub(super) fn plugin_can_scan(plugin: &QRScannerPlugin) -> bool {
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    {
        parse_ffi_bool_result(canScan(plugin))
    }
    #[cfg(target_os = "android")]
    {
        android_impl::plugin_can_scan(plugin)
    }
}

pub(super) fn plugin_scan(plugin: &QRScannerPlugin) -> String {
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    {
        normalize_ffi_result_string(scanSync(plugin))
    }
    #[cfg(target_os = "android")]
    {
        android_impl::plugin_scan(plugin)
    }
}
