//! A query's execution plan: asking for it, its states and, once it is read,
//! its statements drawn in the results' Plan tab.
//!
//! Both kinds are asked on the query's own connection. Only there do its
//! temporary tables, its `SET` options and its current database exist, and a
//! second connection would wait for what an open transaction of this one
//! blocks. The driver sends nothing of the script to a session that wasn't seen
//! planning instead of running, and closes one that doesn't stop.

use std::sync::Arc;

use gentle_core::sql::plan::{Error, Plan, Share, Statement};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{
    EditorState, GutterDecoration, GutterDecorationCollection, RangeDecoration,
    RangeDecorationCollection, RangeDecorationStyle, Rope, RopeExt as _,
};
use gpui_kit::component::notification::Notification;
use gpui_kit::*;

use self::canvas::Canvas;
use super::driver::{Finished, Message};
use super::results::{Entry, Tab};
use super::view::DatabaseView;
use crate::shared::i18n::t;
use crate::shared::ui;

mod canvas;
#[cfg(test)]
pub(super) mod tests;
mod view;
mod words;

/// The server's error for a login that may not see plans.
const DENIED: u32 = 262;

/// The last plan asked for in a query. A plain run forgets it.
#[derive(Default)]
pub(super) struct Planning {
    state: State,
    asked: Asked,
    /// What the server said while it only planned: the results' messages are
    /// the last script's.
    said: Vec<Entry>,
}

#[derive(Default)]
enum State {
    #[default]
    None,
    /// The server is at it: what it sent so far.
    Waiting(Vec<String>),
    /// Dropping it ignores the answer.
    Reading(#[allow(dead_code)] Task<()>),
    /// The login may not see plans.
    Denied(Message),
    /// Why there is none to show, in words.
    Nothing(&'static str),
    Shown(Box<Shown>),
}

/// What it was asked for.
#[derive(Clone, Default)]
struct Asked {
    script: String,
    /// The editor's line it started at.
    first: usize,
    database: String,
    /// There were more plans than what is kept.
    cut: bool,
    /// Nothing of the script was sent.
    refused: bool,
    denied: Option<Message>,
}

/// A plan that was read, and what is seen of it.
pub(super) struct Shown {
    pub(super) plan: Arc<Plan>,
    asked: Asked,
    /// The editor's 0-based lines of each statement, first and last.
    lines: Vec<Option<(usize, usize)>>,
    /// The statement shown.
    pub(super) statement: usize,
    /// Its step in the details.
    selected: usize,
    /// The details are open, when they are over the diagram.
    open: bool,
    canvas: Canvas,
    /// The script of the index is seen.
    index: bool,
    /// What the assistant would get, while the person reads what it takes.
    asking: Option<Share>,
    focus: FocusHandle,
}

/// The lines of a statement marked in the editor of its query, and which one
/// they are of. Apart from the plan: they outlive it until they are taken out.
#[derive(Default)]
pub(super) struct Marked(Option<Marks>);

struct Marks {
    /// The address tells the plan from another one.
    of: (*const Plan, usize),
    lines: RangeDecorationCollection,
    gutter: GutterDecorationCollection,
}

impl Planning {
    /// It is being asked for.
    pub(super) fn start(&mut self, script: &str, first: usize, database: Option<&str>) {
        *self = Self {
            state: State::Waiting(Vec::new()),
            asked: Asked {
                script: script.into(),
                first,
                database: database.unwrap_or_default().into(),
                ..Asked::default()
            },
            said: Vec::new(),
        };
    }

    pub(super) fn arrived(&mut self, text: String) {
        if let State::Waiting(plans) = &mut self.state {
            plans.push(text);
        }
    }

    pub(super) fn say(&mut self, message: Message) {
        self.said.push(Entry::Said(message));
    }

    pub(super) fn cut(&mut self) {
        self.asked.cut = true;
    }

    /// Nothing of the script was sent.
    pub(super) fn refused(&mut self, why: &Message) {
        self.asked.refused = true;
        self.heard(why);
    }

    pub(super) fn is_refused(&self) -> bool {
        self.asked.refused
    }

    /// What the server said while it was at it.
    pub(super) fn heard(&mut self, message: &Message) {
        // `CREATE TABLE` and others have the same number.
        if message.error
            && message.number == DENIED
            && message.text.contains("SHOWPLAN")
            && matches!(self.state, State::Waiting(_))
        {
            self.asked.denied = Some(message.clone());
        }
    }

    /// Its connection ended.
    pub(super) fn interrupted(&mut self) {
        if matches!(self.state, State::Waiting(_)) {
            *self = Self::default();
        }
    }

    pub(super) fn shown(&self) -> Option<&Shown> {
        match &self.state {
            State::Shown(shown) => Some(shown),
            _ => None,
        }
    }

    fn shown_mut(&mut self) -> Option<&mut Shown> {
        match &mut self.state {
            State::Shown(shown) => Some(shown),
            _ => None,
        }
    }
}

impl Shown {
    fn new(plan: Plan, asked: Asked, cx: &mut App) -> Self {
        let lines = plan.lines(&asked.script).into_iter().map(|lines| {
            let lines = lines?;
            let first = asked.first;
            Some((first + lines.start() - 1, first + lines.end() - 1))
        });
        Self {
            lines: lines.collect(),
            selected: plan.statements[0].top,
            plan: Arc::new(plan),
            asked,
            statement: 0,
            open: false,
            canvas: Canvas::default(),
            index: false,
            asking: None,
            focus: cx.focus_handle(),
        }
    }

    fn shown(&self) -> &Statement {
        &self.plan.statements[self.statement]
    }

    /// The step an arrow key goes to: rows flow from right to left.
    fn towards(&self, key: &str) -> Option<usize> {
        let steps = &self.shown().operators;
        let now = &steps[self.selected];
        let beside = |step: usize| steps[step].column == now.column;
        let rows = (0..steps.len()).filter(|step| beside(*step));
        match key {
            "left" => now.parent,
            "right" => {
                // The costliest path goes straight on.
                let level = now.children.iter().min_by_key(|step| steps[**step].row);
                level.copied()
            }
            "up" => rows
                .filter(|step| steps[*step].row < now.row)
                .max_by_key(|step| steps[*step].row),
            "down" => rows
                .filter(|step| steps[*step].row > now.row)
                .min_by_key(|step| steps[*step].row)
                .or_else(|| {
                    let mut children = now.children.clone();
                    children.sort_by_key(|step| steps[*step].row);
                    children.get(1).copied()
                }),
            _ => None,
        }
    }
}

const TOO_LARGE: &str = "The plan is too large to show.";
const WITHOUT: &str = "None of the script's statements has a plan.";

/// Read off the window's thread.
fn read(texts: &[String]) -> Result<Plan, &'static str> {
    match Plan::parse(texts) {
        Ok(plan) if plan.statements.is_empty() => Err(WITHOUT),
        Ok(plan) => Ok(plan),
        Err(Error::TooBig) => Err(TOO_LARGE),
        Err(Error::NotAPlan) => Err("The plan the server sent can't be read."),
    }
}

impl DatabaseView {
    /// The server ended with the query `id`'s: read what it sent.
    pub(super) fn plan_ended(
        &mut self,
        id: usize,
        finished: &Finished,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(query) = self.query_by_id(id) else {
            return;
        };
        let planning = &mut query.plan;
        let State::Waiting(texts) = std::mem::take(&mut planning.state) else {
            return;
        };
        if finished.cancelled {
            return;
        }
        if let Some(why) = planning.asked.denied.take().filter(|_| texts.is_empty()) {
            planning.state = State::Denied(why);
            query.results.tab = Tab::Plan;
            return;
        }
        // An error says more than a plan.
        query.results.tab = match finished.failed && planning.said.is_empty() {
            true => Tab::Messages,
            false => Tab::Plan,
        };
        if texts.is_empty() {
            if planning.asked.cut {
                planning.state = State::Nothing(TOO_LARGE);
            } else if !finished.failed {
                planning.state = State::Nothing(WITHOUT);
            }
            return;
        }
        let asked = std::mem::take(&mut planning.asked);
        let reading = cx.background_spawn(async move { read(&texts) });
        planning.state = State::Reading(cx.spawn_in(window, async move |this, cx| {
            let read = reading.await;
            let _ = this.update_in(cx, |this, _, cx| {
                let state = match read {
                    Ok(plan) => State::Shown(Box::new(Shown::new(plan, asked, cx))),
                    Err(why) => State::Nothing(why),
                };
                if let Some(query) = this.query_by_id(id) {
                    query.plan.state = state;
                    cx.notify();
                }
            });
        }));
    }

