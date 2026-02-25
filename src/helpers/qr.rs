//! QR code rendering: generates an inline SVG string from arbitrary data.

use anyhow::Result;
use qrcode::{QrCode, render::svg};

/// Renders `data` as a QR code and returns a complete inline SVG string.
pub fn render_svg(data: &str) -> Result<String> {
    let code = QrCode::new(data.as_bytes())?;
    Ok(code.render::<svg::Color<'_>>().quiet_zone(true).build())
}
