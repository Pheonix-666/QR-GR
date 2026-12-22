use base64::{engine::general_purpose::STANDARD, Engine as _};
use image::codecs::png::PngEncoder;
use image::{ColorType, ImageEncoder, Rgb, RgbImage};
use qrcode::{Color, EcLevel, QrCode};

const DARK_COLOR: Rgb<u8> = Rgb([0x1a, 0x73, 0xe8]);
const LIGHT_COLOR: Rgb<u8> = Rgb([0xff, 0xff, 0xff]);
const QUIET_ZONE: usize = 2;
const TARGET_SIZE: u32 = 600;

/// Renders a high-error-correction QR code as a 600x600 PNG base64 Data URL
/// matching the previous Node `qrcode.toDataURL` styling (`#1a73e8` on `#ffffff`, margin 2).
pub fn generate_qr_data_url(content: &str) -> Result<String, String> {
    let code = QrCode::with_error_correction_level(content.as_bytes(), EcLevel::H)
        .map_err(|e| format!("QR encode error: {e}"))?;

    let modules = code.width();
    let total_modules = modules + QUIET_ZONE * 2;
    let total_modules_u32 = total_modules as u32;

    let mut img = RgbImage::from_pixel(TARGET_SIZE, TARGET_SIZE, LIGHT_COLOR);
    let colors = code.to_colors();

    // Scale with crisp integer pixels centered on the 600x600 white canvas
    // so module edges never blur during scanning.
    let scale = (TARGET_SIZE / total_modules_u32).max(1);
    let drawn_size = scale * total_modules_u32;
    let offset = TARGET_SIZE.saturating_sub(drawn_size) / 2;

    for row in 0..modules {
        for col in 0..modules {
            if colors[row * modules + col] == Color::Dark {
                let x0 = offset + ((col + QUIET_ZONE) as u32) * scale;
                let y0 = offset + ((row + QUIET_ZONE) as u32) * scale;
                for dy in 0..scale {
                    for dx in 0..scale {
                        let x = x0 + dx;
                        let y = y0 + dy;
                        if x < TARGET_SIZE && y < TARGET_SIZE {
                            img.put_pixel(x, y, DARK_COLOR);
                        }
                    }
                }
            }
        }
    }

    let mut png_bytes = Vec::new();
    let encoder = PngEncoder::new(&mut png_bytes);
    encoder
        .write_image(img.as_raw(), TARGET_SIZE, TARGET_SIZE, ColorType::Rgb8.into())
        .map_err(|e| format!("PNG encode error: {e}"))?;

    Ok(format!("data:image/png;base64,{}", STANDARD.encode(png_bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_png_data_url() {
        let data_url =
            generate_qr_data_url("http://localhost:3000/review/demo?qr=qr-demo-main").unwrap();
        let b64 = data_url
            .strip_prefix("data:image/png;base64,")
            .expect("missing png data URL prefix");
        let bytes = STANDARD.decode(b64).expect("invalid base64");
        // PNG magic bytes
        assert_eq!(&bytes[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        let decoded = image::load_from_memory(&bytes).expect("failed to decode png");
        assert_eq!(decoded.width(), TARGET_SIZE);
        assert_eq!(decoded.height(), TARGET_SIZE);
    }
}
