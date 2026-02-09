use dioxus::prelude::*;
use rand::RngExt;
use std::{iter::repeat_with, mem};

#[cfg(target_arch = "wasm32")]
use gloo_timers::future::TimeoutFuture;
#[cfg(not(target_arch = "wasm32"))]
use tokio::time::{Duration, sleep};

const GLITCH: &[u8] = b"!@#$%^&*+-<>?0123456789ABCDEFXYZ";

#[component]
pub fn GlitchText(
    text: ReadSignal<String>,
    #[props(default = 30)] delay_ms: u64,
    #[props(default = 2)] cycles: usize,
    #[props(default)] class: String,
) -> Element {
    let mut out = use_signal(&*text);
    let cycles = cycles.max(1);

    use_resource(move || async move {
        let current_text = text();
        let chars: Vec<char> = current_text.chars().collect();
        let len = chars.len();
        if len == 0 {
            return;
        }

        let mut buffer = String::with_capacity(current_text.len());
        let mut rng = rand::rng();

        for i in 0..=(len * cycles) {
            let revealed = i / cycles;
            buffer.clear();
            buffer.extend(&chars[..revealed]);

            // Modern functional pattern for filling the glitched part
            buffer.extend(
                repeat_with(|| {
                    let idx = rng.random_range(0..GLITCH.len());
                    GLITCH[idx] as char
                })
                .take(len - revealed),
            );

            {
                let mut writer = out.write();
                buffer = mem::replace(&mut *writer, buffer);
            }

            #[cfg(target_arch = "wasm32")]
            TimeoutFuture::new(delay_ms as u32).await;
            #[cfg(not(target_arch = "wasm32"))]
            sleep(Duration::from_millis(delay_ms)).await;
        }
        out.set(text());
    });

    rsx! {
        span { class, "{out}" }
    }
}
