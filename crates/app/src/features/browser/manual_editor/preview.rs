use std::sync::Arc;

use gentle_core::manual::{
    Capture,
    preview::{FULL_IMAGE, mark_segments},
};
use gpui_kit::*;

use crate::shared::{i18n::t, ui};

const MAX_WIDTH: Pixels = px(360.);

pub(super) fn decode(png: &[u8]) -> Option<Arc<RenderImage>> {
    let mut buffer = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    for pixel in buffer.pixels_mut() {
        pixel.0.swap(0, 2); // RenderImage expects BGRA.
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

pub(super) fn step(id: &str, capture: Option<&Capture>, image: Option<&Arc<RenderImage>>) -> Div {
    let Some((capture, image)) = capture.zip(image) else {
        let label = t("No image");
        return div()
            .debug_selector(|| label.into())
            .text_xs()
            .text_color(ui::muted())
            .child(label);
    };
    let crop = capture.crop.unwrap_or(FULL_IMAGE);
    let [width, height] = capture.dimensions.map(f64::from);
    let ratio = ((width * crop.width) / (height * crop.height)) as f32;
    let image = image.clone();
    let marks = capture.marks.clone();
    div()
        .debug_selector(|| format!("manual-step-preview-{id}"))
        .w_full()
        .max_w(MAX_WIDTH)
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    let width = f64::from(f32::from(bounds.size.width));
                    let height = f64::from(f32::from(bounds.size.height));
                    if width <= 0. || height <= 0. {
                        return;
                    }
                    // Place the full PNG so the crop coincides with the preview bounds.
                    let image_width = (width / crop.width) as f32;
                    let image_height = (height / crop.height) as f32;
                    if !image_width.is_finite() || !image_height.is_finite() {
                        return;
                    }
                    let original = Bounds::new(
                        bounds.origin
                            - point(
                                px(crop.x as f32 * image_width),
                                px(crop.y as f32 * image_height),
                            ),
                        size(px(image_width), px(image_height)),
                    );
                    let _ =
                        window.paint_image(bounds, original, Corners::default(), image, 0, false);
                    if marks.is_empty() {
                        return;
                    }
                    let at = |[x, y]: [f64; 2]| bounds.origin + point(px(x as f32), px(y as f32));
                    let mut path = PathBuilder::stroke(px(2.));
                    for mark in marks {
                        for [from, to] in mark_segments(mark, crop, [width, height]) {
                            path.move_to(at(from));
                            path.line_to(at(to));
                        }
                    }
                    if let Ok(path) = path.build() {
                        window.with_content_mask(Some(ContentMask { bounds }), |window| {
                            window.paint_path(path, ui::accent());
                        });
                    }
                },
            )
            .w_full()
            .aspect_ratio(ratio),
        )
}
