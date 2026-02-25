//! Platform-agnostic async utilities (sleep, timers).

#[cfg(target_arch = "wasm32")]
use gloo_timers::future::TimeoutFuture;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

/// Platform-agnostic async sleep function.
/// Uses `gloo_timers` on WASM targets and `tokio::time::sleep` on native targets.
pub async fn sleep_ms(ms: u64) {
    #[cfg(target_arch = "wasm32")]
    TimeoutFuture::new(ms.try_into().unwrap_or(u32::MAX)).await;
    #[cfg(not(target_arch = "wasm32"))]
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

/// Parses FFI string boolean results (`"true"` / `"false"`).
pub const fn is_true(s: &str) -> bool {
    s.eq_ignore_ascii_case("true")
}

/// Runs a WinRT async operation on a lightweight current-thread runtime.
#[cfg(target_os = "windows")]
pub fn block_on_winrt<F: std::future::Future>(f: F) -> Option<F::Output> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    Some(rt.block_on(f))
}
