//! The colors of the SQL in the Database screen's editors, saved as
//! `sqlColors` in the app's `settings.json`: a ready set, or colors chosen one
//! by one over it.

use serde_json::{Value, json};

use super::highlight::Part;
use crate::contrast::{AA_TEXT, Rgb, ratio};

/// The `sqlColors` key of the app's settings file.
pub const KEY: &str = "sqlColors";

impl Part {
    pub const ALL: [Part; 7] = [
        Part::Keyword,
        Part::Text,
        Part::Number,
        Part::Comment,
        Part::Function,
        Part::Name,
        Part::Operator,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Part::Keyword => "Keywords",
            Part::Text => "Texts",
            Part::Number => "Numbers",
            Part::Comment => "Comments",
            Part::Function => "Functions",
            Part::Name => "Names",
            Part::Operator => "Operators",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Set {
    /// Those of the app's light and dark themes.
    #[default]
    Theme,
    ManagementStudio,
    HighContrast,
    /// Chosen by hand.
    Custom,
}

impl Set {
    pub const ALL: [Set; 4] = [
        Set::Theme,
        Set::ManagementStudio,
        Set::HighContrast,
        Set::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Set::Theme => "Like the theme",
            Set::ManagementStudio => "Management Studio",
            Set::HighContrast => "High contrast",
            Set::Custom => "Custom",
        }
    }
}

impl Part {
    /// Its name in the settings file.
    fn id(self) -> &'static str {
        match self {
            Part::Keyword => "keyword",
            Part::Text => "text",
            Part::Number => "number",
            Part::Comment => "comment",
            Part::Function => "function",
            Part::Name => "name",
            Part::Operator => "operator",
        }
    }
}

impl Set {
    /// Its name in the settings file.
    fn id(self) -> &'static str {
        match self {
            Set::Theme => "theme",
            Set::ManagementStudio => "managementStudio",
            Set::HighContrast => "highContrast",
            Set::Custom => "custom",
        }
    }

    fn from_json(value: &Value) -> Self {
        Set::ALL
            .into_iter()
            .find(|set| value.as_str() == Some(set.id()))
            .unwrap_or_default()
    }

    /// For dark themes and for light ones, in the order of [`Part::ALL`].
    #[rustfmt::skip]
    fn table(self) -> Option<[[u32; 7]; 2]> {
        match self {
            Set::Theme | Set::Custom => None,
            // Its own hues, moved just enough to be read: on white its red has
            // a contrast of 4.0, its magenta 3.1 and its gray 3.9.
            Set::ManagementStudio => Some([
                [0x6cb0f5, 0xff8f8f, 0xe6e6e6, 0x6fc46f, 0xf29bf2, 0xe6e6e6, 0xb4b4b4],
                [0x0000ff, 0xc00000, 0x1a1a1a, 0x006b00, 0xb000b0, 0x1a1a1a, 0x595959],
            ]),
            Set::HighContrast => Some([
                [0xa9dcff, 0xffcfb0, 0xffe66b, 0x9cf0a8, 0xffcbfa, 0xffffff, 0xe0e0e0],
                [0x00309c, 0x7d1a00, 0x5c3600, 0x004f18, 0x6a006a, 0x000000, 0x333333],
            ]),
        }
    }
}

/// Everywhere here `light` says which kind of theme is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SqlColors {
    set: Set,
    /// What the colors chosen by hand are over; never [`Set::Custom`].
    base: Set,
    /// Those, for dark themes and for light ones.
    own: [[Option<u32>; 7]; 2],
}

impl SqlColors {
    pub fn set(self) -> Set {
        self.set
    }

    /// The color `set` gives `part`; `None` is the theme's.
    pub fn of(self, set: Set, part: Part, light: bool) -> Option<u32> {
        let (kind, at) = (usize::from(light), part as usize);
        let ready = |set: Set| set.table().map(|table| table[kind][at]);
        match set {
            Set::Custom => self.own[kind][at].or_else(|| ready(self.base)),
            set => ready(set),
        }
    }

    /// The color of the set shown.
    pub fn color(self, part: Part, light: bool) -> Option<u32> {
        self.of(self.set, part, light)
    }

