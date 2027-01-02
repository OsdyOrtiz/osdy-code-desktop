use super::*;
// Not from the glob: GPUI exports a `test` attribute that shadows `#[test]`.
use std::prelude::v1::test;

use crate::shared::banner::painted::Studio;
use crate::shared::themes::test_catalog;

const BOTH: BannerConfig = config(true, true);
const NONE: BannerConfig = config(false, false);
const DATABASE: [Intro; 3] = [Intro::Query, Intro::Cylinder, Intro::Join];
const INTROS: [Intro; 5] = [
    Intro::Orbit,
    Intro::Terminal,
    Intro::Query,
    Intro::Cylinder,
    Intro::Join,
];

const fn config(show_rose: bool, show_text_logo: bool) -> BannerConfig {
    BannerConfig {
        show_rose,
        show_text_logo,
    }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

#[test]
fn sizes_follow_the_prototypes() {
    for (intro, config, width, expected) in [
        (Intro::Orbit, BOTH, 1000., (700., 192.)),
        (Intro::Orbit, BOTH, 320., (272., 74.606)),
        (Intro::Orbit, config(true, false), 1000., (192., 192.)),
        (Intro::Orbit, config(false, true), 1000., (488., 98.895)),
        (Intro::Terminal, BOTH, 1000., (896., 232.667)),
    ] {
        let (w, h) = intro.size(config, width);
        assert!(near(w, expected.0) && near(h, expected.1), "{w} x {h}");
    }
    for intro in DATABASE {
        let (w, h) = intro.size(BOTH, 1000.);
        assert!(w <= 960. && h > 0., "{intro:?}");
    }
    let (width, _) = Intro::Terminal.size(BOTH, 320.);
    assert!(
        near(width, 304.),
        "the narrow frame leaves the pane's edges"
    );
    for intro in INTROS {
        for width in [0., 320., 1000.] {
            assert_eq!(intro.size(NONE, width), (0., 0.));
        }
    }
}

#[test]
fn the_clock_caps_the_opening_and_reduced_motion_shows_its_end() {
    let playing = Moment::new(2.8, 1., false);
    assert_eq!((playing.t, playing.idle, playing.total), (1., 0., 1.));
    let idle = Moment::new(2.8, 10.8, false);
    assert_eq!((idle.t, idle.idle, idle.total), (2.8, 8., 10.8));
    for elapsed in [0., 1., 5.5, 100.] {
        let still = Moment::new(2.8, elapsed, true);
        assert_eq!((still.t, still.idle, still.total), (2.8, 0., 2.8));
        assert_eq!((still.wink(1.), still.pulse(1.), still.bob()), (0., 1., 0.));
    }
}

#[test]
fn the_raccoon_winks_every_four_seconds() {
    let wink = |total| Moment::new(2.8, total, false).wink(ORBIT_WINK);
    assert_eq!(wink(ORBIT_WINK - 0.1), 0.);
    for lap in [0., 4., 8., 40.] {
        assert!(near(wink(ORBIT_WINK + lap + 0.35), 0.5));
        assert_eq!(wink(ORBIT_WINK + lap + 0.8), 0.);
        assert_eq!(wink(ORBIT_WINK + lap + 3.9), 0.);
    }
}

#[test]
fn the_cursor_pulses_every_1_4_seconds_without_going_out() {
    let pulse = |total| Moment::new(2.8, total, false).pulse(ORBIT_CURSOR);
    assert_eq!(pulse(1.), 1.);
    for beat in [0., 1.4, 14.] {
        assert!(near(pulse(ORBIT_CURSOR + beat), 1.));
        assert!(near(pulse(ORBIT_CURSOR + beat + 0.7), 0.15));
    }
}

#[test]
fn comets_arrive_from_afar_and_stay_half_a_lap_apart_on_the_orbit() {
    for n in 0..2 {
        let start = orbit_comet(n, 0.);
        assert!(start.x.hypot(start.y) > 400., "comet {n} starts outside");
        for now in [3., 10., 60.] {
            let (comet, path) = (orbit_comet(n, now), spot(orbit_angle(n, now), 1.));
            assert!((comet.x - path.x).hypot(comet.y - path.y) < 1.);
        }
    }
    let apart = orbit_angle(1, 7.) - orbit_angle(0, 7.);
    assert!(near(apart, PI));
}

#[test]
fn the_ring_hides_behind_the_raccoon_as_the_badges_orbit_does() {
    for i in 0..200 {
        let turns = i as f32 / 200.;
        let shared = orbit::position(turns, 0.);
        let ours = spot(turns * TAU, 1.);
        assert!(near(ours.x + 192., shared.x) && near(ours.y + 192., shared.y));
        assert!((ours.seen(1.) - shared.visibility).abs() < 0.02, "{turns}");
        assert_eq!(ours.seen(0.), 1.);
    }
}

#[test]
fn the_badge_forms_in_the_middle_and_goes_home() {
    let header = Header::new(BOTH, 1000.);
    let (start, big) = orbit_badge(&header, BOTH, 1000., 1.);
    let (end, rest) = orbit_badge(&header, BOTH, 1000., 2.);
    assert_eq!(start, [500., 96.]);
    assert_eq!(end, header.badge_at);
    assert!(near(big / rest, 1.32) && near(rest, 0.5));
    // The fur comes first and the eyes last, all in place before the hop.
    assert_eq!((layer_arrival(0, 0.84), layer_arrival(6, 1.1)), (0., 0.));
    assert!(layer_arrival(0, 1.) > 0.);
    assert_eq!(layer_arrival(6, 1.8), 1.);
}

#[test]
fn letters_fly_from_the_orbit_to_the_wordmark() {
    let header = Header::new(BOTH, 1000.);
    for (i, mid) in LETTER_MIDS.into_iter().enumerate() {
        assert_eq!(letter_flight(i, 1.36), 0.);
        assert_eq!(letter_flight(i, 2.5), 1.);
        assert_eq!(letter_at(&header, [3., 4.], i, 0.).0, [3., 4.]);
        let (at, turn, scale) = letter_at(&header, [3., 4.], i, 1.);
        assert!(near(at[0], header.word_at[0] + mid * header.glyph));
        assert!(near(at[1], header.word_at[1] + 94. * header.glyph));
        assert!(near(turn, 0.) && near(scale, header.glyph));
    }
    assert_eq!(letters().count(), LETTER_MIDS.len());
}

/// The numbers of the prototypes' `lockup(W, 'stack')`.
#[test]
fn the_database_name_is_laid_out_as_in_the_prototypes() {
    for (width, size, first, last, cursor) in [
        (
            320.,
            [280., 75.235],
            [102.759, 134.666, 36.84, 6.408],
            [272.027, 283.801, 67.154, 47.237],
            [285.826, 65.61, 14.174, 2.517],
        ),
        (
            700.,
            [576.082, 154.791],
            [232.229, 297.877, 75.795, 13.183],
            [580.489, 604.712, 138.164, 97.187],
            [608.878, 134.988, 29.163, 5.178],
        ),
    ] {
        let lockup = Lockup::new(BOTH, width);
        let ink = |i: usize| {
            let letter = lockup.letters[i];
            [letter.left, letter.right, letter.base, letter.top]
        };
        let all = [lockup.width, lockup.height].into_iter().zip(size);
        let all = all.chain(ink(0).into_iter().zip(first));
        let all = all.chain(ink(16).into_iter().zip(last));
        for (got, expected) in all.chain(lockup.cursor.into_iter().zip(cursor)) {
            assert!(near(got, expected), "{width}: {got}, expected {expected}");
        }
    }
    let lockup = Lockup::new(BOTH, 700.);
    assert!(near(lockup.badge_at[0], 139.354) && near(lockup.badge_scale, 0.619));
}

#[test]
fn the_database_name_fits_its_pane_with_its_letters_in_order() {
    for width in [320., 360., 640., 700., 1268.] {
        for config in [BOTH, config(true, false), config(false, true)] {
            let lockup = Lockup::new(config, width);
            let left = (width - lockup.width) / 2.;
            let inside = |from: f32, to: f32| from >= left - 0.01 && to <= width - left + 0.01;
            assert!(left >= 20. - 0.01);
            if config.show_rose {
                // The head's ink, from the center of its canvas.
                let reach = 116. * lockup.badge_scale;
                let [x, _] = lockup.badge_at;
                assert!(inside(x - reach, x + reach));
                assert!(config.show_text_logo || near(x, width / 2.));
            }
            if !config.show_text_logo {
                continue;
            }
            let [x, y, w, h] = lockup.cursor;
            assert!(inside(x, x + w) && y + h <= lockup.height);
            assert!(lockup.letters[16].right < x);
            for letter in &lockup.letters {
                assert!(inside(letter.left, letter.right), "{width}: {letter:?}");
                assert!(letter.top >= 0. && letter.bottom <= lockup.height);
            }
            let (above, below) = lockup.letters.split_at(7);
            for line in [above, below] {
                for pair in line.windows(2) {
                    // Italics lean over the next one's foot, by 14 units.
                    let lean = if pair[0].word == pair[1].word {
                        14.
                    } else {
                        0.
                    };
                    assert!(pair[1].left >= pair[0].right - lean * pair[0].scale);
                }
            }
        }
    }
}

/// Each opening halfway, as what its letters are on changes, and at its end.
const MOMENTS: [(Intro, &[f32]); 5] = [
    (Intro::Orbit, &[0.5, 1.2, 1.9, 2.8]),
    (Intro::Terminal, &[0.8, 1.7, 3.3]),
    (Intro::Query, &[1.1, 2.4, 2.5, 3.25]),
    (Intro::Cylinder, &[0.7, 1.7, 2.1, 3.4]),
    (Intro::Join, &[1.5, 2.1, 2.4, 2.9, 3.4]),
];

fn scene(intro: Intro, at: f32) -> impl Fn() -> AnyElement + 'static {
    move || intro.render(BOTH, 1000., at).into_any_element()
}

