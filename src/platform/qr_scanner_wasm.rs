use js_sys::{JSON, Promise};
use rqrr::PreparedImage;
use wasm_bindgen::{JsCast, prelude::*};
use wasm_bindgen_futures::JsFuture;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, HtmlInputElement, ImageBitmap};

use crate::config;

pub(crate) async fn pick_file_and_decode(capture: bool) -> Option<String> {
    let decoded: Option<String> = try {
        let window = web_sys::window()?;
        let document = window.document()?;

        let input: HtmlInputElement = document.create_element("input").ok()?.dyn_into().ok()?;
        input.set_type("file");
        input.set_accept("image/*");
        if capture {
            input.set_attribute("capture", "environment").ok()?;
        }

        let input_for_closure = input.clone();
        let window_for_closure = window.clone();
        let promise = Promise::new(&mut move |resolve, _| {
            let input_for_change = input_for_closure.clone();
            let resolve_for_cancel = resolve.clone();
            let resolve_for_focus = resolve.clone();
            let input_for_focus = input_for_closure.clone();

            let on_change = Closure::once(move || {
                let val = input_for_change
                    .files()
                    .and_then(|fl| fl.get(0))
                    .map_or(JsValue::NULL, Into::into);
                let _ = resolve.call1(&JsValue::NULL, &val);
            });
            input_for_closure.set_onchange(Some(on_change.as_ref().unchecked_ref()));
            on_change.forget();

            let on_cancel = Closure::once(move || {
                let _ = resolve_for_cancel.call1(&JsValue::NULL, &JsValue::NULL);
            });
            let _ = input_for_closure
                .add_event_listener_with_callback("cancel", on_cancel.as_ref().unchecked_ref());
            on_cancel.forget();

            // Some browsers do not reliably emit `cancel` for file pickers.
            // Resolve on window focus return as a fallback.
            let on_focus = Closure::once(move || {
                let val = input_for_focus
                    .files()
                    .and_then(|fl| fl.get(0))
                    .map_or(JsValue::NULL, Into::into);
                let _ = resolve_for_focus.call1(&JsValue::NULL, &val);
            });
            let _ = window_for_closure
                .add_event_listener_with_callback("focus", on_focus.as_ref().unchecked_ref());
            on_focus.forget();
        });
        input.click();

        let file = JsFuture::from(promise).await.ok()?;
        if file.is_null() || file.is_undefined() {
            return None;
        }

        let bitmap: ImageBitmap = JsFuture::from(
            window
                .create_image_bitmap_with_blob(file.unchecked_ref())
                .ok()?,
        )
        .await
        .ok()?
        .dyn_into()
        .ok()?;

        let (bw, bh) = (f64::from(bitmap.width()), f64::from(bitmap.height()));
        if bw <= 0.0 || bh <= 0.0 {
            return None;
        }
        let scale = (640.0 / bw).min(640.0 / bh).min(1.0);
        let w = (bw * scale).round().max(1.0) as u32;
        let h = (bh * scale).round().max(1.0) as u32;

        let canvas: HtmlCanvasElement = document.create_element("canvas").ok()?.dyn_into().ok()?;
        canvas.set_width(w);
        canvas.set_height(h);
        // This canvas exists only to read pixels back via `get_image_data`, so hint
        // the browser to keep it CPU-backed for faster readback.
        let opts = JSON::parse(r#"{"willReadFrequently":true}"#).ok()?;
        let ctx: CanvasRenderingContext2d = canvas
            .get_context_with_context_options("2d", &opts)
            .ok()??
            .dyn_into()
            .ok()?;
        ctx.draw_image_with_image_bitmap_and_dw_and_dh(
            &bitmap,
            0.0,
            0.0,
            f64::from(w),
            f64::from(h),
        )
        .ok()?;

        let rgba = ctx
            .get_image_data(0.0, 0.0, f64::from(w), f64::from(h))
            .ok()?
            .data()
            .to_vec();
        decode_rgba(&rgba, w as usize, h as usize)?
    };
    decoded
}

pub(crate) fn decode_rgba(rgba: &[u8], w: usize, h: usize) -> Option<String> {
    let mut img = PreparedImage::prepare_from_greyscale(w, h, |x, y| {
        let off = (y * w + x) * 4;
        rgba.get(off..off + 3).map_or(0, |px| {
            ((u16::from(px[0]) * config::qr::LUMA_R
                + u16::from(px[1]) * config::qr::LUMA_G
                + u16::from(px[2]) * config::qr::LUMA_B)
                >> 8) as u8
        })
    });
    img.detect_grids()
        .into_iter()
        .find_map(|g| g.decode().ok().map(|(_, content)| content))
}
