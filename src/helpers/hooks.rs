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
            let val = *remaining.read();
            if val > 0 {
                sleep_ms(1000).await;
                let current = *remaining.read();
                if current > 0 {
                    remaining.set(current - 1);
                }
            } else {
                sleep_ms(100).await; // Idle poll — lightweight
            }
        }
    });
    remaining
}
