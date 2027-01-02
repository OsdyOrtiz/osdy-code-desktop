//! What a run answered: the grid of each result and the messages, under a
//! header that says how it went and shares it.

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::{Arc, Weak};

use gentle_core::sql::agent::{self, Sample};
use gentle_core::sql::batches::split;
use gentle_core::sql::connection::Connection;
use gentle_core::sql::results::ResultSet;
use gentle_core::sql::rows::Row;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableEvent, TableState};
use gpui_kit::component::{Disableable as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub(super) use self::sort::Arranged;
use self::sort::{Sort, follow_column};
use super::agent::Shared;
use super::chart::{Charting, Kept};
use super::driver::{self, Finished};
use super::edits::{
    Edits, KeepAndDown, KeepAndLeft, KeepAndNext, KeepAndPrevious, KeepAndRight, KeepAndUp, Mode,
    Typing, mark, read_only,
};
use super::export::{Format, Part};
use super::filter::{ClearFilter, Filter, Left};
use super::view::{CopyCell, DatabaseView, GRID, ViewEvent};
use crate::shared::i18n::t;
use crate::shared::ui;

mod sort;
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tab {
    Results,
    Messages,
    Plan,
}

const TABS: [Tab; 3] = [Tab::Results, Tab::Messages, Tab::Plan];

/// The script of a run, and the server it ran on.
#[derive(Clone)]
pub(super) struct Ran {
    sql: Rc<str>,
    connection: String,
    server: String,
}

impl Ran {
    pub(super) fn new(sql: &str, connection: &Connection) -> Self {
        Self {
            sql: sql.into(),
            connection: connection.id.clone(),
            server: connection.server.clone(),
        }
    }
}

/// What gave a result: a batch of a script that ran, whatever the editor has
/// now.
#[derive(Clone)]
pub(super) struct Source {
    ran: Rc<str>,
    batch: usize,
    /// The saved connection, and its server then.
    pub(super) connection: String,
    pub(super) server: String,
    pub(super) database: String,
}

impl Source {
    /// The batch's text.
    pub(super) fn sql(&self) -> Option<String> {
        Some(split(&self.ran).into_iter().nth(self.batch)?.sql)
    }
}

/// A line of the Messages tab.
#[derive(Debug, PartialEq)]
pub(super) enum Entry {
    Affected(u64),
    /// Its line is the editor's.
    Said(driver::Message),
}

pub(super) struct Results {
    pub(super) tab: Tab,
    pub(super) sets: Vec<Arc<ResultSet>>,
    /// Which of `sets` the grid shows.
    pub(super) shown: usize,
    /// What gave each of `sets`, once the driver said it.
    sources: Vec<Option<Source>>,
    ran: Option<Ran>,
    /// The batch that is answering.
    batch: Option<Source>,
    /// How each of `sets` that was shown is drawn, by its place.
    drawn: HashMap<usize, Drawn>,
    /// How the last results in each place were charted.
    charted: HashMap<usize, Kept>,
    pub(super) messages: Vec<Entry>,
    list: ListState,
    pub(super) finished: Option<Finished>,
}

/// Kept while another result shows.
pub(super) struct Drawn {
    pub(super) grid: Entity<TableState<Grid>>,
    pub(super) filter: Filter,
    pub(super) chart: Charting,
    /// Its rows are being sorted. Dropping it ignores the answer.
    sorting: Option<Task<()>>,
    /// Other rows are about to take the place of its own.
    pub(super) replacing: Option<Task<()>>,
    pub(super) mode: Mode,
    /// The cell being typed in.
    pub(super) typing: Option<Typing>,
    _events: Subscription,
}

impl Drawn {
    pub(super) fn has_changes(&self, cx: &App) -> bool {
        let edits = self.grid.read(cx).delegate().edits.as_ref();
        edits.is_some_and(|edits| !edits.changes.is_empty())
            || self.typing.as_ref().is_some_and(Typing::is_change)
    }

    pub(super) fn stop_editing(&mut self, cx: &mut App) {
        self.mode = Mode::Off;
        self.typing = None;
        self.grid.update(cx, |grid, cx| {
            grid.delegate_mut().edits = None;
            cx.notify();
        });
    }
}

impl Results {
    pub(super) fn new() -> Self {
        Self {
            tab: Tab::Results,
            sets: Vec::new(),
            shown: 0,
            sources: Vec::new(),
            ran: None,
            batch: None,
            drawn: HashMap::new(),
            charted: HashMap::new(),
            messages: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, px(200.)),
            finished: None,
        }
    }

    /// A new run starts; the tab stays until it has something to show.
    pub(super) fn start(&mut self, ran: Ran) {
        let mut charted = std::mem::take(&mut self.charted);
        for (at, drawn) in &self.drawn {
            charted.insert(*at, drawn.chart.keep(&self.sets[*at]));
        }
        *self = Self {
            tab: self.tab,
            ran: Some(ran),
            charted,
            ..Self::new()
        };
    }

    /// What comes next is of the script's batch `at`.
    pub(super) fn batch(&mut self, at: usize, database: String) {
        self.batch = self.ran.clone().map(|ran| Source {
            ran: ran.sql,
            batch: at,
            connection: ran.connection,
            server: ran.server,
            database,
        });
    }

    /// What gave the shown result.
    pub(super) fn source(&self) -> Option<&Source> {
        self.sources.get(self.shown)?.as_ref()
    }

    /// How the shown result is drawn.
    pub(super) fn drawn_now(&self) -> Option<&Drawn> {
        self.drawn.get(&self.shown)
    }

    pub(super) fn mode(&self) -> Option<&Mode> {
        Some(&self.drawn.get(&self.shown)?.mode)
    }

    pub(super) fn typing(&self) -> Option<&Typing> {
        self.drawn.get(&self.shown)?.typing.as_ref()
    }

    /// The place of the result that the grid `id` draws.
    pub(super) fn place_of(&self, id: EntityId) -> Option<usize> {
        let mut drawn = self.drawn.iter();
        let (at, _) = drawn.find(|(_, drawn)| drawn.grid.entity_id() == id)?;
        Some(*at)
    }

    pub(super) fn drawn_by(&mut self, id: EntityId) -> Option<&mut Drawn> {
        self.drawn(self.place_of(id)?)
    }

    /// How many have changes to their rows not written.
    pub(super) fn changes(&self, cx: &App) -> usize {
        let drawn = self.drawn.values();
        drawn.filter(|drawn| drawn.has_changes(cx)).count()
    }

    pub(super) fn stop_editing(&mut self, cx: &mut App) {
        let drawn = self.drawn.values_mut();
        drawn.for_each(|drawn| drawn.stop_editing(cx));
    }

    pub(super) fn say(&mut self, entry: Entry) {
        let count = self.messages.len();
        self.messages.push(entry);
        self.list.splice(count..count, 1);
    }

    pub(super) fn finish(&mut self, finished: Finished) {
        self.tab = if finished.failed || self.sets.is_empty() {
            Tab::Messages
        } else {
            Tab::Results
        };
        self.finished = Some(finished);
    }

    pub(super) fn grid(&self) -> Option<&Entity<TableState<Grid>>> {
        self.drawn.get(&self.shown).map(|drawn| &drawn.grid)
    }

    pub(super) fn filter(&mut self) -> Option<&mut Filter> {
        self.drawn
            .get_mut(&self.shown)
            .map(|drawn| &mut drawn.filter)
    }

    pub(super) fn filter_field(&self) -> Option<Entity<InputState>> {
        let drawn = self.drawn.get(&self.shown)?;
        Some(drawn.filter.field.clone())
    }

    /// How the result `at` is drawn, once shown.
    pub(super) fn drawn(&mut self, at: usize) -> Option<&mut Drawn> {
        self.drawn.get_mut(&at)
    }

    /// The shown result, or the part of it that its filter leaves.
    pub(super) fn part(&self, cx: &App) -> Option<Part> {
        Some(self.grid()?.read(cx).delegate().part())
    }

    /// The rows that the shown result's grid shows, to share with the
    /// assistant.
    pub(super) fn sample(&self, cx: &App) -> Option<Sample> {
        Some(self.grid()?.read(cx).delegate().sample())
    }

    /// Tells what the shown result's filter leaves, and how it is sorted, from
    /// what was before.
    pub(super) fn filtering(&self) -> Option<usize> {
        Some(self.drawn.get(&self.shown)?.filter.changes)
    }

    /// The same as it is seen, with the changes to its rows.
    pub(super) fn seen(&self, cx: &App) -> Option<Part> {
        Some(self.grid()?.read(cx).delegate().seen())
    }

    pub(super) fn rows(&self) -> usize {
        self.sets.iter().map(|set| set.total).sum()
    }
}

