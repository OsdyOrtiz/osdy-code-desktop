//! The colors of the SQL in the Database screen's editors, as chosen in
//! Configuration › Appearance (`gentle_core::sql::colors`), and the highlighter
//! that paints them. Other editors and the chats keep the kit's own.

use std::cell::Cell;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

use gentle_core::sql::colors::{KEY, Set, SqlColors};
use gentle_core::sql::highlight::{Part, Script};
use gpui_kit::base::input::{HighlightStyleResolver, InputEdit, InputHighlighter};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{EditorState, FoldRange, Rope};
use gpui_kit::{App, Context, Global, HighlightStyle, Hsla, SharedString, Window, rgb};

use super::{themes, ui};

#[derive(Default)]
struct Choice {
    /// The editors read it each time they are drawn.
    colors: Rc<Cell<SqlColors>>,
    /// Where it is saved.
    file: Option<PathBuf>,
}

impl Global for Choice {}

/// Read the saved choice.
pub fn init(cx: &mut App) {
    read_from(themes::store_path(), cx);
}

pub(crate) fn read_from(file: Option<PathBuf>, cx: &mut App) {
    let saved = file.as_ref().and_then(|file| themes::read_key(file, KEY));
    let choice = cx.default_global::<Choice>();
    choice.colors.set(SqlColors::from_json(saved.as_ref()));
    choice.file = file;
}

pub fn chosen(cx: &App) -> SqlColors {
    cx.try_global::<Choice>()
        .map_or_else(SqlColors::default, |choice| choice.colors.get())
}

/// Show `colors` in every open editor and save them.
pub fn choose(colors: SqlColors, cx: &mut App) {
    let choice = cx.default_global::<Choice>();
    choice.colors.set(colors);
    if let Some(file) = &choice.file
        && let Err(err) = themes::write_key(file, KEY, colors.to_json())
    {
        eprintln!("gentle-shell-gpui: could not save the SQL colors: {err}");
    }
    cx.refresh_windows();
}

/// Paint the editor's SQL with the chosen colors, now and when they change.
pub fn follow(editor: &mut EditorState, cx: &mut Context<EditorState>) {
    let colors = cx.default_global::<Choice>().colors.clone();
    editor.set_highlighter_factory(
        Rc::new(move |_| {
            Some(Box::new(Highlighter {
                script: Script::default(),
                colors: colors.clone(),
            }))
        }),
        cx,
    );
}

/// Its name in the kit's themes.
fn kit_name(part: Part) -> &'static str {
    match part {
        Part::Keyword => "keyword",
        Part::Text => "string",
        Part::Number => "number",
        Part::Comment => "comment",
        Part::Function => "function",
        // What the kit's grammar took them for.
        Part::Name => "constant",
        Part::Operator => "operator",
    }
}

fn style(
    colors: SqlColors,
    set: Set,
    part: Part,
    kit: &dyn HighlightStyleResolver,
) -> HighlightStyle {
    match colors.of(set, part, themes::palette(|p| p.light)) {
        Some(color) => Hsla::from(rgb(color)).into(),
        None => kit.style(kit_name(part)).unwrap_or_default(),
    }
}

/// The color `set` gives `part`.
pub fn color(set: Set, part: Part, cx: &App) -> Hsla {
    let style = style(chosen(cx), set, part, &*cx.theme().highlight_theme);
    style.color.unwrap_or_else(ui::fg)
}

/// `sql` as an editor paints it with `set`.
pub fn highlights(sql: &str, set: Set, cx: &App) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut script = Script::default();
    script.set(sql.to_owned());
    let parts = script.parts(0..sql.len()).into_iter();
    parts
        .map(|(range, part)| (range, color(set, part, cx).into()))
        .collect()
}

struct Highlighter {
    script: Script,
    colors: Rc<Cell<SqlColors>>,
}

impl InputHighlighter for Highlighter {
    fn language(&self) -> SharedString {
        "sql".into()
    }

    fn update(
        &mut self,
        _: Option<InputEdit>,
        text: &Rope,
        _: bool,
        _: &mut Window,
        _: &mut Context<EditorState>,
    ) {
        self.script.set(text.to_string());
    }

    /// Only how the text ends up counts: once for a change in many places.
    fn update_batch(
        &mut self,
        edits: &[(InputEdit, Rope)],
        folding: bool,
        window: &mut Window,
        cx: &mut Context<EditorState>,
    ) {
        if let Some((edit, text)) = edits.last() {
            self.update(Some(*edit), text, folding, window, cx);
        }
    }

