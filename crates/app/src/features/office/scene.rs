//! Device-pixel camera and sprites. Labels are native elements drawn above the scene.

use std::{collections::HashMap, sync::Arc};

use gentle_core::office::{
    Rgb, SpriteKey, art,
    world::{Camera, Item, World},
};
use gpui_kit::component::{Sizable as _, button::Button, h_flex};
use gpui_kit::*;

use super::{DESKS, OfficeView};
use crate::shared::{i18n::t, ui};

// Retain animation frames between uses without keeping old offscreen variants forever.
const CACHE_BUDGET: usize = 96 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct SpriteCacheKey {
    sprite: SpriteKey,
    scale: u32,
    dimmed: bool,
    background: Rgb,
}

impl SpriteCacheKey {
    fn new(sprite: SpriteKey, scale: u32, dimmed: bool, background: Rgb) -> Self {
        Self {
            sprite,
            scale,
            dimmed,
            background,
        }
    }
}

struct CachedSprite {
    image: Option<Arc<RenderImage>>,
    size: (u32, u32),
    anchor: (i32, i32),
    last_used: u64,
}

impl CachedSprite {
    fn bytes(&self) -> usize {
        self.image
            .as_ref()
            .map_or(0, |_| self.size.0 as usize * self.size.1 as usize * 4)
    }
}

#[derive(Clone, Copy)]
struct Projection {
    camera: Camera,
    factor: f32,
    // The scene's top-left in device pixels, not window points.
    origin: (f32, f32),
}

impl Projection {
    fn device(self, at: (i32, i32)) -> (f32, f32) {
        let scale = self.camera.scale as f32;
        (
            self.origin.0 + (at.0 + self.camera.origin.0) as f32 * scale,
            self.origin.1 + (at.1 + self.camera.origin.1) as f32 * scale,
        )
    }

    fn point(self, at: (i32, i32)) -> Point<Pixels> {
        let (x, y) = self.device(at);
        point(px(x / self.factor), px(y / self.factor))
    }

    fn sprite_bounds(self, item: Item, size_dp: (u32, u32), anchor: (i32, i32)) -> Bounds<Pixels> {
        let (x, y) = self.device(item.at);
        Bounds::new(
            point(
                px((x - anchor.0 as f32) / self.factor),
                px((y - anchor.1 as f32) / self.factor),
            ),
            size(
                px(size_dp.0 as f32 / self.factor),
                px(size_dp.1 as f32 / self.factor),
            ),
        )
    }
}

#[derive(Default)]
pub(super) struct Scene {
    projection: Option<Projection>,
    clip: Option<Bounds<Pixels>>,
    images: HashMap<SpriteCacheKey, CachedSprite>,
    cache_environment: Option<(u32, f32, Rgb)>,
    frame: u64,
    bytes: usize,
}

impl Scene {
    pub(super) fn drop_images(&mut self, window: &mut Window) {
        for image in self.images.drain().filter_map(|(_, sprite)| sprite.image) {
            let _ = window.drop_image(image);
        }
        self.bytes = 0;
    }

