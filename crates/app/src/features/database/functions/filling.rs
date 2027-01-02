//! Going through the parameters of the function just written: each in its
//! frame, the one being filled with its help and the words it takes.

use std::rc::Rc;

use gentle_core::sql::functions::{Card, Gaps, Need, Taken, Word};
use gpui_kit::component::input::{
    EditorState, InputEditsEvent, RangeDecoration, RangeDecorationCollection, RangeDecorationStyle,
};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::completion::AcceptCompletion;
use super::super::view::DatabaseView;
use crate::shared::i18n::t;
use crate::shared::ui;

actions!(
    database_gaps,
    [NextGap, PrevGap, LeaveGaps, PrevWord, NextWord, UseWord]
);

/// Around the script's editor, besides its own.
const CONTEXT: &str = "GentleDatabaseGaps";
/// And while the gap takes words from a list.
const WORDS: &str = "GentleDatabaseWords";
/// In px at 100 %.
const WIDTH: f32 = 344.;
const WORD: f32 = 26.;
const LIST: f32 = 200.;

pub(super) fn bind_keys(cx: &mut App) {
    let gaps = Some("GentleDatabaseGaps > Input");
    let words = Some("GentleDatabaseWords > Input");
    cx.bind_keys([
        KeyBinding::new("tab", NextGap, gaps),
        KeyBinding::new("shift-tab", PrevGap, gaps),
        KeyBinding::new("escape", LeaveGaps, gaps),
        KeyBinding::new("up", PrevWord, words),
        KeyBinding::new("down", NextWord, words),
        KeyBinding::new("enter", UseWord, words),
    ]);
}

pub(super) struct Filling {
    editor: Entity<EditorState>,
    card: Rc<Card>,
    gaps: Gaps,
    /// The script's length as `gaps` knows it.
    length: usize,
    /// Among the words offered.
    pick: usize,
    words: ScrollHandle,
    frames: RangeDecorationCollection,
    _follow: [Subscription; 2],
}

impl Filling {
    pub(super) fn start(&self) -> usize {
        self.gaps.current().range.start
    }

    fn taken(&self) -> &Taken {
        &self.card.parameters[self.gaps.current().parameter]
    }

    fn choices(&self, cx: &App) -> Vec<Word> {
        let taken = self.taken();
        if taken.words.is_empty() {
            return Vec::new();
        }
        let text = self.editor.read(cx).text();
        taken.choices(&text.slice(self.gaps.current().range.clone()).to_string())
    }

    /// A frame around each gap, and a ground under the one being filled.
    fn draw_frames(&self, cx: &mut App) {
        let mut frames: Vec<_> = (self.gaps.ranges())
            .map(|range| RangeDecoration::new(range).with_color(ui::accent().opacity(0.55)))
            .collect();
        let filled = RangeDecoration::new(self.gaps.current().range.clone());
        let filled = filled.with_style(RangeDecorationStyle::Fill);
        frames.push(filled.with_color(ui::accent().opacity(0.18)));
        self.frames.set(frames, cx);
    }
}

impl DatabaseView {
    /// At the cursor, over the selection, in one step of undo.
    pub(super) fn write_function(
        &mut self,
        card: Rc<Card>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_functions(window, cx);
        let editor = self.query().script.editor.clone();
        let gaps = editor.update(cx, |editor, cx| {
            let range = editor.selected_range();
            let text = editor.text();
            let before = text.chars_at(range.start).reversed().next();
            let after = text.chars_at(range.end).next();
            let written = card.write(before, after);
            // More cursors than one become the one it goes at.
            editor.set_selected_range(range.clone(), cx);
            editor.replace(written.text.clone(), window, cx);
            let gaps = Gaps::new(&written, range.start);
            let end = range.start + written.text.trim_end().len();
            let first = gaps
                .as_ref()
                .map_or(end..end, |gaps| gaps.current().range.clone());
            editor.set_selected_range(first, cx);
            gaps
        });
        let Some(gaps) = gaps else {
            return cx.notify();
        };
        let follow = [
            cx.subscribe(&editor, |this, _, event: &InputEditsEvent, cx| {
                this.follow_edits(event, cx);
            }),
            cx.observe(&editor, |this, _, cx| this.follow_selection(cx)),
        ];
        let filling = Filling {
            length: editor.read(cx).text().len(),
            frames: editor.update(cx, |editor, cx| {
                editor.create_range_decorations_collection(Vec::new(), cx)
            }),
            editor,
            card,
            gaps,
            pick: 0,
            words: ScrollHandle::new(),
            _follow: follow,
        };
        filling.draw_frames(cx);
        self.functions.filling = Some(filling);
        cx.notify();
    }

