//! Platform-agnostic async utilities (sleep, timers, spawning).

#[cfg(not(target_arch = "wasm32"))]
use anyhow::Context;
use anyhow::Result;
#[cfg(not(target_arch = "wasm32"))]
use std::time::{SystemTime, UNIX_EPOCH};
use std::{
    borrow::Cow,
    future::Future,
    io::{Error as IoError, ErrorKind},
    time::Duration,
};

#[cfg(target_arch = "wasm32")]
use std::{future::poll_fn, pin::pin, task::Poll};
#[cfg(target_os = "windows")]
use tokio::{
    runtime::{Builder, Handle},
    task::block_in_place,
};
#[cfg(target_arch = "wasm32")]
use {wasm_bindgen::UnwrapThrowExt, wasm_bindgen_futures::JsFuture};

/// Platform-agnostic timeout wrapper.
pub async fn timeout<F, T>(duration: Duration, future: F) -> Result<T, IoError>
where
    F: Future<Output = T>,
{
    #[cfg(not(target_arch = "wasm32"))]
    {
        tokio::time::timeout(duration, future)
            .await
            .map_err(|_| IoError::new(ErrorKind::TimedOut, "operation timed out"))
    }

    #[cfg(target_arch = "wasm32")]
    {
        let mut future = pin!(future);
        let mut delay = pin!(js_sleep(
            duration.as_millis().try_into().unwrap_or(u32::MAX)
        ));

        poll_fn(|cx| {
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

/// Runs a WinRT future from synchronous Windows bridge code.
///
/// Uses the current Tokio runtime when available, otherwise creates a
/// temporary current-thread runtime.
#[cfg(target_os = "windows")]
pub fn block_on_winrt<F>(future: F) -> Option<F::Output>
where
    F: Future,
{
    if let Ok(handle) = Handle::try_current() {
        return Some(block_in_place(|| handle.block_on(future)));
    }
    let runtime = Builder::new_current_thread().enable_all().build().ok()?;
    Some(runtime.block_on(future))
}

/// Platform-agnostic milliseconds since Unix epoch.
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
pub fn now_epoch_secs() -> u64 {
    now_epoch_millis() / 1000
}

/// Spawns an asynchronous task within the Dioxus runtime.
///
/// This is the safe entry point for all async tasks in the application.
/// It ensures that tasks are executed within the Dioxus runtime context
/// across all platforms, preventing panics when accessing signals.
pub fn spawn<F>(future: F)
where
    F: Future<Output = ()> + 'static,
{
    dioxus::prelude::spawn(future);
}

/// Spawns a CPU-intensive task on a background thread (native) or runs it immediately (WASM).
pub async fn spawn_blocking<F, R>(f: F) -> Result<R>
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    #[cfg(not(target_arch = "wasm32"))]
    {
        tokio::task::spawn_blocking(f)
            .await
            .context("blocking task panicked or was cancelled")
    }
    #[cfg(target_arch = "wasm32")]
    {
        Ok(f())
    }
}

/// Formats a millisecond timestamp as a relative time string (e.g. "5m ago", "2h ago").
///
/// Returns an empty string for timestamp 0, or "Just now" for sub-minute elapsed.
pub fn format_relative_time(millis: u64) -> Cow<'static, str> {
    format_relative_time_at(now_epoch_millis(), millis)
}

/// Formats a millisecond timestamp as a relative time string using a caller-provided `now`.
///
/// Useful when formatting many timestamps in one render pass, avoiding repeated clock reads.
pub fn format_relative_time_at(now_millis: u64, millis: u64) -> Cow<'static, str> {
    if millis == 0 {
        return Cow::Borrowed("");
    }
    let elapsed = now_millis.saturating_sub(millis);
    let mins = elapsed / 60_000;
    let hours = mins / 60;
    let days = hours / 24;

    if days > 0 {
        Cow::Owned(format!("{days}d ago"))
    } else if hours > 0 {
        Cow::Owned(format!("{hours}h ago"))
    } else if mins > 0 {
        Cow::Owned(format!("{mins}m ago"))
    } else {
        Cow::Borrowed("Just now")
    }
}

/// Formats a duration in seconds as a compact uptime string (e.g. "42s", "7m", "3h").
pub fn format_uptime(secs: u64) -> Cow<'static, str> {
    const SECS_PER_MINUTE: u64 = 60;
    const SECS_PER_HOUR: u64 = 3_600;
    if secs >= SECS_PER_HOUR {
        Cow::Owned(format!("{}h", secs / SECS_PER_HOUR))
    } else if secs >= SECS_PER_MINUTE {
        Cow::Owned(format!("{}m", secs / SECS_PER_MINUTE))
    } else {
        Cow::Owned(format!("{secs}s"))
    }
}
