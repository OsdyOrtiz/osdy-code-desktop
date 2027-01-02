//! The inks of the brand's letters and of what flies around them: one for dark
//! grounds and one for light ones, the same in every theme. What the raccoon is
//! made of, and the night under it, never change.

use gentle_core::contrast::Rgb;
use gpui_kit::{Hsla, Rgba, rgb, white};

use super::{NIGHT, mix, night};

/// From this WCAG luminance on a ground is light: both inks read there alike.
const LIGHT: f64 = 0.22;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Ink {
    /// "Osdy".
    pub osdy: Hsla,
    /// "Code", "SQL" and the orbit's rail.
    pub code: Hsla,
    /// "Management", its relation, the dust and the stars.
    pub brow: Hsla,
    /// The cursor.
    pub amber: Hsla,
    /// Comets, cables and sparks.
    pub cyan: Hsla,
    /// What a letter or a line flashes to.
    pub flash: Hsla,
    /// How solid the relation under the name is, and its crow's feet.
    pub line: f32,
    pub crow: f32,
}

impl Ink {
    /// For dark grounds, and for what sits on the brand's own night.
    pub fn night() -> Self {
        Self {
            osdy: night::blue(),
            code: night::violet(),
            brow: rgb(0xb4c3f8).into(),
            amber: night::amber(),
            cyan: rgb(0x7dcfff).into(),
            flash: white(),
            line: 0.55,
            crow: 0.75,
        }
    }

    /// For light grounds: the same hues, darker.
    fn day() -> Self {
        Self {
            osdy: rgb(0x1e58d4).into(),
            code: rgb(0x7336e2).into(),
            brow: rgb(0x4a5f9e).into(),
            amber: rgb(0x83591b).into(),
            cyan: rgb(0x08659b).into(),
            flash: rgb(NIGHT).into(),
            line: 0.8,
            crow: 0.9,
        }
    }

    /// The one that reads on `ground`, taken as opaque.
    pub fn on(ground: Hsla) -> Self {
        let Rgba { r, g, b, .. } = ground.into();
        if Rgb([r, g, b].map(f64::from)).luminance() < LIGHT {
            Self::night()
        } else {
            Self::day()
        }
    }

    /// This ink turned into `other` by `t`, for what goes from one ground to
    /// another.
    pub fn toward(self, other: Self, t: f32) -> Self {
        Self {
            osdy: mix(self.osdy, other.osdy, t),
            code: mix(self.code, other.code, t),
            brow: mix(self.brow, other.brow, t),
            amber: mix(self.amber, other.amber, t),
            cyan: mix(self.cyan, other.cyan, t),
            flash: mix(self.flash, other.flash, t),
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Hsla, Ink, night};
    use crate::shared::themes::{Glass, test_catalog, with_test_theme};
    use crate::shared::ui;
    use gentle_core::contrast::{AA_TEXT, AA_UI, Rgb, ratio};
    use gpui_kit::{Rgba, rgb};

    fn solid(color: Hsla) -> Rgb {
        let color = Rgba::from(color);
        Rgb([color.r, color.g, color.b].map(f64::from))
    }

    #[test]
    fn the_luminance_of_the_ground_picks_the_ink() {
        let night = Ink::night();
        let day = Ink::on(rgb(0xffffff).into());
        assert_ne!(night, day);
        // The grays on both sides of a luminance of 0.22.
        for (ground, ink) in [
            (0x000000, night),
            (0x818181, night),
            (0x828282, day),
            (0xf0f6fd, day),
        ] {
            assert_eq!(Ink::on(rgb(ground).into()), ink, "{ground:06x}");
        }
        // What shows through a clear panel doesn't count.
        let clear = Hsla::from(rgb(0xf0f6fd)).opacity(0.1);
        assert_eq!(Ink::on(clear), day);
    }

    #[test]
    fn every_theme_has_the_same_two_inks_and_they_read_on_its_panel() {
        let (night, day) = (Ink::night(), Ink::on(rgb(0xffffff).into()));
        for theme in test_catalog() {
            let panel = ui::Palette::new(&theme, Glass::DEFAULT).panel;
            let ink = with_test_theme(&theme, || Ink::on(panel));
            let (expected, least) = if theme.light {
                (day, AA_TEXT)
            } else {
                (night, AA_UI)
            };
            assert_eq!(ink, expected, "{}", theme.name);
            for (what, color) in [
                ("Osdy", ink.osdy),
                ("Code and SQL", ink.code),
                ("Management", ink.brow),
                ("the cursor", ink.amber),
                ("the comets", ink.cyan),
            ] {
                let contrast = ratio(solid(color), solid(panel));
                assert!(contrast >= least, "{} {what}: {contrast:.2}", theme.name);
            }
        }
    }

    #[test]
    fn the_welcome_is_a_dark_ground() {
        assert_eq!(Ink::on(night::bg()), Ink::night());
    }
}
