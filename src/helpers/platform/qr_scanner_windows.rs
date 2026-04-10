#![allow(non_snake_case)]

use crate::helpers::async_utils::{block_on_winrt, sleep_ms};
use std::time::{Duration, Instant};
use windows::{
    Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
    Media::Capture::{MediaCapture, MediaCaptureInitializationSettings, StreamingCaptureMode},
    Storage::Streams::{Buffer, DataReader},
};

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

pub(super) fn plugin_can_scan(_: &QRScannerPlugin) -> bool {
    block_on_winrt(init_capture()).flatten().is_some()
}

pub(super) fn plugin_scan(_: &QRScannerPlugin) -> String {
    block_on_winrt(async { scan_loop().await })
        .flatten()
        .unwrap_or_default()
}

pub(super) fn plugin_scan_image(_: &QRScannerPlugin) -> String {
    String::new()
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

    let pixel_count_u64 = u64::from(width).checked_mul(u64::from(height))?;
    let pixel_count = u32::try_from(pixel_count_u64).ok()?;
    let buffer = Buffer::Create(pixel_count).ok()?;
    gray.CopyToBuffer(&buffer).ok()?;

    let reader = DataReader::FromBuffer(&buffer).ok()?;
    let pixel_len = usize::try_from(pixel_count).ok()?;
    let mut pixels = vec![0u8; pixel_len];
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
