//! Animated "glitch" text effect that progressively reveals characters through
//! random noise, creating a hacker-style decode animation.

use std::mem;

use crate::helpers::async_utils::sleep_ms;
use dioxus::prelude::*;
use veilid_core::bytes::Bytes;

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
        // Get random bytes from Veilid's crypto for the entire animation
        let crypto = crate::helpers::encryption::get_cached_async_crypto_system().await;
        let Ok(crypto) = crypto else { return };
        let bytes_needed = (len * cycles + 1) * GLITCH.len();
        let random_bytes: Bytes = crypto.random_bytes(bytes_needed).await;
        let random_bytes: Vec<u8> = random_bytes.to_vec();

        // Total iterations = len * cycles; every `cycles` ticks one more char is "revealed".
        for i in 0..=(len * cycles) {
            let revealed = i / cycles;
            buffer.clear();
            // Already-decoded prefix: real characters.
            buffer.extend(&chars[..revealed]);
            // Remaining suffix: random glitch noise.
            buffer.extend(
                random_bytes
                    .iter()
                    .skip(i)
                    .take(len - revealed)
                    .map(|b| GLITCH[usize::from(*b) % GLITCH.len()] as char),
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
