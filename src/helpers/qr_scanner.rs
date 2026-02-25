//! QR code scanner bridge.
//!
//! On iOS/macOS and Android, uses native camera FFI via `#[manganis::ffi]`.
//! On Windows, uses `MediaCapture` + `rqrr` for software QR decoding.
//! On other platforms, returns empty (no camera access).

#![allow(non_snake_case)]

use crate::helpers::async_utils::is_true;
#[cfg(not(target_arch = "wasm32"))]
use tokio::task::spawn_blocking;
#[cfg(target_arch = "wasm32")]
use dioxus::document::eval;

// ---------------------------------------------------------------------------
// iOS / macOS – Swift via ObjC runtime
// ---------------------------------------------------------------------------
#[cfg(any(target_os = "ios", target_os = "macos"))]
#[manganis::ffi("native/apple")]
extern "Swift" {
    pub type QRScannerPlugin;
    pub fn canScan(this: &QRScannerPlugin) -> String;
    pub fn scan(this: &QRScannerPlugin) -> String;
    pub fn scanImage(this: &QRScannerPlugin) -> String;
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
    use crate::helpers::async_utils::block_on_winrt;
    use windows::{
        Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
        Media::{
            Capture::{
                MediaCapture, MediaCaptureInitializationSettings, StreamingCaptureMode,
            },
            VideoFrame,
        },
        Storage::Streams::{Buffer, DataReader},
    };

    pub struct QRScannerPlugin;
    impl QRScannerPlugin {
        pub fn new() -> Result<Self, &'static str> {
            Ok(Self)
        }
    }

    pub fn canScan(_: &QRScannerPlugin) -> String {
        let ok = block_on_winrt(async {
            let settings = MediaCaptureInitializationSettings::new().ok()?;
            settings
                .SetStreamingCaptureMode(StreamingCaptureMode::Video)
                .ok()?;
            let capture = MediaCapture::new().ok()?;
            capture
                .InitializeWithSettingsAsync(&settings)
                .ok()?
                .await
                .ok()
        })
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
        capture.StartPreviewAsync().ok()?.await.ok()?;

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let mut result = None;
        while std::time::Instant::now() < deadline {
            if let Some(code) = try_decode_frame(&capture).await {
                result = Some(code);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }

        let _ = capture.StopPreviewAsync().ok()?.await;
        result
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
// Public API
// ---------------------------------------------------------------------------

/// Returns `true` if the device has a camera capable of QR scanning.
pub fn can_scan() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        true // Browser camera is checked at scan time via getUserMedia
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let Ok(plugin) = QRScannerPlugin::new() else {
            return false;
        };
        #[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
        {
            canScan(&plugin).ok().as_deref().is_some_and(is_true)
        }
        #[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "android")))]
        {
            is_true(&canScan(&plugin))
        }
    }
}

/// Synchronous QR scan (blocking FFI call). Not used on WASM.
#[cfg(not(target_arch = "wasm32"))]
fn scan_sync() -> String {
    let Ok(plugin) = QRScannerPlugin::new() else {
        return String::new();
    };
    #[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
    {
        scan(&plugin).ok().unwrap_or_default()
    }
    #[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "android")))]
    {
        scan(&plugin)
    }
}

/// Async QR scan. On native platforms, runs the blocking FFI call via
/// `spawn_blocking`; on WASM, uses browser `getUserMedia` + `BarcodeDetector`.
pub async fn scan_async() -> String {
    #[cfg(not(target_arch = "wasm32"))]
    {
        spawn_blocking(scan_sync).await.unwrap_or_default()
    }
    #[cfg(target_arch = "wasm32")]
    {
        let mut js = eval(r#"
            try {
                const stream = await navigator.mediaDevices.getUserMedia({
                    video: { facingMode: "environment" }
                });
                const video = document.getElementById("qr-preview");
                if (video) {
                    video.srcObject = stream;
                    await video.play();
                }

                const canvas = document.createElement("canvas");
                const ctx = canvas.getContext("2d");
                const detector = new BarcodeDetector({ formats: ["qr_code"] });

                // Store cleanup handle on window so stop_scan can cancel
                const result = await new Promise((resolve) => {
                    let attempts = 0;
                    const interval = setInterval(async () => {
                        attempts++;
                        if (attempts > 240) {
                            clearInterval(interval);
                            resolve("");
                            return;
                        }
                        if (!video || video.readyState < video.HAVE_ENOUGH_DATA) return;
                        canvas.width = video.videoWidth;
                        canvas.height = video.videoHeight;
                        ctx.drawImage(video, 0, 0);
                        try {
                            const codes = await detector.detect(canvas);
                            if (codes.length > 0) {
                                clearInterval(interval);
                                resolve(codes[0].rawValue);
                            }
                        } catch (_) {}
                    }, 250);
                    window.__oo_scan_cancel = () => {
                        clearInterval(interval);
                        resolve("");
                    };
                });

                stream.getTracks().forEach(t => t.stop());
                if (video) video.srcObject = null;
                canvas.remove();
                delete window.__oo_scan_cancel;
                dioxus.send(result);
            } catch (e) {
                dioxus.send("");
            }
        "#);
        js.recv::<String>().await.unwrap_or_default()
    }
}

/// Cancel an in-progress scan. No-op on native platforms.
#[allow(clippy::missing_const_for_fn)]
pub fn stop_scan() {
    #[cfg(target_arch = "wasm32")]
    {
        eval("if (window.__oo_scan_cancel) window.__oo_scan_cancel();");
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

/// Decodes a QR code from an uploaded image file via a hidden file input.
/// Returns the decoded string, or empty on failure/cancel.
#[cfg(target_arch = "wasm32")]
pub async fn decode_image_file() -> String {
    let mut js = eval(r#"
        try {
            const input = document.createElement("input");
            input.type = "file";
            input.accept = "image/*";
            const file = await new Promise((resolve) => {
                input.onchange = () => resolve(input.files[0] || null);
                input.click();
            });
            if (!file) { dioxus.send(""); return; }
            const bitmap = await createImageBitmap(file);
            const detector = new BarcodeDetector({ formats: ["qr_code"] });
            const codes = await detector.detect(bitmap);
            dioxus.send(codes.length > 0 ? codes[0].rawValue : "");
        } catch (_) {
            dioxus.send("");
        }
    "#);
    js.recv::<String>().await.unwrap_or_default()
}

#[cfg(target_os = "macos")]
pub async fn decode_image_file() -> String {
    spawn_blocking(|| {
        let Ok(plugin) = QRScannerPlugin::new() else {
            return String::new();
        };
        scanImage(&plugin).ok().unwrap_or_default()
    })
    .await
    .unwrap_or_default()
}

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "macos")))]
#[allow(clippy::unused_async)]
pub async fn decode_image_file() -> String {
    String::new()
}