    pub(super) fn hit<'a>(&self, world: &'a World, at: Point<Pixels>) -> Option<&'a str> {
        let p = self
            .projection
            .filter(|_| self.clip.is_some_and(|clip| clip.contains(&at)))?;
        world.hit(
            &p.camera,
            (
                f32::from(at.x) * p.factor - p.origin.0,
                f32::from(at.y) * p.factor - p.origin.1,
            ),
        )
    }

    /// Where the scene has `at` in the window.
    #[cfg(all(test, unix))]
    pub(super) fn point(&self, at: (i32, i32)) -> Point<Pixels> {
        self.projection.expect("the scene is drawn").point(at)
    }

    fn paint(&mut self, items: Vec<Item>, window: &mut Window) {
        let (Some(p), Some(clip)) = (self.projection, self.clip) else {
            return;
        };
        let color = Rgba::from(ui::well());
        let byte = |channel: f32| (channel * 255.).round() as u8;
        let background = Rgb(byte(color.r), byte(color.g), byte(color.b));
        let environment = (p.camera.scale, p.factor, background);
        if self.cache_environment != Some(environment) {
            self.drop_images(window);
            self.cache_environment = Some(environment);
        }
        // Don't drop an atlas tile while this frame still refers to it.
        if self.bytes > CACHE_BUDGET {
            let mut by_age: Vec<_> = self
                .images
                .iter()
                .filter(|(_, sprite)| sprite.image.is_some())
                .map(|(key, sprite)| (sprite.last_used, *key))
                .collect();
            by_age.sort_unstable_by_key(|(age, _)| *age);
            for (_, key) in by_age {
                if self.bytes <= CACHE_BUDGET {
                    break;
                }
                if let Some(sprite) = self.images.get_mut(&key) {
                    self.bytes -= sprite.bytes();
                    if let Some(image) = sprite.image.take() {
                        let _ = window.drop_image(image);
                    }
                }
            }
        }
        self.frame += 1;
        for item in items {
            let key = SpriteCacheKey::new(item.key, p.camera.scale, item.dimmed, background);
            // Remember geometry even for offscreen sprites: a zoomed frame
            // shouldn't redraw their base art or upload it just to clip it.
            let mut raw = None;
            let sprite = self.images.entry(key).or_insert_with(|| {
                let art = art::draw(key.sprite);
                let sprite = CachedSprite {
                    image: None,
                    size: (art.width * key.scale, art.height * key.scale),
                    anchor: (
                        art.anchor.0 * key.scale as i32,
                        art.anchor.1 * key.scale as i32,
                    ),
                    last_used: self.frame,
                };
                raw = Some(art);
                sprite
            });
            let at = p.sprite_bounds(item, sprite.size, sprite.anchor);
            if !clip.intersects(&at) {
                continue;
            }
            if sprite.image.is_none() {
                let mut art = raw.unwrap_or_else(|| art::draw(key.sprite));
                art::bgra(&mut art.rgba, key.dimmed.then_some(key.background));
                let scaled = art.scaled(key.scale);
                let buffer = image::RgbaImage::from_raw(scaled.width, scaled.height, scaled.rgba)
                    .expect("office sprite buffer matches its dimensions");
                sprite.image = Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])));
                self.bytes += sprite.bytes();
            }
            sprite.last_used = self.frame;
            if let Some(image) = &sprite.image {
                let _ = window.paint_image(clip, at, Corners::default(), image.clone(), 0, false);
            }
        }
    }
}

pub(super) fn element(view: Entity<OfficeView>) -> impl IntoElement {
    let paint_view = view.clone();
    canvas(
        move |bounds, window, cx| {
            let clip = window.content_mask().bounds.intersect(&bounds);
            let factor = window.scale_factor();
            let device = |point: Pixels| (f32::from(point) * factor).round();
            let snapped = Bounds::from_corners(
                point(
                    px(device(clip.left()) / factor),
                    px(device(clip.top()) / factor),
                ),
                point(
                    px(device(clip.right()) / factor),
                    px(device(clip.bottom()) / factor),
                ),
            );
            let (items, mut tags) = view.update(cx, |view, cx| {
                // Leave room for the title and the buttons above the rooms. The
                // stage still clips the art and signs to its own bounds.
                let rem = window.rem_size();
                let inset = (rem * 0.75).min(bounds.size.width / 4.);
                let above = (rem * 5.5).min(bounds.size.height / 3.);
                let left = device(bounds.left() + inset);
                let top = device(bounds.top() + above);
                let viewport = (
                    device(bounds.right() - inset) - left,
                    device(bounds.bottom() - inset.min(bounds.size.height / 4.)) - top,
                );
                let zoom = view.selected.as_deref().filter(|_| view.zoomed);
                let camera = view
                    .world
                    .place(viewport, zoom, (4. * factor).round() as u32);
                let projection = Projection {
                    camera,
                    factor,
                    origin: (left, top),
                };
                view.scene.projection = Some(projection);
                view.scene.clip = Some(snapped);
                let width = rems(11.)
                    .to_pixels(window.rem_size())
                    .min(px(166. * camera.scale as f32 / factor));
                (
                    view.world.draw_list(zoom),
                    tags(view, projection, bounds, clip, width, cx),
                )
            });
            window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                tags.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
            });
            (clip, items, tags)
        },
        move |_, (clip, items, mut tags), window, cx| {
            paint_view.update(cx, |view, _| view.scene.paint(items, window));
            window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                tags.paint(window, cx)
            });
        },
    )
    .size_full()
}

