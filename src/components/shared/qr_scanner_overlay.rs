//! Fullscreen camera QR scanner overlay.
//!
//! On WASM, uses `getUserMedia` for live camera feed with `rqrr` decode.
//! On native platforms, delegates to the existing platform FFI scanner.

use dioxus::prelude::*;

use crate::helpers::qr_scanner;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_futures::JsFuture;
#[cfg(target_arch = "wasm32")]
use web_sys::{
    CanvasRenderingContext2d, HtmlCanvasElement, HtmlVideoElement, MediaStream,
    MediaStreamConstraints, MediaStreamTrack,
};
#[cfg(target_arch = "wasm32")]
use crate::helpers::async_utils::sleep_ms;

/// Fullscreen camera overlay that scans for QR codes.
///
/// Calls `on_result(decoded_string)` on success, or `on_result("")` on
/// cancel / camera error.
#[component]
pub fn QrScannerOverlay(on_result: EventHandler<String>) -> Element {
    const CANCEL_BUTTON_CLASS: &str = "btn btn-sm";
    const CANCEL_BUTTON_FULL_CLASS: &str = "btn btn-sm w-full";

    // On native targets, delegate to the existing FFI scanner immediately.
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut done = use_signal(|| false);

        use_resource(move || async move {
            let result = qr_scanner::scan_async().await;
            if !done() {
                done.set(true);
                on_result.call(result);
            }
        });

        let cancel_click = move |_| {
            if !done() {
                done.set(true);
                on_result.call(String::new());
            }
        };

        let cancel_key = move |e: KeyboardEvent| {
            if e.key() == Key::Escape && !done() {
                done.set(true);
                on_result.call(String::new());
            }
        };

        // Show a minimal overlay while the native scanner is active.
        return rsx! {
            div {
                class: "fixed inset-0 z-50 bg-black/80 grid place-items-center",
                onkeydown: cancel_key,
                tabindex: "0",
                autofocus: true,
                div { class: "flex flex-col items-center gap-4",
                    span { class: "icon-[line-md--loading-twotone-loop] text-white size-8" }
                    p { class: "text-white text-sm", "Camera scanner active…" }
                    button { class: CANCEL_BUTTON_CLASS, onclick: cancel_click, "Cancel" }
                }
            }
        };
    }

