use dioxus::prelude::*;
use rand::Rng;

#[cfg(target_arch = "wasm32")]
use gloo_timers::future::TimeoutFuture;
#[cfg(not(target_arch = "wasm32"))]
use tokio::time::{sleep, Duration};

const GLITCH: &[u8] = b"!@#$%^&*+-<>?0123456789ABCDEFXYZ";

#[component]
pub fn GlitchText(
    text: ReadSignal<String>,
    #[props(default = 30)] delay_ms: u64,
    #[props(default = 2)] cycles: usize,
    #[props(default)] class: String,
) -> Element {
    let mut out = use_signal(|| text.cloned());
    let cycles = cycles.max(1);

    use_future(move || async move {
        let text_owned = text.cloned();
        let chars: Vec<char> = text_owned.chars().collect();
        let len = chars.len();
        let mut rng = rand::rng();
        let mut buffer = String::with_capacity(text_owned.len());

        for i in 0..=(len * cycles) {
            let revealed = i / cycles;
            buffer.clear();
            buffer.extend(chars.iter().take(revealed).copied());
            for _ in revealed..len {
                let idx = rng.random_range(0..GLITCH.len());
                buffer.push(GLITCH[idx] as char);
            }

            out.set(buffer.clone());

            #[cfg(target_arch = "wasm32")]
            TimeoutFuture::new(delay_ms as u32).await;
            #[cfg(not(target_arch = "wasm32"))]
            sleep(Duration::from_millis(delay_ms)).await;
        }
        out.set(text_owned);
    });

    rsx! {
        span { class, "{out}" }
    }
}