    /// What is typed stays, without frames or help.
    pub(super) fn stop_filling(&mut self, cx: &mut Context<Self>) {
        if let Some(filling) = self.functions.filling.take() {
            filling.frames.dispose(cx);
            cx.notify();
        }
    }

    /// The one in the shown query's editor.
    pub(super) fn shown_filling(&self) -> Option<&Filling> {
        let filling = self.functions.filling.as_ref()?;
        let shown = !self.picking && self.shown_page.is_none();
        (shown && filling.editor == self.query().script.editor).then_some(filling)
    }

    /// Whether the gap being filled in the query `id` has a list of its own:
    /// the editor's suggestions would be a second one.
    pub(in super::super) fn offers_words(&self, id: usize) -> bool {
        let filling = self.shown_filling();
        self.query().id == id && filling.is_some_and(|filling| !filling.taken().words.is_empty())
    }

    /// The key context around the editor, with `own` its own.
    pub(in super::super) fn script_context(&self, own: &'static str, cx: &App) -> KeyContext {
        let mut context = KeyContext::default();
        context.add(own);
        if let Some(filling) = self.shown_filling() {
            context.add(CONTEXT);
            if !filling.choices(cx).is_empty() {
                context.add(WORDS);
            }
        }
        context
    }

    fn follow_edits(&mut self, event: &InputEditsEvent, cx: &mut Context<Self>) {
        let Some(filling) = &mut self.functions.filling else {
            return;
        };
        for (edit, text) in event.edits() {
            let new = edit.new_end_byte - edit.start_byte;
            if !filling.gaps.edited(edit.start_byte..edit.old_end_byte, new) {
                return self.stop_filling(cx);
            }
            filling.length = text.len();
        }
        filling.pick = 0;
        filling.words.set_offset(Point::default());
        filling.draw_frames(cx);
        cx.notify();
    }

    fn follow_selection(&mut self, cx: &mut Context<Self>) {
        let Some(filling) = &mut self.functions.filling else {
            return;
        };
        let editor = filling.editor.read(cx);
        // What changed is told apart, and the selection is of the new text.
        if editor.text().len() != filling.length {
            return;
        }
        let at = filling.gaps.place();
        if !filling.gaps.selected(editor.selected_range()) {
            return self.stop_filling(cx);
        }
        if filling.gaps.place() != at {
            filling.pick = 0;
            filling.draw_frames(cx);
            cx.notify();
        }
    }

    /// Select the next gap, or the one before. After the last, the cursor goes
    /// to the end of the call.
    fn go_to_gap(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(filling) = &mut self.functions.filling else {
            return;
        };
        if !filling.gaps.go(forward) {
            return self.leave_gaps(cx);
        }
        filling.pick = 0;
        filling.words.set_offset(Point::default());
        filling.draw_frames(cx);
        let range = filling.gaps.current().range.clone();
        let editor = filling.editor.clone();
        editor.update(cx, |editor, cx| editor.set_selected_range(range, cx));
        cx.notify();
    }

