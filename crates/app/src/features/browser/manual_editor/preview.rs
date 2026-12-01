use std::{cell::Cell, rc::Rc, sync::Arc};

use gentle_core::manual::{
    Capture, Mark, Rectangle,
    edit::{self, Annotation},
    preview::{
        FULL_IMAGE, HIGHLIGHT, Label, Point as UnitPoint, mark_segments, mark_stroke, project,
    },
};
use gpui_kit::{
    component::{
        Sizable as _,
        input::{Input, InputState},
    },
    *,
};

use gpui_kit::prelude::FluentBuilder as _;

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
        return div()
            .debug_selector(|| format!("manual-no-capture-preview-{id}"))
            .rounded_lg()
            .bg(ui::well())
            .p_3()
            .text_xs()
            .text_color(ui::muted())
            .child(t(if capture.is_none() {
                "No capture"
            } else {
                "No image"
            }));
    };
    let crop = capture.crop.unwrap_or(FULL_IMAGE);
    div()
        .debug_selector(|| format!("manual-step-preview-{id}"))
        .w_full()
        .max_w(MAX_WIDTH)
        .child(surface(
            capture.dimensions,
            image,
            Annotation::from(capture),
            crop,
            Overlay::default(),
            |_, _, _| {},
        ))
}

pub(super) fn thumbnail(
    id: &str,
    capture: Option<&Capture>,
    image: Option<&Arc<RenderImage>>,
) -> Div {
    let mut tile = div()
        .flex()
        .items_center()
        .justify_center()
        .w_full()
        .h(rems(4.))
        .rounded_md()
        .overflow_hidden()
        .bg(ui::panel());
    if let Some((capture, image)) = capture.zip(image) {
        let crop = capture.crop.unwrap_or(FULL_IMAGE);
        let [width, height] = capture.dimensions.map(f64::from);
        let ratio = (width * crop.width) / (height * crop.height);
        tile = tile
            .debug_selector(|| format!("manual-step-thumbnail-{id}"))
            .child(
                div()
                    .w_full()
                    .max_w(rems((4. * ratio) as f32))
                    .child(surface(
                        capture.dimensions,
                        image,
                        Annotation::from(capture),
                        crop,
                        Overlay::default(),
                        |_, _, _| {},
                    )),
            );
    } else {
        tile = tile
            .debug_selector(|| format!("manual-no-capture-thumbnail-{id}"))
            .text_xs()
            .text_color(ui::muted())
            .child(t(if capture.is_none() {
                "No capture"
            } else {
                "No image"
            }));
    }
    tile
}

pub(super) enum Pointer {
    Press(usize),
    Move,
    Release,
}

#[derive(Default)]
pub(super) struct Overlay {
    pub selected: Option<usize>,
    pub cropping: bool,
}

pub(super) struct EditSurface {
    pub annotation: Annotation,
    pub overlay: Overlay,
    pub gesturing: bool,
    pub drawing: bool,
    pub label: Option<(UnitPoint, Entity<InputState>)>,
}

