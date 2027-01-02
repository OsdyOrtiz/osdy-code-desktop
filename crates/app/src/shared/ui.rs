//! Design system: the active theme (`themes.rs`, Mapache Neon Tokyo by default)
//! as translucent glass, the gpui-component theme mapped onto it so every
//! stock button, input and menu matches, and shared building blocks
//! (cards, chips, key caps, section labels, entrance animations).
//!
//! Views use these instead of ad-hoc colors so every screen looks alike.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{OnceLock, RwLock};
use std::time::Duration;

use gentle_core::background::{Background, Light};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationElement, AnimationExt as _, App, BoxShadow, Div, ElementId, EntityId,
    FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Rems,
    SharedString, Stateful, Styled, Window, canvas, div, ease_out_quint, point, px, rems, rgb,
};

use crate::shared::themes::{self, Glass, Theme, mix};

// ── Palette ────────────────────────────────────────────────────────────────

/// Every UI role, resolved from a [`Theme`]. Surfaces are the theme's
/// background tinted toward its text and accent, then made translucent so
/// the platform blur shows through.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub light: bool,
    pub window_bg: Hsla,
    /// The ground over a theme's scene or picture, which covers `window_bg`.
    pub scene_ground: Hsla,
    pub top_bar: Hsla,
    pub panel: Hsla,
    pub leading: Hsla,
    pub trailing: Hsla,
    pub header: Hsla,
    pub selected: Hsla,
    pub status_bar: Hsla,
    pub surface: Hsla,
    pub surface_hover: Hsla,
    pub raised: Hsla,
    pub well: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    /// Input borders: the strong border, made to meet 3:1 (WCAG AA for
    /// the boundary of a control) where the theme's own is softer.
    pub input: Hsla,
    pub fg: Hsla,
    pub muted: Hsla,
    pub faint: Hsla,
    pub section: Hsla,
    pub accent: Hsla,
    pub accent_active: Hsla,
    pub accent_deep: Hsla,
    pub on_accent: Hsla,
    pub champagne: Hsla,
    pub info: Hsla,
    pub success: Hsla,
    pub danger: Hsla,
    pub danger_hover: Hsla,
    pub danger_active: Hsla,
    pub warning: Hsla,
    /// The diagram palette's purple and teal, which the theme's roles don't
    /// cover: its `info` turned to those hues, so they keep the theme's
    /// lightness and saturation (pastel stays pastel) and never collide
    /// with the accent the way a pink terminal magenta would.
    pub purple: Hsla,
    pub teal: Hsla,
    pub selection: Hsla,
    pub popover: Hsla,
    pub screen: Hsla,
    pub scrollbar_hover: Hsla,
    pub backdrop: Hsla,
}

fn color(hex: u32, alpha: f32) -> Hsla {
    let mut c: Hsla = rgb(hex).into();
    c.a = alpha;
    c
}

/// `hex` turned to `degrees` of hue, its saturation and lightness kept.
fn with_hue(hex: u32, degrees: f32) -> Hsla {
    let mut c = color(hex, 1.);
    c.h = degrees / 360.;
    c
}

/// The theme's own color beside its accent: `info` or, in the many themes
/// whose blue is the accent, the terminal's cyan.
fn second_color(t: &Theme) -> u32 {
    let hue = |hex: u32| color(hex, 1.).h;
    let off = (hue(t.info) - hue(t.accent)).abs();
    if off.min(1. - off) * 360. < 15. {
        t.ansi[6]
    } else {
        t.info
    }
}

/// Up to this transparency, every text area keeps WCAG AA over its modeled
/// backings. Past it, the extreme stretch trades contrast for clearer glass.
pub const SAFE_TRANSPARENCY: f32 = 0.8;

/// The least the ground stands off a pane (WCAG contrast ratio) at 100 %
/// Panel color: what tells them apart without lines.
const APART: f64 = 1.3;

/// Fraction of the unrelaxed alpha kept at maximum transparency, before Opacity.
const EXTREME_KEEP: f32 = 0.2;

impl Palette {
    /// The theme's roles under `glass` (the Appearance sliders).
    ///
    /// Transparency fades the chrome (the window's ground: title bar, the
    /// gaps between panes) and text areas from their solid alphas. Through
    /// [`SAFE_TRANSPARENCY`], text areas keep a WCAG AA floor based on the
    /// theme's sky colors and background if there's a sky and no picture,
    /// or pure black and white otherwise. Past that point the chrome and
    /// text areas fade further, below the AA floor where needed. Opacity
    /// lifts text areas from the resulting alpha (0) to opaque (1).
    ///
    /// Text colors are nudged first (toward white or black, whichever is
    /// the smaller change, by the least amount) wherever the theme's own
    /// pick would fall short on its backings at [`INK_COVERAGE`], so the
    /// floor never has to make a pane opaque.
    ///
    /// Panel color takes each zone from one neutral tint for all (0) to its
    /// own (1): the accent for the top bar and the leading side, the theme's
    /// second color for the trailing one, a ground that stands off them all.
    pub fn new(t: &Theme, glass: Glass) -> Self {
        use gentle_core::contrast::{
            AA_TEXT, AA_UI, Rgb, WORST_BACKDROPS, min_alpha, ratio, readable,
        };

        let clear = glass.transparency.clamp(0., 1.);
        let opacity = glass.opacity.clamp(0., 1.);
        let extreme = ((clear - SAFE_TRANSPARENCY) / (1. - SAFE_TRANSPARENCY)).clamp(0., 1.);
        let relax = 1. - (1. - EXTREME_KEEP) * extreme;
        let fade = |solid: f32, floor: f32| solid - (solid - floor) * clear;
        let opaque = t.solid || t.oled;
        // Cards lean toward the text color with a hint of the accent.
        let tint = mix(t.fg, t.accent, 0.6);
        let tinted = |amount: f32| mix(t.bg, tint, amount);
        let accent_deep = mix(t.accent, t.bg, 0.2);
        let second = second_color(t);
        // A zone's color, from the neutral one to its own, and how much of
        // what only a colored zone draws is there.
        let zones = glass.color_on(t).clamp(0., Glass::MAX_COLOR);
        let shown = zones.min(1.);
        let zone = |plain: u32, own: u32| mix(plain, own, zones);
        let toward = |color: u32, dark: f32, light: f32| {
            mix(t.bg, color, if t.light { light } else { dark })
        };

        // Each glass role's color, before alpha. OLED: every large surface
        // is true black (blur or a tint would light pixels that should be
        // off); cards and menus sit just above black so they read as layers.
        let black = |other: u32| if t.oled { 0x000000 } else { other };
        let stands = |pane: u32, ground: u32| ratio(Rgb::hex(pane), Rgb::hex(ground)) >= APART;
        // The first of `steps` that stands off, the last one if none does.
        let until = |color: &dyn Fn(f32) -> u32, from: f32, stands: &dyn Fn(u32) -> bool| {
            (0..=30)
                .map(|step| color(from + step as f32 * 0.01))
                .find(|&c| stands(c))
                .unwrap_or_else(|| color(from + 0.3))
        };
        // Light themes lift the panes and lower the ground; dark ones the
        // other way round.
        // A theme on true black keeps its large areas off.
        let own = |color: u32| if t.bg == 0x000000 { 0x000000 } else { color };
        let (own_ground, own_panel) = if t.light {
            let sides =
                [(t.accent, 0.1), (second, 0.11)].map(|(color, amount)| mix(t.bg, color, amount));
            let ground = until(&|a| mix(t.bg, t.accent, a), 0.2, &|c| {
                sides.iter().all(|&side| stands(side, c))
            });
            (ground, mix(t.bg, 0xffffff, 0.6))
        } else {
            let ground = mix(mix(t.bg, 0x000000, 0.72), t.accent, 0.06);
            (ground, until(&tinted, 0.075, &|c| stands(c, ground)))
        };
        let side = |color: u32, dark: f32, light: f32| match t.light {
            true => mix(t.bg, color, light),
            false => until(&|a| mix(t.bg, color, a), dark, &|c| stands(c, own_ground)),
        };
        let (window_plain, panel_plain) = (mix(t.bg, t.fg, 0.03), tinted(0.045));
        let window_c = black(zone(window_plain, own(own_ground)));
        let panel_c = black(zone(panel_plain, own(own_panel)));
        let leading_c = black(zone(panel_plain, own(side(t.accent, 0.16, 0.1))));
        let trailing_c = black(zone(panel_plain, own(side(second, 0.13, 0.11))));
        let top_bar_c = toward(t.accent, 0.2 * zones, 0.24 * zones);
        let header_c = toward(t.accent, 0.13 * zones, 0.14 * zones);
        let surface_c = if t.oled {
            mix(t.bg, t.raised, 0.5)
        } else if t.light {
            tinted(0.09)
        } else {
            zone(tinted(0.09), tinted(0.13))
        };
        let status_c = zone(surface_c, toward(t.accent, 0.24, 0.2));
        // Dark cards need a bigger step to show a hover: a light background
        // reads a 15 % tint, a dark one barely does.
        let hover_c = if t.oled {
            mix(t.raised, t.fg, 0.08)
        } else if t.light {
            tinted(0.15)
        } else {
            tinted(0.22)
        };
        let hover_c = zone(hover_c, toward(t.accent, 0.24, 0.17));
        let raised_c = t.raised;
        let well_c = black(if t.light {
            zone(mix(t.bg, t.fg, 0.035), mix(t.bg, t.fg, 0.05))
        } else {
            zone(tinted(0.02), mix(t.bg, 0x000000, 0.25))
        });
        let popover_c = if t.oled {
            mix(t.bg, t.raised, 0.4)
        } else {
            tinted(0.065)
        };
        let screen_c = black(tinted(0.055));

        // Text colors, made to read on every backing text sits on. Glass
        // backings are taken at `INK_COVERAGE` over the worst backdrops, so
        // the theme's text keeps some glass under it, not just a wall.
        let worst = WORST_BACKDROPS.map(Rgb::hex);
        let coverage = if opaque { 1. } else { INK_COVERAGE };
        let mut backings: Vec<Rgb> = [popover_c, screen_c].map(Rgb::hex).to_vec();
        for c in [
            panel_c, surface_c, hover_c, raised_c, well_c, leading_c, trailing_c,
        ] {
            backings.extend(worst.map(|under| Rgb::hex(c).over(coverage, under)));
        }
        // What is small can be solid, so the ink only minds its own color.
        if zones > 0. {
            backings.extend([status_c, top_bar_c, header_c].map(Rgb::hex));
        }
        let texts = [
            (t.fg, AA_TEXT),
            (t.muted, AA_TEXT),
            (t.accent, AA_TEXT),
            (t.faint, AA_UI),
            (t.info, AA_UI),
            (t.success, AA_UI),
            (t.danger, AA_UI),
            (t.warning, AA_UI),
            (t.border, AA_UI),
        ];
        let ink = |hex: u32, target: f64, on: &[Rgb]| readable(Rgb::hex(hex), on, target).to_hex();
        // The chosen row takes as much of the accent as the theme's text can
        // be read on; only below the least that marks it does the ink move.
        let own_selected = {
            let inks = texts.map(|(hex, target)| (Rgb::hex(ink(hex, target, &backings)), target));
            let (most, least) = if t.light { (24, 18) } else { (36, 28) };
            (least..=most)
                .rev()
                .map(|percent| mix(t.bg, t.accent, percent as f32 / 100.))
                .find(|&c| {
                    inks.iter()
                        .all(|&(ink, target)| ratio(ink, Rgb::hex(c)) >= target)
                })
                .unwrap_or_else(|| mix(t.bg, t.accent, least as f32 / 100.))
        };
        let selected_c = zone(raised_c, own_selected);
        if zones > 0. {
            backings.push(Rgb::hex(selected_c));
        }
        let [
            fg,
            muted,
            accent,
            faint,
            info,
            success,
            danger,
            warning,
            input,
        ] = texts.map(|(hex, target)| ink(hex, target, &backings));
        let on_accent = readable(
            Rgb::hex(if t.light {
                0xffffff
            } else {
                mix(t.bg, t.accent, 0.08)
            }),
            &[Rgb::hex(accent)],
            AA_TEXT,
        )
        .to_hex();

        // What each text area needs to read, over what is below it.
        let needs = [
            (fg, AA_TEXT),
            (muted, AA_TEXT),
            (accent, AA_TEXT),
            (faint, AA_UI),
            (info, AA_UI),
            (success, AA_UI),
            (danger, AA_UI),
            (warning, AA_UI),
            (input, AA_UI),
        ]
        .map(|(c, target)| (Rgb::hex(c), target));
        // Its own color needs to be seen: a colored ground is more solid.
        let own_window_a = fade(0.95, 0.45) * relax;
        let window_a = if opaque {
            1.
        } else {
            let plain = fade(if t.light { 0.92 } else { 0.9 }, 0.3) * relax;
            plain + (own_window_a - plain) * shown
        };
        // On true black the scene is all that lights the gaps.
        let scene_a = if t.bg == 0x000000 {
            0.
        } else {
            own_window_a * shown
        };
        // Hold the fade at the AA floor, then relax it in the extreme stretch
        // before Opacity lifts it toward opaque.
        let text_alpha = |c: u32, faded: f32, below: &[Rgb]| -> f32 {
            if opaque {
                return 1.;
            }
            let floor = min_alpha(Rgb::hex(c), below, &needs) as f32;
            let low = faded.max(floor) * relax;
            low + (1. - low) * opacity
        };
        // A pane sits on the window's ground over the desktop, or directly
        // on the theme backdrop. Only a sky without a picture has a known
        // palette; include the theme bg that the backdrop can fade toward.
        let scene = |under: u32| Rgb::hex(window_c).over(f64::from(scene_a), Rgb::hex(under));
        let grounds: Vec<Rgb> = match &t.background {
            Some(background) if background.image.is_none() && !background.sky.is_empty() => {
                let sky = background.sky.iter().copied();
                sky.chain([t.bg]).map(scene).collect()
            }
            Some(_) => WORST_BACKDROPS.map(scene).to_vec(),
            None => worst
                .map(|d| Rgb::hex(window_c).over(f64::from(window_a), d))
                .to_vec(),
        };
        let pane_a = |c: u32| text_alpha(c, fade(0.93, 0.16), &grounds);
        // A zone with its own color keeps more of it than the middle, which
        // is where a scene shows.
        let own_a = |c: u32| text_alpha(c, fade(0.97, 0.6), &grounds);
        let side_a = |c: u32| {
            let plain = pane_a(c);
            plain + (own_a(c) - plain) * shown
        };
        let (panel_a, leading_a, trailing_a) =
            (pane_a(panel_c), side_a(leading_c), side_a(trailing_c));
        let top_bar_a = match t.clear_top_bar {
            true => 0.,
            // Its text reads from where a scene starts on, not only at 100 %.
            false => own_a(top_bar_c) * (zones / Glass::SCENE_COLOR).min(1.),
        };
        let header_a = if t.oled { 1. } else { 0.75 } * shown;
        // Cards, wells and rows sit on a pane, in the middle or at a side.
        let backings: Vec<Rgb> = [
            (panel_c, panel_a),
            (leading_c, leading_a),
            (trailing_c, trailing_a),
        ]
        .into_iter()
        .flat_map(|(c, a)| {
            let over = move |&under: &Rgb| Rgb::hex(c).over(f64::from(a), under);
            grounds.iter().map(over).collect::<Vec<_>>()
        })
        .collect();
        let surface_a = text_alpha(surface_c, fade(0.94, 0.4), &backings);
        let status_a = text_alpha(status_c, fade(0.94, 0.4), &backings);
        let hover_a = text_alpha(
            hover_c,
            fade(0.96, if t.light { 0.55 } else { 0.65 }),
            &backings,
        );
        let raised_a = text_alpha(raised_c, fade(0.96, 0.7), &backings);
        let selected_a = text_alpha(selected_c, fade(0.96, 0.7), &backings);
        let well_a = text_alpha(well_c, fade(0.92, 0.45), &backings);

        let solid = |hex| color(hex, 1.);
        Self {
            light: t.light,
            window_bg: color(window_c, window_a),
            scene_ground: color(window_c, scene_a),
            top_bar: color(top_bar_c, top_bar_a),
            panel: color(panel_c, panel_a),
            leading: color(leading_c, leading_a),
            trailing: color(trailing_c, trailing_a),
            header: color(header_c, header_a),
            selected: color(selected_c, selected_a),
            status_bar: color(status_c, status_a),
            surface: color(surface_c, surface_a),
            surface_hover: color(hover_c, hover_a),
            raised: color(raised_c, raised_a),
            well: color(well_c, well_a),
            border: if t.oled {
                solid(mix(t.bg, t.border, 0.6))
            } else {
                color(
                    tinted(0.2),
                    if t.solid {
                        1.
                    } else if t.light {
                        0.8
                    } else {
                        0.69
                    },
                )
            },
            border_strong: solid(t.border),
            input: solid(input),
            fg: solid(fg),
            muted: solid(muted),
            faint: solid(faint),
            section: solid(mix(faint, accent, shown)),
            accent: solid(accent),
            accent_active: solid(t.accent_active),
            accent_deep: solid(accent_deep),
            on_accent: solid(on_accent),
            champagne: solid(t.heading),
            info: solid(info),
            success: solid(success),
            danger: solid(danger),
            danger_hover: solid(mix(danger, 0xffffff, 0.2)),
            danger_active: solid(mix(danger, 0x000000, 0.1)),
            warning: solid(warning),
            purple: with_hue(info, 275.),
            teal: with_hue(info, 172.),
            selection: color(mix(t.selection, accent_deep, 0.5), 0.6),
            // Menus, the palette and screens float over content: solid, whatever
            // the transparency, so the conversation behind never bleeds through.
            popover: solid(popover_c),
            screen: solid(screen_c),
            scrollbar_hover: solid(mix(t.border, t.fg, 0.2)),
            backdrop: color(
                0x000000,
                if t.oled {
                    0.75
                } else if t.light {
                    0.25
                } else {
                    0.44
                },
            ),
        }
    }
}

