//! Animated "glitch" text effect that progressively reveals characters through
//! random noise, creating a hacker-style decode animation.

use crate::helpers::async_utils::sleep_ms;
use dioxus::prelude::*;
use rand::RngExt;
use std::{iter::repeat_with, mem};

/// Character pool used for random glitch noise.
const GLITCH: &[u8] = b"!@#$%^&*+-<>?0123456789ABCDEFXYZ";

/// Progressively reveals `text` with random glitch characters.
///
/// Each tick reveals one more real character (left-to-right) while the
/// remaining positions cycle through random `GLITCH` chars for `cycles`
/// iterations per character, then settles to the final text.
#[component]
pub fn GlitchText(
    #[props(into)] text: ReadSignal<String>,
    #[props(default = 30)] delay_ms: u64,
    #[props(default = 2)] cycles: usize,
    #[props(default = "")] class: &'static str,
) -> Element {
    let mut out = use_signal(|| text.read().clone());
    let cycles = cycles.max(1);

    use_resource(move || async move {
        let current_text = text.read();
        let chars: Vec<char> = current_text.chars().collect();
        let len = chars.len();
        if len == 0 {
            return;
        }
        let mut buffer = String::with_capacity(current_text.len());
        let mut rng = rand::rng();
        // Total iterations = len * cycles; every `cycles` ticks one more char is "revealed".
        for i in 0..=(len * cycles) {
            let revealed = i / cycles;
            buffer.clear();
            // Already-decoded prefix: real characters.
            buffer.extend(&chars[..revealed]);
            // Remaining suffix: random glitch noise.
            buffer.extend(
                repeat_with(|| {
                    let idx = rng.random_range(0..GLITCH.len());
                    GLITCH[idx] as char
                })
                .take(len - revealed),
            );
            {
                // Swap buffers to reuse the allocation and minimise writes.
                let mut writer = out.write();
                buffer = mem::replace(&mut *writer, buffer);
            }
            sleep_ms(delay_ms).await;
        }
    });

    rsx! {
        span { class, "{out}" }
    }
}
