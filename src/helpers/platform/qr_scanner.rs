//! QR code scanner bridge.
//!
//! On iOS/macOS and Android, uses native camera FFI via `#[manganis::ffi]`.
//! On Windows, uses `MediaCapture` + `rqrr` for software QR decoding.
//! On WASM, live camera via `getUserMedia` + canvas RGBA extraction + `rqrr`,
//! with file-picker fallback for image uploads.
//! On other platforms, returns empty (no camera access).

#![allow(non_snake_case)]

use crate::helpers::sync::background_errors::report_nonfatal;
#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
use crate::helpers::ffi_boundary::{normalize_ffi_result_string, parse_ffi_bool_result};
#[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "android", target_arch = "wasm32")))]
use crate::helpers::ffi_boundary::parse_ffi_bool;
#[cfg(not(target_arch = "wasm32"))]
use tokio::task::spawn_blocking;
#[cfg(target_arch = "wasm32")]
use {
    js_sys::Promise,
    rqrr::PreparedImage,
    wasm_bindgen::{prelude::*, JsCast},
    wasm_bindgen_futures::JsFuture,
    web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, HtmlInputElement, ImageBitmap},
};

#[cfg(target_os = "windows")]
use {
    crate::helpers::async_utils::{block_on_winrt, sleep_ms},
    std::time::{Duration, Instant},
    windows::{
        Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
        Media::Capture::{
            MediaCapture, MediaCaptureInitializationSettings, StreamingCaptureMode,
        },
        Storage::Streams::{Buffer, DataReader},
    },
};

// ---------------------------------------------------------------------------
// iOS / macOS – Swift via ObjC runtime
// ---------------------------------------------------------------------------
#[cfg(any(target_os = "ios", target_os = "macos"))]
#[manganis::ffi("native/apple")]
extern "Swift" {
    pub type QRScannerPlugin;
    pub fn canScan(this: &QRScannerPlugin) -> String;
    pub async fn scan(this: &QRScannerPlugin) -> String;
    pub async fn scanImage(this: &QRScannerPlugin) -> String;
}

// ---------------------------------------------------------------------------
// Android – Kotlin via JNI
// ---------------------------------------------------------------------------
#[cfg(target_os = "android")]
#[manganis::ffi("native/android")]
extern "Kotlin" {
    pub type QRScannerPlugin;
    pub fn canScan(this: &QRScannerPlugin) -> String;
    pub fn scan(this: &QRScannerPlugin) -> String;
}

// ---------------------------------------------------------------------------
// Windows – MediaCapture + rqrr for software QR decoding
// ---------------------------------------------------------------------------
#[cfg(target_os = "windows")]
mod windows_impl {
    use super::*;

    pub struct QRScannerPlugin;
    impl QRScannerPlugin {
        pub fn new() -> Result<Self, &'static str> {
            Ok(Self)
        }
    }

    async fn init_capture() -> Option<MediaCapture> {
        let settings = MediaCaptureInitializationSettings::new().ok()?;
        settings
            .SetStreamingCaptureMode(StreamingCaptureMode::Video)
            .ok()?;
        let capture = MediaCapture::new().ok()?;
        capture
            .InitializeWithSettingsAsync(&settings)
            .ok()?
            .await
            .ok()?;
        Some(capture)
    }

    pub fn canScan(_: &QRScannerPlugin) -> String {
        let ok = block_on_winrt(init_capture())
        .flatten()
        .is_some();
        if ok { "true" } else { "false" }.to_string()
    }

    pub fn scan(_: &QRScannerPlugin) -> String {
        block_on_winrt(async { scan_loop().await })
            .flatten()
            .unwrap_or_default()
    }

    async fn scan_loop() -> Option<String> {
        let capture = init_capture().await?;
        capture.StartPreviewAsync().ok()?.await.ok()?;

        let deadline = Instant::now() + Duration::from_secs(60);
        while Instant::now() < deadline {
            if let Some(code) = try_decode_frame(&capture).await {
                let _ = capture.StopPreviewAsync().ok()?.await;
                return Some(code);
            }
            sleep_ms(250).await;
        }

        let _ = capture.StopPreviewAsync().ok()?.await;
        None
    }

    async fn try_decode_frame(capture: &MediaCapture) -> Option<String> {
        let frame = capture.GetPreviewFrameAsync().ok()?.await.ok()?;
        let bitmap = frame.SoftwareBitmap().ok()?;
        let width = bitmap.PixelWidth().ok()? as u32;
        let height = bitmap.PixelHeight().ok()? as u32;

        let gray = if bitmap.BitmapPixelFormat().ok()? == BitmapPixelFormat::Gray8 {
            bitmap
        } else {
            SoftwareBitmap::Convert(&bitmap, BitmapPixelFormat::Gray8).ok()?
        };

        let pixel_count = width * height;
        let buffer = Buffer::Create(pixel_count).ok()?;
        gray.CopyToBuffer(&buffer).ok()?;

        let reader = DataReader::FromBuffer(&buffer).ok()?;
        let mut pixels = vec![0u8; pixel_count as usize];
        reader.ReadBytes(&mut pixels).ok()?;

        decode_qr(&pixels, width as usize, height as usize)
    }

    fn decode_qr(pixels: &[u8], width: usize, height: usize) -> Option<String> {
        let mut img = rqrr::PreparedImage::prepare_from_greyscale(width, height, |x, y| {
            pixels.get(y * width + x).copied().unwrap_or(0)
        });
        for grid in img.detect_grids() {
            if let Ok((_, content)) = grid.decode() {
                return Some(content);
            }
        }
        None
    }
}