impl Palette {
    /// Whether the zones have their own colors (Panel color above 0 %).
    pub fn is_zoned(&self) -> bool {
        self.header.a > 0.
    }
}

/// How much of a glass text area the ink is made to read over (with the
/// worst backdrop showing through the rest). A balance: lower keeps more
/// glass but recolors more of a theme (0.85 turned Solarized's blue and
/// Gruvbox's orange pale); 1 only fixes colors that fail on the theme's
/// own background but leaves the panes nearly opaque.
pub const INK_COVERAGE: f64 = 0.92;

/// The panes in the middle of a window, and any without a side.
pub fn panel() -> Hsla {
    themes::palette(|p| p.panel)
}
/// The panel at a window's leading side: the sidebar, a database's explorer.
pub fn leading() -> Hsla {
    themes::palette(|p| p.leading)
}
/// The panel at a window's trailing side: the files.
pub fn trailing() -> Hsla {
    themes::palette(|p| p.trailing)
}
/// Whether each zone has its color, and so the panels stand off the top bar
/// too, clear or not.
pub fn is_zoned() -> bool {
    themes::palette(Palette::is_zoned)
}
/// Behind a diff's lines: as code, or the window's ground while no zone has
/// a color.
pub fn diff_bg() -> Hsla {
    themes::palette(|p| if p.is_zoned() { p.well } else { p.window_bg })
}
/// The window's top bar, over its ground.
pub fn top_bar() -> Hsla {
    themes::palette(|p| p.top_bar)
}
/// A panel's head or tab strip, over the panel.
pub fn header() -> Hsla {
    themes::palette(|p| p.header)
}
/// The row or tab chosen in a list.
pub fn selected() -> Hsla {
    themes::palette(|p| p.selected)
}
/// The bar at a panel's foot.
pub fn status_bar() -> Hsla {
    themes::palette(|p| p.status_bar)
}
/// Cards and fields.
pub fn surface() -> Hsla {
    themes::palette(|p| p.surface)
}
pub fn surface_hover() -> Hsla {
    themes::palette(|p| p.surface_hover)
}
/// User messages, the chosen option of a switch.
pub fn raised() -> Hsla {
    themes::palette(|p| p.raised)
}
/// Code blocks and terminal wells, darker than a card.
pub fn well() -> Hsla {
    themes::palette(|p| p.well)
}
pub fn border() -> Hsla {
    themes::palette(|p| p.border)
}
pub fn border_strong() -> Hsla {
    themes::palette(|p| p.border_strong)
}
/// Borders of text fields: at least 3:1 against what is around them.
pub fn input() -> Hsla {
    themes::palette(|p| p.input)
}
pub fn fg() -> Hsla {
    themes::palette(|p| p.fg)
}
pub fn muted() -> Hsla {
    themes::palette(|p| p.muted)
}
pub fn faint() -> Hsla {
    themes::palette(|p| p.faint)
}
/// Interactive accent: links, focus, selected state.
pub fn accent() -> Hsla {
    themes::palette(|p| p.accent)
}
/// The brand color (the theme's accent; Gentle Shell's pink by default).
pub fn petal() -> Hsla {
    themes::palette(|p| p.accent)
}
pub fn petal_active() -> Hsla {
    themes::palette(|p| p.accent_active)
}
/// Tool titles, headings, inline code.
pub fn champagne() -> Hsla {
    themes::palette(|p| p.champagne)
}
/// Informational blue (running state, models).
pub fn info() -> Hsla {
    themes::palette(|p| p.info)
}
pub fn success() -> Hsla {
    themes::palette(|p| p.success)
}
pub fn danger() -> Hsla {
    themes::palette(|p| p.danger)
}
pub fn warning() -> Hsla {
    themes::palette(|p| p.warning)
}
pub fn purple() -> Hsla {
    themes::palette(|p| p.purple)
}
pub fn teal() -> Hsla {
    themes::palette(|p| p.teal)
}

/// A diagram element's named color in this theme's tones.
pub fn tint(tint: gentle_core::genui::style::Tint) -> Hsla {
    use gentle_core::genui::style::Tint;
    match tint {
        Tint::Blue => info(),
        Tint::Green => success(),
        Tint::Yellow => warning(),
        Tint::Red => danger(),
        Tint::Purple => purple(),
        Tint::Teal => teal(),
        Tint::Pink => accent(),
        Tint::Gold => champagne(),
        Tint::Gray => muted(),
    }
}

/// Opaque-ish glass for full-window screens and palettes.
pub fn screen_bg() -> Hsla {
    themes::palette(|p| p.screen)
}
/// Floating cards, menus and the task island: solid at any transparency, so
/// what is behind them never bleeds through.
pub fn popover_bg() -> Hsla {
    themes::palette(|p| p.popover)
}
/// The dimmed layer behind screens and dialogs.
pub fn backdrop() -> Hsla {
    themes::palette(|p| p.backdrop)
}