    fn plan_mut(&mut self) -> Option<&mut Shown> {
        self.query_mut().plan.shown_mut()
    }

    /// Before drawing: its diagram for the size it has, and its statement
    /// marked in the editor.
    pub(super) fn prepare_plan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rem = window.rem_size();
        let over = self.covers_plan();
        for (at, query) in self.queries.iter_mut().enumerate() {
            let editor = query.script.editor.clone();
            let in_sight = at == self.active && query.results.tab == Tab::Plan;
            let several = query.plan.shown().filter(|_| in_sight);
            let several = several.filter(|shown| shown.plan.statements.len() > 1);
            query.marked.mark(several, &editor, cx);
            if let Some(shown) = query.plan.shown_mut().filter(|_| in_sight) {
                let covered = match over && shown.open {
                    true => view::DETAILS + 12.,
                    false => 0.,
                };
                let statement = &shown.plan.statements[shown.statement];
                (shown.canvas).prepare(statement, shown.selected, covered, rem);
            }
        }
    }

    /// Show another statement of the plan.
    fn turn_statement(&mut self, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        let rem = window.rem_size();
        let Some(shown) = self.plan_mut() else {
            return;
        };
        if to >= shown.plan.statements.len() {
            return;
        }
        // What the person was reading was of the other one.
        shown.asking = None;
        shown.index = false;
        shown.statement = to;
        shown.selected = shown.shown().top;
        let statement = &shown.plan.statements[to];
        shown.canvas.fit(statement, shown.selected, rem);
        let line = shown.lines[to].map(|(first, _)| first);
        let editor = self.query().script.editor.clone();
        // Moving the cursor would lose what is selected to run.
        if let Some(line) = line
            && editor.read(cx).selected_range().is_empty()
        {
            self.go_to_line(line, window, cx);
        }
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn turn_statement_for_test(
        &mut self,
        to: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.turn_statement(to, window, cx);
    }

    fn select_step(
        &mut self,
        step: usize,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rem = window.rem_size();
        if let Some(shown) = self.plan_mut() {
            shown.selected = step;
            shown.open |= open;
            let statement = &shown.plan.statements[shown.statement];
            shown.canvas.reveal(statement, step, rem);
            window.focus(&shown.focus, cx);
            cx.notify();
        }
    }

    fn zoom_plan(&mut self, to: view::Zoom, window: &mut Window, cx: &mut Context<Self>) {
        let rem = window.rem_size();
        if let Some(shown) = self.plan_mut() {
            let statement = &shown.plan.statements[shown.statement];
            let canvas = &mut shown.canvas;
            let zoom = match to {
                view::Zoom::Fit => return self.fit_plan(window, cx),
                view::Zoom::Whole => 1.,
                view::Zoom::By(factor) => canvas.zoom * factor,
            };
            canvas.zoom_to(zoom, None, statement, rem);
            cx.notify();
        }
    }

    fn fit_plan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rem = window.rem_size();
        if let Some(shown) = self.plan_mut() {
            let statement = &shown.plan.statements[shown.statement];
            shown.canvas.fit(statement, shown.selected, rem);
            cx.notify();
        }
    }