#[test]
fn every_theme_of_a_kind_paints_the_same_colors() {
    let mut studio = Studio::new(false);
    let themes = test_catalog();
    for (intro, moments) in MOMENTS {
        for &at in moments {
            let mut kinds = [None, None];
            for theme in &themes {
                let colors = studio.paint(theme, scene(intro, at));
                assert!(colors.len() > 8, "{intro:?} at {at} paints");
                let kind = &mut kinds[usize::from(theme.light)];
                let (first, expected) = kind.get_or_insert_with(|| (&theme.name, colors.clone()));
                let same = colors == *expected;
                assert!(same, "{intro:?} at {at}: {} and {first}", theme.name);
            }
            let [Some((_, dark)), Some((_, light))] = kinds else {
                panic!("a catalog of both kinds");
            };
            let changes = intro != Intro::Terminal;
            assert_eq!(dark != light, changes, "{intro:?} at {at}");
        }
    }
}

/// Before anything leaves the query's line, the cylinder and the tables.
#[test]
fn what_sits_on_the_night_keeps_its_ink_on_any_ground() {
    let mut studio = Studio::new(false);
    let themes = test_catalog();
    for (intro, at) in [
        (Intro::Query, 0.985),
        (Intro::Query, 1.45),
        (Intro::Cylinder, 1.3),
        (Intro::Join, 0.3),
    ] {
        let expected = studio.paint(&themes[0], scene(intro, at));
        for theme in &themes[1..] {
            let same = studio.paint(theme, scene(intro, at)) == expected;
            assert!(same, "{intro:?} at {at}: {}", theme.name);
        }
    }
}