    /// Whether what is shown was chosen by hand.
    pub fn is_own(self, part: Part, light: bool) -> bool {
        self.set == Set::Custom && self.own[usize::from(light)][part as usize].is_some()
    }

    fn has_own(self) -> bool {
        self.own.iter().flatten().any(Option::is_some)
    }

    /// Whether there is nothing to go back from.
    pub fn is_default(self) -> bool {
        self.set == Set::Theme && !self.has_own()
    }

    /// Show `set`. What was chosen by hand stays, to come back to it.
    pub fn choose(mut self, set: Set) -> Self {
        self.set = set;
        if set != Set::Custom && !self.has_own() {
            self.base = set;
        }
        self
    }

    /// Give `part` a color by hand. Over a ready set it starts from that one.
    pub fn pick(mut self, part: Part, light: bool, color: u32) -> Self {
        if self.set != Set::Custom {
            self = Self {
                set: Set::Custom,
                base: self.set,
                own: Default::default(),
            };
        }
        self.own[usize::from(light)][part as usize] = Some(color);
        self
    }

    /// Give `part` back its color of the set below.
    pub fn reset(mut self, part: Part, light: bool) -> Self {
        self.own[usize::from(light)][part as usize] = None;
        self
    }

    /// The saved value; whatever can't be read is the theme's.
    pub fn from_json(value: Option<&Value>) -> Self {
        let Some(value) = value else {
            return Self::default();
        };
        let base = Set::from_json(&value["base"]);
        let own = ["dark", "light"]
            .map(|kind| Part::ALL.map(|part| value[kind][part.id()].as_str().and_then(parse_hex)));
        Self {
            set: Set::from_json(&value["set"]),
            base: match base {
                Set::Custom => Set::Theme,
                base => base,
            },
            own,
        }
    }

    pub fn to_json(self) -> Value {
        let [dark, light] = self.own.map(|own| {
            let chosen = Part::ALL.into_iter().zip(own);
            let chosen =
                chosen.filter_map(|(part, color)| Some((part.id().to_owned(), hex(color?).into())));
            Value::Object(chosen.collect())
        });
        json!({
            "set": self.set.id(),
            "base": self.base.id(),
            "dark": dark,
            "light": light,
        })
    }
}

/// `#7aa2f7`.
pub fn hex(color: u32) -> String {
    format!("#{color:06x}")
}

/// Six digits, with or without the `#`.
pub fn parse_hex(text: &str) -> Option<u32> {
    let text = text.trim();
    let digits = text.strip_prefix('#').unwrap_or(text);
    let whole = digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit());
    whole.then(|| u32::from_str_radix(digits, 16).ok())?
}

