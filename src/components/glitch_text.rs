use dioxus::prelude::*;
use rand::Rng;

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
    let mut out = use_signal(String::new);

    let chars = use_memo(move || {
        let text = text();
        let mut chars: Vec<char> = Vec::with_capacity(text.len());
        chars.extend(text.chars());
        chars
    });

    use_effect(move || {
        let chars = chars();
        spawn(async move {
            let mut rng = rand::rng();
            let len = chars.len();
            let mut buffer = String::with_capacity(len);

            for i in 0..len {
                for _ in 0..cycles {
                    buffer.clear();
                    buffer.extend(chars.iter().take(i).copied());
                    buffer.extend(
                        (i..len)
                            .map(|_| GLITCH[rng.random_range(0..GLITCH.len())] as char)
                    );

                    out.set(std::mem::replace(&mut buffer, String::with_capacity(len)));

                    #[cfg(not(target_arch = "wasm32"))]
                    sleep(Duration::from_millis(delay_ms)).await;
                    #[cfg(target_arch = "wasm32")]
                    TimeoutFuture::new(delay_ms as u32).await;
                }
            }

            out.set(chars.into_iter().collect());
        });
    });

    rsx! {
        span { class, "{out}" }
    }
}
