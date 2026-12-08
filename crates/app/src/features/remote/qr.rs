use std::sync::Arc;

use gpui_kit::RenderImage;
use qrcode::{Color, QrCode};

const SCALE: u32 = 4;
const QUIET_ZONE: u32 = 4;

pub(super) fn render_image(url: &str) -> Option<Arc<RenderImage>> {
    let code = QrCode::new(url).ok()?;
    let side = (code.width() as u32 + 2 * QUIET_ZONE) * SCALE;
    // RenderImage expects BGRA; grayscale uses the same bytes in RGBA.
    let mut pixels = image::RgbaImage::from_pixel(side, side, image::Rgba([255; 4]));
    for y in 0..code.width() {
        for x in 0..code.width() {
            if code[(x, y)] == Color::Dark {
                let left = (x as u32 + QUIET_ZONE) * SCALE;
                let top = (y as u32 + QUIET_ZONE) * SCALE;
                for py in top..top + SCALE {
                    for px in left..left + SCALE {
                        pixels.put_pixel(px, py, image::Rgba([0, 0, 0, 255]));
                    }
                }
            }
        }
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
}

#[cfg(test)]
mod tests {
    use gpui_kit::size;

    use super::*;

    #[test]
    fn qr_has_scaled_finder_pattern_and_white_quiet_zone() {
        let image = render_image("osdy-remote://pair").unwrap();
        // This payload fits a version 2 symbol (25 modules), plus four quiet
        // modules on each side, with each module rendered at 4 px.
        let side = (25 + 8) * 4;
        assert_eq!(image.size(0), size(side.into(), side.into()));
        let bytes = image.as_bytes(0).unwrap();
        let pixel = |x, y| {
            let offset = ((y * side + x) * 4) as usize;
            &bytes[offset..offset + 4]
        };
        assert_eq!(pixel(15, 16), [255, 255, 255, 255]);
        assert_eq!(pixel(16, 16), [0, 0, 0, 255]);
        assert_eq!(pixel(19, 23), [0, 0, 0, 255]);
        assert_eq!(pixel(20, 23), [255, 255, 255, 255]);
    }
}