    fn leave_gaps(&mut self, cx: &mut Context<Self>) {
        let Some(filling) = &self.functions.filling else {
            return;
        };
        let (editor, end) = (filling.editor.clone(), filling.gaps.end());
        self.stop_filling(cx);
        editor.update(cx, |editor, cx| editor.set_selected_range(end..end, cx));
    }

    /// Put `word` in the gap, and go to the next one.
    fn fill_gap(&mut self, word: Word, window: &mut Window, cx: &mut Context<Self>) {
        let Some(filling) = &self.functions.filling else {
            return;
        };
        let (editor, range) = (filling.editor.clone(), filling.gaps.current().range.clone());
        editor.update(cx, |editor, cx| {
            editor.set_selected_range(range, cx);
            editor.replace(word.word, window, cx);
        });
        // Once the gaps have followed it.
        cx.defer_in(window, |this, _, cx| this.go_to_gap(true, cx));
    }

    /// The editor has the keyboard, and not its search panel, and no menu of
    /// suggestions open: that one has its own keys.
    fn is_filling(&self, window: &Window, cx: &App) -> bool {
        self.shown_filling().is_some_and(|filling| {
            let editor = filling.editor.read(cx);
            editor.focus_handle(cx).is_focused(window) && !editor.completion_menu_state().open
        })
    }

    pub(in super::super) fn next_gap(
        &mut self,
        _: &NextGap,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_filling(window, cx) {
            match self.picked_word(cx) {
                Some(word) => self.fill_gap(word, window, cx),
                None => self.go_to_gap(true, cx),
            }
        } else {
            self.accept_completion(&AcceptCompletion, window, cx);
        }
    }

    pub(in super::super) fn prev_gap(
        &mut self,
        _: &PrevGap,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.is_filling(window, cx) {
            true => self.go_to_gap(false, cx),
            false => cx.propagate(),
        }
    }

    pub(in super::super) fn escape_gaps(
        &mut self,
        _: &LeaveGaps,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.is_filling(window, cx) {
            true => self.leave_gaps(cx),
            false => cx.propagate(),
        }
    }

    fn picked_word(&self, cx: &App) -> Option<Word> {
        let filling = self.shown_filling()?;
        filling.choices(cx).get(filling.pick).copied()
    }

    pub(in super::super) fn use_word(
        &mut self,
        _: &UseWord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.picked_word(cx).filter(|_| self.is_filling(window, cx)) {
            Some(word) => self.fill_gap(word, window, cx),
            None => cx.propagate(),
        }
    }

    pub(in super::super) fn next_word(
        &mut self,
        _: &NextWord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_word(true, window, cx);
    }

    pub(in super::super) fn prev_word(
        &mut self,
        _: &PrevWord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_word(false, window, cx);
    }

    fn move_word(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.shown_filling().map_or(0, |f| f.choices(cx).len());
        let fills = self.is_filling(window, cx);
        let Some(filling) = self
            .functions
            .filling
            .as_mut()
            .filter(|_| fills && count > 0)
        else {
            return cx.propagate();
        };
        let step = if forward { 1 } else { count - 1 };
        filling.pick = (filling.pick + step) % count;
        filling.words.scroll_to_item(filling.pick);
        cx.notify();
    }

