//! QR code rendering: generates an inline SVG string and PNG bytes from arbitrary data.

use std::io::Cursor;

use anyhow::Result;
use png::{BitDepth, ColorType, Encoder};
use qrcode::{render::svg, Color, QrCode};

/// Renders `data` as a QR code and returns a complete inline SVG string.
pub fn render_svg(data: &str) -> Result<String> {
    let code = QrCode::new(data.as_bytes())?;
    Ok(code.render::<svg::Color<'_>>().quiet_zone(true).build())
}

/// Renders `data` as a QR code PNG (8-bit grayscale, scaled up).
/// Returns raw PNG bytes suitable for download/sharing.
#[allow(clippy::cast_possible_truncation)]
pub fn render_png(data: &str, scale: u32) -> Result<Vec<u8>> {
    let code = QrCode::new(data.as_bytes())?;
    let modules = code.to_colors();
    let qr_width = code.width();
    let quiet = 1_u32;
    let qr_width_u32 = u32::try_from(qr_width).unwrap_or(0);
    let img_width = (qr_width_u32 + quiet * 2) * scale;
    let img_height = img_width;

    // Build raw grayscale (1 byte per pixel) image
    let mut pixels = vec![255u8; (img_width * img_height) as usize];
    for (i, color) in modules.iter().enumerate() {
        if *color == Color::Dark {
            let mx = (i % qr_width) as u32 + quiet;
            let my = (i / qr_width) as u32 + quiet;
            for dy in 0..scale {
                for dx in 0..scale {
                    let px = mx * scale + dx;
                    let py = my * scale + dy;
                    pixels[(py * img_width + px) as usize] = 0;
                }
            }
        }
    }

    // Encode using the png crate (proper DEFLATE compression)
    let mut buf = Vec::new();
    {
        let mut encoder = Encoder::new(Cursor::new(&mut buf), img_width, img_height);
        encoder.set_color(ColorType::Grayscale);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&pixels)?;
    }
    Ok(buf)
}
