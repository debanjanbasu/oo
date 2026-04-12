//! QR code rendering: generates WebP bytes from arbitrary data,
//! plus a ready-to-display [`ShareableQrData`] bundle used by `QrShareCard`.

use std::io::Cursor;

use anyhow::Result;
use base64::engine::{Engine, general_purpose::STANDARD};
use bytes::Bytes;
use image_webp::{ColorType, WebPEncoder};
use qrcode::{Color, QrCode};

use crate::helpers::spawn_blocking;

/// Pre-rendered QR code bundle ready for display and sharing.
#[derive(Clone)]
pub struct ShareableQrData {
    /// WebP bytes for download/share/display.
    pub webp: Bytes,
    /// Deep-link URL (e.g. `oo://chat?…` or `oo://pair?…`).
    pub link: String,
}

impl ShareableQrData {
    /// Renders `qr_payload` into WebP and pairs it with `link`.
    ///
    /// Must be called from an async context — the heavy rendering is
    /// offloaded via `spawn_blocking`.
    pub async fn generate(qr_payload: &str, link: String) -> Result<Self> {
        let payload = qr_payload.to_owned();
        let webp = spawn_blocking(move || {
            Ok::<_, anyhow::Error>(Bytes::from(render_webp(&payload, 16)?))
        })
        .await??;
        Ok(Self { webp, link })
    }
}

/// Returns a `data:image/webp;base64,…` URL for use in `<img src>`.
pub fn to_data_url(webp: &[u8]) -> String {
    format!("data:image/webp;base64,{}", STANDARD.encode(webp))
}

/// Renders `data` as a QR code WebP (lossless, 8-bit grayscale, scaled up).
/// Returns raw WebP bytes suitable for download/sharing/display.
// SAFETY: QR module dimensions and pixel indices are small (≤177×scale); well under u32::MAX and usize::MAX.
#[allow(clippy::cast_possible_truncation)]
pub fn render_webp(data: &str, scale: u32) -> Result<Vec<u8>> {
    let code = QrCode::new(data.as_bytes())?;
    let modules = code.to_colors();
    let qr_width = code.width();
    let quiet = 1_u32;
    let qr_width_u32 = u32::try_from(qr_width)
        .map_err(|_| anyhow::anyhow!("QR module width does not fit into u32"))?;
    let img_width = (qr_width_u32 + quiet * 2) * scale;
    let img_height = img_width;

    // L8: one byte per pixel, 0x00 = black, 0xFF = white
    let mut pixels = vec![0xFFu8; (img_width * img_height) as usize];

    for (i, color) in modules.iter().enumerate() {
        if *color == Color::Dark {
            let mx = (i % qr_width) as u32 + quiet;
            let my = (i / qr_width) as u32 + quiet;
            for dy in 0..scale {
                for dx in 0..scale {
                    let px = mx * scale + dx;
                    let py = my * scale + dy;
                    pixels[(py * img_width + px) as usize] = 0x00;
                }
            }
        }
    }

    let mut buf = Vec::new();
    WebPEncoder::new(Cursor::new(&mut buf)).encode(&pixels, img_width, img_height, ColorType::L8)?;
    Ok(buf)
}
