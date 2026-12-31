//! Searching in a database's code and names: what is typed, the answer and
//! where each match leads. Nothing here runs a script. `panel` draws it.
//!
//! Each search goes on a connection of its own, for it may take long and the
//! tree's own would wait: letting go of it stops the search.

use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use gentle_core::i18n::Language;
use gentle_core::sql::catalog::{Kind, Node, Script, ScriptAs};
use gentle_core::sql::results::ResultSet;
use gentle_core::sql::search::{Code, Found, LOCKED, What, parse, patient, query};
use gpui_kit::component::input::{InputEvent, InputState, Position};
use gpui_kit::*;

use super::edits::Apart;
use super::explorer::Reveal;
use super::view::{DatabaseView, warn};
use crate::shared::i18n::{Message, language, sync_placeholder, t};

mod panel;
#[cfg(test)]
mod tests;

pub(super) use panel::bind_keys;

const SEARCH: &str = "Search in names and code";
/// How long nothing has to be typed for the search to start by itself.
const PAUSE: Duration = Duration::from_millis(500);

/// How long the server has to answer. It gives up on its own when someone's
/// lock keeps it waiting.
const PATIENCE: Duration = Duration::from_secs(60);

/// A row of the results.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Row {
    /// By its first match; whether its own name is one.
    Object { at: usize, named: bool },
    /// A column, a parameter, or a table's check, default or computed column.
    Member { at: usize },
    /// The `line`th of the lines a match has.
    Line { at: usize, line: usize },
    /// What isn't among the lines.
    Rest { at: usize },
}

struct Answer {
    /// What was searched, which the lines mark.
    text: String,
    found: Found,
    rows: Vec<Row>,
}

impl Answer {
    fn new(text: String, found: Found) -> Self {
        let mut objects: Vec<(String, Vec<usize>)> = Vec::new();
        for (at, one) in found.matches.iter().enumerate() {
            let object = Node::key(&one.node);
            match objects.iter_mut().find(|(other, _)| *other == object) {
                Some((_, all)) => all.push(at),
                None => objects.push((object, vec![at])),
            }
        }
        let mut rows = Vec::new();
        for (_, all) in &objects {
            let of = |at: &usize| &found.matches[*at].what;
            rows.push(Row::Object {
                at: all[0],
                named: all.iter().any(|at| *of(at) == What::Name),
            });
            for at in all {
                let code = match of(at) {
                    What::Name => continue,
                    What::Column(_) | What::Parameter(_) => {
                        rows.push(Row::Member { at: *at });
                        continue;
                    }
                    What::Code(code) => code,
                };
                if code.member.is_some() {
                    rows.push(Row::Member { at: *at });
                }
                rows.extend((0..code.lines.len()).map(|line| Row::Line { at: *at, line }));
                if code.lines.is_empty() || code.count > code.lines.len() || code.cut {
                    rows.push(Row::Rest { at: *at });
                }
            }
        }
        Self { text, found, rows }
    }

    fn objects(&self) -> usize {
        let rows = self.rows.iter();
        rows.filter(|row| matches!(row, Row::Object { .. })).count()
    }
}

enum State {
    /// Nothing was asked, or what was typed since isn't yet.
    Idle,
    Searching,
    Stopped,
    /// It took too long, or someone's lock was in the way.
    Late,
    Failed(String),
    Done(Rc<Answer>),
}

pub(super) struct CodeSearch {
    open: bool,
    input: Entity<InputState>,
    input_language: Language,
    database: Option<String>,
    state: State,
    /// The pause or the search. Dropping it stops them.
    work: Option<Task<()>>,
    /// Among the answer's rows.
    cursor: usize,
    scroll: UniformListScrollHandle,
    _typed: Subscription,
}

impl CodeSearch {
    pub(super) fn new(window: &mut Window, cx: &mut Context<DatabaseView>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(t(SEARCH)));
        Self {
            open: false,
            database: None,
            state: State::Idle,
            work: None,
            cursor: 0,
            scroll: UniformListScrollHandle::new(),
            input_language: language(),
            _typed: cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.search_soon(cx);
                }
            }),
            input,
        }
    }

    pub(super) fn sync_language(&mut self, window: &mut Window, cx: &mut App) {
        let seen = &mut self.input_language;
        sync_placeholder(&self.input, SEARCH, seen, window, cx);
    }

    /// What it found stays for when it opens again.
    pub(super) fn hide(&mut self) {
        self.open = false;
        self.work = None;
        if matches!(self.state, State::Searching) {
            self.state = State::Idle;
        }
    }

    /// With what it found, which belongs to a server.
    pub(super) fn clear(&mut self) {
        self.open = false;
        self.database = None;
        self.state = State::Idle;
        self.work = None;
    }

    fn answer(&self) -> Option<Rc<Answer>> {
        match &self.state {
            State::Done(answer) => Some(answer.clone()),
            _ => None,
        }
    }
}

