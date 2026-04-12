#![allow(non_snake_case)]

use std::{
    thread,
    time::{Duration, Instant},
};

use crate::config;

use v4l::{
    Format, FourCC,
    buffer::Type,
    io::traits::CaptureStream,
    prelude::*,
};

pub struct QRScannerPlugin;

impl QRScannerPlugin {
    pub fn new() -> Result<Self, &'static str> {
        Ok(Self)
    }
}

pub(super) fn plugin_can_scan(_: &QRScannerPlugin) -> bool {
    Device::new(0).is_ok()
}

pub(super) fn plugin_scan(_: &QRScannerPlugin) -> String {
    scan_loop().unwrap_or_default()
}

fn scan_loop() -> Option<String> {
    let mut dev = Device::new(0).ok()?;

    // Request GREY (8-bit luma) so rqrr can decode directly.
    // If the driver rejects it, fall back to whatever it picks (e.g. YUYV).
    let grey_fmt = Format::new(640, 480, FourCC::new(b"GREY"));
    let actual = dev.set_format(&grey_fmt).ok()?;
    let is_grey = actual.fourcc == FourCC::new(b"GREY");
    let width = actual.width as usize;
    let height = actual.height as usize;

    let mut stream = MmapStream::with_buffers(&mut dev, Type::VideoCapture, 4).ok()?;

    let deadline = Instant::now() + Duration::from_secs(config::qr::SCAN_TIMEOUT_SECS);
    while Instant::now() < deadline {
        if let Ok((buf, _meta)) = stream.next() {
            let luma = if is_grey {
                buf.to_vec()
            } else {
                yuyv_to_luma(buf, width, height)
            };
            if let Some(code) = decode_qr(&luma, width, height) {
                return Some(code);
            }
        }
        thread::sleep(Duration::from_millis(config::qr::POLL_INTERVAL_MS));
    }
    None
}

/// Convert YUYV (4:2:2) to greyscale by extracting the Y channel.
fn yuyv_to_luma(yuyv: &[u8], width: usize, height: usize) -> Vec<u8> {
    let pixel_count = width * height;
    let mut luma = Vec::with_capacity(pixel_count);
    // YUYV packs two pixels in 4 bytes: [Y0, U, Y1, V]
    for chunk in yuyv.chunks_exact(4) {
        luma.push(chunk[0]);
        if luma.len() < pixel_count {
            luma.push(chunk[2]);
        }
    }
    luma
}

fn decode_qr(pixels: &[u8], width: usize, height: usize) -> Option<String> {
    let mut img = rqrr::PreparedImage::prepare_from_greyscale(width, height, |x, y| {
        pixels.get(y * width + x).copied().unwrap_or(0)
    });
    img.detect_grids()
        .into_iter()
        .find_map(|g| g.decode().ok().map(|(_, content)| content))
}