/// The monospace family the app uses when the user hasn't chosen one.
const DEFAULT_MONO: &str = if cfg!(target_os = "macos") {
    "Menlo"
} else if cfg!(target_os = "windows") {
    "Consolas"
} else {
    "DejaVu Sans Mono"
};

/// The kit's default interface and monospace families.
static KIT_FAMILIES: OnceLock<(SharedString, SharedString)> = OnceLock::new();

/// The chosen code and terminal families, set by `apply_theme`; `None` is
/// the default. Render code has no `cx` to ask, so they live here.
static CODE_FONT: RwLock<Option<SharedString>> = RwLock::new(None);
static TERMINAL_FONT: RwLock<Option<SharedString>> = RwLock::new(None);

/// The code and terminal sizes in px at 100 % zoom (f32 bits), set by
/// `apply_theme`. Render code reads them without a `cx`.
static CODE_SIZE: AtomicU32 = AtomicU32::new(gentle_core::fonts::DEFAULT_CODE_SIZE.to_bits());
static TERMINAL_SIZE: AtomicU32 =
    AtomicU32::new(gentle_core::fonts::DEFAULT_TERMINAL_SIZE.to_bits());

/// Text sizes shared by workspace navigation and docked Git History,
/// at the default interface and code font sizes.
pub const SIDEBAR_TEXT_SIZE: f32 = 12.5;
pub const SIDEBAR_METADATA_SIZE: f32 = 10.5;

/// Code text of `px_at_100` px (at the default code size and 100 % zoom) as
/// rems: it follows the chosen code size and the zoom (the rem), and at the
/// default code size it is exactly `rems(px_at_100 / 16.)`. Every
/// `ui::mono()` text is sized through it.
pub fn code_rems(px_at_100: f32) -> Rems {
    let code = f32::from_bits(CODE_SIZE.load(Ordering::Relaxed));
    rems(px_at_100 * (code / gentle_core::fonts::DEFAULT_CODE_SIZE) / REM_AT_100)
}

/// Linear scale factor from the chosen code size to the default. Canvas/diagram
/// mono text sized directly in px uses this so it follows the code size while
/// keeping its own zoom factor; at the default code size it is exactly `1.0`.
pub fn code_scale() -> f32 {
    f32::from_bits(CODE_SIZE.load(Ordering::Relaxed)) / gentle_core::fonts::DEFAULT_CODE_SIZE
}

/// The rem at 100 % zoom: the interface text size, which only Interface size
/// (the zoom) changes.
const REM_AT_100: f32 = gentle_core::fonts::DEFAULT_INTERFACE_SIZE;

/// The terminal font size in px for a window whose rem size is `rem`: the
/// chosen terminal size times the interface zoom.
pub fn terminal_px(px_at_100: f32, rem: Pixels) -> Pixels {
    let terminal = f32::from_bits(TERMINAL_SIZE.load(Ordering::Relaxed));
    let zoom = f32::from(rem) / REM_AT_100;
    px(px_at_100 * (terminal / gentle_core::fonts::DEFAULT_TERMINAL_SIZE) * zoom)
}

fn chosen_or_default(slot: &RwLock<Option<SharedString>>) -> SharedString {
    slot.read()
        .ok()
        .and_then(|chosen| chosen.clone())
        .unwrap_or_else(default_mono)
}

pub(crate) fn default_mono() -> SharedString {
    SharedString::new_static(DEFAULT_MONO)
}

/// The kit's interface family before any app font override.
pub(crate) fn default_interface(cx: &App) -> SharedString {
    KIT_FAMILIES.get().map_or_else(
        || cx.theme().font_family.clone(),
        |(family, _)| family.clone(),
    )
}

fn store_font(slot: &RwLock<Option<SharedString>>, family: Option<SharedString>) {
    if let Ok(mut chosen) = slot.write() {
        *chosen = family;
    }
}

/// The monospace family for code, paths and numbers in the interface.
pub fn mono() -> SharedString {
    chosen_or_default(&CODE_FONT)
}

/// The family of terminal panes: its own choice, else the code font.
pub fn terminal_mono() -> SharedString {
    chosen_or_default(&TERMINAL_FONT)
}

/// Map the gpui-component theme onto the active palette so stock components
/// match. Switches gpui-component's light/dark mode with the theme first.
/// The interface size sets the font size, which gpui-component's root makes
/// every window's rem size: everything sized in rems follows it. The chosen
/// fonts replace the kit's families; with none chosen they stay as they are.
pub fn apply_theme(cx: &mut App) {
    use gpui_kit::component::{Theme as KitTheme, ThemeMode};
    let p = themes::palette(|p| *p);
    let scale = f32::from(cx.global::<themes::Themes>().interface_size) / 100.;
    let fonts = cx.global::<themes::Themes>().fonts.clone();
    store_font(&CODE_FONT, fonts.code.clone());
    store_font(&TERMINAL_FONT, fonts.terminal_family().cloned());
    use themes::FontSlot;
    let code_size = fonts.size(FontSlot::Code);
    CODE_SIZE.store(code_size.to_bits(), Ordering::Relaxed);
    TERMINAL_SIZE.store(fonts.size(FontSlot::Terminal).to_bits(), Ordering::Relaxed);
    let mode = if p.light {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    };
    if KitTheme::global(cx).is_dark() == p.light {
        KitTheme::change(mode, None, cx);
    }
    let clear = color(0x000000, 0.);
    KitTheme::update(cx, |theme| {
        // The kit's own families, taken before the first override.
        let (family, mono_family) = KIT_FAMILIES
            .get_or_init(|| (theme.font_family.clone(), theme.mono_font_family.clone()));
        theme.font_family = fonts.interface.clone().unwrap_or_else(|| family.clone());
        theme.mono_font_family = fonts.code.clone().unwrap_or_else(|| mono_family.clone());
        let c = &mut theme.colors;
        c.background = p.window_bg;
        c.foreground = p.fg;
        c.border = p.border;
        c.input = p.input;
        c.ring = p.accent;
        c.caret = p.accent_active;
        c.selection = p.selection;
        c.muted = p.surface;
        c.muted_foreground = p.muted;
        c.accent = p.surface_hover;
        c.accent_foreground = p.fg;
        c.popover = p.popover;
        c.popover_foreground = p.fg;
        c.list = clear;
        c.list_hover = p.surface_hover;
        c.list_active = p.selected;
        c.list_active_border = p.accent;
        c.primary = p.accent;
        c.primary_hover = p.accent_active;
        c.primary_active = p.accent_deep;
        c.primary_foreground = p.on_accent;
        // Buttons read their own tokens, not `primary`/`secondary`.
        c.button_primary = p.accent;
        c.button_primary_hover = p.accent_active;
        c.button_primary_active = p.accent_deep;
        c.button_primary_foreground = p.on_accent;
        c.button = p.surface;
        c.button_hover = p.surface_hover;
        c.button_active = p.raised;
        c.button_foreground = p.fg;
        c.button_secondary = p.surface;
        c.button_secondary_hover = p.surface_hover;
        c.button_secondary_active = p.raised;
        c.button_secondary_foreground = p.fg;
        c.button_danger = p.danger;
        c.button_danger_hover = p.danger_hover;
        c.button_danger_active = p.danger_active;
        c.button_danger_foreground = p.on_accent;
        c.secondary = p.surface;
        c.secondary_hover = p.surface_hover;
        c.secondary_active = p.raised;
        c.secondary_foreground = p.fg;
        c.danger = p.danger;
        c.danger_hover = p.danger_hover;
        c.danger_active = p.danger_active;
        c.danger_foreground = p.on_accent;
        c.success = p.success;
        c.warning = p.warning;
        c.info = p.info;
        c.link = p.accent;
        c.link_hover = p.accent_active;
        c.scrollbar = clear;
        c.scrollbar_thumb = p.border_strong;
        c.scrollbar_thumb_hover = p.scrollbar_hover;
        c.tab_bar = clear;
        c.tab = clear;
        c.tab_active = p.selected;
        c.tab_foreground = p.muted;
        c.tab_active_foreground = p.fg;
        c.title_bar = clear;
        // Tern has no rule under the title bar: the ground is the gap.
        c.title_bar_border = clear;
        c.overlay = color(0x000000, if p.light { 0.3 } else { 0.48 });
        // The data grid (DataTable). Not `table_head*`: Markdown tables use them.
        c.table = clear;
        c.table_hover = p.surface_hover;
        // Drawn over the selected cell's text.
        c.table_active = p.accent.opacity(0.18);
        c.table_active_border = p.accent;
        c.table_row_border = p.border;
        c.switch = p.border_strong;
        c.progress_bar = p.accent;
        c.slider_bar = p.accent;
        c.skeleton = p.surface_hover;
        c.window_border = p.border_strong;
        c.sidebar = p.panel;
        c.sidebar_border = p.border;
        c.sidebar_foreground = p.fg;
        c.sidebar_accent = p.surface_hover;
        c.sidebar_accent_foreground = p.fg;
        c.sidebar_primary = p.accent;
        c.sidebar_primary_foreground = p.on_accent;
        // 16 px at 100 %: the rem every `rems(px_at_100 / 16.)` is written for.
        theme.font_size = px(REM_AT_100 * scale);
        theme.mono_font_size = px(code_size * scale);
        theme.radius = px(8. * scale);
        theme.radius_lg = px(12. * scale);
    });
}

// ── Building blocks ────────────────────────────────────────────────────────

/// The standard card: tool calls, rail sections, settings groups.
pub fn card() -> Div {
    div()
        .flex()
        .flex_col()
        .rounded_xl()
        .bg(surface())
        .border_1()
        .border_color(border())
}

/// A darker inset for code, command output and diffs.
pub fn well_box() -> Div {
    div()
        .flex()
        .flex_col()
        .rounded_lg()
        .bg(well())
        .border_1()
        .border_color(border())
        .font_family(mono())
        .text_size(code_rems(12.))
}

/// Small pill: language, model, status.
pub fn chip(text: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .px_1p5()
        .py(px(1.))
        .rounded_md()
        .text_size(rems(10.5 / 16.))
        .text_color(color)
        .bg(color.opacity(0.12))
        .border_1()
        .border_color(color.opacity(0.22))
        .child(text.into())
}

/// How much of a tone [`wash`] has.
const WASH: f32 = 0.15;

/// A solid surface in `color`'s tone, for what is marked with it and has text
/// on it: see [`ink_on`].
pub fn wash(color: Hsla) -> Hsla {
    popover_bg().blend(color.opacity(WASH))
}

/// `color` as text on the solid `surface`: itself or, when it wouldn't read
/// (4.5:1), nudged by the least toward white or black.
pub fn ink_on(color: Hsla, surface: Hsla) -> Hsla {
    use gentle_core::contrast::{AA_TEXT, Rgb, readable};
    let solid = |color: Hsla| {
        let color = gpui_kit::Rgba::from(color);
        Rgb([color.r, color.g, color.b].map(f64::from))
    };
    rgb(readable(solid(color), &[solid(surface)], AA_TEXT).to_hex()).into()
}

/// "Press ⌃C again to close" (`Ctrl+C` off macOS) for a double Ctrl+C's
/// window (`gentle_core::double_interrupt::WINDOW`), placed by the pane that
/// shows it: on the pane's own surface so it reads over its content, in the
/// interface's `font` (a terminal's draws ⌃ as ^), fading in quickly and out
/// as the window closes. `id`: a new one per hint, so each runs its own fade.
pub fn close_hint(id: u64, font: SharedString) -> impl IntoElement {
    let chord = if cfg!(target_os = "macos") {
        "⌃C"
    } else {
        "Ctrl+C"
    };
    press_again_hint(
        id,
        crate::shared::i18n::t("Press {chord} again to close").replace("{chord}", chord),
        font,
    )
}

