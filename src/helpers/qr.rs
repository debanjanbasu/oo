//! QR code rendering: generates an inline SVG string and PNG bytes from arbitrary data.

use anyhow::Result;
use qrcode::{Color, QrCode, render::svg};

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
    let img_width = (qr_width as u32 + quiet * 2) * scale;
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

    // Encode as minimal PNG (uncompressed DEFLATE)
    encode_grayscale_png(img_width, img_height, &pixels)
}

/// Minimal PNG encoder for 8-bit grayscale. Uses uncompressed DEFLATE (store blocks).
#[allow(clippy::cast_possible_truncation, clippy::unnecessary_wraps)]
fn encode_grayscale_png(width: u32, height: u32, pixels: &[u8]) -> Result<Vec<u8>> {
    let mut buf = Vec::new();

    // PNG signature
    buf.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

    // IHDR chunk
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(0); // color type: grayscale
    ihdr.extend_from_slice(&[0, 0, 0]); // compression, filter, interlace
    write_png_chunk(&mut buf, b"IHDR", &ihdr);

    // IDAT chunk — raw image data wrapped in zlib (uncompressed)
    // Each scanline: filter byte (0 = None) + width bytes
    let scanline_len = 1 + width as usize;
    let mut raw = Vec::with_capacity(scanline_len * height as usize);
    for y in 0..height as usize {
        raw.push(0); // filter: None
        let start = y * width as usize;
        raw.extend_from_slice(&pixels[start..start + width as usize]);
    }

    let idat_data = zlib_store(&raw);
    write_png_chunk(&mut buf, b"IDAT", &idat_data);

    // IEND chunk
    write_png_chunk(&mut buf, b"IEND", &[]);

    Ok(buf)
}

#[allow(clippy::cast_possible_truncation, clippy::trivially_copy_pass_by_ref)]
fn write_png_chunk(buf: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    buf.extend_from_slice(&(data.len() as u32).to_be_bytes());
    buf.extend_from_slice(chunk_type);
    buf.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(chunk_type);
    crc_input.extend_from_slice(data);
    buf.extend_from_slice(&png_crc32(&crc_input).to_be_bytes());
}

fn png_crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    crc ^ 0xFFFF_FFFF
}

/// Wraps raw bytes in a zlib container using DEFLATE store (no compression) blocks.
#[allow(clippy::cast_possible_truncation)]
fn zlib_store(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 64);
    // zlib header: CM=8, CINFO=7, FCHECK so header % 31 == 0
    out.extend_from_slice(&[0x78, 0x01]);

    // Split into DEFLATE store blocks (max 65535 bytes each)
    let max_block = 65535;
    let chunks: Vec<&[u8]> = data.chunks(max_block).collect();
    for (i, chunk) in chunks.iter().enumerate() {
        out.push(u8::from(i == chunks.len() - 1)); // BFINAL
        let len = chunk.len() as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes()); // NLEN
        out.extend_from_slice(chunk);
    }

    // Adler-32 checksum
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}