/// The most characters of a value a cell draws: a 100 MB value must not
/// reach the text layout.
const CELL_CHARS: usize = 300;
/// Rows that size the columns, and the widths they can take, in characters.
const SIZING_ROWS: usize = 50;
const COLUMN_CHARS: (usize, usize) = (4, 60);

/// `value` on one line, cut to what a cell can show.
pub(super) fn preview(value: &str) -> String {
    let mut chars = value.chars();
    let mut text: String = (chars.by_ref().take(CELL_CHARS))
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if chars.next().is_some() {
        text.push('…');
    }
    text
}

/// The grid's rows and columns. The kit counts both as they are seen; what is
/// theirs (values, types, changes) goes by the result's. [`Grid::row`] and
/// [`Grid::data_column`] go from one to the other, and [`Grid::find`] and
/// [`Grid::view_column`] back.
pub(super) struct Grid {
    pub(super) set: Arc<ResultSet>,
    /// The row number's and then the result's, in its order.
    columns: Vec<Column>,
    /// The result's columns in the order they are seen, after the row's number.
    order: Vec<usize>,
    /// Whether the cells being drawn are the header's.
    in_header: bool,
    /// What the filter leaves; `None`: every row.
    left: Option<Left>,
    sort: Option<Sort>,
    /// Every row as `sort` has them, once found out.
    sorted: Option<Arc<Vec<usize>>>,
    /// What both leave, in the order it is seen; `None`: the result's own.
    rows: Option<Arc<Vec<usize>>>,
    /// While its rows can be changed.
    pub(super) edits: Option<Edits>,
    view: WeakEntity<DatabaseView>,
}

/// A row of a result, or a cell of it, as it was painted: what a press there
/// is for, whatever the grid has in that place by then.
#[derive(Clone)]
struct Painted {
    set: Weak<ResultSet>,
    row: Row,
    /// The result's; `None` is the row's number.
    column: Option<usize>,
}

/// What a cell shows.
enum Shown<'a> {
    Value(Option<&'a str>),
    /// Of a new row: the server gives the column its default.
    Default,
}

