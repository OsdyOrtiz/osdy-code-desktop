//! The functions a script can call, the server's and those of the query's
//! database, in a panel over the editor: searched, told in a card and written
//! at the cursor. `panel` draws it, `filling` goes through the parameters of
//! the one just written.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gentle_core::i18n::Language;
use gentle_core::sql::functions::{Card, Group, cards, search};
use gentle_core::sql::schema::Function;
use gpui_kit::component::input::{EditorState, InputEvent, InputState};
use gpui_kit::*;

use super::names::Names;
use super::view::DatabaseView;
use crate::shared::i18n::{language, sync_placeholder, t};

mod filling;
mod panel;
#[cfg(test)]
mod tests;

use filling::Filling;

actions!(
    database_functions,
    [
        /// Open the panel, or close it.
        ShowFunctions,
        PrevFunction,
        NextFunction,
        PrevGroup,
        NextGroup,
        /// The card, when it is longer than the panel.
        CardUp,
        CardDown,
        WriteFunction,
        CloseFunctions
    ]
);

const CONTEXT: &str = "GentleDatabaseFunctions";
const SEARCH: &str = "Search by name or by what it does: date, round";
const SHORTCUT: &str = "ctrl-shift-space";
/// How long the pointer stays on a row for its card to be shown, so that
/// crossing others on the way to the card doesn't change it.
const REST: Duration = Duration::from_millis(90);

/// After `completion`'s, which has Enter and Tab too.
pub(super) fn bind_keys(cx: &mut App) {
    let script = Some("GentleDatabaseScript > Input");
    // The search field has the keyboard, and its own meaning for these.
    let context = Some("GentleDatabaseFunctions > Input");
    cx.bind_keys([
        KeyBinding::new(SHORTCUT, ShowFunctions, script),
        KeyBinding::new(SHORTCUT, CloseFunctions, context),
        KeyBinding::new("up", PrevFunction, context),
        KeyBinding::new("down", NextFunction, context),
        KeyBinding::new("tab", NextGroup, context),
        KeyBinding::new("shift-tab", PrevGroup, context),
        KeyBinding::new("pageup", CardUp, context),
        KeyBinding::new("pagedown", CardDown, context),
        KeyBinding::new("enter", WriteFunction, context),
        KeyBinding::new("escape", CloseFunctions, context),
    ]);
    filling::bind_keys(cx);
}

/// Where a place of the editor is in the window, which the panel and the help
/// go beside.
#[derive(Clone, Copy, PartialEq)]
struct Spot {
    line: Bounds<Pixels>,
    editor: Bounds<Pixels>,
}

impl Spot {
    /// Of the byte `at`, as the editor was last drawn. The nearest side of the
    /// editor when it is scrolled out of sight.
    fn of(editor: &EditorState, at: usize) -> Self {
        let area = editor.input_bounds();
        let height = editor.line_height().unwrap_or(px(20.));
        let found = editor.range_to_bounds(&(at..at));
        let origin = found.map_or(area.origin, |line| line.origin);
        let last = (area.bottom() - height).max(area.top());
        let origin = point(
            origin.x.clamp(area.left(), area.right()),
            origin.y.clamp(area.top(), last),
        );
        Self {
            line: Bounds::new(origin, size(px(0.), height)),
            editor: area,
        }
    }
}

pub(super) struct Functions {
    /// The query whose editor it is over.
    open: Option<usize>,
    input: Entity<InputState>,
    input_language: Language,
    /// The server's and `own`, in `told`.
    cards: Vec<Rc<Card>>,
    own: Option<Arc<Vec<Function>>>,
    told: Language,
    /// `None` for all.
    group: Option<Group>,
    /// The places among the cards of what the search leaves, of any group.
    found: Vec<usize>,
    /// Of those, the ones listed.
    listed: Vec<usize>,
    /// Among the listed.
    cursor: usize,
    list: ListState,
    card: ScrollHandle,
    /// The row under the pointer, and the wait for its card.
    pointed: Option<(usize, Task<()>)>,
    spot: Option<Spot>,
    filling: Option<Filling>,
    _typed: Subscription,
}

