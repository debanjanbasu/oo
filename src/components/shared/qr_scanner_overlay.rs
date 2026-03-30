//! Fullscreen camera QR scanner overlay.
//!
//! On WASM, uses `getUserMedia` for live camera feed with `rqrr` decode.
//! On native platforms, delegates to the existing platform FFI scanner.

use dioxus::prelude::*;

use crate::helpers::qr_scanner;

/// Fullscreen camera overlay that scans for QR codes.
///
/// Calls `on_result(decoded_string)` on success, or `on_result("")` on
/// cancel / camera error.
#[component]
pub fn QrScannerOverlay(on_result: EventHandler<String>) -> Element {
    // On native targets, delegate to the existing FFI scanner immediately.
    #[cfg(not(target_arch = "wasm32"))]
    {
        use_resource(move || async move {
            let result = qr_scanner::scan_async().await;
            on_result.call(result);
        });

        // Show a minimal overlay while the native scanner is active.
        return rsx! {
            div { class: "fixed inset-0 bg-black/80 grid place-items-center",
                div { class: "flex flex-col items-center gap-4",
                    span { class: "icon-[line-md--loading-twotone-loop] text-white size-8" }
                    p { class: "text-white text-sm", "Camera scanner active…" }
                    button {
                        class: "btn btn-sm btn-ghost text-white",
                        onclick: move |_| on_result.call(String::new()),
                        "Cancel"
                    }
                }
            }
        };
    }

    // -----------------------------------------------------------------------
    // WASM: live camera via getUserMedia
    // -----------------------------------------------------------------------
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::{prelude::*, JsCast};
        use wasm_bindgen_futures::JsFuture;
        use web_sys::{
            CanvasRenderingContext2d, HtmlCanvasElement, HtmlVideoElement, MediaStream,
            MediaStreamConstraints, MediaStreamTrack,
        };

        use crate::helpers::async_utils::sleep_ms;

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

        // Cancel handler.
        let cancel = move |_| {
            if !done() {
                done.set(true);
                stop_tracks();
                on_result.call(String::new());
            }
        };

        // If camera failed, just fire on_result and show nothing.
        if error.read().is_some() {
            on_result.call(String::new());
            return rsx! {};
        }

        rsx! {
            div { class: "fixed inset-0 bg-black flex flex-col",
                // Video feed fills remaining space.
                video {
                    id: "oo-qr-video",
                    class: "flex-1 h-0 w-full object-cover",
                    autoplay: true,
                    playsinline: true,
                    muted: true,
                }

                // Hidden canvas for pixel extraction.
                canvas { id: "oo-qr-canvas", class: "hidden" }

                // Bottom bar with hint and cancel.
                div { class: "shrink-0 flex items-center justify-between p-4 bg-black/60",
                    p { class: "text-white/70 text-xs", "Point camera at a QR code" }
                    button {
                        class: "btn btn-sm btn-ghost text-white",
                        onclick: cancel,
                        "Cancel"
                    }
                }
            }
        }
    }
}