impl Grid {
    fn new(set: Arc<ResultSet>, view: WeakEntity<DatabaseView>, window: &Window) -> Self {
        let rem = window.rem_size();
        // A monospaced character is about 0.6 of its size, plus the padding.
        let width = |chars: usize| {
            ui::code_rems(12.).to_pixels(rem) * (chars as f32 * 0.62) + rems(1.).to_pixels(rem)
        };
        let column = |key: String, name: SharedString, chars: usize| {
            Column::new(key, name).width(width(chars)).p_0()
        };
        let digits = set.rows.len().to_string().len();
        let mut columns = vec![
            column("#".into(), "#".into(), digits.max(2))
                .fixed_left()
                .movable(false)
                .resizable(false)
                .selectable(false),
        ];
        columns.extend(set.columns.iter().enumerate().map(|(at, name)| {
            let values = set.rows.iter().take(SIZING_ROWS);
            let chars = values
                .map(|row| {
                    row[at]
                        .as_deref()
                        .map_or(4, |v| v.chars().take(100).count())
                })
                // Its header also has an arrow when it is sorted.
                .chain([name.chars().count() + 3])
                .max();
            let (least, most) = COLUMN_CHARS;
            let chars = chars.unwrap_or_default().clamp(least, most);
            let column = column(at.to_string(), preview(name).into(), chars);
            if set.is_number(at) {
                column.text_right()
            } else {
                column
            }
        }));
        Self {
            order: (0..set.columns.len()).collect(),
            set,
            columns,
            in_header: false,
            left: None,
            sort: None,
            sorted: None,
            rows: None,
            edits: None,
            view,
        }
    }

    /// What isn't written yet stays, whatever the filter looks for.
    pub(super) fn leave(&mut self, left: Option<Left>) {
        self.left = left;
        if let (Some(left), Some(edits)) = (&mut self.left, &self.edits) {
            let all: BTreeSet<usize> = left.rows.iter().copied().chain(edits.changed()).collect();
            left.rows = Arc::new(all.into_iter().collect());
        }
        self.arrange();
    }

    /// The result's column that the grid has at `column`; `None` for the row's
    /// number.
    pub(super) fn data_column(&self, column: usize) -> Option<usize> {
        self.order.get(column.checked_sub(1)?).copied()
    }

    /// Where the grid has the result's `column`.
    pub(super) fn view_column(&self, column: usize) -> Option<usize> {
        Some(self.order.iter().position(|at| *at == column)? + 1)
    }

    fn painted(&self, row: Row, column: Option<usize>) -> Painted {
        Painted {
            set: Arc::downgrade(&self.set),
            row,
            column,
        }
    }

    fn is_of(&self, set: &Weak<ResultSet>) -> bool {
        Arc::as_ptr(&self.set) == set.as_ptr()
    }

    /// Where the grid has now what was painted, if it still does.
    fn place(&self, painted: &Painted) -> Option<(usize, usize)> {
        if !self.is_of(&painted.set) {
            return None;
        }
        let column = match painted.column {
            Some(column) => self.view_column(column)?,
            None => 0,
        };
        Some((self.find(painted.row)?, column))
    }

    /// The result's rows that are shown.
    fn shown(&self) -> usize {
        (self.rows.as_ref()).map_or(self.set.rows.len(), |rows| rows.len())
    }

    fn added(&self) -> impl Iterator<Item = Row> {
        self.edits.iter().flat_map(|edits| edits.changes.added())
    }

    /// Those and the new ones.
    pub(super) fn count(&self) -> usize {
        self.shown() + self.added().count()
    }

    /// The grid's row `at`: the new ones go last.
    pub(super) fn row(&self, at: usize) -> Option<Row> {
        let shown = self.shown();
        if at >= shown {
            return self.added().nth(at - shown);
        }
        Some(Row::Shown(match &self.rows {
            Some(rows) => *rows.get(at)?,
            None => at,
        }))
    }

    /// Where the grid has `row`.
    pub(super) fn find(&self, row: Row) -> Option<usize> {
        match (row, &self.rows) {
            (Row::Shown(at), Some(rows)) => rows.iter().position(|row| *row == at),
            (Row::Shown(at), None) => Some(at),
            (Row::Added(_), _) => {
                let at = self.added().position(|added| added == row)?;
                Some(self.shown() + at)
            }
        }
    }

    /// What a cell shows, by the result's column.
    fn cell_of(&self, row: Row, column: usize) -> Option<Shown<'_>> {
        let given = (self.edits.as_ref()).and_then(|edits| edits.changes.value(row, column));
        if let Some(value) = given {
            return Some(Shown::Value(value));
        }
        match row {
            Row::Shown(at) => Some(Shown::Value(self.set.rows.get(at)?.get(column)?.as_deref())),
            Row::Added(_) => Some(Shown::Default),
        }
    }

    /// The value a cell shows; `None` also for a default.
    pub(super) fn current(&self, row: Row, column: usize) -> Option<&str> {
        match self.cell_of(row, column)? {
            Shown::Value(value) => value,
            Shown::Default => None,
        }
    }

    pub(super) fn part(&self) -> Part {
        Part {
            set: self.set.clone(),
            rows: self.rows.clone(),
            filtered: self.left.is_some(),
            columns: self.order.clone(),
            changes: None,
        }
    }

    /// What a chart of it is of: what the grid shows, whatever its order.
    pub(super) fn charted(&self) -> Part {
        let edits = self.edits.as_ref().map(|edits| &edits.changes);
        Part {
            set: self.set.clone(),
            rows: self.left.as_ref().map(|left| left.rows.clone()),
            filtered: self.left.is_some(),
            columns: (0..self.set.columns.len()).collect(),
            changes: edits.filter(|changes| !changes.is_empty()).cloned(),
        }
    }

    fn sample(&self) -> Sample {
        let shown = agent::Shown {
            count: self.count(),
            total: self.set.total,
            filtered: self.left.is_some(),
            unwritten: (self.edits.as_ref()).is_some_and(|edits| !edits.changes.is_empty()),
        };
        let names = self.order.iter().map(|at| self.set.columns[*at].clone());
        agent::share_rows(&names.collect::<Vec<_>>(), shown, |row, at| {
            self.current(self.row(row)?, self.order[at])
        })
    }

    pub(super) fn seen(&self) -> Part {
        let changes = self.edits.as_ref().map(|edits| edits.changes.clone());
        Part {
            changes: changes.filter(|changes| !changes.is_empty()),
            ..self.part()
        }
    }

    /// A row as text to paste, while the grid has it.
    fn line(&self, painted: &Painted) -> Option<String> {
        self.place(painted)?;
        let mut line = ResultSet::default();
        let value = |at: &usize| self.current(painted.row, *at).map(str::to_owned);
        line.push(self.order.iter().map(value).collect());
        Some(line.tsv(0..1, false))
    }

    /// A cell of `column`, whose text ends where its numbers do.
    fn cell(&self, column: usize) -> Div {
        let numbers = (self.data_column(column)).is_none_or(|at| self.set.is_number(at));
        cell().when(numbers, |cell| cell.justify_end())
    }

    /// The whole value of a cell, by the result's column.
    fn text(&self, row: Row, column: usize) -> Option<&str> {
        Some(match self.cell_of(row, column)? {
            Shown::Value(value) => value.unwrap_or("NULL"),
            Shown::Default => "",
        })
    }

    /// The same of the grid's cell; `None` for the row's number.
    pub(super) fn value(&self, row: usize, column: usize) -> Option<&str> {
        self.text(self.row(row)?, self.data_column(column)?)
    }

    fn export(&self, format: Format, window: &mut Window, cx: &mut App) {
        let part = self.seen();
        let _ = (self.view).update(cx, |view, cx| view.export(part, format, window, cx));
    }

    fn copy(&self, painted: &Painted, cx: &mut App) {
        let here = self.place(painted).and(painted.column);
        if let Some(value) = here.and_then(|column| self.text(painted.row, column)) {
            cx.write_to_clipboard(ClipboardItem::new_string(value.to_owned()));
        }
    }
}