// ---------------------------------------------------------------------------
// Fallback (Linux desktop — no camera access)
// ---------------------------------------------------------------------------
#[cfg(not(any(
    target_os = "ios",
    target_os = "macos",
    target_os = "android",
    target_os = "windows",
    target_arch = "wasm32",
)))]
mod fallback {
    pub struct QRScannerPlugin;
    impl QRScannerPlugin {
        pub fn new() -> Result<Self, &'static str> {
            Ok(Self)
        }
    }
    pub fn canScan(_: &QRScannerPlugin) -> String {
        "false".to_string()
    }
    pub fn scan(_: &QRScannerPlugin) -> String {
        String::new()
    }
}

// ---------------------------------------------------------------------------
// Unified internal imports
// ---------------------------------------------------------------------------
#[cfg(target_os = "windows")]
use windows_impl::*;
#[cfg(not(any(
    target_os = "ios",
    target_os = "macos",
    target_os = "android",
    target_os = "windows",
    target_arch = "wasm32",
)))]
use fallback::*;

// ---------------------------------------------------------------------------
// WASM: file-input → canvas RGBA → Rust grayscale → rqrr decode
// ---------------------------------------------------------------------------

/// Opens a file picker (with optional camera capture via `capture="environment"`),
/// draws the selected image onto an off-screen canvas, extracts RGBA pixels
/// directly via web-sys, then decodes QR codes in Rust with `rqrr`.
#[cfg(target_arch = "wasm32")]
async fn pick_and_decode_qr(capture: bool) -> String {
    pick_file_and_decode(capture).await.unwrap_or_default()
}

#[cfg(target_arch = "wasm32")]
async fn pick_file_and_decode(capture: bool) -> Option<String> {
    let window = web_sys::window()?;
    let document = window.document()?;

    let input: HtmlInputElement = document.create_element("input").ok()?.dyn_into().ok()?;
    input.set_type("file");
    input.set_accept("image/*");
    if capture {
        input.set_attribute("capture", "environment").ok()?;
    }

    // Resolve with the selected File on change, or null on cancel.
    let input_for_closure = input.clone();
    let promise = Promise::new(&mut move |resolve, _| {
        let input_for_change = input_for_closure.clone();
        let resolve_for_cancel = resolve.clone();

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
    });
    input.click();

    let file = JsFuture::from(promise).await.ok()?;
    if file.is_null() || file.is_undefined() {
        return None;
    }

    // createImageBitmap(file) → scale to max 640 px per side
    let bitmap: ImageBitmap =
        JsFuture::from(window.create_image_bitmap_with_blob(file.unchecked_ref()).ok()?)
            .await
            .ok()?
            .dyn_into()
            .ok()?;

    let (bw, bh) = (f64::from(bitmap.width()), f64::from(bitmap.height()));
    let scale = (640.0 / bw).min(640.0 / bh).min(1.0);
    let w = (bw * scale).round() as u32;
    let h = (bh * scale).round() as u32;

    // Draw onto off-screen canvas and extract RGBA pixels
    let canvas: HtmlCanvasElement = document.create_element("canvas").ok()?.dyn_into().ok()?;
    canvas.set_width(w);
    canvas.set_height(h);
    let ctx: CanvasRenderingContext2d = canvas.get_context("2d").ok()??.dyn_into().ok()?;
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
    decode_rgba(&rgba, w as usize, h as usize)
}