// -----------------------------------------------------------------------
// WASM: live camera via getUserMedia
// -----------------------------------------------------------------------
#[cfg(target_arch = "wasm32")]
{

        /// How often (ms) we grab a frame and attempt QR decode.
        const DECODE_INTERVAL_MS: u64 = 250;

        // Shared stream handle so both the decode loop and cleanup can stop it.
        let stream: Signal<Option<MediaStream>> = use_signal(|| None);
        let mut error = use_signal(|| None::<String>);
        let mut done = use_signal(|| false);

        // Acquire the camera stream once on mount.
        let mut stream_w = stream;
        use_resource(move || async move {
            let result: Option<MediaStream> = try {
                let window = web_sys::window()?;
                let media_devices = window.navigator().media_devices().ok()?;

                let constraints = MediaStreamConstraints::new();
                // Request rear camera; browser falls back to any camera if unavailable.
                let video_constraint =
                    js_sys::JSON::parse(r#"{"facingMode":"environment"}"#).ok()?;
                constraints.set_video(&video_constraint);

                let promise = media_devices
                    .get_user_media_with_constraints(&constraints)
                    .ok()?;
                let stream: MediaStream =
                    JsFuture::from(promise).await.ok()?.dyn_into().ok()?;
                stream
            };
            match result {
                Some(s) => stream_w.set(Some(s)),
                None => error.set(Some("Camera not available".to_string())),
            }
        });

        // Attach stream to the video element once available.
        let stream_for_effect = stream;
        use_effect(move || {
            let Some(ref s) = *stream_for_effect.read() else {
                return;
            };
            let Some(window) = web_sys::window() else {
                return;
            };
            let Some(document) = window.document() else {
                return;
            };
            let Some(el) = document.get_element_by_id("oo-qr-video") else {
                return;
            };
            let Ok(video) = el.dyn_into::<HtmlVideoElement>() else {
                return;
            };
            video.set_src_object(Some(s));
        });

        // Background decode loop.
        let stream_for_decode = stream;
        use_future(move || async move {
            // Wait for stream to be available.
            loop {
                if stream_for_decode.read().is_some() || done() {
                    break;
                }
                sleep_ms(50).await;
            }
            if done() {
                return;
            }

            // Get or create the hidden canvas for pixel extraction.
            let canvas_ctx: Option<(HtmlCanvasElement, CanvasRenderingContext2d)> = try {
                let window = web_sys::window()?;
                let document = window.document()?;
                let el = document.get_element_by_id("oo-qr-canvas")?;
                let canvas: HtmlCanvasElement = el.dyn_into().ok()?;
                let ctx: CanvasRenderingContext2d = canvas
                    .get_context("2d")
                    .ok()??
                    .dyn_into()
                    .ok()?;
                (canvas, ctx)
            };
            let Some((canvas, ctx)) = canvas_ctx else {
                return;
            };

            loop {
                if done() {
                    break;
                }
                sleep_ms(DECODE_INTERVAL_MS).await;
                if done() {
                    break;
                }

                // Read video dimensions and sync canvas.
                let decoded: Option<String> = try {
                    let window = web_sys::window()?;
                    let document = window.document()?;
                    let el = document.get_element_by_id("oo-qr-video")?;
                    let video: HtmlVideoElement = el.dyn_into().ok()?;

                    let vw = video.video_width();
                    let vh = video.video_height();
                    if vw == 0 || vh == 0 {
                        None?
                    }
                    canvas.set_width(vw);
                    canvas.set_height(vh);

                    ctx.draw_image_with_html_video_element(&video, 0.0, 0.0)
                        .ok()?;
                    let rgba = ctx
                        .get_image_data(0.0, 0.0, f64::from(vw), f64::from(vh))
                        .ok()?
                        .data()
                        .to_vec();

                    qr_scanner::decode_rgba(&rgba, vw as usize, vh as usize)?
                };

                if let Some(content) = decoded {
                    if !done() {
                        done.set(true);
                        on_result.call(content);
                    }
                    break;
                }
            }
        });

        // Stop all tracks helper.
        let stop_tracks = move || {
            if let Some(ref s) = *stream.read() {
                let tracks = s.get_tracks();
                for i in 0..tracks.length() {
                    if let Ok(track) = tracks.get(i).dyn_into::<MediaStreamTrack>() {
                        track.stop();
                    }
                }
            }
        };

        // Cleanup on unmount.
        use_drop(move || {
            stop_tracks();
        });

        // Cancel handlers.
        let cancel_click = move |_| {
            if !done() {
                done.set(true);
                stop_tracks();
                on_result.call(String::new());
            }
        };

        let cancel_key = move |e: KeyboardEvent| {
            if e.key() == Key::Escape && !done() {
                done.set(true);
                stop_tracks();
                on_result.call(String::new());
            }
        };

        // If camera failed, keep the overlay open and show an explicit error.
        if let Some(err) = error.read().as_ref() {
            return rsx! {
                div { class: "fixed inset-0 z-50 bg-black/85 grid place-items-center p-4",
                    div { class: "w-full max-w-sm rounded-box border border-base-content/20 bg-base-100/10 backdrop-blur-sm p-4 space-y-3",
                        p { class: "text-white text-sm font-semibold", "Camera unavailable" }
                        p { class: "text-white/80 text-xs", "{err}" }
                        button {
                            class: CANCEL_BUTTON_FULL_CLASS,
                            onclick: cancel_click,
                            "Close"
                        }
                    }
                }
            };
        }

        rsx! {
            div {
                class: "pair-qr-overlay fixed inset-0 z-50 bg-black overflow-hidden",
                onkeydown: cancel_key,
                tabindex: "0",
                autofocus: true,
                video {
                    id: "oo-qr-video",
                    class: "absolute inset-0 h-full w-full object-cover",
                    autoplay: true,
                    playsinline: true,
                    muted: true,
                }

                // Hidden canvas for pixel extraction.
                canvas { id: "oo-qr-canvas", class: "hidden" }

                // Slight dim over the camera feed so controls remain readable.
                div { class: "pointer-events-none absolute inset-0 bg-black/25" }

                // Bottom bar with hint and cancel.
                div { class: "absolute inset-x-0 bottom-0 z-10 flex items-center justify-between px-4 pt-4 pb-[max(1rem,env(safe-area-inset-bottom))] bg-linear-to-t from-black/95 via-black/75 to-transparent",
                    p { class: "text-white/80 text-xs", "Point camera at a QR code" }
                    button { class: CANCEL_BUTTON_CLASS, onclick: cancel_click, "Cancel" }
                }
            }
        }
    }
}