fn cell() -> Div {
    div()
        .size_full()
        .flex()
        .items_center()
        .px_2()
        .font_family(ui::mono())
        .text_size(ui::code_rems(12.))
}

impl TableDelegate for Grid {
    fn columns_count(&self, _: &App) -> usize {
        self.columns.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.count()
    }

    fn column(&self, column: usize, _: &App) -> Column {
        let at = self.data_column(column).map_or(0, |at| at + 1);
        self.columns[at].clone()
    }

    /// The kit keeps the row's number, which is fixed, out of it.
    fn move_column(
        &mut self,
        from: usize,
        to: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) {
        if let (Some(from), Some(to)) = (from.checked_sub(1), to.checked_sub(1)) {
            let column = self.order.remove(from);
            self.order.insert(to, column);
        }
    }

    fn render_th(
        &mut self,
        column: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        self.in_header = true;
        // The kit leaves room after it for its own sort icon, in its own color:
        // the header's goes over it, up to the column's edge, which clips it.
        let ground = div()
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .right(rems(-1.))
            .bg(ui::popover_bg());
        let from = self.data_column(column);
        let locked = self.edits.as_ref().and_then(|edits| {
            let to = edits.editable.columns.get(from?)?;
            (!to.editable).then(|| read_only(to, &edits.editable.table))
        });
        let name = self.column(column, cx).name;
        self.cell(column)
            .id(("database-column", column))
            .debug_selector(move || format!("database-header-{column}"))
            .relative()
            .text_color(ui::muted())
            .child(ground)
            .when_some(locked, |cell, why| {
                cell.italic()
                    .tooltip(move |window, cx| ui::tooltip(why.clone()).build(window, cx))
            })
            .child(div().relative().truncate().child(name.clone()))
            .when_some(from, |cell, from| self.sortable(cell, from, &name))
    }

