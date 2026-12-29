//! The office's drawings, made in code so every part can change colour.

use super::{Look, SpriteKey};

mod annex;
mod furniture;
mod person;
mod pixels;
mod room;

/// How many different screens a busy desk cycles through.
pub const SCREEN_FRAMES: u8 = 8;

/// An annex's floor, in tiles along both sides.
pub const ANNEX_SIZE: u32 = 4;

/// Straight-alpha RGBA pixels and the point that sits on the scene position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sprite {
    pub width: u32,
    pub height: u32,
    /// The pixel painted at the item's position: the back corner of a room or
    /// prop's tile on the floor, or the middle of a person's feet.
    pub anchor: (i32, i32),
    pub rgba: Vec<u8>,
}

impl Sprite {
    /// Every pixel as a `factor`×`factor` block, anchor included.
    pub fn scaled(&self, factor: u32) -> Sprite {
        let (width, height) = (self.width * factor, self.height * factor);
        let anchor = (self.anchor.0 * factor as i32, self.anchor.1 * factor as i32);
        let stride = self.width as usize * 4;
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        if stride != 0 && factor != 0 {
            for row in self.rgba.chunks_exact(stride) {
                let start = rgba.len();
                for pixel in row.as_chunks::<4>().0 {
                    for _ in 0..factor {
                        rgba.extend_from_slice(pixel);
                    }
                }
                let expanded_row = start..rgba.len();
                for _ in 1..factor {
                    rgba.extend_from_within(expanded_row.clone());
                }
            }
        }
        Sprite {
            width,
            height,
            anchor,
            rgba,
        }
    }
}

pub fn draw(key: SpriteKey) -> Sprite {
    match key {
        SpriteKey::Room { theme, accent } => room::draw(theme, accent),
        SpriteKey::Prop {
            prop,
            theme,
            accent,
        } => furniture::draw(prop, theme, accent),
        SpriteKey::Person {
            look,
            pose,
            frame,
            back,
            flip,
        } => person::draw(look, pose, frame, back, flip),
        SpriteKey::Shadow => person::shadow(),
    }
}

/// Prepare sprite pixels for the app's BGRA image atlas.
pub fn bgra(pixels: &mut [u8], dim_with: Option<super::Rgb>) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        if let Some(super::Rgb(r, g, b)) = dim_with {
            for (value, background) in pixel[..3].iter_mut().zip([r, g, b]) {
                *value = ((u16::from(*value) + u16::from(background)) / 2) as u8;
            }
        }
        pixel.swap(0, 2);
    }
}