/// The answer to `sql`, or how the search is left without it.
async fn ask(apart: &Apart, sql: String, cx: &AsyncApp) -> Result<ResultSet, State> {
    let late = async {
        cx.background_executor().timer(PATIENCE).await;
        Err(State::Late)
    };
    let answer = async {
        match apart.answer(sql).await {
            Some(Ok(set)) => Ok(set),
            Some(Err(message)) if message.number == LOCKED => Err(State::Late),
            Some(Err(message)) => Err(State::Failed(message.text)),
            None => Err(State::Failed(t("The connection was lost.").into())),
        }
    };
    smol::future::or(answer, late).await
}

/// Where `typed` is in `text`, as the search compares: upper and lower case are
/// the same.
fn places(text: &str, typed: &str) -> Vec<Range<usize>> {
    let same = |a: char, b: char| a == b || a.to_lowercase().eq(b.to_lowercase());
    let wanted: Vec<char> = typed.chars().collect();
    let all: Vec<(usize, char)> = text.char_indices().collect();
    let (mut found, mut at) = (Vec::new(), 0);
    while !wanted.is_empty() && at + wanted.len() <= all.len() {
        let mut here = all[at..].iter().zip(&wanted);
        if here.all(|((_, a), b)| same(*a, *b)) {
            let end = at + wanted.len();
            let to = all.get(end).map_or(text.len(), |(to, _)| *to);
            found.push(all[at].0..to);
            at = end;
        } else {
            at += 1;
        }
    }
    found
}

/// `text` from near its first place on, so that a narrow row shows it, and the
/// places in what is left.
fn near(text: &str, typed: &str) -> (String, Vec<Range<usize>>) {
    /// Characters before the place that a row has room for.
    const BEFORE: usize = 24;
    let first = places(text, typed).first().map_or(0, |place| place.start);
    let cut = text[..first].chars().count().saturating_sub(BEFORE);
    let text = match cut {
        0 => text.to_owned(),
        _ => {
            let rest: String = text.chars().skip(cut).collect();
            format!("…{}", rest.trim_start())
        }
    };
    let places = places(&text, typed);
    (text, places)
}

impl DatabaseView {
    /// Open the search in a database, with `text` to look for if one is given.
    pub(super) fn open_search(
        &mut self,
        database: Option<String>,
        text: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.link.is_on() {
            return;
        }
        self.library.close();
        self.search.open = true;
        let input = self.search.input.clone();
        let changed = database.is_some() && database != self.search.database;
        if changed || self.search.database.is_none() {
            self.search.database = database.or_else(|| self.query().database.clone());
        }
        let given = text.is_some();
        if let Some(text) = text {
            input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
        if given || changed {
            self.search_now(cx);
        }
        input.update(cx, |input, cx| {
            input.set_selected_range(0..input.text().len(), cx);
            input.focus(window, cx);
        });
        // The ones it can be changed for.
        self.read_databases(cx);
        cx.notify();
    }

    pub(super) fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.hide();
        self.focus_content(window, cx);
        cx.notify();
    }