    fn render_td(
        &mut self,
        row: usize,
        column: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        self.in_header = false;
        let Some(at) = self.row(row) else {
            return div().into_any_element();
        };
        let state = cx.weak_entity();
        let from = self.data_column(column);
        let painted = self.painted(at, from);
        let select = cx.listener({
            let painted = painted.clone();
            move |table, _: &MouseDownEvent, _, cx| {
                if let Some((row, column)) = table.delegate().place(&painted) {
                    table.set_selected_cell(row, column, cx);
                }
            }
        });
        let click = clicked(state.clone(), painted.clone());
        let Some(from) = from else {
            let mark = self.edits.as_ref().and_then(|edits| mark(edits, at));
            let number = match at {
                Row::Shown(place) => (place + 1).to_string(),
                Row::Added(_) => String::new(),
            };
            let cell = self
                .cell(column)
                .text_color(ui::muted())
                .id(("database-row", row))
                .debug_selector(move || format!("database-row-{row}"))
                .map(|cell| match mark {
                    Some((icon, tone)) => cell.child(Icon::new(icon).xsmall().text_color(tone)),
                    None => cell.child(number),
                })
                .on_click(click);
            if self.edits.is_none() {
                return cell.into_any_element();
            }
            return cell
                .on_mouse_down(MouseButton::Right, select)
                .context_menu(move |menu, _, cx| row_menu(menu, &state, &painted, cx))
                .into_any_element();
        };
        if let Some((_, _, input)) = (self.edits.as_ref())
            .and_then(|edits| edits.open.as_ref())
            .filter(|(open, column, _)| (*open, *column) == (at, from))
        {
            return self
                .cell(column)
                .debug_selector(|| "database-cell-input".into())
                .bg(ui::well())
                .border_1()
                .border_color(ui::accent())
                // The table would take the keyboard back.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(Input::new(input).appearance(false).xsmall().p_0())
                .into_any_element();
        }
        let shown = self.cell_of(at, from).unwrap_or(Shown::Value(None));
        let look = self.edits.as_ref().map(|edits| {
            let wrong = |(row, column): (Row, Option<usize>)| {
                row == at && column.is_none_or(|column| column == from)
            };
            (
                edits.changes.is_deleted(at),
                edits.changes.value(at, from).is_some(),
                edits.wrong.is_some_and(wrong),
                edits
                    .editable
                    .columns
                    .get(from)
                    .is_some_and(|c| !c.editable),
            )
        });
        let (deleted, changed, wrong, locked) = look.unwrap_or_default();
        let (text, none) = match shown {
            Shown::Value(Some(value)) => (preview(value), false),
            Shown::Value(None) => ("NULL".into(), true),
            Shown::Default if locked => (t("by the server").into(), true),
            Shown::Default => (t("default").into(), true),
        };
        self.cell(column)
            .id(("database-cell", row * self.columns.len() + column))
            .debug_selector(move || format!("database-cell-{row}-{column}"))
            .text_color(if none || locked || deleted {
                ui::muted()
            } else {
                ui::fg()
            })
            .when(none, |cell| cell.italic())
            .when(changed, |cell| {
                cell.bg(ui::accent().opacity(0.14))
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .when(deleted, |cell| {
                cell.bg(ui::danger().opacity(0.08)).line_through()
            })
            .when(wrong, |cell| cell.border_1().border_color(ui::danger()))
            .child(div().truncate().child(text))
            .on_click(click)
            .on_mouse_down(MouseButton::Right, select)
            .context_menu(move |menu, _, cx| {
                let menu = cell_menu(menu, state.clone(), &painted);
                row_menu(menu, &state, &painted, cx)
            })
            .into_any_element()
    }

    /// The kit draws it after each row's last column, the header's too, whose
    /// own color isn't the app's.
    fn render_last_empty_col(
        &mut self,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div()
            .h_full()
            .min_w_3()
            .flex_1()
            .when(self.in_header, |rest| rest.bg(ui::popover_bg()))
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(left) = &self.left else {
            return hint(t("No rows."));
        };
        let view = self.view.clone();
        let text = t("No rows contain “{text}”").replace("{text}", &preview(&left.text));
        hint(text)
            .debug_selector(|| "database-no-matches".into())
            .flex_col()
            .gap_2()
            .child(
                Button::new("database-no-matches-clear")
                    .debug_selector(|| "database-no-matches-clear".into())
                    .outline()
                    .xsmall()
                    .label(t("Clear"))
                    .on_click(move |_, window, cx| {
                        let _ = view.update(cx, |view, cx| {
                            view.clear_filter(&ClearFilter, window, cx);
                        });
                    }),
            )
    }

    fn cell_label(&self, row: usize, column: usize, _: &App) -> Option<SharedString> {
        self.value(row, column).map(|value| preview(value).into())
    }
}

type Menu = gpui_kit::component::menu::PopupMenu;

/// A click selects the cell, and another on the same one opens it. In place of
/// the kit's own, which go by the place.
fn clicked(
    state: WeakEntity<TableState<Grid>>,
    painted: Painted,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) {
    move |event, window, cx| {
        cx.stop_propagation();
        let opens = state.update(cx, |table, cx| {
            let place = table.delegate().place(&painted)?;
            let again = event.click_count() == 2 && table.selected_cell() == Some(place);
            table.set_selected_cell(place.0, place.1, cx);
            again.then(|| table.delegate().view.clone())
        });
        if let (Ok(Some(view)), Some(column)) = (opens, painted.column) {
            let _ = view.update(cx, |view, cx| {
                if view.has(&painted, cx) {
                    view.open_cell(painted.row, column, None, window, cx);
                }
            });
        }
    }
}

fn cell_menu(menu: Menu, state: WeakEntity<TableState<Grid>>, painted: &Painted) -> Menu {
    let item = |label: &'static str, act: fn(&Grid, &Painted, &mut Window, &mut App)| {
        let (state, painted) = (state.clone(), painted.clone());
        PopupMenuItem::new(t(label)).on_click(move |_, window, cx| {
            if let Some(state) = state.upgrade() {
                // The entity can't be read while `act` changes the app.
                let grid = state.read(cx).delegate();
                let grid = Grid {
                    set: grid.set.clone(),
                    columns: Vec::new(),
                    order: grid.order.clone(),
                    in_header: false,
                    left: grid.left.clone(),
                    sort: grid.sort,
                    sorted: grid.sorted.clone(),
                    rows: grid.rows.clone(),
                    edits: grid.edits.clone(),
                    view: grid.view.clone(),
                };
                act(&grid, &painted, window, cx);
            }
        })
    };
    menu.item(item("Copy value", |grid, painted, _, cx| {
        grid.copy(painted, cx)
    }))
    .item(item("Copy row", |grid, painted, _, cx| {
        if let Some(text) = grid.line(painted) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }))
    .item(item("Copy all with headers", |grid, _, _, cx| {
        let part = grid.seen();
        let _ = grid.view.update(cx, |view, cx| view.copy_all(part, cx));
    }))
    .separator()
    .item(item("Export CSV…", |grid, _, window, cx| {
        grid.export(Format::Csv, window, cx);
    }))
    .item(item("Export Excel…", |grid, _, window, cx| {
        grid.export(Format::Excel, window, cx);
    }))
}

/// What a menu adds while the rows can be changed, for a cell or only for its
/// row.
fn row_menu(menu: Menu, state: &WeakEntity<TableState<Grid>>, painted: &Painted, cx: &App) -> Menu {
    type Act = Box<dyn Fn(&mut DatabaseView, &mut Window, &mut Context<DatabaseView>)>;
    let Some(state) = state.upgrade() else {
        return menu;
    };
    let grid = state.read(cx).delegate();
    let (Some(edits), Some(_)) = (&grid.edits, grid.place(painted)) else {
        return menu;
    };
    let (row, column) = (painted.row, painted.column);
    let view = &grid.view;
    let item = |label: &'static str, act: Act| {
        let (view, painted) = (view.clone(), painted.clone());
        PopupMenuItem::new(t(label)).on_click(move |_, window, cx| {
            let _ = view.update(cx, |view, cx| {
                if view.has(&painted, cx) {
                    act(view, window, cx);
                }
            });
        })
    };
    let deleted = edits.changes.is_deleted(row);
    let menu = match column {
        None => menu,
        Some(column) => {
            let to = edits.editable.columns.get(column);
            let fixed = deleted || to.is_none_or(|to| !to.editable);
            let same = edits.changes.value(row, column).is_none();
            let edit: Act = Box::new(move |this, window, cx| {
                this.edit_in_dialog(row, column, window, cx);
            });
            let null: Act = Box::new(move |this, window, cx| {
                this.nullify(row, column, window, cx);
            });
            let undo: Act = Box::new(move |this, _, cx| this.undo_cell(row, column, cx));
            menu.separator()
                .item(item("Edit the value…", edit).disabled(fixed))
                .item(item("Set NULL", null).disabled(fixed || to.is_some_and(|to| !to.nullable)))
                .item(item("Undo this cell", undo).disabled(same))
                .separator()
        }
    };
    let turn: Act = Box::new(move |this, window, cx| this.turn_row(row, window, cx));
    let undo: Act = Box::new(move |this, _, cx| this.undo_row(row, cx));
    menu.item(item("Delete the row", turn).disabled(deleted))
        .item(item("Undo this row", undo).disabled(!edits.is_changed(row)))
}

