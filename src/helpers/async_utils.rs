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
