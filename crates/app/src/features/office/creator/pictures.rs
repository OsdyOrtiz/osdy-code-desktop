//! The creator's pixel art, scaled by whole device pixels and painted at
//! device-pixel positions, like the office's scene.

use std::{collections::HashMap, sync::Arc};

use gentle_core::office::{
    Look, Pose, SpriteKey,
    art::{self, Sprite},
    world::preview_set,
};
use gpui_kit::*;

use super::CharacterCreator;

/// Rows between the middle of the preview and the feet.
const FEET: i32 = 14;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Picture {
    Portrait(Look),
    /// Down to the waist, so every hairstyle shows whole.
    Bust(Look),
    /// What is around the person, `size` art pixels.
    Set {
        pose: Pose,
        size: (u32, u32),
    },
    Person {
        look: Look,
        pose: Pose,
        frame: u8,
        back: bool,
    },
}

impl Picture {
    pub(super) const PORTRAIT: (u32, u32) = (24, 24);
    pub(super) const BUST: (u32, u32) = (26, 33);

    fn draw(self) -> Sprite {
        let person = |look, pose, frame, back| {
            art::draw(SpriteKey::Person {
                look,
                pose,
                frame,
                back,
                // As the boss sits at its desk.
                flip: pose == Pose::RaiseHand,
            })
        };
        match self {
            Self::Portrait(look) => Sprite {
                anchor: (0, 0),
                ..art::portrait(&look)
            },
            Self::Bust(look) => {
                let mut bust = blank(Self::BUST);
                stamp(&mut bust, &person(look, Pose::Idle, 0, false), (-4, 0));
                bust
            }
            Self::Set { pose, size } => {
                let mut set = blank(size);
                let (items, at) = preview_set(pose);
                // The point under the person lands on the set's anchor.
                set.anchor = (size.0 as i32 / 2, size.1 as i32 / 2 + FEET);
                for item in items {
                    let sprite = art::draw(item.key);
                    let corner = (
                        set.anchor.0 + item.at.0 - at.0 - sprite.anchor.0,
                        set.anchor.1 + item.at.1 - at.1 - sprite.anchor.1,
                    );
                    stamp(&mut set, &sprite, corner);
                }
                set
            }
            Self::Person {
                look,
                pose,
                frame,
                back,
            } => person(look, pose, frame, back),
        }
    }
}

fn blank((width, height): (u32, u32)) -> Sprite {
    Sprite {
        width,
        height,
        anchor: (0, 0),
        rgba: vec![0; width as usize * height as usize * 4],
    }
}

/// Paint `sprite` over `on` with its top-left at `corner`, clipped.
fn stamp(on: &mut Sprite, sprite: &Sprite, corner: (i32, i32)) {
    for y in 0..sprite.height as i32 {
        for x in 0..sprite.width as i32 {
            let (tx, ty) = (x + corner.0, y + corner.1);
            if tx < 0 || ty < 0 || tx >= on.width as i32 || ty >= on.height as i32 {
                continue;
            }
            let from = (y as usize * sprite.width as usize + x as usize) * 4;
            let to = (ty as usize * on.width as usize + tx as usize) * 4;
            let source = &sprite.rgba[from..from + 4];
            let target = &mut on.rgba[to..to + 4];
            let alpha = u16::from(source[3]);
            if target[3] == 0 {
                target.copy_from_slice(source);
            } else {
                // Only the shadow is translucent, and it falls on the floor.
                for (under, over) in target[..3].iter_mut().zip(source) {
                    *under = ((u16::from(*over) * alpha + u16::from(*under) * (255 - alpha)) / 255)
                        as u8;
                }
            }
        }
    }
}

struct Cached {
    image: Arc<RenderImage>,
    size: (u32, u32),
    anchor: (i32, i32),
    used: bool,
}

#[derive(Default)]
pub(super) struct Pictures(HashMap<(Picture, u32), Cached>);

impl Pictures {
    /// Forget what the last frame didn't paint. Call it once per frame,
    /// before painting.
    pub(super) fn sweep(&mut self, window: &mut Window) {
        self.0.retain(|_, cached| {
            let keep = std::mem::take(&mut cached.used);
            if !keep {
                let _ = window.drop_image(cached.image.clone());
            }
            keep
        });
    }