/// "Press Esc again to stop" for a double Esc's window: the first Esc while
/// the agent runs only arms the stop, so a stray press never cancels a turn.
/// Same look and fade as [`close_hint`].
pub fn stop_hint(id: u64, font: SharedString) -> impl IntoElement {
    press_again_hint(
        id,
        crate::shared::i18n::t("Press Esc again to stop").to_string(),
        font,
    )
}

fn press_again_hint(id: u64, text: String, font: SharedString) -> impl IntoElement {
    div()
        .rounded_md()
        .bg(panel())
        .font_family(font)
        .child(chip(text, muted()))
        .with_animation(
            ElementId::NamedInteger("close-hint".into(), id),
            Animation::new(gentle_core::double_interrupt::WINDOW),
            |el, t| el.opacity((t / 0.15).min((1. - t) / 0.35).clamp(0., 1.)),
        )
}

/// A vertical resize handle for sidebar edges, as wide as the window body's
/// `gap_1p5` (6 px at 100 %) so it fills the gap beside a sidebar. It shows no
/// visible line until hover or an active resize, when a 2×40 px pill lights up.
pub fn resize_handle(id: impl Into<ElementId>, active: bool, hover: bool) -> Stateful<Div> {
    div()
        .id(id.into())
        .group("resize-handle")
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .w(rems(6. / 16.))
        .h_full()
        .cursor_col_resize()
        .child(
            div()
                .w(px(2.))
                .h(px(40.))
                .rounded_full()
                .bg(petal())
                .opacity(if active { 1. } else { 0. })
                .when(hover, |pill| {
                    pill.group_hover("resize-handle", |s| s.opacity(1.))
                }),
        )
}

/// A provider's dot color in model pickers: stable per provider name, from
/// the theme's tones.
pub fn provider_color(provider: &str) -> Hsla {
    let palette = [petal(), info(), success(), champagne(), warning()];
    let hash = provider
        .bytes()
        .fold(0usize, |h, b| h.wrapping_mul(31).wrapping_add(b as usize));
    palette[hash % palette.len()]
}

/// Prefix used by common Cmd shortcuts on macOS and Ctrl shortcuts elsewhere.
///
/// This matches the `key!()` bindings in `app/mod.rs`. Shortcuts that differ
/// beyond their primary modifier should use [`platform_shortcut`] instead.
pub const fn shortcut_prefix() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl+"
    }
}

/// Display a Cmd/Ctrl shortcut, such as `⌘K` or `Ctrl+K`.
pub fn shortcut(key: &str) -> String {
    format!("{}{key}", shortcut_prefix())
}

/// Display a Cmd/Ctrl+Shift shortcut, such as `⌘⇧T` or `Ctrl+Shift+T`.
pub fn shortcut_shift(key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("⌘⇧{key}")
    } else {
        format!("Ctrl+Shift+{key}")
    }
}

/// A shortcut with genuinely different bindings on each platform.
///
/// For example, tiled panes use `⌘D` but `Ctrl+Shift+D` off macOS.
/// Being `const` also allows static hints in other modules to use it.
pub const fn platform_shortcut(mac: &'static str, other: &'static str) -> &'static str {
    if cfg!(target_os = "macos") {
        mac
    } else {
        other
    }
}

/// A key cap for shortcut hints (`esc`, `↵`, `⌘`). Use [`key_button`] when the
/// hint stands for one action the user could click.
pub fn kbd(text: impl Into<SharedString>) -> Div {
    div()
        .min_w(rems(20. / 16.))
        .h(rems(20. / 16.))
        .px_1p5()
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .border_1()
        .border_color(border_strong())
        .bg(surface())
        .font_family(mono())
        .text_size(code_rems(10.5))
        .text_color(muted())
        .child(text.into())
}