impl Functions {
    pub(super) fn new(window: &mut Window, cx: &mut Context<DatabaseView>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(t(SEARCH)));
        Self {
            open: None,
            input_language: language(),
            cards: Vec::new(),
            own: None,
            told: language(),
            group: None,
            found: Vec::new(),
            listed: Vec::new(),
            cursor: 0,
            list: ListState::new(0, ListAlignment::Top, px(200.)),
            card: ScrollHandle::new(),
            pointed: None,
            spot: None,
            filling: None,
            _typed: cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.functions.group = None;
                    this.find_functions(cx);
                }
            }),
            input,
        }
    }

    fn tell(&mut self, own: Option<Arc<Vec<Function>>>) {
        let known = own.as_deref().map(Vec::as_slice).unwrap_or_default();
        self.told = language();
        self.cards = cards(known, self.told);
        self.own = own;
    }

    fn chosen(&self) -> Option<&Rc<Card>> {
        self.cards.get(*self.listed.get(self.cursor)?)
    }

    fn count(&self, group: Group) -> usize {
        let found = self.found.iter();
        found.filter(|&&at| self.cards[at].group == group).count()
    }

    fn show(&mut self, at: usize) {
        self.cursor = at;
        self.card.set_offset(Point::default());
    }
}

/// What can be told of the functions of the query's database.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Own {
    /// Without a connection, nothing.
    Off,
    Reading(String),
    Unread(String),
    Read {
        database: String,
        /// Why these may not be all, or as they are now.
        doubt: Option<&'static str>,
    },
}

impl DatabaseView {
    fn own_functions(&self) -> Own {
        let query = self.query();
        let (Some(_), Some(database)) = (query.driver(), query.database.clone()) else {
            return Own::Off;
        };
        match self.names(&database) {
            Some(Names::Loading) => Own::Reading(database),
            None | Some(Names::Failed) => Own::Unread(database),
            Some(Names::Ready { truncated, .. }) => Own::Read {
                doubt: if self.names_are_old(&database) {
                    Some("They couldn't be read again: they may have changed.")
                } else {
                    truncated.then_some(
                        "There may be more: the database has more objects than the app reads.",
                    )
                },
                database,
            },
        }
    }

    /// What was read of the query's database, `None` unless it was.
    fn read_functions(&self) -> Option<Arc<Vec<Function>>> {
        match self.own_functions() {
            Own::Read { database, .. } => self.functions_of(&database),
            _ => None,
        }
    }

    pub(super) fn show_functions(
        &mut self,
        _: &ShowFunctions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.picking || self.shown_page.is_some() {
            return;
        }
        self.stop_filling(cx);
        let own = self.read_functions();
        let (id, editor) = (self.query().id, self.query().script.editor.clone());
        let spot = editor.update(cx, |editor, cx| {
            editor.dismiss_lsp_overlays(cx);
            Spot::of(editor, editor.cursor())
        });
        let functions = &mut self.functions;
        (functions.open, functions.spot) = (Some(id), Some(spot));
        functions.group = None;
        functions.tell(own);
        functions.input.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
        self.find_functions(cx);
    }

