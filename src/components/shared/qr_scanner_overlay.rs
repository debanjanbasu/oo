// NOTE: This file is intentionally kept as a single module (~313 LOC) because
// it is a single component (QrScannerOverlay) with platform-conditional logic
// (#[cfg] blocks for wasm32 vs native). Splitting by platform would duplicate
// the component signature and complicate the cfg gating.

//! Fullscreen camera QR scanner overlay.
//!
//! On WASM, uses `getUserMedia` for live camera feed with `rqrr` decode.
//! On native platforms, delegates to the existing platform FFI scanner.

use dioxus::prelude::*;

use crate::platform::qr_scanner;

#[cfg(target_arch = "wasm32")]
use crate::helpers::async_utils::sleep_ms;
#[cfg(target_arch = "wasm32")]
use js_sys::JSON;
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
const DECODE_INTERVAL_MS: u64 = 250;
#[cfg(target_arch = "wasm32")]
const VIDEO_ELEMENT_ID: &str = "oo-qr-video";
#[cfg(target_arch = "wasm32")]
const CANVAS_ELEMENT_ID: &str = "oo-qr-canvas";

#[cfg(not(target_arch = "wasm32"))]
fn render_native_overlay(
    cancel_click: impl FnMut(MouseEvent) + Copy + 'static,
    cancel_key: impl FnMut(KeyboardEvent) + Copy + 'static,
) -> Element {
    const CANCEL_BUTTON_CLASS: &str = "btn";

    rsx! {
        div {
            class: "fixed inset-0 z-50 bg-black/80 grid place-items-center",
            onkeydown: cancel_key,
            tabindex: "0",
            autofocus: true,
            div { class: "flex flex-col items-center gap-4",
                span { class: "icon-[line-md--loading-twotone-loop] text-white size-8" }
                p { class: "text-white", "Camera scanner active…" }
                button { class: CANCEL_BUTTON_CLASS, onclick: cancel_click, "Cancel" }
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn render_wasm_error_overlay(
    err: &str,
    cancel_click: impl FnMut(MouseEvent) + Copy + 'static,
) -> Element {
    rsx! {
        div { class: "fixed inset-0 z-50 bg-black/85 grid place-items-center p-4",
            div { class: "w-full max-w-sm rounded-box border border-base-content/20 bg-base-100/10 backdrop-blur-sm p-4 space-y-3",
                p { class: "text-white", "Camera unavailable" }
                p { class: "text-white/80", "{err}" }
                button {
                    class: "btn btn-sm w-full",
                    onclick: cancel_click,
                    "Close"
                }
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn render_wasm_scanner_overlay(
    cancel_click: impl FnMut(MouseEvent) + Copy + 'static,
    cancel_key: impl FnMut(KeyboardEvent) + Copy + 'static,
) -> Element {
    const CANCEL_BUTTON_CLASS: &str = "btn";

    rsx! {
        div {
            class: "pair-qr-overlay fixed inset-0 z-50 bg-black overflow-hidden",
            onkeydown: cancel_key,
            tabindex: "0",
            autofocus: true,
            video {
                id: VIDEO_ELEMENT_ID,
                class: "absolute inset-0 h-full w-full object-cover",
                autoplay: true,
                playsinline: true,
                muted: true,
            }

            canvas { id: CANVAS_ELEMENT_ID, class: "hidden" }

            div { class: "pointer-events-none absolute inset-0 bg-black/25" }

            div { class: "absolute inset-x-0 bottom-0 z-10 flex items-center justify-between px-4 pt-4 pb-[max(1rem,env(safe-area-inset-bottom))] bg-linear-to-t from-black/95 via-black/75 to-transparent",
                p { class: "text-white/80", "Point camera at a QR code" }
                button { class: CANCEL_BUTTON_CLASS, onclick: cancel_click, "Cancel" }
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn get_document() -> Option<web_sys::Document> {
    web_sys::window()?.document()
}

#[cfg(target_arch = "wasm32")]
fn attach_stream_to_video(stream: &MediaStream) {
    let Some(el) = get_document().and_then(|doc| doc.get_element_by_id(VIDEO_ELEMENT_ID)) else {
        return;
    };
    let Ok(video) = el.dyn_into::<HtmlVideoElement>() else {
        return;
    };
    video.set_src_object(Some(stream));
}

#[cfg(target_arch = "wasm32")]
async fn request_camera_stream() -> Option<MediaStream> {
    let window = web_sys::window()?;
    let media_devices = window.navigator().media_devices().ok()?;

    let constraints = MediaStreamConstraints::new();
    let video_constraint = JSON::parse(r#"{"facingMode":"environment"}"#).ok()?;
    constraints.set_video(&video_constraint);

    let promise = media_devices
        .get_user_media_with_constraints(&constraints)
        .ok()?;
    JsFuture::from(promise).await.ok()?.dyn_into().ok()
}

#[cfg(target_arch = "wasm32")]
fn canvas_context() -> Option<(HtmlCanvasElement, CanvasRenderingContext2d)> {
    let el = get_document()?.get_element_by_id(CANVAS_ELEMENT_ID)?;
    let canvas: HtmlCanvasElement = el.dyn_into().ok()?;
    // The decode loop reads pixels back every frame via `get_image_data`, so hint
    // the browser to keep this canvas CPU-backed (avoids the Canvas2D
    // "willReadFrequently" readback-performance warning).
    let opts = JSON::parse(r#"{"willReadFrequently":true}"#).ok()?;
    let ctx: CanvasRenderingContext2d = canvas
        .get_context_with_context_options("2d", &opts)
        .ok()??
        .dyn_into()
        .ok()?;
    Some((canvas, ctx))
}

#[cfg(target_arch = "wasm32")]
fn decode_from_video_frame(
    canvas: &HtmlCanvasElement,
    ctx: &CanvasRenderingContext2d,
) -> Option<String> {
    let el = get_document()?.get_element_by_id(VIDEO_ELEMENT_ID)?;
    let video: HtmlVideoElement = el.dyn_into().ok()?;

    let vw = video.video_width();
    let vh = video.video_height();
    if vw == 0 || vh == 0 {
        return None;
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

    qr_scanner::decode_rgba(&rgba, vw as usize, vh as usize)
}

#[cfg(target_arch = "wasm32")]
fn stop_stream_tracks(stream: Signal<Option<MediaStream>>) {
    let Some(ref s) = *stream.read() else {
        return;
    };
    let tracks = s.get_tracks();
    for i in 0..tracks.length() {
        if let Ok(track) = tracks.get(i).dyn_into::<MediaStreamTrack>() {
            track.stop();
        }
    }
}

/// Fullscreen camera overlay that scans for QR codes.
///
/// Calls `on_result(Some(decoded_string))` on success, or `on_result(None)` on
/// cancel / camera error.
#[component]
pub fn QrScannerOverlay(on_result: EventHandler<Option<String>>) -> Element {
    // On native targets, delegate to the existing FFI scanner immediately.
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut done = use_signal(|| false);

        use_resource(move || async move {
            let result = qr_scanner::scan_async().await;
            if !*done.peek() {
                done.set(true);
                let value = if result.is_empty() { None } else { Some(result) };
                on_result.call(value);
            }
        });

        let cancel_click = move |_| {
            if !*done.peek() {
                done.set(true);
                on_result.call(None);
            }
        };

        let cancel_key = move |e: KeyboardEvent| {
            if e.key() == Key::Escape && !*done.peek() {
                done.set(true);
                on_result.call(None);
            }
        };

        return render_native_overlay(cancel_click, cancel_key);
    }

    // -----------------------------------------------------------------------
    // WASM: live camera via getUserMedia
    // -----------------------------------------------------------------------
    #[cfg(target_arch = "wasm32")]
    {
        // Session state.
        let stream: Signal<Option<MediaStream>> = use_signal(|| None);
        let mut error = use_signal(|| None::<String>);
        let mut done = use_signal(|| false);

        // Camera/session lifecycle: acquire stream on mount.
        let mut stream_w = stream;
        use_resource(move || async move {
            match request_camera_stream().await {
                Some(s) => stream_w.set(Some(s)),
                None => error.set(Some("Camera not available".to_string())),
            }
        });

        // Camera/session lifecycle: attach stream to the video element.
        let stream_for_effect = stream;
        use_effect(move || {
            let Some(ref s) = *stream_for_effect.read() else {
                return;
            };
            attach_stream_to_video(s);
        });

        // Decode loop: poll frames and decode QR payload.
        let stream_for_decode = stream;
        use_future(move || async move {
            loop {
                if stream_for_decode.read().is_some() || done() {
                    break;
                }
                sleep_ms(50).await;
            }
            if done() {
                return;
            }

            let Some((canvas, ctx)) = canvas_context() else {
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

                if let Some(content) = decode_from_video_frame(&canvas, &ctx) {
                    if !done() {
                        done.set(true);
                        on_result.call(Some(content));
                    }
                    break;
                }
            }
        });

        // Camera/session lifecycle: stop tracks on exit.
        let stop_tracks = move || stop_stream_tracks(stream);

        use_drop(move || {
            stop_tracks();
        });

        let cancel_click = move |_| {
            if !done() {
                done.set(true);
                stop_tracks();
                on_result.call(None);
            }
        };

        let cancel_key = move |e: KeyboardEvent| {
            if e.key() == Key::Escape && !done() {
                done.set(true);
                stop_tracks();
                on_result.call(None);
            }
        };

        if let Some(err) = error.read().as_ref() {
            return render_wasm_error_overlay(err, cancel_click);
        }

        render_wasm_scanner_overlay(cancel_click, cancel_key)
    }
}
