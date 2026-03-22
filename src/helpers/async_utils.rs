//! Platform-agnostic async utilities (sleep, timers).

use anyhow::{Context, Result};
use std::{
    future::Future,
    io::{Error as IoError, ErrorKind},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[cfg(target_arch = "wasm32")]
use std::{pin::pin, task::Poll};
#[cfg(target_arch = "wasm32")]
use {wasm_bindgen::UnwrapThrowExt, wasm_bindgen_futures::JsFuture};

#[cfg(not(target_arch = "wasm32"))]
pub async fn timeout<F: Future<Output = T>, T>(
    duration: Duration,
    future: F,
) -> Result<T, IoError> {
    tokio::time::timeout(duration, future)
        .await
        .map_err(|_| IoError::new(ErrorKind::TimedOut, "operation timed out"))
}

#[cfg(target_arch = "wasm32")]
pub async fn timeout<F: Future<Output = T>, T>(
    duration: Duration,
    future: F,
) -> Result<T, IoError> {
    let mut future = pin!(future);
    let mut delay = pin!(js_sleep(
        duration.as_millis().try_into().unwrap_or(u32::MAX)
    ));

    std::future::poll_fn(|cx| {
        if let Poll::Ready(result) = future.as_mut().poll(cx) {
            return Poll::Ready(Ok(result));
        }
        match delay.as_mut().poll(cx) {
            Poll::Ready(()) => Poll::Ready(Err(IoError::new(
                ErrorKind::TimedOut,
                "operation timed out",
            ))),
            Poll::Pending => Poll::Pending,
        }
    })
    .await
}

/// Creates an async delay via `setTimeout` + `Promise` on WASM.
#[cfg(target_arch = "wasm32")]
async fn js_sleep(ms: u32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let _ = web_sys::window()
            .expect_throw("no global window")
            .set_timeout_with_callback_and_timeout_and_arguments_0(
                &resolve,
                i32::try_from(ms).unwrap_or(i32::MAX),
            );
    });
    let _ = JsFuture::from(promise).await;
}

/// Platform-agnostic async sleep function.
pub async fn sleep_ms(ms: u64) {
    #[cfg(target_arch = "wasm32")]
    js_sleep(ms.try_into().unwrap_or(u32::MAX)).await;

    #[cfg(not(target_arch = "wasm32"))]
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

/// Platform-agnostic milliseconds since Unix epoch.
///
/// Uses `js_sys::Date::now()` on WASM, `SystemTime` on native.
#[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
pub fn now_epoch_millis() -> u64 {
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now() as u64
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64
    }
}

/// Platform-agnostic seconds since Unix epoch.
#[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
pub fn now_epoch_secs() -> u64 {
    #[cfg(target_arch = "wasm32")]
    {
        (js_sys::Date::now() / 1000.0) as u64
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    }
}

pub const fn is_true(s: &str) -> bool {
    s.eq_ignore_ascii_case("true")
}

/// Spawns a CPU-intensive task on a background thread (native) or runs it immediately (WASM).
pub async fn spawn_thread_if_possible<F, R>(f: F) -> Result<R>
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    #[cfg(not(target_arch = "wasm32"))]
    {
        tokio::task::spawn_blocking(f)
            .await
            .context("spawn_cpu task panicked or was cancelled")
    }
    #[cfg(target_arch = "wasm32")]
    {
        Ok(f())
    }
}

#[cfg(target_os = "windows")]
pub fn block_on_winrt<F: Future>(f: F) -> Option<F::Output> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    Some(rt.block_on(f))
}
