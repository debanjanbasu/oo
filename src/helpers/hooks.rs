//! Reusable Dioxus hooks.

use dioxus::prelude::*;

use crate::helpers::async_utils::sleep_ms;

/// A simple countdown timer that decrements every second.
///
/// Returns a `Signal<u64>` with the remaining seconds.
/// When the countdown reaches zero, the signal stays at 0.
#[allow(clippy::future_not_send)]
pub fn use_countdown(initial_secs: u64) -> Signal<u64> {
    let mut remaining = use_signal(|| initial_secs);
    use_future(move || async move {
        loop {
            let secs = remaining.read();
            if *secs > 0 {
                let new_secs = secs.saturating_sub(1);
                drop(secs);
                remaining.set(new_secs);
            } else {
                drop(secs);
            }
            sleep_ms(1000).await;
        }
    });
    remaining
}