/// Head and shoulders, 24×24.
pub fn portrait(look: &Look) -> Sprite {
    person::draw(*look, super::Pose::Idle, 0, false, false).crop(5, 0, 24, 24)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::office::{Annex, Face, Frames, Hair, Pose, Prop, Rgb, Theme, Top};

    fn look() -> Look {
        Look {
            woman: false,
            skin: Rgb(246, 199, 155),
            hair: Hair::Short,
            hair_color: Rgb(43, 34, 48),
            face: Face::Calm,
            top: Top::Suit,
            top_color: Rgb(60, 76, 140),
            legs_color: Rgb(44, 52, 96),
            detail_color: Rgb(232, 160, 48),
            glasses: false,
            headphones: false,
            cap: false,
            frames: Frames::Dark,
        }
    }

    fn person(look: Look, flip: bool) -> SpriteKey {
        SpriteKey::Person {
            look,
            pose: Pose::Idle,
            frame: 0,
            back: false,
            flip,
        }
    }

    fn pixel(sprite: &Sprite, x: u32, y: u32) -> &[u8] {
        let start = ((y * sprite.width + x) * 4) as usize;
        &sprite.rgba[start..start + 4]
    }

    #[test]
    fn office_bgra_swaps_channels_and_dims_only_the_color() {
        let mut pixels = [200, 100, 20, 255, 4, 50, 80, 71, 0, 0, 0, 0];
        let mut dimmed = pixels;
        bgra(&mut pixels, None);
        bgra(&mut dimmed, Some(Rgb(20, 40, 60)));
        assert_eq!(pixels, [20, 100, 200, 255, 80, 50, 4, 71, 0, 0, 0, 0]);
        assert_eq!(dimmed, [40, 70, 110, 255, 70, 45, 12, 71, 30, 20, 10, 0]);
    }

    #[test]
    fn scaling_repeats_whole_pixels_and_moves_the_anchor() {
        let sprite = Sprite {
            width: 2,
            height: 1,
            anchor: (1, -1),
            rgba: vec![9, 8, 7, 255, 4, 5, 6, 71],
        };
        let scaled = sprite.scaled(3);
        assert_eq!(
            (scaled.width, scaled.height, scaled.anchor),
            (6, 3, (3, -3))
        );
        let row = [[9, 8, 7, 255]; 3].into_iter().chain([[4, 5, 6, 71]; 3]);
        let row: Vec<_> = row.flatten().collect();
        assert_eq!(scaled.rgba, row.repeat(3));
    }

    #[test]
    fn person_uses_look_colours_without_recolouring_skin() {
        let look = look();
        let original = draw(person(look, false));
        let changed = draw(person(
            Look {
                hair_color: Rgb(190, 102, 238),
                ..look
            },
            false,
        ));
        assert_eq!(
            (original.width, original.height, original.anchor),
            (34, 46, (17, 41))
        );
        assert_eq!(pixel(&original, 17, 6), [43, 34, 48, 255]);
        assert_eq!(pixel(&original, 23, 16), [246, 199, 155, 255]);
        assert_eq!(pixel(&original, 21, 26), [60, 76, 140, 255]);
        assert_eq!(pixel(&original, 19, 35), [44, 52, 96, 255]);
        assert_eq!(pixel(&original, 17, 24), [232, 160, 48, 255]);
        assert_eq!(pixel(&changed, 17, 6), [190, 102, 238, 255]);
        let original_pixels = original.rgba.as_chunks::<4>().0;
        let changed_pixels = changed.rgba.as_chunks::<4>().0;
        for (before, after) in original_pixels.iter().zip(changed_pixels) {
            if *before == [246, 199, 155, 255] {
                assert_eq!(before, after);
            }
        }
    }

    /// Standing, walking, at a desk and on the sofa, from both sides.
    const SEEN: [(Pose, bool); 7] = [
        (Pose::Idle, false),
        (Pose::Idle, true),
        (Pose::Walk, false),
        (Pose::Walk, true),
        (Pose::Type, true),
        (Pose::Type, false),
        (Pose::Sit, false),
    ];

    fn seen(look: Look, (pose, back): (Pose, bool)) -> Sprite {
        draw(SpriteKey::Person {
            look,
            pose,
            frame: 1,
            back,
            flip: false,
        })
    }

    /// Nobody loses pixels at the sprite's edges.
    fn assert_whole(sprite: &Sprite, what: &str) {
        for x in 0..sprite.width {
            assert_eq!(pixel(sprite, x, sprite.height - 1)[3], 0, "{what}");
        }
        for y in 0..sprite.height {
            assert_eq!(pixel(sprite, 0, y)[3], 0, "{what}");
            assert_eq!(pixel(sprite, sprite.width - 1, y)[3], 0, "{what}");
        }
    }

    #[test]
    fn each_new_hairstyle_has_its_own_shape_from_every_side() {
        let new = [
            Hair::CenterPart,
            Hair::OverShoulder,
            Hair::Headband,
            Hair::LongCurls,
            Hair::Waves,
            Hair::SweptBob,
            Hair::Quiff,
            Hair::Fade,
            Hair::Crew,
            Hair::SideSwept,
            Hair::ShortWaves,
        ];
        let old = [
            Hair::Short,
            Hair::Spiky,
            Hair::Bob,
            Hair::Long,
            Hair::Ponytail,
            Hair::Bun,
            Hair::Curly,
            Hair::Shaved,
        ];
        for view in SEEN {
            let mut drawn: Vec<_> = old.map(|hair| seen(Look { hair, ..look() }, view)).to_vec();
            for hair in new {
                let sprite = seen(Look { hair, ..look() }, view);
                assert_whole(&sprite, &format!("{hair:?} {view:?}"));
                assert!(!drawn.contains(&sprite), "{hair:?} {view:?}");
                drawn.push(sprite);
            }
        }
    }

    #[test]
    fn each_new_outfit_is_different_and_uses_its_colours() {
        let new = [
            Top::Blazer,
            Top::SkirtSuit,
            Top::Blouse,
            Top::BeltedBlouse,
            Top::Sleeveless,
            Top::StrapDress,
            Top::DressShirt,
            Top::PocketShirt,
            Top::PinstripeShirt,
            Top::Pullover,
            Top::HalfZip,
        ];
        for woman in [false, true] {
            let mut drawn = Vec::new();
            for top in new {
                let worn = Look {
                    top,
                    woman,
                    ..look()
                };
                let front = seen(worn, (Pose::Idle, false));
                assert!(!drawn.contains(&front), "{top:?}");
                for (part, color) in [("top", worn.top_color), ("detail", worn.detail_color)] {
                    let Rgb(r, g, b) = color;
                    assert!(
                        front.rgba.as_chunks::<4>().0.contains(&[r, g, b, 255]),
                        "{top:?} {part}"
                    );
                }
                for view in SEEN {
                    assert_whole(&seen(worn, view), &format!("{top:?} {view:?}"));
                }
                drawn.push(front);
            }
        }
    }

    #[test]
    fn sleeveless_clothes_leave_the_arms_bare_in_every_pose() {
        for top in [Top::Sleeveless, Top::StrapDress] {
            for pose in [Pose::Idle, Pose::Walk, Pose::Type, Pose::RaiseHand] {
                for back in [false, true] {
                    let sprite = seen(Look { top, ..look() }, (pose, back));
                    let y = if matches!(pose, Pose::Type | Pose::RaiseHand) {
                        29
                    } else {
                        25
                    };
                    let bare = pixel(&sprite, 10, y);
                    assert_eq!(bare, [246, 199, 155, 255], "{top:?} {pose:?} {back}");
                }
            }
        }
    }

    #[test]
    fn frames_only_show_on_glasses_and_only_from_the_front() {
        let worn = |glasses, frames, back| {
            seen(
                Look {
                    glasses,
                    frames,
                    ..look()
                },
                (Pose::Idle, back),
            )
        };
        let mut drawn = Vec::new();
        for frames in [
            Frames::Dark,
            Frames::Clear,
            Frames::Gold,
            Frames::Red,
            Frames::CatEye,
        ] {
            let front = worn(true, frames, false);
            assert!(!drawn.contains(&front), "{frames:?}");
            drawn.push(front);
            for (glasses, back) in [(false, false), (true, true)] {
                assert_eq!(
                    worn(glasses, frames, back),
                    worn(false, Frames::Dark, back),
                    "{frames:?}"
                );
            }
        }
    }

    #[test]
    fn flip_mirrors_the_finished_sprite() {
        let normal = draw(person(look(), false));
        let flipped = draw(person(look(), true));
        assert_ne!(normal.rgba, flipped.rgba);
        assert_eq!(normal.anchor, flipped.anchor);
        for y in 0..normal.height {
            for x in 0..normal.width {
                assert_eq!(
                    pixel(&normal, x, y),
                    pixel(&flipped, normal.width - 1 - x, y)
                );
            }
        }
    }

    #[test]
    fn portrait_is_the_head_and_shoulders_crop() {
        let full = draw(person(look(), false));
        let portrait = portrait(&look());
        assert_eq!((portrait.width, portrait.height), (24, 24));
        for y in 0..24 {
            for x in 0..24 {
                assert_eq!(pixel(&portrait, x, y), pixel(&full, x + 5, y));
            }
        }
    }

    #[test]
    fn equal_keys_draw_equal_pixels() {
        let key = SpriteKey::Prop {
            prop: Prop::Desk { screen: Some(3) },
            theme: Theme::Cherry,
            accent: Rgb(168, 72, 104),
        };
        assert_eq!(draw(key), draw(key));
    }

    #[test]
    fn busy_desk_frames_differ_and_an_idle_screen_is_dark() {
        let desk = |screen| {
            draw(SpriteKey::Prop {
                prop: Prop::Desk { screen },
                theme: Theme::Night,
                accent: Rgb(88, 200, 208),
            })
        };
        let off = desk(None);
        let colors = [
            [88, 240, 200, 255],
            [240, 192, 80, 255],
            [138, 180, 248, 255],
            [240, 136, 112, 255],
        ];
        let off_pixels = off.rgba.as_chunks::<4>().0;
        assert!(off_pixels.contains(&[20, 28, 52, 255]));
        assert!(!off_pixels.iter().any(|p| colors.contains(p)));
        let mut frames = Vec::new();
        for frame in 0..SCREEN_FRAMES {
            let active = desk(Some(frame));
            assert_eq!(
                (active.width, active.height, active.anchor),
                (off.width, off.height, off.anchor)
            );
            let active_pixels = active.rgba.as_chunks::<4>().0;
            assert!(active_pixels.iter().any(|p| colors.contains(p)));
            assert!(!frames.contains(&active));
            frames.push(active);
        }
    }

    #[test]
    fn room_anchor_is_the_back_corner_at_floor_level() {
        let room = draw(SpriteKey::Room {
            theme: Theme::Day,
            accent: Rgb(184, 60, 92),
        });
        assert_eq!(
            (room.width, room.height, room.anchor),
            (260, 188, (122, 52))
        );
        assert_eq!(pixel(&room, 122, 52), [172, 148, 137, 255]);
        assert_eq!(pixel(&room, 122, 51), [172, 148, 137, 255]);
        assert_ne!(pixel(&room, 122, 53), [172, 148, 137, 255]);
    }

    const THEMES: [Theme; 5] = [
        Theme::Night,
        Theme::Day,
        Theme::Forest,
        Theme::Sea,
        Theme::Cherry,
    ];

    fn prop(prop: Prop, theme: Theme) -> Sprite {
        draw(SpriteKey::Prop {
            prop,
            theme,
            accent: Rgb(88, 200, 208),
        })
    }

    /// The pixel `dx`, `dy` away from the anchor, or nothing outside.
    fn around(sprite: &Sprite, dx: i32, dy: i32) -> Option<&[u8]> {
        let (x, y) = (sprite.anchor.0 + dx, sprite.anchor.1 + dy);
        let inside =
            (0..sprite.width as i32).contains(&x) && (0..sprite.height as i32).contains(&y);
        inside
            .then(|| pixel(sprite, x as u32, y as u32))
            .filter(|p| p[3] != 0)
    }

    fn assert_all_differ(sprites: &[Sprite]) {
        for (i, sprite) in sprites.iter().enumerate() {
            assert!(!sprites[..i].contains(sprite), "drawing {i} is repeated");
        }
    }

    #[test]
    fn coffee_brews_a_cup_and_the_printer_feeds_a_page() {
        for theme in THEMES {
            let coffee: Vec<_> = (0..=4)
                .map(|frame| prop(Prop::Coffee { frame }, theme))
                .collect();
            assert_all_differ(&coffee);
            let stream = [0x7a, 0x4a, 0x2c, 255];
            let pours = |s: &Sprite| s.rgba.as_chunks::<4>().0.contains(&stream);
            assert_eq!(
                coffee.iter().map(pours).collect::<Vec<_>>(),
                [false, true, true, true, false]
            );

            let paper = [0xfb, 0xfa, 0xf4, 255];
            let sheets: Vec<_> = (0..=4)
                .map(|frame| prop(Prop::Printer { frame }, theme))
                .map(|s| {
                    s.rgba
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .filter(|p| **p == paper)
                        .count()
                })
                .collect();
            assert_eq!(sheets[0], 0);
            assert!(sheets.is_sorted_by(|a, b| a < b), "{sheets:?}");
        }
    }

    #[test]
    fn whiteboard_fills_up_from_wiped_to_two_different_drawings() {
        let board = |drawing, step| prop(Prop::Whiteboard { drawing, step }, Theme::Day);
        assert_eq!(board(0, 0), board(1, 0));
        assert_ne!(board(0, 6), board(1, 6));
        for drawing in 0..2 {
            let paper = [0xfb, 0xfa, 0xf4, 255];
            let blank: Vec<_> = (0..=6)
                .map(|step| board(drawing, step))
                .map(|s| {
                    s.rgba
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .filter(|p| **p == paper)
                        .count()
                })
                .collect();
            assert!(blank.is_sorted_by(|a, b| a > b), "{blank:?}");
        }
    }

    #[test]
    fn annexes_differ_and_come_alive_while_somebody_uses_them() {
        for theme in THEMES {
            let mut drawn = Vec::new();
            for room in [Annex::Meeting, Annex::Archive, Annex::Arcade, Annex::Lounge] {
                for frame in 0..=3 {
                    drawn.push(prop(Prop::Annex { room, frame }, theme));
                }
            }
            assert_all_differ(&drawn);
        }
    }

    #[test]
    fn annexes_have_a_whole_floor_and_stay_clear_of_the_office() {
        for (room, left) in [
            (Annex::Meeting, true),
            (Annex::Archive, true),
            (Annex::Arcade, false),
            (Annex::Lounge, false),
        ] {
            for frame in 0..=3 {
                let sprite = prop(Prop::Annex { room, frame }, Theme::Day);
                let at = |(x, y): (f64, f64)| ((x - y) * 16., (x + y) * 8.);
                // The office is painted over its annexes, so nothing in them
                // may reach its furniture or who sits there.
                for (thing, tile) in [
                    (Some(Prop::Sofa), (0.2, 4.6)),
                    (Some(Prop::Desk { screen: None }), (3.6, 4.8)),
                    (Some(Prop::Chair), (4., 5.65)),
                    (Some(Prop::Desk { screen: None }), (6., 0.4)),
                    (Some(Prop::Chair), (6.4, 1.25)),
                    (Some(Prop::Desk { screen: None }), (6., 2.6)),
                    (Some(Prop::Chair), (6.4, 3.45)),
                    (Some(Prop::Server), (6.05, 4.8)),
                    (Some(Prop::Coffee { frame: 0 }), (7.03, 4.8)),
                    // Who works behind the glass, raised 6 px by the chair.
                    (None, (6.9 - 0.375, 3.65 - 0.375)),
                ] {
                    let annex = at(if left { (0., 7.) } else { (8., 3.) });
                    let tile = at(tile);
                    let shift = (tile.0 - annex.0, tile.1 - annex.1);
                    let thing_drawn = match thing {
                        Some(thing) => prop(thing, Theme::Day),
                        None => seen(look(), (Pose::Type, true)),
                    };
                    let mut shared = 0;
                    for y in 0..thing_drawn.height {
                        for x in 0..thing_drawn.width {
                            let dx = x as i32 - thing_drawn.anchor.0 + shift.0.round() as i32;
                            let dy = y as i32 - thing_drawn.anchor.1 + shift.1.round() as i32;
                            shared += usize::from(
                                pixel(&thing_drawn, x, y)[3] != 0
                                    && around(&sprite, dx, dy).is_some(),
                            );
                        }
                    }
                    // Edges that touch may share a few pixels.
                    assert!(shared <= 12, "{room:?} {thing:?}: {shared}");
                }
                for x in 0..ANNEX_SIZE as i32 {
                    for y in 0..ANNEX_SIZE as i32 {
                        let floor = around(&sprite, (x - y) * 16, (x + y) * 8 + 8);
                        assert!(floor.is_some(), "{room:?} {x} {y}");
                    }
                }
            }
        }
    }

    #[test]
    fn people_drink_read_and_write_without_losing_pixels() {
        for woman in [false, true] {
            for hair in [Hair::Short, Hair::LongCurls] {
                for top in [Top::Suit, Top::StrapDress, Top::PinstripeShirt] {
                    let look = Look {
                        woman,
                        hair,
                        top,
                        ..look()
                    };
                    let mut drawn = vec![seen(look, (Pose::Idle, false))];
                    drawn.push(seen(look, (Pose::Idle, true)));
                    for pose in [Pose::Drink, Pose::Read, Pose::Write] {
                        for frame in 0..2 {
                            let from = |back| {
                                draw(SpriteKey::Person {
                                    look,
                                    pose,
                                    frame,
                                    back,
                                    flip: false,
                                })
                            };
                            let sprite = from(false);
                            assert_eq!(sprite, from(true), "each pose has only one side");
                            assert_whole(&sprite, &format!("{pose:?} {look:?}"));
                            let eye = [0x2a, 0x1c, 0x34, 255];
                            assert_eq!(
                                sprite.rgba.as_chunks::<4>().0.contains(&eye),
                                pose != Pose::Write
                            );
                            drawn.push(sprite);
                        }
                    }
                    assert_all_differ(&drawn);
                }
            }
        }
    }

    #[test]
    fn shadow_composites_both_passes_around_the_feet() {
        let shadow = draw(SpriteKey::Shadow);
        assert_eq!(
            (shadow.width, shadow.height, shadow.anchor),
            (14, 6, (7, 3))
        );
        assert_eq!(pixel(&shadow, 0, 0), [0, 0, 0, 0]);
        assert_eq!(pixel(&shadow, 7, 0), [28, 16, 56, 71]);
        assert_eq!(pixel(&shadow, 0, 3), [28, 16, 56, 71]);
        let middle = pixel(&shadow, 7, 3);
        assert_eq!(&middle[..3], [28, 16, 56]);
        assert!((122..=123).contains(&middle[3]));
    }
}
