//! The composer's keystroke effects, each on or off on its own and saved as
//! `typingEffects` (a list of names) in the app's `settings.json`. They play
//! next to the paws and notes ([`crate::typing_kisses`]), never while the
//! system reduces motion.

use std::time::{Duration, Instant};

use serde_json::Value;

/// The `typingEffects` key of the app's settings file.
pub const KEY: &str = "typingEffects";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypingEffect {
    /// The composer shakes a few pixels on each keystroke.
    Shake,
    /// The composer's edge flashes in petal on each keystroke.
    Glow,
    /// A `×N` counter that climbs while you keep typing.
    Combo,
    /// A burst of pixel sparks falls from the caret.
    Sparks,
    /// A ring spreads from the caret.
    Ripple,
    /// The letter just typed pops: small, then big, fading out.
    Pop,
}

impl TypingEffect {
    pub const ALL: [TypingEffect; 6] = [
        TypingEffect::Shake,
        TypingEffect::Glow,
        TypingEffect::Combo,
        TypingEffect::Sparks,
        TypingEffect::Ripple,
        TypingEffect::Pop,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TypingEffect::Shake => "Shake",
            TypingEffect::Glow => "Glow",
            TypingEffect::Combo => "Combo",
            TypingEffect::Sparks => "Sparks",
            TypingEffect::Ripple => "Ripple",
            TypingEffect::Pop => "Pop",
        }
    }

    /// The name saved in `typingEffects`.
    fn key(self) -> &'static str {
        match self {
            TypingEffect::Shake => "shake",
            TypingEffect::Glow => "glow",
            TypingEffect::Combo => "combo",
            TypingEffect::Sparks => "sparks",
            TypingEffect::Ripple => "ripple",
            TypingEffect::Pop => "pop",
        }
    }

    fn bit(self) -> u8 {
        1 << (self as u8)
    }
}

/// The effects turned on. None by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TypingEffects(u8);

impl TypingEffects {
    pub fn has(self, effect: TypingEffect) -> bool {
        self.0 & effect.bit() != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The same set with `effect` turned on or off.
    pub fn toggled(self, effect: TypingEffect) -> Self {
        TypingEffects(self.0 ^ effect.bit())
    }

    /// The saved list: known names (any case) turn their effect on; unknown
    /// names, other values, or no key leave everything off.
    pub fn from_json(value: Option<&Value>) -> Self {
        let mut set = TypingEffects::default();
        for name in value
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if let Some(effect) = TypingEffect::ALL
                .into_iter()
                .find(|e| e.key().eq_ignore_ascii_case(name))
            {
                set.0 |= effect.bit();
            }
        }
        set
    }

    pub fn to_json(self) -> Value {
        Value::Array(
            TypingEffect::ALL
                .into_iter()
                .filter(|e| self.has(*e))
                .map(|e| Value::String(e.key().into()))
                .collect(),
        )
    }

    /// The effects that play, given the system's reduce-motion setting.
    pub fn playing(self, reduce_motion: bool) -> Self {
        if reduce_motion {
            TypingEffects::default()
        } else {
            self
        }
    }
}

/// How long a pause ends a combo.
pub const COMBO_BREAK: Duration = Duration::from_millis(1200);

/// The arcade cheer a streak of `count` keystrokes has earned, if any.
pub fn combo_cheer(count: u32) -> Option<&'static str> {
    const CHEERS: [(u32, &str); 8] = [
        (150, "GODLIKE!"),
        (100, "LEGENDARY!"),
        (75, "ULTRA COMBO!"),
        (50, "MASTER COMBO!"),
        (35, "KILLER COMBO!"),
        (20, "GREAT COMBO!"),
        (10, "SUPER HIT!"),
        (5, "NICE!"),
    ];
    CHEERS
        .into_iter()
        .find(|(from, _)| count >= *from)
        .map(|(_, cheer)| cheer)
}