/// A clickable [`kbd`]: same cap, with a pointer and a hover; the caller adds
/// `.on_click(...)` doing what the key does.
pub fn key_button(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Stateful<Div> {
    use gpui_kit::InteractiveElement as _;
    kbd(text)
        .id(id)
        .cursor_pointer()
        .hover(|d| d.text_color(fg()).border_color(petal().opacity(0.6)))
}

/// Uppercase micro heading for sections.
pub fn section_label(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(rems(10. / 16.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(themes::palette(|p| p.section))
        .child(text.into().to_uppercase())
}

/// The full-window screen chrome every overlay shares: dimmed backdrop,
/// centered glass panel with a header (icon, title, subtitle, trailing).
/// `width` is in px at 100 % and grows with the interface size.
pub fn screen(width: Option<f32>) -> (Div, Div) {
    let backdrop = div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .p(rems(32. / 16.))
        .child(scrim("screen-scrim"));
    let panel = div()
        .flex()
        .flex_col()
        .max_h_full()
        .when_some(width, |d, w| d.w(rems(w / 16.)))
        .when(width.is_none(), |d| d.size_full().max_w(rems(1280. / 16.)))
        .rounded_2xl()
        .border_1()
        .border_color(border_strong())
        .bg(screen_bg())
        .shadow_2xl()
        .overflow_hidden();
    (backdrop, panel)
}

/// Use the button's click path even when the press activates the window.
/// Wait for release so that the same click cannot interact with UI it opens.
/// Pass false for disabled or busy actions.
pub fn click_through(
    button: Button,
    enabled: bool,
    action: impl Fn(&(), &mut Window, &mut App) + 'static,
) -> Button {
    if !enabled {
        return button;
    }
    button.on_click(move |_, window, cx| action(&(), window, cx))
}

/// Header row for [`screen`] panels.
pub fn screen_header() -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .px_5()
        .py_3()
        .gap_3()
        .border_b_1()
        .border_color(border())
}

/// A text field frame for `Input::new(..).appearance(false)`: same height,
/// radius and border everywhere.
pub fn field() -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .h(rems(34. / 16.))
        .px_3()
        .rounded_lg()
        .bg(well())
        .border_1()
        .border_color(input())
}

/// The todo island's floating card: solid, a soft outline, a deep shadow and
/// round corners. Composer menus (model, permissions, chip cards) open in it
/// with `Popover::appearance(false)`, so they match the island instead of
/// the stock popover frame. It sets the UI font and text color itself, as
/// that frame did: a menu opened from a monospace bar must not inherit it.
/// Rows inside should round to [`ISLAND_ROW`].
pub fn island(cx: &App) -> Div {
    div()
        .font_family(cx.theme().font_family.clone())
        .text_color(fg())
        .bg(popover_bg())
        .rounded(rems(18. / 16.))
        .border_1()
        .border_color(border_strong().opacity(0.8))
        .overflow_hidden()
        .shadow(vec![BoxShadow {
            color: backdrop().opacity(0.34),
            offset: point(px(0.), px(10.)),
            blur_radius: px(30.),
            spread_radius: px(2.),
            inset: false,
        }])
}

/// A tooltip that stands off the UI behind it: the stock tooltip with the
/// island's outline and a small soft shadow, so a glass popover surface does
/// not blend into what it covers. Use it with `.tooltip(|window, cx|
/// ui::tooltip(text).build(window, cx))`.
pub fn tooltip(text: impl Into<SharedString>) -> Tooltip {
    Tooltip::new(text.into())
        .border_color(border_strong().opacity(0.8))
        .shadow(vec![BoxShadow {
            color: backdrop().opacity(0.3),
            offset: point(px(0.), px(4.)),
            blur_radius: px(14.),
            spread_radius: px(0.),
            inset: false,
        }])
}

/// Corner radius (px at 100 %) of a row inside an [`island`] with 6 px
/// padding, so the row's corners follow the card's:
/// `.rounded(rems(ISLAND_ROW / 16.))`.
pub const ISLAND_ROW: f32 = 12.;

/// The inset search field for an island picker. The caller owns input state and focus.
pub fn search_well(search: &gpui_kit::Entity<InputState>) -> Div {
    div().p(rems(6. / 16.)).child(
        h_flex()
            .items_center()
            .gap_2()
            .h(rems(36. / 16.))
            .px_3()
            .rounded(rems(ISLAND_ROW / 16.))
            .bg(well())
            .child(Icon::new(IconName::Search).xsmall().text_color(faint()))
            .child(div().flex_1().child(Input::new(search).appearance(false))),
    )
}

/// An island picker row. Highlight follows the cursor, while the check marks
/// the applied choice. The caller supplies the row content and click handler.
pub fn picker_row(
    id: impl Into<ElementId>,
    highlighted: bool,
    chosen: bool,
    icon: Option<IconName>,
    content: impl IntoElement,
) -> Stateful<Div> {
    use gpui_kit::InteractiveElement as _;
    h_flex()
        .id(id)
        .w_full()
        .gap_2()
        .px_3()
        .py_1p5()
        .rounded(rems(ISLAND_ROW / 16.))
        .cursor_pointer()
        .hover(|s| s.bg(surface_hover()))
        .when(highlighted, |d| d.bg(surface_hover()))
        .children(icon.map(|icon| Icon::new(icon).xsmall().text_color(muted())))
        .child(content)
        .when(chosen, |d| {
            d.child(Icon::new(IconName::Check).xsmall().text_color(accent()))
        })
}

/// Segmented toggle (tabs inside a well): one shared look for every
/// "This project / All", "Agents / Activity", "Pro / Max" switch.
pub fn segmented(
    id: &'static str,
    labels: &[&'static str],
    selected: Option<usize>,
    on_select: impl Fn(&usize, &mut gpui_kit::Window, &mut App) + 'static,
) -> Div {
    let options = labels.iter().map(|label| (None, *label));
    segments(id, options, selected, false, on_select)
}

/// [`segmented`] with an icon before each label or, `compact`, in its place.
pub fn icon_segmented(
    id: &'static str,
    options: &[(IconName, &'static str)],
    selected: Option<usize>,
    compact: bool,
    on_select: impl Fn(&usize, &mut Window, &mut App) + 'static,
) -> Div {
    let options = options.iter().map(|(icon, label)| (Some(*icon), *label));
    segments(id, options, selected, compact, on_select)
}

fn segments(
    id: &'static str,
    options: impl Iterator<Item = (Option<IconName>, &'static str)>,
    selected: Option<usize>,
    compact: bool,
    on_select: impl Fn(&usize, &mut Window, &mut App) + 'static,
) -> Div {
    use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};
    let on_select = std::rc::Rc::new(on_select);
    div()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .p(px(2.))
        .gap(px(2.))
        .rounded_lg()
        .bg(well())
        .border_1()
        .border_color(border())
        .children(options.enumerate().map(|(i, (icon, label))| {
            let active = Some(i) == selected;
            let on_select = on_select.clone();
            let option = div()
                .id((id, i))
                .debug_selector(move || format!("{id}-{i}"))
                .px_2p5()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .text_xs()
                .whitespace_nowrap()
                .when(active, |d| d.bg(raised()).text_color(fg()))
                .when(!active, |d| {
                    d.text_color(muted()).hover(|d| d.text_color(fg()))
                })
                .on_click(move |_, window, cx| on_select(&i, window, cx));
            let Some(icon) = icon else {
                return option.child(label);
            };
            let option = option
                .flex()
                .items_center()
                .gap_1p5()
                .child(Icon::new(icon).xsmall());
            match compact {
                true => option.tooltip(move |window, cx| tooltip(label).build(window, cx)),
                false => option.child(label),
            }
        }))
}

/// A fixed group of header actions. Flexible text and optional metadata
/// belong outside this group, so they cannot clip its buttons.
pub fn header_actions() -> Div {
    h_flex().flex_none().gap_1()
}

/// A full segmented selector when space permits, otherwise an icon-only
/// menu with the same options and current selection.
pub fn adaptive_segmented(
    id: &'static str,
    labels: &[&'static str],
    selected: Option<usize>,
    compact: bool,
    on_select: impl Fn(&usize, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    use gpui_kit::component::button::{Button, ButtonVariants as _};
    use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};

    if compact {
        let on_select = std::rc::Rc::new(on_select);
        let tooltip = selected.and_then(|index| labels.get(index)).map_or_else(
            || crate::shared::i18n::t("View mode").to_string(),
            |label| crate::shared::i18n::t("View mode: {label}").replace("{label}", label),
        );
        let labels = labels.to_vec();
        Button::new(id)
            .ghost()
            .xsmall()
            .icon(Icon::new(IconName::Ellipsis))
            .tooltip(tooltip)
            .dropdown_menu(move |menu, _, _| {
                labels
                    .iter()
                    .enumerate()
                    .fold(menu, |menu, (index, label)| {
                        let on_select = on_select.clone();
                        menu.item(
                            PopupMenuItem::new(*label)
                                .checked(selected == Some(index))
                                .on_click(move |_, window, cx| on_select(&index, window, cx)),
                        )
                    })
            })
            .into_any_element()
    } else {
        segmented(id, labels, selected, on_select).into_any_element()
    }
}

// ── Motion ─────────────────────────────────────────────────────────────────

/// A gentle spring with a ~3% overshoot, for anything that opens or unfolds.
pub fn spring(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    let c1 = 0.7;
    let c3 = c1 + 1.;
    1. + c3 * (t - 1.).powi(3) + c1 * (t - 1.).powi(2)
}

/// Fade and rise into place once, when first rendered. It slides with
/// `relative().top()`, like [`pop_in`], so the rows around it don't move.
pub fn appear(id: impl Into<ElementId>, element: Div) -> AnimationElement<Div> {
    element.with_animation(
        id,
        Animation::new(Duration::from_millis(220)).with_easing(ease_out_quint()),
        |el, t| el.opacity(t).relative().top(px((1.0 - t) * 6.0)),
    )
}

/// [`appear`] after `delay`, rising `rise` px: staggered entrances (the
/// welcome screen's intro, then its steps one by one).
pub fn appear_after(
    id: impl Into<ElementId>,
    delay: Duration,
    rise: f32,
    element: Div,
) -> AnimationElement<Div> {
    const RUN: f32 = 420.;
    let wait = delay.as_millis() as f32;
    element.with_animation(
        id,
        Animation::new(Duration::from_millis((wait + RUN) as u64)),
        move |el, t| {
            let local = ((t * (wait + RUN) - wait) / RUN).clamp(0., 1.);
            // ease-out-quint, applied here so the wait stays linear.
            let eased = 1. - (1. - local).powi(5);
            el.opacity(eased).relative().top(px((1. - eased) * rise))
        },
    )
}

/// Screens, dialogs and menus open with the same soft spring: they rise a
/// little, settle with a gentle overshoot, and fade in without a hard pop.
pub fn pop_in(id: impl Into<ElementId>, element: Div) -> AnimationElement<Div> {
    element.with_animation(id, Animation::new(Duration::from_millis(340)), |el, t| {
        // The spring runs in the animator: GPUI's easing must stay in 0..=1.
        let s = spring(t);
        // `top` on a relative element slides visually without nudging the
        // siblings it shares a flex row or column with.
        el.opacity(s.min(1.)).relative().top(px((1. - s) * 12.))
    })
}

/// Fade a popover's content in just behind its surface, without changing the
/// surface's measured size (so the positioner never jumps).
pub fn popover_in(id: impl Into<ElementId>, element: Div) -> AnimationElement<Div> {
    element.with_animation(id, Animation::new(Duration::from_millis(300)), |el, t| {
        el.opacity(spring(t).min(1.))
    })
}

/// The dimmed sheet behind a screen. It fades in with the panel's spring.
pub fn scrim(id: impl Into<ElementId>) -> AnimationElement<Div> {
    div().absolute().inset_0().bg(backdrop()).with_animation(
        id,
        Animation::new(Duration::from_millis(220)).with_easing(ease_out_quint()),
        |el, t| el.opacity(t),
    )
}

/// The veil an agent tab wears while files are dragged over it: the tab's own
/// ground, [`popover_bg`] at 88 %, faded in with [`scrim`]'s curve and no
/// travel. Not `backdrop()` (the scrim's black): this one keeps the pane's colour
/// while it hides what is on it, and 88 % is as light as the words over it can
/// go and still clear AA over a bright backdrop.
pub fn veil(id: impl Into<ElementId>) -> AnimationElement<Div> {
    div()
        .absolute()
        .inset_0()
        .bg(popover_bg().opacity(0.88))
        .with_animation(
            id,
            Animation::new(Duration::from_millis(220)).with_easing(ease_out_quint()),
            |el, t| el.opacity(t),
        )
}

// ── Live indicators ────────────────────────────────────────────────────────
//
// Pulses, spinners and shimmers run for a whole agent turn. A `with_animation`
// asks for a frame at the display's rate (120 Hz on ProMotion), and every frame
// re-renders the view it sits in and its ancestors, the whole conversation
// included. These draw from one app clock instead and ask their view for the
// next frame `SLOW_FRAME` after it last drew: ~30 fps, smooth for slow motion,
// a quarter of the work. A view that draws for another reason meanwhile (a
// streamed answer, a sidebar pulse) has already moved its indicators along, so
// the frame waits again rather than drawing on top: indicators and streaming
// share frames instead of adding up. The conversation's own indicators go
// further: they draw on a live overlay ([`crate::shared::overlay`]), so their
// frames redraw the overlay and not the conversation under it.

/// How often live indicators redraw.
const SLOW_FRAME: Duration = Duration::from_millis(33);

/// Seconds since the first live indicator drew; every indicator shares it.
pub(crate) fn live_clock() -> f32 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_secs_f32()
}

/// Where a loop of `period` seconds is now, 0..1.
fn live_phase(period: f32) -> f32 {
    (live_clock() / period).fract()
}

/// `window.request_animation_frame()`, counted by the resource diagnostics
/// under the caller's line. Views call this rather than GPUI's directly.
#[track_caller]
pub(crate) fn request_animation_frame(window: &Window) {
    crate::shared::diagnostics::frame_at(std::panic::Location::caller());
    window.request_animation_frame();
}

/// Redraw the view being drawn after [`SLOW_FRAME`], once however many
/// indicators it holds. Nothing with reduced motion.
#[track_caller]
pub(crate) fn request_slow_frame(window: &mut Window, cx: &mut App) {
    request_frame_from(std::panic::Location::caller(), SLOW_FRAME, window, cx);
}

/// Redraw the view being drawn after `delay`, once however many elements
/// ask. Nothing with reduced motion.
#[track_caller]
pub(crate) fn request_frame_in(delay: Duration, window: &mut Window, cx: &mut App) {
    request_frame_from(std::panic::Location::caller(), delay, window, cx);
}

/// [`request_frame_in`], counted under `at`. Every draw of the view moves its
/// pending frame to `delay` after that draw. Each delay keeps its own frame,
/// so a clock's second doesn't hold back a spinner's step.
fn request_frame_from(
    at: &'static std::panic::Location<'static>,
    delay: Duration,
    window: &mut Window,
    cx: &mut App,
) {
    type Pending = std::collections::HashMap<(EntityId, Duration), std::time::Instant>;
    thread_local! {
        /// Frames on the way, by view and delay, with when the view last
        /// asked (drew).
        static PENDING: std::cell::RefCell<Pending> = Default::default();
    }
    if cx.reduce_motion() {
        return;
    }
    crate::shared::diagnostics::frame_at(at);
    let key = (window.current_view(), delay);
    let now = std::time::Instant::now();
    if PENDING.with(|pending| pending.borrow_mut().insert(key, now).is_some()) {
        return;
    }
    cx.spawn(async move |cx| {
        let mut wait = delay;
        loop {
            cx.background_executor().timer(wait).await;
            let since = PENDING.with(|pending| pending.borrow().get(&key).map(|at| at.elapsed()));
            match since {
                Some(since) if since < delay => wait = delay - since,
                _ => break,
            }
        }
        PENDING.with(|pending| pending.borrow_mut().remove(&key));
        cx.update(|cx| cx.notify(key.0));
    })
    .detach();
}

thread_local! {
    /// Set while [`still`] builds: indicators built then ask for no frames.
    static STILL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Builds with `build` indicators that ask for no frames: a still copy
/// that only holds an indicator's place (see [`crate::shared::overlay`]).
pub(crate) fn still<R>(build: impl FnOnce() -> R) -> R {
    let was = STILL.with(|still| still.replace(true));
    let built = build();
    STILL.with(|still| still.set(was));
    built
}

/// A zero-size element that keeps its view redrawing every `delay` while
/// it's on screen, counted under the line that placed the indicator.
/// Nothing when built [`still`].
#[track_caller]
fn frames_every(delay: Duration) -> impl IntoElement {
    let at = std::panic::Location::caller();
    let still = STILL.with(std::cell::Cell::get);
    canvas(
        move |_, window, cx| {
            if !still {
                request_frame_from(at, delay, window, cx)
            }
        },
        |_, _, _, _| {},
    )
    .size_0()
}

/// Keeps a clock counting whole seconds current: one redraw a second,
/// for rows where nothing else moves.
#[track_caller]
pub(crate) fn each_second() -> impl IntoElement {
    frames_every(Duration::from_secs(1))
}

/// A soft breathing pulse for live indicators.
#[track_caller]
pub fn pulse(element: Div) -> Div {
    let breath = gpui_kit::pulsating_between(0.35, 1.0)(live_phase(1.4));
    element.opacity(breath).child(frames_every(SLOW_FRAME))
}

/// The color of an activity light: `warning` when an agent needs you, the
/// `accent` while one works, `purple` for subagents (the helpers' tone) and
/// `champagne` for background jobs (the commands' tone).
pub fn light_color(light: Light) -> Hsla {
    match light {
        Light::NeedsYou => warning(),
        Light::Working => accent(),
        Light::Subagents => purple(),
        Light::Jobs => champagne(),
    }
}

/// The icon of what runs in background, for rows with room for it.
pub fn light_icon(light: Light) -> Option<IconName> {
    match light {
        Light::Subagents => Some(IconName::Bot),
        Light::Jobs => Some(IconName::SquareTerminal),
        Light::NeedsYou | Light::Working => None,
    }
}

/// A round activity light `size` px wide (scaled with the interface); it breathes while work runs.
pub fn light_dot(light: Light, size: f32) -> Div {
    let dot = div()
        .size(rems(size / 16.))
        .flex_none()
        .rounded_full()
        .bg(light_color(light));
    if light.pulses() { pulse(dot) } else { dot }
}

/// What runs in background, as small icons with their counts (`Bot 2`,
/// `SquareTerminal 1`); nothing when it is idle.
pub fn background_marks(background: Background) -> Option<Div> {
    if background.is_idle() {
        return None;
    }
    let mark = |light: Light, count: usize| {
        (count > 0).then(|| {
            h_flex()
                .flex_none()
                .gap(px(2.))
                .text_color(light_color(light))
                .children(light_icon(light).map(|icon| Icon::new(icon).xsmall()))
                .child(
                    div()
                        .font_family(mono())
                        .text_size(code_rems(10.5))
                        .child(count.to_string()),
                )
        })
    };
    Some(
        h_flex()
            .flex_none()
            .gap_1()
            .children(mark(Light::Subagents, background.subagents))
            .children(mark(Light::Jobs, background.jobs)),
    )
}

/// A loading spinner (the Loader icon turning), for rows that stay on screen
/// while work runs.
#[track_caller]
pub fn spinner(size: impl Into<gpui_kit::component::Size>, color: Hsla) -> Div {
    div()
        .flex_none()
        .child(
            gpui_kit::component::Icon::new(gpui_kit::component::IconName::Loader)
                .with_size(size)
                .text_color(color)
                .transform(gpui_kit::Transformation::rotate(gpui_kit::percentage(
                    live_phase(0.8),
                ))),
        )
        .child(frames_every(SLOW_FRAME))
}

/// Markdown the agent writes, after Tern's: more air between blocks than
/// the reader's default, so a glance finds where each part starts, and
/// code spans (paths, commands, names) in their own tint, so they stand
/// out of the prose as landmarks. The tint darkens on a light theme, where
/// the theme's teal is too pale to read. Their backing is solid (the
/// popover color with a touch of the tint): the panes are glass, and a
/// translucent wash over a busy theme backdrop lets the code get lost.
/// It goes through the highlight every code span takes, table cells
/// included.
pub fn prose_style() -> gpui_kit::component::text::TextViewStyle {
    gpui_kit::component::text::TextViewStyle::default()
        .paragraph_gap(rems(1.))
        .inline_code(gpui_kit::HighlightStyle {
            color: Some(code_tint()),
            background_color: Some(code_backing()),
            ..Default::default()
        })
        .code_block(prose_code_block())
}

/// [`prose_style`] for a narrow side pane such as a helper's thread:
/// tighter paragraphs and headings barely above the body size, so a
/// `###` marks a section without shouting over the tool rows around it.
pub fn compact_prose_style() -> gpui_kit::component::text::TextViewStyle {
    prose_style()
        .paragraph_gap(rems(0.5))
        .heading_font_size(|level, base| if level <= 2 { base * 1.15 } else { base * 1.05 })
}

/// The solid backing of the agent's code spans (see [`prose_style`]),
/// path spans included.
pub fn code_backing() -> Hsla {
    solid_mix(popover_bg(), code_tint(), 0.14)
}

/// A fenced block in the agent's Markdown, after Tern's: rounded on a
/// hairline, its language and Copy along the top (the block's actions,
/// see `SessionView::markdown_view`), lines with room to read plain text.
fn prose_code_block() -> gpui_kit::StyleRefinement {
    gpui_kit::StyleRefinement::default()
        .pt(rems(36. / 16.))
        .rounded_lg()
        .border_color(border())
        .line_height(gpui_kit::relative(1.7))
}

/// The code spans' tint: the theme's teal, darker on a light theme.
fn code_tint() -> Hsla {
    let teal = teal();
    if popover_bg().l > 0.5 {
        Hsla {
            l: teal.l * 0.55,
            s: (teal.s * 1.2).min(1.),
            ..teal
        }
    } else {
        teal
    }
}

/// List markers (bullets, numbers) in the agent's Markdown: tinted, so a
/// list's items are found at a glance down its edge.
pub fn prose_list_style() -> gpui_kit::StyleRefinement {
    gpui_kit::StyleRefinement::default().text_color(info())
}

/// `base` moved `t` of the way to `tint`, fully opaque.
fn solid_mix(base: Hsla, tint: Hsla, t: f32) -> Hsla {
    let (a, b) = (gpui_kit::Rgba::from(base), gpui_kit::Rgba::from(tint));
    let lerp = |x: f32, y: f32| x + (y - x) * t;
    gpui_kit::Rgba {
        r: lerp(a.r, b.r),
        g: lerp(a.g, b.g),
        b: lerp(a.b, b.b),
        a: 1.,
    }
    .into()
}

/// `text` with a soft highlight sweeping across it, from `base` to
/// `highlight` and back.
#[track_caller]
pub fn shimmer(text: impl Into<SharedString>, base: Hsla, highlight: Hsla) -> Div {
    const SPREAD: f32 = 0.3;
    let text: SharedString = text.into();
    let count = text.chars().count().max(1) as f32;
    // The band enters from the left edge and leaves past the right one.
    let center = -SPREAD + live_phase(2.0) * (1. + 2. * SPREAD);
    let mut runs = Vec::new();
    for (i, (at, ch)) in text.char_indices().enumerate() {
        let x = (i as f32 + 0.5) / count;
        let glow = (1. - ((x - center) / SPREAD).abs()).max(0.);
        let glow = glow * glow * (3. - 2. * glow);
        let color = Hsla {
            h: if glow > 0.5 { highlight.h } else { base.h },
            s: base.s + (highlight.s - base.s) * glow,
            l: base.l + (highlight.l - base.l) * glow,
            a: base.a + (highlight.a - base.a) * glow,
        };
        runs.push((
            at..at + ch.len_utf8(),
            gpui_kit::HighlightStyle {
                color: Some(color),
                ..Default::default()
            },
        ));
    }
    div()
        .min_w_0()
        .text_color(base)
        .child(gpui_kit::StyledText::new(text).with_highlights(runs))
        .child(frames_every(SLOW_FRAME))
}

/// A short bright streak orbiting a rounded box clockwise, its tail fading
/// out, for work in progress (round the composer's action button while the
/// agent works). It fills its bounds; `radius` is their corner radius,
/// clamped to half the shorter side, so a large one runs a circle.
#[track_caller]
pub fn orbit(color: Hsla, radius: Rems) -> Div {
    let phase = live_phase(2.4);
    div()
        .size_full()
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let radius = radius.to_pixels(window.rem_size());
                    paint_orbit(bounds, radius, phase, color, window);
                },
            )
            .size_full(),
        )
        .child(frames_every(SLOW_FRAME))
}

/// A five-second orbit with a pause on each side, for compaction in progress.
#[track_caller]
pub(crate) fn paused_orbit(color: Hsla, radius: Rems) -> Div {
    let t = live_phase(5.);
    let ease = |x: f32| x * x * (3. - 2. * x);
    let phase = if t < 0.2 {
        0.
    } else if t < 0.55 {
        0.5 * ease((t - 0.2) / 0.35)
    } else if t < 0.75 {
        0.5
    } else {
        0.5 + 0.5 * ease((t - 0.75) / 0.25)
    };
    div()
        .size_full()
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    let radius = radius.to_pixels(window.rem_size());
                    paint_orbit(
                        bounds,
                        radius,
                        if cx.reduce_motion() { 0. } else { phase },
                        color,
                        window,
                    );
                },
            )
            .size_full(),
        )
        .child(frames_every(SLOW_FRAME))
}