    fn plan_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (key, shift) = (&event.keystroke.key, event.keystroke.modifiers.shift);
        let Some(shown) = self.plan_mut() else {
            return;
        };
        match key.as_str() {
            "left" | "right" | "up" | "down" => {
                if let Some(step) = shown.towards(key) {
                    self.select_step(step, true, window, cx);
                }
            }
            "-" => self.zoom_plan(view::Zoom::By(1. / view::STEP), window, cx),
            "=" | "+" => self.zoom_plan(view::Zoom::By(view::STEP), window, cx),
            "1" | "!" if shift => self.fit_plan(window, cx),
            "0" | ")" if shift => self.zoom_plan(view::Zoom::Whole, window, cx),
            "escape" if shown.open => {
                shown.open = false;
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Put a script that the plan suggests in a query of its own, on the plan's
    /// database: the person runs it, or not.
    fn take_to_query(&mut self, sql: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(shown) = self.query().plan.shown() else {
            return;
        };
        let database = Some(shown.asked.database.clone()).filter(|name| !name.is_empty());
        self.push_query(database, window, cx);
        self.show_query(self.active, window, cx);
        self.insert_script(sql, window, cx);
        let text = t("It is in a new query. Nothing ran.");
        window.push_notification(Notification::info(text), cx);
    }
}

impl Marked {
    /// Mark the statement that `shown` shows, while the editor still has the
    /// script it is of, in place of what was marked.
    fn mark(&mut self, shown: Option<&Shown>, editor: &Entity<EditorState>, cx: &mut App) {
        let of = shown.map(|shown| (Arc::as_ptr(&shown.plan), shown.statement));
        if self.0.as_ref().map(|marks| marks.of) == of {
            return;
        }
        if let Some(marks) = self.0.take() {
            marks.lines.dispose(cx);
            marks.gutter.dispose(cx);
        }
        let Some((shown, of)) = shown.zip(of) else {
            return;
        };
        let range = shown.range(editor.read(cx).text());
        self.0 = Some(editor.update(cx, |editor, cx| {
            let line = range.iter().map(|range| {
                RangeDecoration::new(range.clone())
                    .with_style(RangeDecorationStyle::Fill)
                    .with_color(ui::accent().opacity(0.12))
            });
            let edge = range
                .iter()
                .map(|range| GutterDecoration::new(range.clone()).with_color(ui::accent()));
            Marks {
                of,
                lines: editor.create_range_decorations_collection(line.collect(), cx),
                gutter: editor.create_gutter_decorations_collection(edge.collect(), cx),
            }
        }));
    }

    #[cfg(test)]
    fn ranges(&self, cx: &App) -> Vec<std::ops::Range<usize>> {
        let marks = self.0.as_ref();
        marks.map_or(Vec::new(), |marks| marks.lines.get_ranges(cx))
    }
}

impl Shown {
    /// Where the editor has the statement shown.
    fn range(&self, text: &Rope) -> Option<std::ops::Range<usize>> {
        let (first, last) = self.lines[self.statement]?;
        let whole = text.to_string();
        let (start, end) = (
            text.line_start_offset(self.asked.first),
            text.line_end_offset(self.asked.first),
        );
        // It may have started halfway along its line.
        let at = start + whole.get(start..)?.find(&self.asked.script)?;
        (at <= end).then(|| text.line_start_offset(first)..text.line_end_offset(last))
    }
}
