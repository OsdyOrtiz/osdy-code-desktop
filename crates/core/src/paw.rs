//! Action kinds and pixel geometry for the live paw indicator.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    Thinking,
    Read,
    Edit,
    Command,
    Search,
    Web,
    Subagent,
    Other,
}

impl ActionKind {
    /// With no tool running, the live agent is thinking or waiting.
    pub fn for_tool(name: Option<&str>) -> Self {
        use crate::transcript::steps::StepKind;

        let Some(name) = name else {
            return Self::Thinking;
        };
        match name {
            // Web search is distinct from a local file/content search.
            n if n.starts_with("web") => Self::Web,
            "glob" => Self::Search,
            "command" | "exec_command" => Self::Command,
            "spawn_agent" => Self::Subagent,
            _ => match StepKind::of(name) {
                StepKind::Read => Self::Read,
                StepKind::Edit => Self::Edit,
                StepKind::Command => Self::Command,
                StepKind::Search => Self::Search,
                StepKind::Web => Self::Web,
                StepKind::Delegate => Self::Subagent,
                StepKind::Other => Self::Other,
            },
        }
    }

    pub fn sprite(self) -> &'static [&'static str; 8] {
        match self {
            Self::Thinking => &BRAIN,
            Self::Read => &EYE,
            Self::Edit => &PENCIL,
            Self::Command => &TERMINAL,
            Self::Search => &MAGNIFIER,
            Self::Web => &GLOBE,
            Self::Subagent => &DOUBLE_PAW,
            Self::Other => &PAW,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pixel {
    pub x: f32,
    pub y: f32,
    pub alpha: f32,
}

pub fn pixels(sprite: &[&str; 8]) -> impl Iterator<Item = Pixel> {
    sprite.iter().enumerate().flat_map(|(y, row)| {
        row.bytes().enumerate().filter_map(move |(x, cell)| {
            matches!(cell, b'#' | b'o').then_some(Pixel {
                x: x as f32,
                y: y as f32,
                alpha: 1.,
            })
        })
    })
}

/// Pairs row-major pixels by index, easing their travel and fading extras
/// in place. A frame contains only visible pixels, including at its endpoints.
pub fn morph(sprite: &[&str; 8], t: f32) -> impl Iterator<Item = Pixel> {
    let t = t.clamp(0., 1.);
    let k = t * t * (3. - 2. * t);
    let (mut from, mut to) = (pixels(&PAW), pixels(sprite));
    std::iter::from_fn(move || match (from.next(), to.next()) {
        (Some(a), Some(b)) => Some(Pixel {
            x: a.x + (b.x - a.x) * k,
            y: a.y + (b.y - a.y) * k,
            alpha: 1.,
        }),
        (Some(a), None) => (k < 1.).then_some(Pixel { alpha: 1. - k, ..a }),
        (None, Some(b)) => (k > 0.).then_some(Pixel { alpha: k, ..b }),
        (None, None) => None,
    })
}

pub const PAW: [&str; 8] = [
    "..oo.oo..",
    "..##.##..",
    "oo.....oo",
    "#o..o..o#",
    "...o#o...",
    "..o###o..",
    ".o#####o.",
    "..ooooo..",
];

// Same 9 × 8 grid and ink symbols as the typing and welcome paw.
const BRAIN: [&str; 8] = [
    "..##.##..",
    ".##.#.##.",
    ".##.#.##.",
    "##.###.##",
    "#.##.##.#",
    "###...###",
    ".###.###.",
    "..##.##..",
];
const EYE: [&str; 8] = [
    ".........",
    "...###...",
    ".##...##.",
    "#..###..#",
    "#..###..#",
    ".##...##.",
    "...###...",
    ".........",
];
const PENCIL: [&str; 8] = [
    ".........",
    "......#..",
    ".....#.#.",
    "....#.##.",
    "...#.##..",
    "..#.##...",
    ".####....",
    ".##......",
];
const TERMINAL: [&str; 8] = [
    ".........",
    "#########",
    "#.......#",
    "#.#.....#",
    "#..#....#",
    "#.#.###.#",
    "#.......#",
    "#########",
];
const MAGNIFIER: [&str; 8] = [
    "..###....",
    ".#...#...",
    "#.....#..",
    "#.....#..",
    ".#...#...",
    "..#####..",
    "......##.",
    ".......##",
];
const GLOBE: [&str; 8] = [
    "..#####..",
    ".#.#.#.#.",
    "#.#...#.#",
    "#########",
    "#.#...#.#",
    "#.#...#.#",
    ".#.#.#.#.",
    "..#####..",
];
const DOUBLE_PAW: [&str; 8] = [
    "......oo.",
    "......##.",
    ".oo..o..o",
    ".##...##.",
    "o..o.o##o",
    ".##...oo.",
    "o##o.....",
    ".oo......",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_names_choose_the_action_kind() {
        use ActionKind::*;
        assert_eq!(ActionKind::for_tool(None), Thinking);
        for (kind, names) in [
            (Read, &["read"][..]),
            (Edit, &["edit", "write"]),
            (
                Command,
                &[
                    "bash",
                    "bash_background",
                    "monitor",
                    "codemode",
                    "command",
                    "exec_command",
                ],
            ),
            (Search, &["grep", "find", "glob", "ls", "search"]),
            (Web, &["web_fetch", "web_search", "fetch", "browser"]),
            (
                Subagent,
                &["subagent", "subagent_run", "subagent_spawn", "spawn_agent"],
            ),
            (
                Other,
                &["todo", "screen", "gentle_ui", "tool_from_extension"],
            ),
        ] {
            for &name in names {
                assert_eq!(ActionKind::for_tool(Some(name)), kind, "{name}");
            }
        }
    }

    #[test]
    fn action_sprites_use_distinct_nine_by_eight_grids_and_exact_morph_endpoints() {
        use ActionKind::*;
        let mut seen = std::collections::HashSet::new();
        for kind in [Thinking, Read, Edit, Command, Search, Web, Subagent, Other] {
            let sprite = kind.sprite();
            assert!(sprite.iter().all(|row| row.len() == 9), "{kind:?}");
            assert!(seen.insert(sprite), "{kind:?}");
            assert_eq!(
                morph(sprite, 0.).collect::<Vec<_>>(),
                pixels(&PAW).collect::<Vec<_>>()
            );
            assert_eq!(
                morph(sprite, 1.).collect::<Vec<_>>(),
                pixels(sprite).collect::<Vec<_>>()
            );
        }
        assert_eq!(Other.sprite(), &PAW);
    }

    #[test]
    fn subagent_sprite_shows_two_staggered_paw_prints() {
        let sprite: Vec<_> = pixels(ActionKind::Subagent.sprite()).collect();
        assert!(sprite.iter().all(|pixel| pixel.x != 4.));
        let right: Vec<_> = sprite
            .iter()
            .filter(|pixel| pixel.x > 4.)
            .copied()
            .collect();
        let left_shifted: Vec<_> = sprite
            .iter()
            .filter(|pixel| pixel.x < 4.)
            .map(|&pixel| Pixel {
                x: pixel.x + 5.,
                y: pixel.y - 2.,
                ..pixel
            })
            .collect();
        assert!(!right.is_empty());
        assert_eq!(left_shifted, right);
    }

    #[test]
    fn morph_has_exact_endpoints_and_fades_unmatched_pixels() {
        let sparse = ["........#"; 8];
        let dense = ["#########"; 8];
        let paw_count = pixels(&PAW).count();
        for target in [&sparse, &dense, &PAW] {
            assert_eq!(
                morph(target, 0.).collect::<Vec<_>>(),
                pixels(&PAW).collect::<Vec<_>>()
            );
            assert_eq!(
                morph(target, 1.).collect::<Vec<_>>(),
                pixels(target).collect::<Vec<_>>()
            );
        }
        let halfway = morph(&sparse, 0.5).collect::<Vec<_>>();
        assert_eq!(
            halfway[0],
            Pixel {
                x: 5.,
                y: 0.,
                alpha: 1.
            }
        );
        assert_eq!(halfway.len(), paw_count);
        assert!(halfway[8..].iter().all(|pixel| pixel.alpha == 0.5));
        assert!(
            morph(&dense, 0.5)
                .skip(paw_count)
                .all(|pixel| pixel.alpha == 0.5)
        );
    }
}