    /// Under the gap being filled, or over it where there is no room.
    pub(in super::super) fn render_filling(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.is_filling(window, cx) || self.functions.open.is_some() {
            return None;
        }
        let (filling, spot) = (self.shown_filling()?, self.functions.spot?);
        let (taken, choices) = (filling.taken(), filling.choices(cx));
        let (at, count) = filling.gaps.place();
        let last = at + 1 == count;
        let place = t("{at} of {count}")
            .replace("{at}", &(at + 1).to_string())
            .replace("{count}", &count.to_string());
        let quiet = |text: String| div().text_xs().text_color(ui::muted()).child(text);
        let key = |key: &'static str, does: &'static str| {
            let keys = h_flex().gap_1().children(key.split(' ').map(ui::kbd));
            keys.child(quiet(t(does).into()))
        };
        // What was left out is told once the rest is there.
        let others: Vec<_> = (filling.card.parameters.iter())
            .filter(|other| other.need != Need::Always && other.name != "…")
            .map(|other| other.name.clone())
            .collect();
        let others = (last && !others.is_empty())
            .then(|| t("It also takes {names}").replace("{names}", &others.join(", ")));
        let does = match (choices.is_empty(), last) {
            (false, _) => "write and go on",
            (true, true) => "finish",
            (true, false) => "next",
        };
        let help = v_flex()
            .px_3()
            .py_2()
            .gap_1()
            .child(
                h_flex()
                    .items_baseline()
                    .gap_2()
                    .child(
                        div()
                            .font_family(ui::mono())
                            .text_size(ui::code_rems(12.5))
                            .font_weight(FontWeight::BOLD)
                            .child(taken.name.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(ui::mono())
                            .text_size(ui::code_rems(12.))
                            .text_color(ui::champagne())
                            .child(taken.kind.clone()),
                    )
                    .child(quiet(place).flex_none()),
            )
            .children((!taken.help.is_empty()).then(|| quiet(taken.help.into())))
            .children(others.map(quiet))
            .child(
                h_flex()
                    .pt_0p5()
                    .gap_3()
                    .flex_wrap()
                    .when(!choices.is_empty(), |keys| keys.child(key("↑ ↓", "choose")))
                    .child(key("Tab", does))
                    .child(key("Esc", "leave")),
            );
        let words = (!choices.is_empty()).then(|| {
            div()
                .id("database-gap-words")
                .max_h(rems(LIST / 16.))
                .p_1p5()
                .border_t_1()
                .border_color(ui::border())
                .overflow_y_scroll()
                .track_scroll(&filling.words)
                .children((choices.iter().enumerate()).map(|(at, word)| {
                    let word = *word;
                    h_flex()
                        .id(("database-gap-word", at))
                        .debug_selector(move || format!("database-gap-word-{at}"))
                        .min_h(rems(WORD / 16.))
                        .px_2p5()
                        .gap_2()
                        .rounded_lg()
                        .cursor_pointer()
                        .hover(|row| row.bg(ui::surface_hover()))
                        .when(at == filling.pick, |row| row.bg(ui::surface_hover()))
                        // The editor keeps the keyboard.
                        .on_mouse_down(MouseButton::Left, |_, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.fill_gap(word, window, cx);
                        }))
                        .child(
                            div()
                                .flex_none()
                                .font_family(ui::mono())
                                .text_size(ui::code_rems(12.5))
                                .child(word.word),
                        )
                        .child(quiet(word.help.into()).flex_1().min_w_0().truncate())
                        .child(quiet(word.short.into()).flex_none())
                }))
        });
        let scale = window.rem_size() / px(16.);
        let gap = px(6.) * scale;
        // A little more than it takes, so that it never covers its line.
        let list = (choices.len() as f32 * WORD + 13.).min(LIST);
        let height = px(120. + if choices.is_empty() { 0. } else { list }) * scale;
        let below = window.viewport_size().height - spot.line.bottom() - gap;
        let (anchor, top) = if below >= height || below >= spot.line.top() {
            (Anchor::TopLeft, spot.line.bottom() + gap)
        } else {
            (Anchor::BottomLeft, spot.line.top() - gap)
        };
        let island = ui::island(cx)
            .debug_selector(|| "database-gap".into())
            .occlude()
            .w(rems(WIDTH / 16.))
            .rounded(rems(ui::ISLAND_ROW / 16.))
            .text_size(rems(13. / 16.))
            .child(help)
            .children(words);
        let place = anchored()
            .anchor(anchor)
            .position(point(spot.line.left() - px(10.) * scale, top))
            .snap_to_window_with_margin(px(8.));
        Some(deferred(place.child(island)).into_any_element())
    }
}