pub(super) fn original(
    dimensions: [u32; 2],
    image: &Arc<RenderImage>,
    edit: EditSurface,
    callback: impl Fn(Pointer, UnitPoint, UnitPoint, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let hit = Rc::new(Cell::new(Bounds::default()));
    let callback = Rc::new(callback);
    let press = callback.clone();
    let press_bounds = hit.clone();
    let input = edit.label;
    div()
        .id("manual-image-canvas")
        .debug_selector(|| "manual-image-canvas".into())
        .relative()
        .w_full()
        .when(edit.drawing, |canvas| canvas.cursor_crosshair())
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            let bounds = press_bounds.get();
            if bounds.contains(&event.position)
                && let Some((p, size)) = unit_at(bounds, event.position)
            {
                press(Pointer::Press(event.click_count), p, size, window, cx);
            }
        })
        .child(surface(
            dimensions,
            image,
            edit.annotation,
            FULL_IMAGE,
            edit.overlay,
            move |bounds, window, _| {
                hit.set(bounds);
                if edit.gesturing {
                    let move_callback = callback.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture
                            && let Some((p, size)) = unit_at(bounds, event.position)
                        {
                            move_callback(Pointer::Move, p, size, window, cx);
                        }
                    });
                    let release = callback.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture
                            && event.button == MouseButton::Left
                            && let Some((p, size)) = unit_at(bounds, event.position)
                        {
                            release(Pointer::Release, p, size, window, cx);
                        }
                    });
                }
            },
        ))
        .when_some(input, |body, (at, input)| {
            body.child(
                div()
                    .absolute()
                    .left(relative((at[0] - 0.15).clamp(0., 0.62) as f32))
                    .top(relative(at[1].min(0.82) as f32))
                    .w(relative(0.38))
                    .min_w(px(64.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .debug_selector(|| "manual-image-label-input".into())
                    .child(Input::new(&input).small()),
            )
        })
}

fn unit_at(bounds: Bounds<Pixels>, at: Point<Pixels>) -> Option<(UnitPoint, UnitPoint)> {
    let widths = [bounds.size.width, bounds.size.height];
    if widths.into_iter().any(|v| v <= px(0.)) {
        return None;
    }
    let local = at - bounds.origin;
    Some((
        [local.x / widths[0], local.y / widths[1]].map(|v| f64::from(v).clamp(0., 1.)),
        widths.map(|v| f64::from(f32::from(v))),
    ))
}

fn surface(
    dimensions: [u32; 2],
    image: &Arc<RenderImage>,
    annotation: Annotation,
    crop: Rectangle,
    overlay: Overlay,
    listen: impl Fn(Bounds<Pixels>, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let [width, height] = dimensions.map(f64::from);
    let ratio = ((width * crop.width) / (height * crop.height)) as f32;
    let image = image.clone();
    canvas(
        |_, _, _| (),
        move |bounds, (), window, cx| {
            listen(bounds, window, cx);
            let width = f64::from(f32::from(bounds.size.width));
            let height = f64::from(f32::from(bounds.size.height));
            if width <= 0. || height <= 0. {
                return;
            }
            let display_size = [width, height];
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
            let at = |[x, y]: UnitPoint| bounds.origin + point(px(x as f32), px(y as f32));
            let display = |p| at(project(p, crop, display_size));
            let [r, g, b, _] = HIGHLIGHT;
            let red = rgb(u32::from_be_bytes([0, r, g, b]));
            let stroke = |mark: &Mark, thickness| {
                let mut path = PathBuilder::stroke(px(thickness));
                for [from, to] in mark_segments(mark, crop, display_size) {
                    path.move_to(at(from));
                    path.line_to(at(to));
                }
                path.build()
            };
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                for (index, mark) in annotation.marks.iter().enumerate() {
                    let selected = overlay.selected == Some(index);
                    if let Some(label) = Label::for_mark(mark, crop, display_size) {
                        let origin = at(label.origin);
                        let [w, h] = label.size.map(|v| px(v as f32));
                        let pill = Bounds::new(origin, size(w, h));
                        window.paint_quad(quad(
                            pill,
                            h / 2.,
                            red,
                            px(if selected { 2. } else { 0. }),
                            ui::fg(),
                            BorderStyle::default(),
                        ));
                        let font = px(label.font_size as f32);
                        let label: SharedString = label.text.into_owned().into();
                        let run = TextRun {
                            len: label.len(),
                            font: window.text_style().font(),
                            color: white(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let line = window.text_system().shape_line(label, font, &[run], None);
                        window.with_content_mask(Some(ContentMask { bounds: pill }), |window| {
                            let _ = line.paint(
                                origin + point((w - line.width) / 2., px(0.)),
                                h,
                                TextAlign::Left,
                                None,
                                window,
                                cx,
                            );
                        });
                    } else {
                        let thickness = mark_stroke(width) as f32;
                        if selected && let Ok(path) = stroke(mark, thickness + 3.) {
                            window.paint_path(path, ui::screen_bg());
                        }
                        if let Ok(path) = stroke(mark, thickness) {
                            window.paint_path(path, red);
                        }
                    }
                }
                let handles = if overlay.cropping {
                    if let Some(rect) = annotation.crop {
                        let start = display([rect.x, rect.y]);
                        let end = display([rect.x + rect.width, rect.y + rect.height]);
                        for (left, top, right, bottom) in [
                            (bounds.left(), bounds.top(), bounds.right(), start.y),
                            (bounds.left(), end.y, bounds.right(), bounds.bottom()),
                            (bounds.left(), start.y, start.x, end.y),
                            (end.x, start.y, bounds.right(), end.y),
                        ] {
                            window.paint_quad(fill(
                                Bounds::new(point(left, top), size(right - left, bottom - top)),
                                ui::backdrop(),
                            ));
                        }
                        if let Ok(path) = stroke(&Mark::Rect(rect), 2.) {
                            window.paint_path(path, ui::fg());
                        }
                        edit::rect_handles(rect).into()
                    } else {
                        vec![]
                    }
                } else {
                    overlay
                        .selected
                        .and_then(|index| annotation.marks.get(index))
                        .map_or_else(Vec::new, edit::mark_handles)
                };
                for (_, handle) in handles {
                    let center = display(handle);
                    let edge = px(edit::HANDLE_RADIUS as f32);
                    window.paint_quad(quad(
                        Bounds::new(center - point(edge / 2., edge / 2.), size(edge, edge)),
                        px(1.),
                        ui::fg(),
                        px(1.),
                        ui::screen_bg(),
                        BorderStyle::default(),
                    ));
                }
            });
        },
    )
    .w_full()
    .aspect_ratio(ratio)
}