/// On a panel the head needs its own night under it, contour included.
#[test]
fn the_loose_raccoon_has_the_night_under_it() {
    let mut studio = Studio::new(false);
    for theme in &test_catalog() {
        for (intro, at) in [
            (Intro::Orbit, 1.2),
            (Intro::Orbit, 2.8),
            (Intro::Terminal, 3.3),
            (Intro::Query, 3.25),
            (Intro::Cylinder, 3.4),
            (Intro::Join, 3.4),
        ] {
            let colors = studio.paint(theme, scene(intro, at));
            let find = |hex: u32| {
                let color = Background::from(Hsla::from(rgb(hex)));
                colors.iter().rposition(|one| *one == color)
            };
            let (head, fur) = (find(0x15162a), find(0x739bfd));
            assert!(head.is_some() && head < fur, "{intro:?}: {}", theme.name);
        }
    }
}

struct Stage {
    intro: Intro,
    config: BannerConfig,
    width: f32,
    elapsed: f32,
}

impl Render for Stage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // Measure the child itself rather than stretching it to the window height.
        div().flex().items_start().child(
            div()
                .flex_none()
                .debug_selector(|| "intro".into())
                .child(self.intro.render(self.config, self.width, self.elapsed)),
        )
    }
}

/// Every phase paints, in every variant, in a box of exactly `size`.
#[::gpui::test]
fn every_variant_paints_in_its_box(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (stage, cx) = cx.add_window_view(|_, _| Stage {
        intro: Intro::Orbit,
        config: BOTH,
        width: 1000.,
        elapsed: 0.,
    });
    for still in [false, true] {
        cx.update(|_, cx| cx.set_reduce_motion(still));
        for intro in INTROS {
            for config in [BOTH, config(true, false), config(false, true), NONE] {
                for width in [0., 320., 1000.] {
                    for elapsed in [0., 0.3, 0.7, 1., 1.5, 2.3, 2.5, 3.2, 5.5, 7.9, 60.] {
                        stage.update(cx, |stage, cx| {
                            *stage = Stage {
                                intro,
                                config,
                                width,
                                elapsed,
                            };
                            cx.notify();
                        });
                        cx.run_until_parked();
                        let drawn = cx.debug_bounds("intro").unwrap().size;
                        let (w, h) = intro.size(config, width);
                        assert!((f32::from(drawn.width) - w).abs() <= 1.);
                        assert!(
                            (f32::from(drawn.height) - h).abs() <= 1.,
                            "{intro:?} width={width} elapsed={elapsed}: {drawn:?}, expected {w}x{h}"
                        );
                    }
                }
            }
        }
    }
}
