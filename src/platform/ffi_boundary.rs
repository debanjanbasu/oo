//! Shared helpers for platform FFI boundary normalization.

/// Parse platform bool responses that cross FFI as strings.
#[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "android")))]
pub fn parse_ffi_bool(value: &str) -> bool {
    value.eq_ignore_ascii_case("true")
}

/// Normalize fallible FFI string payloads.
#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
pub fn normalize_ffi_result_string<E>(value: Result<String, E>) -> String {
    value.unwrap_or_default()
}

/// Parse fallible FFI bool payloads represented as strings.
#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
pub fn parse_ffi_bool_result<E>(value: Result<String, E>) -> bool {
    value
        .ok()
        .as_deref()
        .is_some_and(|text| text.eq_ignore_ascii_case("true"))
}