fn tags(
    view: &OfficeView,
    p: Projection,
    bounds: Bounds<Pixels>,
    clip: Bounds<Pixels>,
    width: Pixels,
    cx: &Context<OfficeView>,
) -> AnyElement {
    let mut overlay = div().w(bounds.size.width).h(bounds.size.height).relative();
    for session in &view.sessions {
        let id = &session.state.id;
        let selected = view.selected.as_ref() == Some(id);
        let Some(at) = view.world.sign(id).map(|at| p.point(at)) else {
            continue;
        };
        if !clip.contains(&at) {
            continue;
        }
        let title = session.title.clone();
        let pick = id.clone();
        let status = if session.state.needs_you {
            t("It needs you").to_owned()
        } else {
            format!("{}/{DESKS}", view.world.working_helpers(id))
        };
        let sign = Button::new(ElementId::Name(format!("office-sign-{id}").into()))
            .small()
            .outline()
            .w(width)
            .toggled(selected)
            .bg(if selected {
                ui::raised()
            } else {
                ui::popover_bg()
            })
            .border_color(if session.state.needs_you {
                ui::warning()
            } else if selected {
                ui::accent()
            } else {
                ui::border_strong()
            })
            .accessibility_label(format!("{title}, {status}"))
            .child(
                h_flex()
                    .w_full()
                    .gap_1p5()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(if session.state.needs_you {
                                ui::warning()
                            } else {
                                ui::muted()
                            })
                            .child(status),
                    ),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                cx.stop_propagation();
                this.choose(pick.clone(), event.click_count() >= 2, cx);
            }));
        overlay = overlay.child(
            div()
                .absolute()
                .left(at.x - bounds.left() - width / 2.)
                .bottom(bounds.bottom() - at.y)
                .child(sign),
        );
    }
    if let Some(session) = view
        .zoom_target()
        .and_then(|id| view.sessions.iter().find(|s| s.state.id == id))
    {
        // The desks' distance, so that two tags side by side don't overlap.
        let width = width.min(px(72. * p.camera.scale as f32 / p.factor));
        for (id, at) in view.world.helper_tags(&session.state.id) {
            let Some(helper) = session.state.helpers.iter().find(|h| h.id == id) else {
                continue;
            };
            let Some((name, _)) = view.world.helper_person(&session.state.id, &id) else {
                continue;
            };
            let role = &helper.agent;
            let role = role.strip_prefix("gentle-ai-").unwrap_or(role);
            let at = p.point(at);
            if !clip.contains(&at) {
                continue;
            }
            overlay = overlay.child(
                div()
                    .absolute()
                    .left(at.x - bounds.left() - width / 2.)
                    .top(at.y - bounds.top())
                    .w(width)
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .max_w_full()
                            .truncate()
                            .rounded_md()
                            .px_1p5()
                            .text_xs()
                            .text_color(ui::fg())
                            .bg(ui::popover_bg())
                            .child(format!("{name} · {role}")),
                    ),
            );
        }
    }
    overlay.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Rgb, SpriteCacheKey, SpriteKey};

    #[test]
    fn office_cache_distinguishes_device_scales_and_dimmed_backgrounds() {
        let key = |scale, dimmed, background| {
            SpriteCacheKey::new(SpriteKey::Shadow, scale, dimmed, background)
        };
        let bg = Rgb(10, 20, 30);
        assert_eq!(key(2, true, bg), key(2, true, bg));
        assert_ne!(key(2, true, bg), key(4, true, bg));
        assert_ne!(key(2, true, bg), key(2, false, bg));
        assert_ne!(key(2, true, bg), key(2, true, Rgb(30, 20, 10)));
    }
}
