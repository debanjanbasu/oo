//! Reusable Dioxus hooks.

use dioxus::prelude::*;

use crate::helpers::async_utils::sleep_ms;

/// A simple countdown timer that decrements every second.
///
/// Returns a `Signal<u64>` with the remaining seconds.
/// When the countdown reaches zero, the signal stays at 0 and the timer pauses.
/// Setting the signal to a non-zero value resumes the countdown.
///
/// Uses 1-second polling rather than timer-based scheduling. This is intentional:
/// the hook is client-side only, fires at most once per second, and the polling
/// approach avoids platform-specific timer APIs while staying trivially
/// cancellable via the Dioxus future lifecycle.
#[allow(clippy::future_not_send)]
pub fn use_countdown(initial_secs: u64) -> Signal<u64> {
    let mut remaining = use_signal(|| initial_secs);
    use_future(move || async move {
        loop {
            let current = *remaining.read();
            if current == 0 {
                // Paused — wait for external signal to resume
                // Use longer sleep when idle (1s instead of 100ms)
                sleep_ms(1000).await;
                continue;
            }
            sleep_ms(1000).await;
            let now = *remaining.read();
            if now > 0 {
                remaining.set(now.saturating_sub(1));
            }
        }
    });
    remaining
}