/// The contrast of `color` over `ground` when it is too low to read well, with
/// one decimal and never rounded up.
pub fn hard_to_read(color: u32, ground: u32) -> Option<f64> {
    let ratio = ratio(Rgb::hex(color), Rgb::hex(ground));
    (ratio < AA_TEXT).then(|| (ratio * 10.).floor() / 10.)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Swatch {
    pub name: &'static str,
    /// How it is said with its name, `{color}`.
    pub shade: &'static str,
    pub color: u32,
}

/// Ten hues twice, the theme's `text` and three grays: light ones for dark
/// themes and dark ones for light themes.
pub fn swatches(light: bool, text: u32) -> Vec<Swatch> {
    const HUES: [(&str, f64); 10] = [
        ("Red", 2.),
        ("Orange", 26.),
        ("Yellow", 46.),
        ("Green", 125.),
        ("Turquoise", 172.),
        ("Sky blue", 200.),
        ("Blue", 218.),
        ("Violet", 262.),
        ("Magenta", 300.),
        ("Pink", 335.),
    ];
    let hues = |shade, saturation, lightness| {
        HUES.map(|(name, hue)| Swatch {
            name,
            shade,
            color: from_hsl(hue, saturation, lightness),
        })
    };
    let (clear, soft, grays) = match light {
        true => (
            hues("{color}", 0.85, 0.33),
            hues("{color}, medium", 0.6, 0.42),
            [0x4d4d4d, 0x6b6b6b, 0x9a9a9a],
        ),
        false => (
            hues("{color}", 0.85, 0.74),
            hues("{color}, soft", 0.55, 0.64),
            [0xc8c8c8, 0xa0a0a0, 0x6e6e6e],
        ),
    };
    let plain = |name, color| Swatch {
        name,
        shade: "{color}",
        color,
    };
    let rest = [
        plain("Text color", text),
        plain("Gray", grays[0]),
        plain("Medium gray", grays[1]),
        plain("Faint gray", grays[2]),
    ];
    [&clear[..], &soft, &rest].concat()
}

fn from_hsl(hue: f64, saturation: f64, lightness: f64) -> u32 {
    let reach = saturation * lightness.min(1. - lightness);
    let channel = |n: f64| {
        let k = (n + hue / 30.) % 12.;
        lightness - reach * (k - 3.).min(9. - k).clamp(-1., 1.)
    };
    Rgb([channel(0.), channel(8.), channel(4.)]).to_hex()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const DARK: bool = false;
    const LIGHT: bool = true;

    #[test]
    fn each_set_has_its_colors_for_dark_and_for_light_themes() {
        let colors = SqlColors::default();
        for (set, light, expected) in [
            (
                Set::ManagementStudio,
                DARK,
                [
                    0x6cb0f5, 0xff8f8f, 0xe6e6e6, 0x6fc46f, 0xf29bf2, 0xe6e6e6, 0xb4b4b4,
                ],
            ),
            (
                Set::ManagementStudio,
                LIGHT,
                [
                    0x0000ff, 0xc00000, 0x1a1a1a, 0x006b00, 0xb000b0, 0x1a1a1a, 0x595959,
                ],
            ),
            (
                Set::HighContrast,
                DARK,
                [
                    0xa9dcff, 0xffcfb0, 0xffe66b, 0x9cf0a8, 0xffcbfa, 0xffffff, 0xe0e0e0,
                ],
            ),
            (
                Set::HighContrast,
                LIGHT,
                [
                    0x00309c, 0x7d1a00, 0x5c3600, 0x004f18, 0x6a006a, 0x000000, 0x333333,
                ],
            ),
        ] {
            let found = Part::ALL.map(|part| colors.of(set, part, light));
            assert_eq!(found, expected.map(Some), "{set:?} {light}");
        }
        // The theme's are the kit's to say.
        for light in [DARK, LIGHT] {
            assert!(
                Part::ALL
                    .iter()
                    .all(|&p| colors.of(Set::Theme, p, light).is_none())
            );
        }
    }

    #[test]
    fn a_color_by_hand_starts_from_the_set_and_is_only_for_its_kind_of_theme() {
        let colors = SqlColors::default().choose(Set::ManagementStudio);
        let colors = colors.pick(Part::Text, DARK, 0x123456);
        assert_eq!(colors.set(), Set::Custom);
        assert_eq!(colors.color(Part::Text, DARK), Some(0x123456));
        assert!(colors.is_own(Part::Text, DARK));
        assert_eq!(colors.color(Part::Keyword, DARK), Some(0x6cb0f5));
        assert_eq!(colors.color(Part::Text, LIGHT), Some(0xc00000));
        assert!(!colors.is_own(Part::Text, LIGHT));
    }

    #[test]
    fn another_set_keeps_what_was_chosen_by_hand_until_a_new_one_starts() {
        let own = SqlColors::default()
            .choose(Set::HighContrast)
            .pick(Part::Name, LIGHT, 0xabcdef);
        let away = own.choose(Set::ManagementStudio);
        assert_eq!(away.color(Part::Name, LIGHT), Some(0x1a1a1a));
        assert!(!away.is_own(Part::Name, LIGHT));
        assert_eq!(away.choose(Set::Custom), own);
        let again = away.pick(Part::Text, LIGHT, 0x111111);
        assert_eq!(again.color(Part::Name, LIGHT), Some(0x1a1a1a));
        assert_eq!(again.color(Part::Text, LIGHT), Some(0x111111));
    }

    #[test]
    fn custom_with_nothing_chosen_looks_as_the_set_before_it() {
        let colors = SqlColors::default()
            .choose(Set::ManagementStudio)
            .choose(Set::Custom);
        assert_eq!(colors.set(), Set::Custom);
        assert_eq!(colors.color(Part::Keyword, DARK), Some(0x6cb0f5));
    }

    #[test]
    fn one_part_or_everything_goes_back() {
        let colors = SqlColors::default()
            .choose(Set::ManagementStudio)
            .pick(Part::Text, DARK, 0x123456)
            .pick(Part::Text, LIGHT, 0x654321);
        let back = colors.reset(Part::Text, DARK);
        assert_eq!(back.set(), Set::Custom);
        assert_eq!(back.color(Part::Text, DARK), Some(0xff8f8f));
        assert_eq!(back.color(Part::Text, LIGHT), Some(0x654321));
        assert!(SqlColors::default().is_default());
        assert!(!colors.is_default());
        // What is chosen by hand counts even while another set is shown.
        assert!(!colors.choose(Set::Theme).is_default());
    }

    #[test]
    fn it_is_saved_and_read_back() {
        let colors = SqlColors::default()
            .choose(Set::ManagementStudio)
            .pick(Part::Text, DARK, 0x00ff0a)
            .pick(Part::Operator, LIGHT, 0x123456);
        assert_eq!(
            colors.to_json(),
            json!({
                "set": "custom",
                "base": "managementStudio",
                "dark": {"text": "#00ff0a"},
                "light": {"operator": "#123456"},
            })
        );
        for colors in [
            colors,
            colors.choose(Set::HighContrast),
            SqlColors::default(),
            SqlColors::default().choose(Set::HighContrast),
        ] {
            assert_eq!(SqlColors::from_json(Some(&colors.to_json())), colors);
        }
    }

    #[test]
    fn a_broken_value_is_the_themes_and_keeps_what_can_be_read() {
        assert!(SqlColors::from_json(None).is_default());
        for broken in [
            json!(null),
            json!(7),
            json!("managementStudio"),
            json!([1]),
            json!({"set": "solarized"}),
            json!({"set": 3, "base": {}, "dark": [], "light": "no"}),
            json!({"set": "theme", "dark": {"text": "red", "what": "#123456", "name": 5}}),
        ] {
            assert!(SqlColors::from_json(Some(&broken)).is_default(), "{broken}");
        }
        let read = SqlColors::from_json(Some(&json!({
            "set": "custom", "base": "custom", "dark": {"text": "#12345", "name": "#123456"},
        })));
        assert_eq!(read.set(), Set::Custom);
        assert_eq!(read.color(Part::Text, DARK), None);
        assert_eq!(read.color(Part::Name, DARK), Some(0x123456));
    }

    #[test]
    fn a_hex_color_is_six_digits_with_or_without_its_sign() {
        assert_eq!(parse_hex(" #7AA2f7 "), Some(0x7aa2f7));
        assert_eq!(parse_hex("7aa2f7"), Some(0x7aa2f7));
        for wrong in [
            "", "#", "#7aa2f", "#7aa2f77", "#7aa2fg", "+7aa2f", "##7aa2f",
        ] {
            assert_eq!(parse_hex(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_color_under_the_readable_ratio_says_how_little_it_has() {
        // 3.43 to 1, never rounded up.
        assert_eq!(hard_to_read(0x007fff, 0xf0f3f8), Some(3.4));
        assert_eq!(hard_to_read(0x777777, 0xffffff), Some(4.4));
        assert_eq!(hard_to_read(0x000000, 0xffffff), None);
    }

    #[test]
    fn the_swatches_are_light_on_dark_and_dark_on_light() {
        let (dark, light) = (swatches(DARK, 0xc0caf5), swatches(LIGHT, 0x1f2328));
        assert_eq!((dark.len(), light.len()), (24, 24));
        assert_eq!(dark[20].color, 0xc0caf5);
        // Of the drawing.
        assert_eq!((dark[0].color, light[0].color), (0xf58884, 0x9c110d));
        for swatch in &dark[..10] {
            assert_eq!(hard_to_read(swatch.color, 0x201b38), None, "{swatch:?}");
        }
    }
}