/// A sentence in the middle of an empty area.
pub(super) fn hint(text: impl Into<SharedString>) -> Div {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .text_sm()
        .text_color(ui::muted())
        .child(text.into())
}

/// `Msg 208, Level 16, State 1, Line 5`; `None` for the driver's own words.
pub(super) fn heading(message: &driver::Message) -> Option<String> {
    if message.number == 0 {
        return None;
    }
    let mut text = t("Msg {number}, Level {level}, State {state}")
        .replace("{number}", &message.number.to_string())
        .replace("{level}", &message.severity.to_string())
        .replace("{state}", &message.state.to_string());
    if let Some(procedure) = &message.procedure {
        text += &t(", Procedure {procedure}").replace("{procedure}", procedure);
    }
    if let Some(line) = message.line {
        text += &t(", Line {line}").replace("{line}", &(line + 1).to_string());
    }
    Some(text)
}

pub(super) fn affected(rows: u64) -> String {
    t(if rows == 1 {
        "{count} row affected"
    } else {
        "{count} rows affected"
    })
    .replace("{count}", &rows.to_string())
}

pub(super) fn rows_label(rows: usize) -> String {
    t(if rows == 1 {
        "{count} row"
    } else {
        "{count} rows"
    })
    .replace("{count}", &rows.to_string())
}

impl DatabaseView {
    pub(super) fn add_result(
        &mut self,
        id: usize,
        set: ResultSet,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(query) = self.query_by_id(id) else {
            return;
        };
        query.results.sets.push(Arc::new(set));
        let source = query.results.batch.clone();
        query.results.sources.push(source);
        if query.results.sets.len() == 1 {
            // It is the plan that was asked for.
            if query.run.as_ref().is_none_or(|run| run.plans.is_none()) {
                query.results.tab = Tab::Results;
            }
            self.show_result(id, 0, window, cx);
        }
    }

    pub(super) fn show_result(
        &mut self,
        id: usize,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.weak_entity();
        let Some(query) = self.query_by_id(id) else {
            return;
        };
        let Some(set) = query.results.sets.get(at).cloned() else {
            return;
        };
        query.results.shown = at;
        let charted = query.results.charted.remove(&at);
        query.results.drawn.entry(at).or_insert_with(|| {
            let chart = Charting::new(charted, &set, cx);
            let grid = Grid::new(set, view, window);
            let grid = cx.new(|cx| {
                TableState::new(grid, window, cx)
                    .cell_selectable(true)
                    .row_header(false)
                    .row_selectable(false)
                    .col_selectable(false)
            });
            let filter = Filter::new(id, at, window, cx);
            let events = cx.subscribe(&grid, |_, grid, event, cx| {
                if let TableEvent::MoveColumn(from, to) = event {
                    follow_column(&grid, *from, *to, cx);
                }
            });
            Drawn {
                grid,
                filter,
                chart,
                sorting: None,
                replacing: None,
                mode: Mode::Off,
                typing: None,
                _events: events,
            }
        });
        cx.notify();
    }

    /// Whether the shown grid still has what was painted.
    fn has(&self, painted: &Painted, cx: &App) -> bool {
        let grid = self.query().results.grid();
        grid.is_some_and(|grid| grid.read(cx).delegate().place(painted).is_some())
    }

    fn copy_cell(&mut self, _: &CopyCell, _: &mut Window, cx: &mut Context<Self>) {
        let Some(grid) = self.query().results.grid().cloned() else {
            return;
        };
        grid.update(cx, |grid, cx| {
            let Some((row, column)) = grid.selected_cell() else {
                return;
            };
            let grid = grid.delegate();
            if let Some(row) = grid.row(row) {
                grid.copy(&grid.painted(row, grid.data_column(column)), cx);
            }
        });
    }