    fn styles(
        &self,
        range: &Range<usize>,
        kit: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let colors = self.colors.get();
        let mut runs = Vec::new();
        let mut at = range.start;
        for (part_range, part) in self.script.parts(range.clone()) {
            if at < part_range.start {
                runs.push((at..part_range.start, HighlightStyle::default()));
            }
            at = part_range.end;
            runs.push((part_range, style(colors, colors.set(), part, kit)));
        }
        if at < range.end {
            runs.push((at..range.end, HighlightStyle::default()));
        }
        #[cfg(test)]
        PAINTED.set(runs.clone());
        runs
    }

    fn fold_ranges(&self, _: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }
}

#[cfg(test)]
thread_local! {
    /// What the last of these editors to be drawn painted.
    static PAINTED: std::cell::RefCell<Vec<(Range<usize>, HighlightStyle)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// What was painted since the last time it was asked for.
#[cfg(test)]
pub(crate) fn take_painted() -> Vec<(Range<usize>, HighlightStyle)> {
    PAINTED.take()
}

#[cfg(test)]
mod tests {
    use gentle_core::contrast::{AA_TEXT, Rgb, ratio};
    use gpui_kit::component::{Theme as KitTheme, ThemeMode};
    use gpui_kit::{TestAppContext, rgb};

    use super::*;
    use crate::shared::{themes, ui};

    fn opaque(color: Hsla) -> Rgb {
        let color = color.to_rgb();
        Rgb([color.r, color.g, color.b].map(f64::from))
    }

    #[test]
    fn every_ready_set_reads_on_every_themes_editors() {
        for theme in themes::load_catalog(Vec::new(), Vec::new()) {
            themes::with_test_theme(&theme, || {
                // The script's editor, and the ones of the forms.
                let grounds = [ui::popover_bg(), ui::popover_bg().blend(ui::well())];
                for (set, least) in [(Set::ManagementStudio, AA_TEXT), (Set::HighContrast, 7.)] {
                    for (part, ground) in Part::ALL.iter().flat_map(|p| grounds.map(|g| (p, g))) {
                        let color = SqlColors::default().of(set, *part, theme.light).unwrap();
                        let ratio = ratio(Rgb::hex(color), opaque(ground));
                        assert!(ratio >= least, "{} {set:?} {part:?}: {ratio}", theme.name);
                    }
                }
            });
        }
    }

    #[gpui::test]
    fn like_the_theme_is_what_the_editors_had(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            let text = themes::palette(|p| p.fg);
            for (mode, before) in [
                (
                    ThemeMode::Dark,
                    [0x87b1f6, 0xa3e09f, 0xcc9e00, 0x9d9d9d, 0xb3c5f3, 0xcc9e00],
                ),
                (
                    ThemeMode::Light,
                    [0x0433ff, 0x036a07, 0x0433ff, 0x007fff, 0x0000a2, 0xc5060b],
                ),
            ] {
                KitTheme::change(mode, None, cx);
                let expected = before.map(|hex| opaque(rgb(hex).into()).to_hex());
                let found = Part::ALL.map(|part| opaque(color(Set::Theme, part, cx)).to_hex());
                assert_eq!(found[..6], expected);
                // No color of its own: the text's.
                assert_eq!(color(Set::Theme, Part::Operator, cx), text);
            }
        });
    }

    #[gpui::test]
    fn a_choice_is_saved_beside_the_other_settings_and_read_back(cx: &mut TestAppContext) {
        let dir =
            std::env::temp_dir().join(format!("gs-sql-colors-{:x}", getrandom::u64().unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.json");
        let broken = r#"{"theme": "Clay", "sqlColors": {"set": 7}, "panelColor": 1.2}"#;
        std::fs::write(&file, broken).unwrap();
        cx.update(|cx| {
            read_from(Some(file.clone()), cx);
            assert_eq!(chosen(cx), SqlColors::default());
            assert_eq!(std::fs::read_to_string(&file).unwrap(), broken);

            let colors =
                SqlColors::default()
                    .choose(Set::HighContrast)
                    .pick(Part::Text, true, 0x123456);
            choose(colors, cx);
            assert_eq!(chosen(cx), colors);
            read_from(Some(file.clone()), cx);
            assert_eq!(chosen(cx), colors);
        });
        let saved: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(
            (&saved["theme"], &saved["panelColor"]),
            (&"Clay".into(), &1.2.into())
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