/// Convert RGBA pixels to greyscale and decode QR codes with `rqrr`.
#[cfg(target_arch = "wasm32")]
pub(crate) fn decode_rgba(rgba: &[u8], w: usize, h: usize) -> Option<String> {
    let mut img = PreparedImage::prepare_from_greyscale(w, h, |x, y| {
        let off = (y * w + x) * 4;
        rgba.get(off..off + 3).map_or(0, |px| {
            ((u16::from(px[0]) * 77 + u16::from(px[1]) * 150 + u16::from(px[2]) * 29) >> 8) as u8
        })
    });
    img.detect_grids()
        .into_iter()
        .find_map(|g| g.decode().ok().map(|(_, content)| content))
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
fn plugin_can_scan(plugin: &QRScannerPlugin) -> bool {
    parse_ffi_bool_result(canScan(plugin))
}

#[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "android", target_arch = "wasm32")))]
fn plugin_can_scan(plugin: &QRScannerPlugin) -> bool {
    parse_ffi_bool(&canScan(plugin))
}

#[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
fn plugin_scan(plugin: &QRScannerPlugin) -> String {
    normalize_ffi_result_string(scan(plugin))
}

#[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "android", target_arch = "wasm32")))]
fn plugin_scan(plugin: &QRScannerPlugin) -> String {
    scan(plugin)
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
fn plugin_scan_image(plugin: &QRScannerPlugin) -> String {
    normalize_ffi_result_string(scanImage(plugin))
}

#[cfg(not(any(target_os = "ios", target_os = "macos", target_arch = "wasm32")))]
fn plugin_scan_image(_: &QRScannerPlugin) -> String {
    String::new()
}

#[cfg(not(target_arch = "wasm32"))]
async fn run_native_scan(task: fn() -> String, context: &'static str) -> String {
    match spawn_blocking(task).await {
        Ok(value) => value,
        Err(e) => {
            report_nonfatal("helpers.platform.qr_scanner", context, e);
            String::new()
        }
    }
}

/// Returns `true` if the device has a camera capable of QR scanning.
pub fn can_scan() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()
            .and_then(|w| w.navigator().media_devices().ok())
            .is_some()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let Ok(plugin) = QRScannerPlugin::new() else {
            return false;
        };
        plugin_can_scan(&plugin)
    }
}

/// Synchronous QR scan (blocking FFI call). Not used on WASM.
#[cfg(not(target_arch = "wasm32"))]
fn scan_sync() -> String {
    let Ok(plugin) = QRScannerPlugin::new() else {
        report_nonfatal(
            "helpers.platform.qr_scanner",
            "QR scanner plugin unavailable",
            "plugin init failed",
        );
        return String::new();
    };
    plugin_scan(&plugin)
}

/// Async QR scan. On native platforms, runs the blocking FFI call via
/// `spawn_blocking`; on WASM, opens a file picker (with camera capture on
/// mobile) and decodes the resulting image with `rqrr`.
pub async fn scan_async() -> String {
    #[cfg(not(target_arch = "wasm32"))]
    {
        run_native_scan(scan_sync, "QR scan failed").await
    }
    #[cfg(target_arch = "wasm32")]
    {
        pick_and_decode_qr(true).await
    }
}

/// Synchronous image-file QR decode (blocking FFI call). Not used on WASM.
#[cfg(not(target_arch = "wasm32"))]
fn scan_image_sync() -> String {
    let Ok(plugin) = QRScannerPlugin::new() else {
        report_nonfatal(
            "helpers.platform.qr_scanner",
            "QR image decode plugin unavailable",
            "plugin init failed",
        );
        return String::new();
    };
    plugin_scan_image(&plugin)
}

/// Async image-file QR decode. Opens a file picker (no camera capture) and
/// decodes the selected image. Available on WASM and macOS.
pub async fn scan_image_file_async() -> String {
    #[cfg(not(target_arch = "wasm32"))]
    {
        run_native_scan(scan_image_sync, "QR image decode failed").await
    }
    #[cfg(target_arch = "wasm32")]
    {
        pick_and_decode_qr(false).await
    }
}

#[cfg(any(target_arch = "wasm32", target_os = "macos"))]
pub const fn can_decode_image_file() -> bool {
    true
}

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "macos")))]
pub const fn can_decode_image_file() -> bool {
    false
}