    /// And the keyboard goes back to the script.
    pub(super) fn close_functions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.functions.open.take().is_none() {
            return;
        }
        let functions = &mut self.functions;
        functions.cards.clear();
        functions.found.clear();
        functions.listed.clear();
        (functions.own, functions.pointed) = (None, None);
        self.focus_content(window, cx);
        cx.notify();
    }

    /// Before drawing it: what was read since, the language, and whether what
    /// it is over is still there.
    pub(super) fn sync_functions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let functions = &mut self.functions;
        let seen = &mut functions.input_language;
        sync_placeholder(&functions.input, SEARCH, seen, window, cx);
        let Some(id) = functions.open else {
            return;
        };
        if self.query().id != id || self.picking || self.shown_page.is_some() {
            return self.close_functions(window, cx);
        }
        let own = self.read_functions();
        let same = match (&own, &self.functions.own) {
            (Some(now), Some(before)) => Arc::ptr_eq(now, before),
            (now, before) => now.is_none() && before.is_none(),
        };
        if !same || self.functions.told != language() {
            let chosen = self.functions.chosen().map(|card| card.name.clone());
            self.functions.tell(own);
            self.find_functions(cx);
            let functions = &mut self.functions;
            let listed = functions.listed.iter();
            let at = listed
                .map(|&at| &functions.cards[at].name)
                .position(|name| Some(name) == chosen.as_ref());
            functions.cursor = at.unwrap_or_default();
            functions.list.scroll_to_reveal_item(functions.cursor);
        }
    }

    /// What the search and the group leave, from the first one.
    fn find_functions(&mut self, cx: &mut Context<Self>) {
        let typed = self.functions.input.read(cx).value();
        let functions = &mut self.functions;
        functions.found = search(&functions.cards, &typed);
        if let Some(group) = functions.group
            && typed.trim().is_empty()
        {
            // In its own order: the most used first.
            let cards = functions.cards.iter().enumerate();
            let cards = cards.filter(|(_, card)| card.group == group);
            functions.listed = cards.map(|(at, _)| at).collect();
        } else {
            let of = |at: &usize| {
                let group = functions.group;
                group.is_none_or(|group| functions.cards[*at].group == group)
            };
            functions.listed = functions.found.iter().copied().filter(of).collect();
        }
        functions.list.reset(functions.listed.len());
        functions.pointed = None;
        functions.show(0);
        cx.notify();
    }

    fn choose_group(&mut self, group: Option<Group>, window: &mut Window, cx: &mut Context<Self>) {
        self.functions.group = group;
        self.find_functions(cx);
        let input = self.functions.input.clone();
        input.update(cx, |input, cx| input.focus(window, cx));
    }

    fn next_group(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let groups = Group::ALL.map(Some);
        let groups: Vec<_> = [None].into_iter().chain(groups).collect();
        let at = groups
            .iter()
            .position(|group| *group == self.functions.group);
        let step = if forward { 1 } else { groups.len() - 1 };
        let next = (at.unwrap_or_default() + step) % groups.len();
        self.choose_group(groups[next], window, cx);
    }

    fn next_function(&mut self, forward: bool, cx: &mut Context<Self>) {
        let functions = &mut self.functions;
        let count = functions.listed.len();
        if count > 0 {
            let step = if forward { 1 } else { count - 1 };
            functions.show((functions.cursor + step) % count);
            functions.list.scroll_to_reveal_item(functions.cursor);
            functions.pointed = None;
            cx.notify();
        }
    }

    /// The pointer moved over the row `at`.
    fn point_at_function(&mut self, at: usize, cx: &mut Context<Self>) {
        let functions = &mut self.functions;
        if functions.pointed.as_ref().is_some_and(|(on, _)| *on == at) {
            return;
        }
        let rest = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REST).await;
            let _ = this.update(cx, |this, cx| {
                if at < this.functions.listed.len() && at != this.functions.cursor {
                    this.functions.show(at);
                    cx.notify();
                }
            });
        });
        functions.pointed = Some((at, rest));
    }

    fn scroll_card(&mut self, down: bool, cx: &mut Context<Self>) {
        let card = &self.functions.card;
        let page = card.bounds().size.height * if down { -0.8 } else { 0.8 };
        let to = (card.offset().y + page).clamp(-card.max_offset().y, px(0.));
        card.set_offset(point(px(0.), to));
        cx.notify();
    }

    /// The one of the card.
    fn write_chosen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(card) = self.functions.chosen().cloned() {
            self.write_function(card, window, cx);
        }
    }

    /// Follows where the panel or the help goes, which the editor only knows
    /// once it is drawn. To place after it.
    pub(super) fn follow_spot(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let gap = self.shown_filling().map(Filling::start);
        let editor = self.query().script.editor.clone();
        let open = self.functions.open.is_some();
        if !open && gap.is_none() {
            return None;
        }
        let (before, view) = (self.functions.spot, cx.weak_entity());
        let follow = canvas(
            |_, _, _| {},
            move |_, (), window, cx| {
                let drawn = editor.read(cx);
                let now = Spot::of(drawn, gap.unwrap_or_else(|| drawn.cursor()));
                if before != Some(now) {
                    window.defer(cx, move |_, cx| {
                        let _ = view.update(cx, |view, cx| {
                            view.functions.spot = Some(now);
                            cx.notify();
                        });
                    });
                }
            },
        );
        Some(follow.absolute().size_0())
    }
}