/// The keystroke streak the Combo effect counts.
#[derive(Debug, Clone, Copy, Default)]
pub struct Combo {
    count: u32,
    last: Option<Instant>,
}

impl Combo {
    /// Count a keystroke at `now`: the streak grows, or starts again at 1
    /// after a pause of [`COMBO_BREAK`] or more. Returns the new count.
    pub fn hit(&mut self, now: Instant) -> u32 {
        let alive = self
            .last
            .is_some_and(|last| now.saturating_duration_since(last) < COMBO_BREAK);
        self.count = if alive { self.count + 1 } else { 1 };
        self.last = Some(now);
        self.count
    }

    pub fn count(&self) -> u32 {
        self.count
    }

    /// When the last keystroke landed.
    pub fn last(&self) -> Option<Instant> {
        self.last
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn nothing_saved_means_every_effect_off() {
        assert!(TypingEffects::from_json(None).is_empty());
        assert!(TypingEffects::from_json(Some(&json!("shake"))).is_empty());
    }

    #[test]
    fn known_names_turn_on_unknown_ones_are_ignored_and_it_round_trips() {
        let set = TypingEffects::from_json(Some(&json!(["SHAKE", "ripple", "boom", 3])));
        assert!(set.has(TypingEffect::Shake));
        assert!(set.has(TypingEffect::Ripple));
        assert!(!set.has(TypingEffect::Glow));
        assert_eq!(set.to_json(), json!(["shake", "ripple"]));
        let mut all = TypingEffects::default();
        for effect in TypingEffect::ALL {
            all = all.toggled(effect);
        }
        assert_eq!(TypingEffects::from_json(Some(&all.to_json())), all);
        assert_eq!(
            all.to_json(),
            json!(["shake", "glow", "combo", "sparks", "ripple", "pop"])
        );
    }

    #[test]
    fn effects_combine_and_toggle_independently() {
        let set = TypingEffects::default()
            .toggled(TypingEffect::Shake)
            .toggled(TypingEffect::Combo);
        assert!(set.has(TypingEffect::Shake) && set.has(TypingEffect::Combo));
        let set = set.toggled(TypingEffect::Shake);
        assert!(!set.has(TypingEffect::Shake) && set.has(TypingEffect::Combo));
    }

    #[test]
    fn reduce_motion_stops_every_effect() {
        let set = TypingEffects::default().toggled(TypingEffect::Glow);
        assert_eq!(set.playing(false), set);
        assert!(set.playing(true).is_empty());
    }

    #[test]
    fn cheers_climb_with_the_streak() {
        assert_eq!(combo_cheer(4), None);
        assert_eq!(combo_cheer(5), Some("NICE!"));
        assert_eq!(combo_cheer(10), Some("SUPER HIT!"));
        assert_eq!(combo_cheer(49), Some("KILLER COMBO!"));
        assert_eq!(combo_cheer(50), Some("MASTER COMBO!"));
        assert_eq!(combo_cheer(1000), Some("GODLIKE!"));
        // Every cheer can be drawn in the pixel font.
        for count in [5, 10, 20, 35, 50, 75, 100, 150] {
            let cheer = combo_cheer(count).unwrap();
            assert!(cheer.chars().all(|c| crate::pixel_font::glyph(c).is_some()));
        }
    }

    #[test]
    fn a_combo_grows_while_typing_and_restarts_after_a_pause() {
        let start = Instant::now();
        let mut combo = Combo::default();
        assert_eq!(combo.hit(start), 1);
        assert_eq!(combo.hit(start + Duration::from_millis(300)), 2);
        assert_eq!(combo.hit(start + Duration::from_millis(1400)), 3);
        // Exactly the break ends it.
        assert_eq!(
            combo.hit(start + Duration::from_millis(1400) + COMBO_BREAK),
            1
        );
        assert_eq!(combo.count(), 1);
    }
}