    pub(super) fn render_results(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let query = self.query();
        let results = &query.results;
        // In the place of the grid.
        let chart = results.charting();
        let grid = results.tab == Tab::Results && chart.is_none();
        let view = cx.weak_entity();
        let tabs = ui::segmented(
            "database-results-tabs",
            &[t("Results"), t("Messages"), t("Plan")],
            TABS.iter().position(|tab| *tab == results.tab),
            move |at, _, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.query_mut().results.tab = TABS[*at];
                    cx.notify();
                });
            },
        );
        let body = match results.tab {
            Tab::Results if let Some(chart) = chart => self.render_chart(chart, window, cx),
            Tab::Results => match results.grid() {
                Some(grid) => div()
                    .size_full()
                    .key_context(GRID)
                    .on_action(cx.listener(Self::copy_cell))
                    .on_action(cx.listener(Self::find_rows))
                    .on_action(cx.listener(Self::edit_cell))
                    .on_action(cx.listener(Self::set_null))
                    .on_action(cx.listener(Self::delete_selected))
                    .on_action(cx.listener(Self::cancel_cell))
                    .map(|grid| {
                        let go = |down, right| {
                            move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                                this.keep_and_move(down, right, window, cx);
                            }
                        };
                        let (down, up) = (go(1, 0), go(-1, 0));
                        let (next, previous) = (go(0, 1), go(0, -1));
                        grid.on_action(cx.listener(move |t, _: &KeepAndDown, w, cx| down(t, w, cx)))
                            .on_action(cx.listener(move |t, _: &KeepAndUp, w, cx| up(t, w, cx)))
                            .on_action(cx.listener(move |t, _: &KeepAndNext, w, cx| next(t, w, cx)))
                            .on_action(
                                cx.listener(move |t, _: &KeepAndPrevious, w, cx| {
                                    previous(t, w, cx)
                                }),
                            )
                    })
                    .on_action(cx.listener(|this, _: &KeepAndLeft, window, cx| {
                        this.keep_or_stay(-1, window, cx);
                    }))
                    .on_action(cx.listener(|this, _: &KeepAndRight, window, cx| {
                        this.keep_or_stay(1, window, cx);
                    }))
                    .on_key_down(cx.listener(Self::type_over))
                    .relative()
                    .child(DataTable::new(grid).xsmall().bordered(false))
                    .children(self.take_composed_text(cx))
                    .into_any_element(),
                None if query.is_running() => hint(t("Waiting for results…")).into_any_element(),
                None if results.finished.is_some() => {
                    hint(t("The script returned no rows.")).into_any_element()
                }
                None => hint(t("Run a script to see its results here.")).into_any_element(),
            },
            Tab::Messages => list(
                results.list.clone(),
                cx.processor(|this, at: usize, _, cx| this.render_message(at, cx)),
            )
            .size_full()
            .into_any_element(),
            Tab::Plan => self.render_plan(cx),
        };
        v_flex()
            .debug_selector(|| "database-results".into())
            .size_full()
            .min_h_0()
            .child(
                h_flex()
                    .flex_none()
                    .px_3()
                    .py_1()
                    .gap_2()
                    .map(|bar| match self.is_results_tight() {
                        // In two lines: the buttons never fall out of it.
                        true => bar.flex_wrap(),
                        false => bar.overflow_hidden(),
                    })
                    .child(tabs)
                    .when(results.tab == Tab::Results, |d| {
                        d.children(self.render_view_switch(cx))
                            .children(self.render_picker(cx))
                    })
                    .when(results.tab == Tab::Plan, |d| {
                        d.children(self.render_plan_kind())
                    })
                    .child(div().flex_1())
                    .when(results.tab == Tab::Results, |d| {
                        d.children(self.render_filter(cx))
                    })
                    .children(self.render_status(cx))
                    .children(self.render_share_with_assistant(cx))
                    .when(results.tab == Tab::Plan, |d| {
                        d.children(self.render_plan_actions(cx))
                    })
                    .children(self.render_picture_buttons(cx))
                    .when(grid, |d| {
                        d.child(self.render_edit_toggle(cx))
                            .child(self.render_share(cx))
                    }),
            )
            .when(grid, |d| d.children(self.render_edit_bar(cx)))
            .child(match results.tab {
                // Only its diagram is in a well.
                Tab::Plan => div().flex_1().min_h_0().child(body),
                _ => div().flex_1().min_h_0().px_3().pb_2().child(
                    div()
                        .size_full()
                        .rounded_lg()
                        .overflow_hidden()
                        .bg(ui::well())
                        .child(body),
                ),
            })
    }

    /// Which result of several, and what of it is missing.
    fn render_picker(&self, cx: &mut Context<Self>) -> Option<Div> {
        let id = self.query().id;
        let results = &self.query().results;
        let set = results.sets.get(results.shown)?;
        let label = |at: usize, rows: usize| {
            t("Result {at} of {count}")
                .replace("{at}", &(at + 1).to_string())
                .replace("{count}", &results.sets.len().to_string())
                + " · "
                + &rows_label(rows)
        };
        let several = (results.sets.len() > 1).then(|| {
            let choices: Vec<_> = (results.sets.iter().enumerate())
                .map(|(at, set)| label(at, set.total))
                .collect();
            let (shown, view) = (results.shown, cx.weak_entity());
            Button::new("database-result-picker")
                .ghost()
                .xsmall()
                .label(label(shown, set.total))
                .dropdown_caret(true)
                .dropdown_menu(move |menu, _, _| {
                    let menu = menu.scrollable(true).max_h(px(320.));
                    choices.iter().enumerate().fold(menu, |menu, (at, label)| {
                        let view = view.clone();
                        menu.item(
                            PopupMenuItem::new(label.clone())
                                .checked(at == shown)
                                .on_click(move |_, window, cx| {
                                    let _ = view.update(cx, |this, cx| {
                                        this.show_result(id, at, window, cx);
                                    });
                                }),
                        )
                    })
                })
        });
        // The chart says it itself.
        let cut = (set.truncated() && results.charting().is_none()).then(|| {
            let text = t("Showing the first {shown} of {total} rows")
                .replace("{shown}", &set.rows.len().to_string())
                .replace("{total}", &set.total.to_string());
            div()
                .truncate()
                .text_xs()
                .text_color(ui::warning())
                .child(text)
        });
        Some(h_flex().min_w_0().gap_2().children(several).children(cut))
    }

    fn render_message(&mut self, at: usize, cx: &mut Context<Self>) -> AnyElement {
        match self.query().results.messages.get(at) {
            None => div().into_any_element(),
            Some(entry) => Self::render_entry("database-message", at, entry, cx),
        }
    }

    pub(super) fn render_entry(
        name: &'static str,
        at: usize,
        entry: &Entry,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row = div()
            .id((name, at))
            .w_full()
            .px_2()
            .py_1()
            .rounded_md()
            .font_family(ui::mono())
            .text_size(ui::code_rems(12.));
        match entry {
            Entry::Affected(rows) => row
                .text_color(ui::muted())
                .child(affected(*rows))
                .into_any_element(),
            Entry::Said(message) => {
                let line = message.line.filter(|_| message.error);
                row.text_color(if message.error {
                    ui::danger()
                } else {
                    ui::fg()
                })
                .children(heading(message).filter(|_| message.error))
                .child(div().child(SharedString::from(message.text.clone())))
                .when_some(line, |row, line| {
                    row.debug_selector(move || format!("{name}-{at}"))
                        .cursor_pointer()
                        .hover(|row| row.bg(ui::surface_hover()))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.go_to_line(line, window, cx);
                        }))
                })
                .into_any_element()
            }
        }
    }

    /// While the assistant is open: what is shown, the result or the messages,
    /// is only read by it once shared.
    fn render_share_with_assistant(&self, cx: &mut Context<Self>) -> Option<Button> {
        let agent = self.agent.as_ref()?.read(cx);
        if !agent.is_shown() {
            return None;
        }
        let query = self.query();
        let [rows, said] = agent.can_read((cx.entity_id(), query.id), query);
        let (what, shared) = match query.results.tab {
            Tab::Results => (Shared::Result, rows?),
            Tab::Messages => (Shared::Messages, said?),
            // It has its own button, which asks first.
            Tab::Plan => return None,
        };
        let tip = t(match (what, shared) {
            (_, true) => "The assistant can read this. Click to stop sharing it.",
            (Shared::Result, _) => {
                "Let the assistant read these rows, which go to your model's provider"
            }
            (Shared::Messages, _) => {
                "Let the assistant read these messages, which go to your model's provider"
            }
        });
        let button = Button::new("database-share")
            .debug_selector(|| "database-share".into())
            .ghost()
            .xsmall()
            .icon(Icon::new(IconName::Bot))
            .selected(shared)
            .tooltip(tip)
            .map(|button| match self.is_results_tight() {
                true => button,
                false => button.label(t(if shared { "Shared" } else { "Share it" })),
            })
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(ViewEvent::Share(what))));
        Some(button)
    }

    /// How the last run went, when it isn't just fine, and the ends of an open
    /// transaction. The bar under the query has the rest.
    fn render_status(&self, cx: &mut Context<Self>) -> Option<Div> {
        let query = self.query();
        let results = &query.results;
        let last = results.finished.as_ref().filter(|_| query.run.is_none());
        let said = last.and_then(|last| Some((last, outcome(last, results, cx)?)));
        if said.is_none() && !query.open_transaction {
            return None;
        }
        let bar = h_flex()
            .debug_selector(|| "database-status".into())
            .flex_none()
            .gap_2()
            .text_xs()
            .text_color(ui::muted())
            .children(said.map(|(finished, text)| {
                let (icon, tone) = if finished.cancelled {
                    (IconName::Ban, ui::warning())
                } else if finished.failed {
                    (IconName::CircleAlert, ui::danger())
                } else {
                    (IconName::CircleCheck, ui::success())
                };
                let selector = format!("database-outcome: {text}");
                h_flex()
                    .debug_selector(move || selector)
                    .gap_2()
                    .child(Icon::new(icon).xsmall().text_color(tone))
                    .child(text)
            }))
            .when(query.open_transaction, |bar| {
                bar.children(self.render_transaction_ends(cx))
            });
        Some(bar)
    }

    /// Keep what the open transaction did, or undo it.
    fn render_transaction_ends(&self, cx: &mut Context<Self>) -> [Button; 2] {
        let ready = self.query().is_ready();
        [
            (
                true,
                "database-commit",
                IconName::Check,
                "Commit changes",
                "Keep the changes of the transaction (COMMIT)",
            ),
            (
                false,
                "database-rollback",
                IconName::Undo2,
                "Undo changes",
                "Undo everything the transaction did (ROLLBACK)",
            ),
        ]
        .map(|(commit, id, icon, label, tip)| {
            Button::new(id)
                .debug_selector(move || id.into())
                .outline()
                .xsmall()
                .icon(Icon::new(icon))
                .tooltip(t(tip))
                .disabled(!ready)
                .map(|button| match self.is_results_tight() {
                    true => button,
                    false => button.label(t(label)),
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.end_transaction(commit, window, cx);
                }))
        })
    }
}

/// "0.04 s"
pub(super) fn seconds(ms: u64) -> String {
    if ms < 60_000 {
        format!("{:.2} s", ms as f64 / 1000.)
    } else {
        ui::format_duration(ms)
    }
}

/// "Finished with errors · 1 of 3 rows"; `None` when all the rows are there
/// and nothing went wrong.
fn outcome(finished: &Finished, results: &Results, cx: &App) -> Option<String> {
    let left = results.part(cx).filter(|_| results.tab == Tab::Results);
    let left = left.filter(|part| part.filtered);
    let left = left.and_then(|part| Some((part.rows?.len(), part.set.rows.len())));
    let left = left.map(|(left, all)| {
        t("{shown} of {count} rows")
            .replace("{shown}", &left.to_string())
            .replace("{count}", &all.to_string())
    });
    let ended = if finished.cancelled {
        Some(t("Cancelled"))
    } else if finished.failed {
        Some(t("Finished with errors"))
    } else {
        // The plan's own says it.
        let quiet = results.tab == Tab::Plan || !results.sets.is_empty();
        (!quiet).then(|| t("Finished"))
    };
    let parts: Vec<_> = [ended.map(str::to_owned), left]
        .into_iter()
        .flatten()
        .collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}
