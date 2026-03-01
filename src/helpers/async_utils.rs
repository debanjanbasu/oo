//! Platform-agnostic async utilities (sleep, timers).

use std::time::Duration;

#[cfg(target_arch = "wasm32")]
use std::future::Future;

#[cfg(not(target_arch = "wasm32"))]
pub async fn timeout<F: Future<Output = T>, T>(
    duration: Duration,
    future: F,
) -> Result<T, std::io::Error> {
    tokio::time::timeout(duration, future)
        .await
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "operation timed out"))
}

#[cfg(target_arch = "wasm32")]
pub async fn timeout<F: Future<Output = T>, T>(duration: Duration, future: F) -> Result<T, std::io::Error> {
    use gloo_timers::future::TimeoutFuture;
    use std::pin::Pin;
    use std::task::{Context, Poll};

    struct TimeoutWrapper<F> {
        future: F,
        delay: TimeoutFuture,
    }

    impl<F: Future> Future for TimeoutWrapper<F> {
        type Output = Result<F::Output, ()>;

        fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
            unsafe {
                let this = self.get_unchecked_mut();
                if let Poll::Ready(result) = Pin::new_unchecked(&mut this.future).poll(cx) {
                    return Poll::Ready(Ok(result));
                }
                match Pin::new(&mut this.delay).poll(cx) {
                    Poll::Ready(()) => Poll::Ready(Err(())),
                    Poll::Pending => Poll::Pending,
                }
            }
        }
    }

    TimeoutWrapper {
        future,
        delay: TimeoutFuture::new(duration.as_millis().try_into().unwrap_or(u32::MAX)),
    }
    .await
    .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "operation timed out"))
}

/// Platform-agnostic async sleep function.
pub async fn sleep_ms(ms: u64) {
    #[cfg(target_arch = "wasm32")]
    gloo_timers::future::TimeoutFuture::new(ms.try_into().unwrap_or(u32::MAX)).await;

    #[cfg(not(target_arch = "wasm32"))]
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

pub const fn is_true(s: &str) -> bool {
    s.eq_ignore_ascii_case("true")
}

#[cfg(target_os = "windows")]
pub fn block_on_winrt<F: std::future::Future>(f: F) -> Option<F::Output> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    Some(rt.block_on(f))
}
