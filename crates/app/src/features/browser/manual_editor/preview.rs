use std::{cell::Cell, rc::Rc, sync::Arc};

use gentle_core::manual::{
    Capture, Mark,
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
    div()
        .debug_selector(|| format!("manual-step-preview-{id}"))
        .w_full()
        .max_w(MAX_WIDTH)
        .child(surface(capture, image, None, None))
}

pub(super) fn original(
    capture: &Capture,
    image: &Arc<RenderImage>,
    first: Option<[f64; 2]>,
    on_point: impl Fn(&[f64; 2], &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let hit = Rc::new(Cell::new(Bounds::default()));
    div()
        .id("manual-image-canvas")
        .debug_selector(|| "manual-image-canvas".into())
        .w_full()
        .max_w(MAX_WIDTH)
        .child(surface(capture, image, Some(hit.clone()), first))
        .on_click(move |event, window, cx| {
            let bounds = hit.get();
            let at = event.position();
            if bounds.contains(&at) && bounds.size.width > px(0.) && bounds.size.height > px(0.) {
                let local = at - bounds.origin;
                let unit = [local.x / bounds.size.width, local.y / bounds.size.height];
                on_point(&unit.map(f64::from), window, cx);
            }
        })
}

fn surface(
    capture: &Capture,
    image: &Arc<RenderImage>,
    hit: Option<Rc<Cell<Bounds<Pixels>>>>,
    first: Option<[f64; 2]>,
) -> impl IntoElement {
    let editing = hit.is_some();
    let crop = if editing {
        FULL_IMAGE
    } else {
        capture.crop.unwrap_or(FULL_IMAGE)
    };
    let boundary = capture.crop;
    let [width, height] = capture.dimensions.map(f64::from);
    let ratio = ((width * crop.width) / (height * crop.height)) as f32;
    let image = image.clone();
    let marks = capture.marks.clone();
    canvas(
        move |bounds, _, _| {
            if let Some(hit) = &hit {
                hit.set(bounds);
            }
        },
        move |bounds, (), window, cx| {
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
            let _ = window.paint_image(bounds, original, Corners::default(), image, 0, false);
            let at = |[x, y]: [f64; 2]| bounds.origin + point(px(x as f32), px(y as f32));
            let display = |[x, y]: [f64; 2]| at([x * width, y * height]);
            let stroke = |marks: &[Mark], thickness| {
                let mut path = PathBuilder::stroke(px(thickness));
                for &mark in marks {
                    for [from, to] in mark_segments(mark, crop, [width, height]) {
                        path.move_to(at(from));
                        path.line_to(at(to));
                    }
                }
                path.build()
            };
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                if let Some(boundary) = boundary.filter(|_| editing) {
                    let outline = [Mark::Rect(boundary)];
                    for (thickness, color) in [(5., ui::screen_bg()), (3., ui::warning())] {
                        if let Ok(path) = stroke(&outline, thickness) {
                            window.paint_path(path, color);
                        }
                    }
                }
                if !marks.is_empty()
                    && let Ok(path) = stroke(&marks, 2.)
                {
                    window.paint_path(path, ui::accent());
                }
                if editing {
                    for (index, mark) in marks.into_iter().enumerate() {
                        let anchor = match mark {
                            Mark::Rect(rect) => [rect.x, rect.y],
                            Mark::Arrow { from, .. } => from,
                        };
                        let at = display(anchor);
                        let text: SharedString = (index + 1).to_string().into();
                        let run = TextRun {
                            len: text.len(),
                            font: window.text_style().font(),
                            color: ui::fg(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let line = window.text_system().shape_line(text, px(11.), &[run], None);
                        let origin = point(
                            at.x.min(bounds.right() - line.width - px(4.)),
                            at.y.min(bounds.bottom() - px(14.)),
                        );
                        window.paint_quad(fill(
                            Bounds::new(origin, size(line.width + px(4.), px(14.))),
                            ui::screen_bg(),
                        ));
                        let _ = line.paint(
                            origin + point(px(2.), px(0.)),
                            px(14.),
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                    if let Some(p) = first {
                        let at = display(p);
                        for (edge, color) in [(10., ui::screen_bg()), (6., ui::fg())] {
                            let edge = px(edge);
                            window.paint_quad(fill(
                                Bounds::new(at - point(edge / 2., edge / 2.), size(edge, edge)),
                                color,
                            ));
                        }
                    }
                }
            });
        },
    )
    .w_full()
    .aspect_ratio(ratio)
}