    pub(super) fn drop_images(&mut self, window: &mut Window) {
        for (_, cached) in self.0.drain() {
            let _ = window.drop_image(cached.image);
        }
    }

    /// Paint `picture` with its anchor on `at`, in device pixels.
    fn paint(
        &mut self,
        picture: Picture,
        scale: u32,
        at: (i32, i32),
        clip: Bounds<Pixels>,
        window: &mut Window,
    ) {
        let cached = self.0.entry((picture, scale)).or_insert_with(|| {
            let mut sprite = picture.draw();
            art::bgra(&mut sprite.rgba, None);
            let sprite = sprite.scaled(scale);
            let buffer = image::RgbaImage::from_raw(sprite.width, sprite.height, sprite.rgba)
                .expect("creator picture buffer matches its dimensions");
            Cached {
                image: Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])),
                size: (sprite.width, sprite.height),
                anchor: sprite.anchor,
                used: true,
            }
        });
        cached.used = true;
        let factor = window.scale_factor();
        let bounds = Bounds::new(
            point(
                px((at.0 - cached.anchor.0) as f32 / factor),
                px((at.1 - cached.anchor.1) as f32 / factor),
            ),
            size(
                px(cached.size.0 as f32 / factor),
                px(cached.size.1 as f32 / factor),
            ),
        );
        let image = cached.image.clone();
        let _ = window.paint_image(clip, bounds, Corners::default(), image, 0, false);
    }
}

/// `bounds` in whole device pixels: left, top, width and height.
fn device(bounds: Bounds<Pixels>, factor: f32) -> (i32, i32, i32, i32) {
    let edge = |value: Pixels| (f32::from(value) * factor).round() as i32;
    let (left, top) = (edge(bounds.left()), edge(bounds.top()));
    (
        left,
        top,
        edge(bounds.right()) - left,
        edge(bounds.bottom()) - top,
    )
}

fn clipped(bounds: Bounds<Pixels>, window: &Window) -> Bounds<Pixels> {
    let (left, top, width, height) = device(
        bounds.intersect(&window.content_mask().bounds),
        window.scale_factor(),
    );
    let factor = window.scale_factor();
    Bounds::new(
        point(px(left as f32 / factor), px(top as f32 / factor)),
        size(px(width as f32 / factor), px(height as f32 / factor)),
    )
}

/// `picture`, whose art measures `art`, as big as fits in the element.
pub(super) fn icon(
    view: Entity<CharacterCreator>,
    picture: Picture,
    art: (u32, u32),
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, cx| {
            let (left, top, width, height) = device(bounds, window.scale_factor());
            let (w, h) = (art.0 as i32, art.1 as i32);
            let scale = (width / w).min(height / h).max(1);
            let at = (
                left + (width - w * scale) / 2,
                top + (height - h * scale) / 2,
            );
            let clip = clipped(bounds, window);
            view.update(cx, |view, _| {
                view.pictures.paint(picture, scale as u32, at, clip, window)
            });
        },
    )
    .size_full()
}

/// The person in their set, filling the element.
pub(super) fn stage(
    view: Entity<CharacterCreator>,
    look: Look,
    pose: Pose,
    frame: u8,
    back: bool,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, cx| {
            let factor = window.scale_factor();
            let (left, top, width, height) = device(bounds, factor);
            // The person and some room around them, up to 8 points per pixel.
            let scale = (width / 100)
                .min(height / 156)
                .min((8. * factor) as i32)
                .max(1);
            let at = (left + width / 2, top + height / 2 + FEET * scale);
            // One more pixel on each side for what the halves round down.
            let size = ((width / scale + 3) as u32, (height / scale + 3) as u32);
            let clip = clipped(bounds, window);
            view.update(cx, |view, _| {
                for picture in [
                    Picture::Set { pose, size },
                    Picture::Person {
                        look,
                        pose,
                        frame,
                        back,
                    },
                ] {
                    view.pictures.paint(picture, scale as u32, at, clip, window);
                }
            });
        },
    )
    .size_full()
}