    /// Something else was typed: what was found, or was being, isn't of it.
    fn search_soon(&mut self, cx: &mut Context<Self>) {
        self.search.state = State::Idle;
        self.search.work = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let _ = this.update(cx, |this, cx| this.search_now(cx));
        }));
        cx.notify();
    }

    fn search_now(&mut self, cx: &mut Context<Self>) {
        let text = self.search.input.read(cx).value().to_string();
        self.search.state = State::Idle;
        self.search.work = None;
        self.search.cursor = 0;
        cx.notify();
        let (Some(database), Some(origin)) = (self.search.database.clone(), self.origin()) else {
            return;
        };
        let Some(sql) = query(&database, &text) else {
            return;
        };
        let apart = Apart::open(&origin, "master");
        self.search.state = State::Searching;
        self.search.work = Some(cx.spawn(async move |this, cx| {
            let found = async {
                apart.ready().await.map_err(State::Failed)?;
                let rows = ask(&apart, sql, cx).await?;
                // Whole definitions, up to hundreds of them.
                let read = cx.background_executor().spawn(async move {
                    let found = parse(&database, &text, &rows);
                    Answer::new(text, found)
                });
                Ok(read.await)
            }
            .await;
            let _ = this.update(cx, |this, cx| {
                this.search.state = match found {
                    Ok(answer) => State::Done(Rc::new(answer)),
                    Err(state) => state,
                };
                cx.notify();
            });
        }));
    }

    fn stop_search(&mut self, cx: &mut Context<Self>) {
        self.search.work = None;
        self.search.state = State::Stopped;
        cx.notify();
    }

    fn search_in(&mut self, database: String, cx: &mut Context<Self>) {
        if self.search.database.as_ref() != Some(&database) {
            self.search.database = Some(database);
            self.search_now(cx);
        }
    }

    fn move_in_search(&mut self, forward: bool, cx: &mut Context<Self>) {
        let count = self.search.answer().map_or(0, |answer| answer.rows.len());
        if count > 0 {
            let step = if forward { 1 } else { count - 1 };
            let cursor = (self.search.cursor + step) % count;
            self.search.cursor = cursor;
            let nearest = ScrollStrategy::Nearest;
            self.search.scroll.scroll_to_item(cursor, nearest);
            cx.notify();
        }
    }

    /// Enter: search what was typed, or open the row it is on.
    fn enter_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.search.state {
            State::Done(_) => self.open_match(self.search.cursor, window, cx),
            State::Searching => {}
            _ => self.search_now(cx),
        }
    }

    /// Code is opened at its line; the rest is shown in the explorer.
    fn open_match(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(answer) = self.search.answer() else {
            return;
        };
        let Some(row) = answer.rows.get(at) else {
            return;
        };
        self.search.cursor = at;
        let (Row::Object { at, .. } | Row::Member { at } | Row::Line { at, .. } | Row::Rest { at }) =
            row;
        let one = &answer.found.matches[*at];
        let reveal = match (row, &one.what) {
            (Row::Object { .. }, _) | (_, What::Name) => Reveal::of(&one.node),
            (_, What::Column(name)) => Reveal::part(&one.node, Kind::Column, name),
            (_, What::Parameter(name)) => Reveal::part(&one.node, Kind::Parameter, name),
            // A table's: its script has it among other things.
            (_, What::Code(code)) if code.member.is_some() => Reveal::of(&one.node),
            (row, What::Code(code)) => {
                let line = match row {
                    Row::Line { line, .. } => Some(*line),
                    _ => None,
                };
                let text = answer.text.clone();
                return self.open_code(&one.node, code.clone(), line, text, window, cx);
            }
        };
        if let Some(reveal) = reveal {
            self.reveal(reveal, window, cx);
        }
        cx.notify();
    }

    /// The object's `ALTER` in a new query, with the cursor on the `line`th of
    /// the ones found with `searched`, wherever it is now. Nothing runs.
    fn open_code(
        &mut self,
        node: &Node,
        code: Code,
        line: Option<usize>,
        searched: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Script::Definition(sql), Some(origin)) =
            (node.script_for(ScriptAs::Alter), self.origin())
        else {
            return;
        };
        let (apart, node) = (Apart::open(&origin, "master"), node.clone());
        self.search.work = Some(cx.spawn_in(window, async move |this, cx| {
            let read = async {
                apart.ready().await?;
                let rows = ask(&apart, patient(&sql), cx).await;
                let rows = rows.map_err(|state| match state {
                    State::Failed(why) => why,
                    _ => t("The code took too long to read: someone may be changing it. Try again.").into(),
                })?;
                let text = node.finish_as(ScriptAs::Alter, &rows).ok_or_else(|| {
                    let why = "“{name}” can't be scripted: its definition is encrypted or not visible to this login.";
                    Message::with(why, [("{name}", node.label())]).render()
                })?;
                let place = line.and_then(|line| code.line_in(&rows, &text, line, &searched));
                Ok((text, place))
            };
            let read = read.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let (text, place) = match read {
                    Ok(read) => read,
                    Err(why) => return warn(why, window, cx),
                };
                if line.is_some() && place.is_none() {
                    let text = "The code changed since the search, and what you looked for isn't in it any more: it is open at its start.";
                    warn(t(text).into(), window, cx);
                }
                this.search.hide();
                this.open_in_new_query(text, node.database.clone(), window, cx);
                let editor = this.query().script.editor.clone();
                editor.update(cx, |editor, cx| {
                    let line = place.unwrap_or(1).saturating_sub(1);
                    editor.set_cursor_position(Position::new(line as u32, 0), window, cx);
                });
            });
        }));
    }
}