/// Compaction over the whole conversation: a soft band of `color` sweeping
/// up every 1.6 s and a core breathing at the center. Reduced motion keeps
/// the core still and leaves the band out.
#[track_caller]
pub(crate) fn compaction_sweep(color: Hsla) -> Div {
    let band = live_phase(1.6);
    let breath = live_phase(1.2);
    div()
        .size_full()
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    use gpui_kit::{
                        Bounds, ContentMask, fill, linear_color_stop, linear_gradient, size,
                    };
                    let still = cx.reduce_motion();
                    window.with_content_mask(Some(ContentMask { bounds }), |window| {
                        if !still {
                            let tall = px(140.);
                            let half = tall / 2.;
                            let eased = band * band * (3. - 2. * band);
                            let top = bounds.origin.y + bounds.size.height
                                - (bounds.size.height + tall) * eased;
                            for (y, from, to) in [(top, 0., 0.3), (top + half, 0.3, 0.)] {
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(bounds.origin.x, y),
                                        size(bounds.size.width, half),
                                    ),
                                    linear_gradient(
                                        180.,
                                        linear_color_stop(color.opacity(from), 0.),
                                        linear_color_stop(color.opacity(to), 1.),
                                    ),
                                ));
                            }
                        }
                        let swell = if still {
                            1.
                        } else {
                            1. + 0.35 * (std::f32::consts::PI * breath).sin().powi(2)
                        };
                        let center = bounds.center();
                        for (scale, alpha) in [(3., 0.08), (2., 0.18), (1., 1.)] {
                            let r = px(5. * swell * scale);
                            window.paint_quad(
                                fill(
                                    Bounds::new(center - point(r, r), size(r * 2., r * 2.)),
                                    color.opacity(alpha),
                                )
                                .corner_radii(r),
                            );
                        }
                    });
                },
            )
            .size_full(),
        )
        .child(frames_every(SLOW_FRAME))
}

/// [`orbit`]'s streak: its head `phase` of the way round the border, the
/// tail drawn as pieces of rising opacity.
fn paint_orbit(
    bounds: gpui_kit::Bounds<Pixels>,
    radius: Pixels,
    phase: f32,
    color: Hsla,
    window: &mut Window,
) {
    use std::f32::consts::{FRAC_PI_2, PI};
    const STROKE: f32 = 1.5;
    const PIECES: usize = 16;
    // On the border's own line.
    let inset = STROKE / 2.;
    let w = f32::from(bounds.size.width) - 2. * inset;
    let h = f32::from(bounds.size.height) - 2. * inset;
    if w <= 0. || h <= 0. {
        return;
    }
    let r = (f32::from(radius) - inset).clamp(0., w.min(h) / 2.);
    let (ox, oy) = (
        f32::from(bounds.origin.x) + inset,
        f32::from(bounds.origin.y) + inset,
    );
    // The perimeter, clockwise from the top edge's start: edge, corner, ...
    let (a, b, q) = (w - 2. * r, h - 2. * r, FRAC_PI_2 * r);
    let total = 2. * a + 2. * b + 4. * q;
    let arc = |cx: f32, cy: f32, start: f32, s: f32| {
        let t = start + if q > 0. { s / q * FRAC_PI_2 } else { 0. };
        point(px(ox + cx + r * t.cos()), px(oy + cy + r * t.sin()))
    };
    let at = |s: f32| {
        let mut s = s.rem_euclid(total);
        if s < a {
            return point(px(ox + r + s), px(oy));
        }
        s -= a;
        if s < q {
            return arc(w - r, r, -FRAC_PI_2, s);
        }
        s -= q;
        if s < b {
            return point(px(ox + w), px(oy + r + s));
        }
        s -= b;
        if s < q {
            return arc(w - r, h - r, 0., s);
        }
        s -= q;
        if s < a {
            return point(px(ox + w - r - s), px(oy + h));
        }
        s -= a;
        if s < q {
            return arc(r, h - r, FRAC_PI_2, s);
        }
        s -= q;
        if s < b {
            return point(px(ox), px(oy + h - r - s));
        }
        s -= b;
        arc(r, r, PI, s.min(q))
    };
    let length = (total * 0.2).min(180.);
    let head = phase * total;
    let piece = length / PIECES as f32;
    for i in 0..PIECES {
        let from = head - length + i as f32 * piece;
        let mut path = gpui_kit::PathBuilder::stroke(px(STROKE));
        path.move_to(at(from));
        for k in 1..=4 {
            path.line_to(at(from + piece * k as f32 / 4.));
        }
        if let Ok(path) = path.build() {
            let fade = (i + 1) as f32 / PIECES as f32;
            window.paint_path(path, color.opacity(fade * fade));
        }
    }
}

/// `~/a/b/leaf` split into a muted prefix and the leaf, for path labels.
pub fn split_path(path: &std::path::Path) -> (String, String) {
    let display = match dirs::home_dir() {
        Some(home) if path.starts_with(&home) => {
            let rest = path.strip_prefix(&home).unwrap_or(path);
            if rest.as_os_str().is_empty() {
                "~".to_string()
            } else {
                format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display())
            }
        }
        _ => path.display().to_string(),
    };
    match display.rfind(['/', '\\']) {
        Some(i) if i + 1 < display.len() => {
            (display[..=i].to_string(), display[i + 1..].to_string())
        }
        _ => (String::new(), display),
    }
}

/// The last `max` lines of `text`, plus how many were hidden.
pub fn tail(text: &str, max: usize) -> (String, usize) {
    let lines: Vec<&str> = text.trim_end().lines().collect();
    let hidden = lines.len().saturating_sub(max);
    (lines[hidden..].join("\n"), hidden)
}

pub fn format_duration(ms: u64) -> String {
    if ms < 60_000 {
        format!("{:.1}s", ms as f64 / 1000.0)
    } else {
        format!("{}m{}s", ms / 60_000, (ms % 60_000) / 1000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_settles_with_a_soft_overshoot() {
        assert!(spring(0.).abs() < 1e-6);
        assert!((spring(1.) - 1.).abs() < 1e-6);
        let peak = (0..=100)
            .map(|i| spring(i as f32 / 100.))
            .fold(0., f32::max);
        assert!(peak > 1.0 && peak < 1.05, "peak was {peak}");
    }

    #[test]
    fn shortcuts_follow_the_platform_key_bindings() {
        let (simple, shifted, special, prefix) = if cfg!(target_os = "macos") {
            ("⌘K", "⌘⇧T", "⌘D", "⌘")
        } else {
            ("Ctrl+K", "Ctrl+Shift+T", "Ctrl+Shift+D", "Ctrl+")
        };
        assert_eq!(shortcut("K"), simple);
        assert_eq!(shortcut_shift("T"), shifted);
        assert_eq!(platform_shortcut("⌘D", "Ctrl+Shift+D"), special);
        assert_eq!(shortcut_prefix(), prefix);
    }

    #[test]
    fn tail_keeps_last_lines() {
        assert_eq!(tail("a\nb\nc\n", 2), ("b\nc".to_string(), 1));
        assert_eq!(tail("a", 5), ("a".to_string(), 0));
    }

    /// The colors a screen got before the zones had their own, as the bytes
    /// drawn, hashed (FNV-1a): a line per theme, a column per glass of
    /// [`plain`].
    const PLAIN: &str = include_str!("ui/plain.tsv");

    fn plain(p: &Palette) -> u64 {
        [
            p.window_bg,
            p.panel,
            p.surface,
            p.surface_hover,
            p.raised,
            p.well,
            p.border,
            p.border_strong,
            p.input,
            p.fg,
            p.muted,
            p.faint,
            p.accent,
            p.accent_active,
            p.accent_deep,
            p.on_accent,
            p.champagne,
            p.info,
            p.success,
            p.danger,
            p.danger_hover,
            p.danger_active,
            p.warning,
            p.purple,
            p.teal,
            p.selection,
            p.popover,
            p.screen,
            p.scrollbar_hover,
            p.backdrop,
        ]
        .into_iter()
        .flat_map(|color| {
            let c = gpui_kit::Rgba::from(color);
            [c.r, c.g, c.b, c.a].map(|channel| (channel * 255.).round() as u8)
        })
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
    }

    fn with_color(color: f32) -> Glass {
        Glass {
            color: Some(color),
            ..Glass::DEFAULT
        }
    }

    #[test]
    fn without_panel_color_every_theme_looks_as_it_did() {
        let catalog = crate::shared::themes::test_catalog();
        for line in PLAIN.lines() {
            let (name, hashes) = line.split_once('\t').unwrap();
            let theme = catalog.iter().find(|t| t.name == name).unwrap();
            let glasses = [(0.4, 0.25), (0., 0.), (0.8, 0.), (1., 0.25)];
            for ((transparency, opacity), hash) in glasses.into_iter().zip(hashes.split('\t')) {
                let p = Palette::new(
                    theme,
                    Glass {
                        opacity,
                        ..clear_at(transparency)
                    },
                );
                assert_eq!(format!("{:016x}", plain(&p)), hash, "{name}");
                assert_eq!((p.leading, p.trailing), (p.panel, p.panel), "{name}");
                assert_eq!((p.selected, p.status_bar), (p.raised, p.surface), "{name}");
                assert_eq!(p.section, p.faint, "{name}");
                assert!(!p.is_zoned(), "{name}");
                let unseen = [p.top_bar.a, p.header.a, p.scene_ground.a];
                assert_eq!(unseen, [0.; 3], "{name}");
            }
        }
    }

    #[test]
    fn a_theme_with_a_scene_starts_with_less_panel_color_to_show_it() {
        for theme in [themes::example_themes(), themes::builtin_themes()].concat() {
            let scene = theme.background.as_ref();
            let scene = scene.is_some_and(|b| b.scene.is_some() || b.image.is_some());
            let start = if scene { Glass::SCENE_COLOR } else { 1. };
            assert_eq!(Glass::DEFAULT.color_on(&theme), start, "{}", theme.name);
            let plain = |glass| format!("{:?}", Palette::new(&theme, glass).panel);
            assert_eq!(
                plain(Glass::DEFAULT),
                plain(with_color(start)),
                "{}",
                theme.name
            );
            // What a person chose goes for every theme.
            assert_eq!(with_color(0.7).color_on(&theme), 0.7, "{}", theme.name);
        }
    }

    #[test]
    fn our_themes_with_a_scene_show_it_behind_the_top_bar() {
        for theme in [themes::example_themes(), themes::builtin_themes()].concat() {
            let p = Palette::new(&theme, Glass::DEFAULT);
            let clear = theme.background.as_ref().is_some_and(|b| b.scene.is_some());
            assert_eq!(p.top_bar.a == 0., clear, "{}", theme.name);
            // The panels stand off it all the same, each with its color.
            assert!(p.is_zoned(), "{}", theme.name);
        }
    }

    #[test]
    fn the_ground_stands_off_every_pane() {
        use gentle_core::contrast::{Rgb, ratio};
        let solid = |c: Hsla| {
            let c = gpui_kit::Rgba::from(c);
            Rgb([c.r, c.g, c.b].map(f64::from))
        };
        for theme in crate::shared::themes::test_catalog() {
            // On true black they are told apart by their heads and rows.
            if theme.bg == 0x000000 {
                continue;
            }
            // At 100 %: a scene starts under it, to be seen.
            let p = Palette::new(&theme, with_color(1.));
            let ground = solid(p.window_bg);
            let off = [p.panel, p.leading, p.trailing].map(|c| ratio(solid(c), ground));
            assert!(
                off.iter().all(|&ratio| ratio >= 1.2),
                "{}: {off:.2?}",
                theme.name
            );
        }
    }

    #[test]
    fn the_trailing_side_has_another_color_even_if_info_is_the_accent() {
        let catalog = crate::shared::themes::test_catalog();
        let find = |name: &str| catalog.iter().find(|t| t.name == name).unwrap();
        for (name, second) in [
            ("Gentleman-Sexy", find("Gentleman-Sexy").info),
            ("Mapache Neon Tokyo", find("Mapache Neon Tokyo").ansi[6]),
        ] {
            assert_eq!(second_color(find(name)), second, "{name}");
        }
    }

    #[test]
    fn oled_themes_take_the_color_only_where_little_is_lit() {
        for theme in crate::shared::themes::test_catalog() {
            if theme.bg != 0 {
                continue;
            }
            for color in [1., Glass::MAX_COLOR] {
                let p = Palette::new(&theme, with_color(color));
                for large in [p.window_bg, p.panel, p.leading, p.trailing, p.well] {
                    assert_eq!(large.opacity(1.).l, 0., "{} at {color}", theme.name);
                }
                assert_eq!(p.scene_ground.a, 0., "{} at {color}", theme.name);
            }
            let p = Palette::new(&theme, Glass::DEFAULT);
            for small in [p.top_bar, p.header, p.selected, p.status_bar] {
                assert!(small.l > 0., "{}", theme.name);
            }
        }
    }

    /// The glass at `transparency`, Opacity 0 (the clearest it gets).
    fn clear_at(transparency: f32) -> Glass {
        Glass {
            transparency,
            blur: 0.,
            opacity: 0.,
            color: Some(0.),
        }
    }

    #[test]
    fn palette_follows_the_theme() {
        let catalog = crate::shared::themes::test_catalog();
        let find = |name: &str| catalog.iter().find(|t| t.name == name).unwrap();
        let cute = Palette::new(find("Gentleman-Cute"), clear_at(0.));
        assert!(!cute.light);
        assert_eq!(cute.fg, Hsla::from(rgb(0xf6eff3)));
        assert_eq!(cute.border_strong, Hsla::from(rgb(0x563040)));
        let latte = Palette::new(find("Catppuccin Latte"), clear_at(0.));
        assert!(latte.light);
        assert!(latte.fg.l < latte.window_bg.l);
    }

    #[test]
    fn transparency_fades_glass_but_not_text_or_modals() {
        let catalog = crate::shared::themes::test_catalog();
        let cute = catalog.iter().find(|t| t.name == "Gentleman-Cute").unwrap();
        let (solid, clear) = (
            Palette::new(cute, clear_at(0.)),
            Palette::new(cute, clear_at(1.)),
        );
        for (a, b) in [
            (solid.window_bg, clear.window_bg),
            (solid.panel, clear.panel),
            (solid.surface, clear.surface),
        ] {
            assert!(b.a < a.a, "{b:?} should be clearer than {a:?}");
        }
        assert_eq!(solid.fg, clear.fg);
        assert_eq!(solid.accent, clear.accent);
        // Menus, the palette and screens stay solid even at full transparency.
        assert_eq!(clear.popover.a, 1.);
        assert_eq!(clear.screen.a, 1.);
        // Out-of-range values clamp instead of going negative.
        assert_eq!(Palette::new(cute, clear_at(3.)), clear);
    }

    #[test]
    fn extreme_transparency_makes_glass_clearer_without_capping_opacity() {
        let catalog = crate::shared::themes::test_catalog();
        for name in ["Gentleman-Cute", "Mapache Neon Tokyo"] {
            let theme = catalog.iter().find(|t| t.name == name).unwrap();
            let safe = Palette::new(theme, clear_at(SAFE_TRANSPARENCY));
            let extreme = Palette::new(theme, clear_at(1.));
            for (role, safe, extreme) in [
                ("panel", safe.panel, extreme.panel),
                ("surface", safe.surface, extreme.surface),
                ("well", safe.well, extreme.well),
                ("window", safe.window_bg, extreme.window_bg),
            ] {
                assert!(
                    extreme.a < safe.a,
                    "{name} {role}: {} >= {}",
                    extreme.a,
                    safe.a
                );
            }
            assert!(
                extreme.panel.a <= 0.3 * safe.panel.a,
                "{name} panel: {} is more than 30% of {}",
                extreme.panel.a,
                safe.panel.a,
            );
            let opaque = Glass {
                opacity: 1.,
                ..clear_at(1.)
            };
            assert_eq!(Palette::new(theme, opaque).panel.a, 1., "{name}");
        }
    }

    #[test]
    fn scene_sky_allows_a_clearer_panel_at_the_aa_limit() {
        let catalog = crate::shared::themes::test_catalog();
        let theme = catalog
            .iter()
            .find(|t| t.name == "Mapache Neon Tokyo")
            .unwrap();
        let mut without_sky = theme.clone();
        without_sky.background.as_mut().unwrap().sky.clear();
        let glass = clear_at(SAFE_TRANSPARENCY);
        let sky_panel = Palette::new(theme, glass).panel.a;
        let fallback_panel = Palette::new(&without_sky, glass).panel.a;
        assert!(
            sky_panel < fallback_panel,
            "{sky_panel} >= {fallback_panel}"
        );
    }

    #[test]
    fn chrome_follows_transparency_and_text_areas_hold_their_floor() {
        let catalog = crate::shared::themes::test_catalog();
        let cute = catalog.iter().find(|t| t.name == "Gentleman-Cute").unwrap();
        let close = |a: f32, b: f32| (a - b).abs() < 1e-5;
        let fade = |solid: f32, floor: f32, clear: f32| solid - (solid - floor) * clear;
        // The chrome is the transparency's fade, nothing else.
        let p = Palette::new(cute, clear_at(0.6));
        assert!(close(p.window_bg.a, fade(0.9, 0.3, 0.6)));
        assert!(close(p.border.a, 0.69));
        // Up to the AA limit, text areas go no clearer than the fade or floor.
        let safe = Palette::new(cute, clear_at(SAFE_TRANSPARENCY));
        assert!(safe.panel.a >= fade(0.93, 0.16, SAFE_TRANSPARENCY));
        assert!(safe.panel.a > safe.window_bg.a, "{:?}", safe.panel);
        // Opacity still lifts them to opaque at the extreme, step by step.
        let clear = Palette::new(cute, clear_at(1.));
        let mut last = 0.;
        for opacity in [0., 0.25, 0.5, 0.75, 1.] {
            let p = Palette::new(
                cute,
                Glass {
                    opacity,
                    ..clear_at(1.)
                },
            );
            assert!(p.panel.a > last, "opacity {opacity}: {:?}", p.panel);
            last = p.panel.a;
            // The chrome doesn't follow Opacity.
            assert_eq!(p.window_bg, clear.window_bg);
        }
        assert_eq!(last, 1.);
        // Blur is the backdrop's business: the palette doesn't change.
        let blurred = Glass {
            blur: 1.,
            ..clear_at(0.6)
        };
        assert_eq!(Palette::new(cute, blurred), p);
    }

    /// Every text and UI color of `p` against every backing it sits on, as
    /// composited over `backdrop`: `(role, ratio, target)`.
    fn contrasts(p: &Palette, backdrop: u32, pictured: bool) -> Vec<(&'static str, f64, f64)> {
        use gentle_core::contrast::{AA_TEXT, AA_UI, Rgb, ratio};
        let split = |c: Hsla| {
            let c = gpui_kit::Rgba::from(c);
            (Rgb([c.r, c.g, c.b].map(f64::from)), f64::from(c.a))
        };
        let over = |c: Hsla, below: Rgb| {
            let (c, a) = split(c);
            c.over(a, below)
        };
        // Panes sit on the window's ground, or right on a theme's backdrop;
        // cards, wells and rows on a pane.
        let ground = over(
            if pictured {
                p.scene_ground
            } else {
                p.window_bg
            },
            Rgb::hex(backdrop),
        );
        let mut backings = vec![split(p.popover).0, split(p.screen).0];
        if p.top_bar.a > 0. {
            backings.push(over(p.top_bar, ground));
        }
        for pane in [p.panel, p.leading, p.trailing] {
            let pane = over(pane, ground);
            backings.push(pane);
            for role in [
                p.surface,
                p.surface_hover,
                p.raised,
                p.well,
                p.header,
                p.selected,
                p.status_bar,
            ] {
                backings.push(over(role, pane));
            }
            backings.push(over(p.selected, over(p.header, pane)));
        }
        let roles = [
            ("fg", p.fg, AA_TEXT),
            ("muted", p.muted, AA_TEXT),
            ("accent", p.accent, AA_TEXT),
            ("faint", p.faint, AA_UI),
            ("info", p.info, AA_UI),
            ("success", p.success, AA_UI),
            ("danger", p.danger, AA_UI),
            ("warning", p.warning, AA_UI),
            ("input", p.input, AA_UI),
        ];
        let mut out: Vec<_> = roles
            .iter()
            .map(|&(name, c, target)| {
                let worst = backings
                    .iter()
                    .map(|&b| ratio(split(c).0, b))
                    .fold(f64::INFINITY, f64::min);
                (name, worst, target)
            })
            .collect();
        // Labels on accent buttons.
        out.push((
            "on_accent",
            ratio(split(p.on_accent).0, split(p.accent).0),
            AA_TEXT,
        ));
        out
    }

    #[test]
    fn every_builtin_theme_meets_aa_over_its_backings_in_the_safe_range() {
        use gentle_core::contrast::WORST_BACKDROPS;

        // Text needs 4.5:1; hints, status colors and input borders need 3:1.
        // Test against the theme's sky and bg, or black and white otherwise.
        let catalog = crate::shared::themes::test_catalog();
        let mut failures = Vec::new();
        for theme in &catalog {
            let backdrops = match &theme.background {
                Some(background) if background.image.is_none() && !background.sky.is_empty() => {
                    background.sky.iter().copied().chain([theme.bg]).collect()
                }
                _ => WORST_BACKDROPS.to_vec(),
            };
            let glasses = [Glass::DEFAULT, clear_at(SAFE_TRANSPARENCY), clear_at(0.)]
                .into_iter()
                .flat_map(|glass| {
                    [0., Glass::SCENE_COLOR, 1., Glass::MAX_COLOR].map(|color| Glass {
                        color: Some(color),
                        ..glass
                    })
                });
            for glass in glasses {
                let p = Palette::new(theme, glass);
                for &backdrop in &backdrops {
                    for (role, ratio, target) in contrasts(&p, backdrop, theme.background.is_some())
                    {
                        if ratio < target {
                            failures.push(format!(
                                "{} {role} {ratio:.2} < {target} over #{backdrop:06x} at {glass:?}",
                                theme.name
                            ));
                        }
                    }
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn text_on_a_washed_surface_meets_aa_in_every_theme() {
        use gentle_core::contrast::{AA_TEXT, Rgb, ratio};
        let solid = |color: Hsla| {
            let color = gpui_kit::Rgba::from(color);
            Rgb([color.r, color.g, color.b].map(f64::from))
        };
        for theme in crate::shared::themes::test_catalog() {
            let p = Palette::new(&theme, Glass::DEFAULT);
            for tone in [p.danger, p.success, p.teal, p.info, p.purple, p.muted] {
                let surface = p.popover.blend(tone.opacity(WASH));
                for text in [p.fg, p.muted, p.warning, tone] {
                    let found = ratio(solid(ink_on(text, surface)), solid(surface));
                    assert!(found >= AA_TEXT - 0.01, "{}: {found:.2}", theme.name);
                }
            }
        }
    }

    #[test]
    fn ink_that_already_reads_is_left_alone() {
        // Gentleman-Cute's own text colors read on their glass: no nudge.
        let catalog = crate::shared::themes::test_catalog();
        let cute = catalog.iter().find(|t| t.name == "Gentleman-Cute").unwrap();
        let p = Palette::new(cute, Glass::DEFAULT);
        assert_eq!(p.fg, Hsla::from(rgb(cute.fg)));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn linux_default_keeps_glass_readable_without_desktop_blur() {
        // Linux compositors rarely blur behind a window (X11 never does), so
        // until the user moves the slider the desktop must not read through.
        let catalog = crate::shared::themes::test_catalog();
        let cute = catalog.iter().find(|t| t.name == "Gentleman-Cute").unwrap();
        let p = Palette::new(cute, Glass::DEFAULT);
        for surface in [p.window_bg, p.panel, p.surface] {
            assert!(
                surface.a >= 0.8,
                "{surface:?} lets the desktop show through"
            );
        }
    }

    #[test]
    fn solid_surfaces_stay_opaque_at_any_transparency() {
        // A theme asking for solid surfaces (the way Studio does) keeps every
        // glass role alpha 1.0 whatever the transparency, in its own colors.
        let text = r##"{
            "name": "Solid Check",
            "solid": true,
            "vars": {"bg": "#1b1b1d"},
            "colors": {"text": "#ececec", "userMessageBg": "#2a2a2e"}
        }"##;
        let theme = crate::shared::themes::parse_pi_theme(
            text,
            crate::shared::themes::Source::Gentle,
            None,
        )
        .unwrap();
        assert!(theme.solid);
        let raised = Hsla::from(rgb(0x2a2a2e));
        for clear in [0., 0.6, 1.] {
            let p = Palette::new(&theme, clear_at(clear));
            for surface in [p.window_bg, p.panel, p.surface, p.well, p.screen, p.popover] {
                assert_eq!(surface.a, 1., "at transparency {clear}");
            }
            // The theme's own colors, not OLED's black.
            assert_eq!(p.raised, raised, "at transparency {clear}");
            assert!(p.panel != Hsla::from(rgb(0x000000)));
        }
        // Nothing left fades: the whole palette is the same at any setting.
        let all = Glass {
            transparency: 1.,
            blur: 1.,
            opacity: 1.,
            color: Some(0.),
        };
        assert_eq!(
            Palette::new(&theme, clear_at(0.)),
            Palette::new(&theme, all)
        );
    }

    #[test]
    fn oled_surfaces_stay_true_black_at_any_transparency() {
        let catalog = crate::shared::themes::test_catalog();
        let oled = catalog
            .iter()
            .find(|t| t.name == crate::shared::themes::OLED_THEME)
            .unwrap();
        let black = Hsla::from(rgb(0x000000));
        for clear in [0., 0.6, 1.] {
            let p = Palette::new(oled, clear_at(clear));
            for surface in [p.window_bg, p.panel, p.well, p.screen] {
                assert_eq!(surface, black, "at transparency {clear}");
            }
            // Layers above black stay opaque too, so nothing behind them glows.
            assert_eq!((p.surface.a, p.popover.a, p.raised.a), (1., 1., 1.));
        }
    }

    #[test]
    fn code_rems_scales_with_the_chosen_code_size() {
        use std::sync::atomic::Ordering;

        struct Guard(u32);
        impl Drop for Guard {
            fn drop(&mut self) {
                CODE_SIZE.store(self.0, Ordering::Relaxed);
            }
        }

        let guard = Guard(CODE_SIZE.load(Ordering::Relaxed));
        let close = |a: f32, b: f32| (a - b).abs() < 1e-5;

        CODE_SIZE.store(
            gentle_core::fonts::DEFAULT_CODE_SIZE.to_bits(),
            Ordering::Relaxed,
        );
        assert!(close(code_scale(), 1.0));
        assert_eq!(code_rems(12.), rems(12. / 16.));
        assert_eq!(code_rems(16.), rems(1.0));

        CODE_SIZE.store(26_f32.to_bits(), Ordering::Relaxed);
        assert!(close(
            code_scale(),
            26. / gentle_core::fonts::DEFAULT_CODE_SIZE
        ));
        assert_eq!(code_rems(12.), rems(24. / 16.));

        drop(guard);
    }
}
