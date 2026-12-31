//! What a run answered: the grid of each result and the messages, under a
//! header that says how it went and shares it.

use std::collections::HashMap;
use std::sync::Arc;

use gentle_core::sql::results::ResultSet;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableState};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::driver::{self, Finished};
use super::export::{Format, Part};
use super::filter::{ClearFilter, Filter, Left};
use super::view::{CopyCell, DatabaseView, GRID};
use crate::shared::i18n::t;
use crate::shared::ui;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tab {
    Results,
    Messages,
}

const TABS: [Tab; 2] = [Tab::Results, Tab::Messages];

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
    /// How each of `sets` that was shown is drawn, by its place.
    drawn: HashMap<usize, Drawn>,
    pub(super) messages: Vec<Entry>,
    list: ListState,
    pub(super) finished: Option<Finished>,
}

/// Kept while another result shows.
pub(super) struct Drawn {
    pub(super) grid: Entity<TableState<Grid>>,
    pub(super) filter: Filter,
}

impl Results {
    pub(super) fn new() -> Self {
        Self {
            tab: Tab::Results,
            sets: Vec::new(),
            shown: 0,
            drawn: HashMap::new(),
            messages: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, px(200.)),
            finished: None,
        }
    }

    /// A new run starts; the tab stays until it has something to show.
    pub(super) fn clear(&mut self) {
        *self = Self {
            tab: self.tab,
            ..Self::new()
        };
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

/// The grid's rows. Its first column is the row's number, so the result's
/// column `n` is the grid's `n + 1`.
pub(super) struct Grid {
    set: Arc<ResultSet>,
    columns: Vec<Column>,
    /// Whether the cells being drawn are the header's.
    in_header: bool,
    /// What the filter leaves; `None`: every row.
    left: Option<Left>,
    view: WeakEntity<DatabaseView>,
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
                // Its header also has the kit's room for a sort icon.
                .chain([name.chars().count() + 1])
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
            set,
            columns,
            in_header: false,
            left: None,
            view,
        }
    }

    pub(super) fn leave(&mut self, left: Option<Left>) {
        self.left = left;
    }

    /// The place in the result of the grid's `row`.
    fn place(&self, row: usize) -> Option<usize> {
        match &self.left {
            Some(left) => left.rows.get(row).copied(),
            None => Some(row),
        }
    }

    pub(super) fn part(&self) -> Part {
        Part {
            set: self.set.clone(),
            rows: self.left.as_ref().map(|left| left.rows.clone()),
        }
    }

    /// A cell of `column`, whose text ends where its numbers do.
    fn cell(&self, column: usize) -> Div {
        let numbers = column == 0 || self.set.is_number(column - 1);
        cell().when(numbers, |cell| cell.justify_end())
    }

    /// The whole value of the grid's cell; `None` for the row's number.
    pub(super) fn value(&self, row: usize, column: usize) -> Option<&str> {
        let row = self.set.rows.get(self.place(row)?)?;
        let value = row.get(column.checked_sub(1)?)?;
        Some(value.as_deref().unwrap_or("NULL"))
    }

    fn export(&self, format: Format, window: &mut Window, cx: &mut App) {
        let part = self.part();
        let _ = (self.view).update(cx, |view, cx| view.export(part, format, window, cx));
    }

    pub(super) fn copy(&self, row: usize, column: usize, cx: &mut App) {
        if let Some(value) = self.value(row, column) {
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
        (self.left.as_ref()).map_or(self.set.rows.len(), |left| left.rows.len())
    }

    fn column(&self, column: usize, _: &App) -> Column {
        self.columns[column].clone()
    }

    fn render_th(
        &mut self,
        column: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        self.in_header = true;
        // The kit leaves room after it for a sort icon, in its own color: the
        // header's goes over it, up to the column's edge, which clips it.
        let ground = div()
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .right(rems(-1.))
            .bg(ui::popover_bg());
        self.cell(column)
            .relative()
            .text_color(ui::muted())
            .child(ground)
            .child(
                div()
                    .relative()
                    .truncate()
                    .child(self.columns[column].name.clone()),
            )
    }

    fn render_td(
        &mut self,
        row: usize,
        column: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        self.in_header = false;
        let Some(place) = self.place(row) else {
            return div().into_any_element();
        };
        let Some(at) = column.checked_sub(1) else {
            let number = self
                .cell(column)
                .text_color(ui::muted())
                .child((place + 1).to_string());
            return number.into_any_element();
        };
        let value = self.set.rows[place][at].as_deref();
        let state = cx.weak_entity();
        self.cell(column)
            .id(("database-cell", row * self.columns.len() + column))
            .debug_selector(move || format!("database-cell-{row}-{column}"))
            .text_color(if value.is_some() {
                ui::fg()
            } else {
                ui::muted()
            })
            .when(value.is_none(), |cell| cell.italic())
            .child(div().truncate().child(value.map_or("NULL".into(), preview)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |table, _, _, cx| table.set_selected_cell(row, column, cx)),
            )
            .context_menu(move |menu, _, _| cell_menu(menu, state.clone(), row, column))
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

fn cell_menu(menu: Menu, state: WeakEntity<TableState<Grid>>, row: usize, column: usize) -> Menu {
    let item = |label: &'static str, act: fn(&Grid, usize, usize, &mut Window, &mut App)| {
        let state = state.clone();
        PopupMenuItem::new(t(label)).on_click(move |_, window, cx| {
            if let Some(state) = state.upgrade() {
                // The entity can't be read while `act` changes the app.
                let grid = state.read(cx).delegate();
                let grid = Grid {
                    set: grid.set.clone(),
                    columns: Vec::new(),
                    in_header: false,
                    left: grid.left.clone(),
                    view: grid.view.clone(),
                };
                act(&grid, row, column, window, cx);
            }
        })
    };
    menu.item(item("Copy value", |grid, row, column, _, cx| {
        grid.copy(row, column, cx)
    }))
    .item(item("Copy row", |grid, row, _, _, cx| {
        let row = grid.place(row).unwrap_or(usize::MAX);
        let text = grid.set.tsv(row..row.saturating_add(1), false);
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }))
    .item(item("Copy all with headers", |grid, _, _, _, cx| {
        let part = grid.part();
        let _ = grid.view.update(cx, |view, cx| view.copy_all(part, cx));
    }))
    .separator()
    .item(item("Export CSV…", |grid, _, _, window, cx| {
        grid.export(Format::Csv, window, cx);
    }))
    .item(item("Export Excel…", |grid, _, _, window, cx| {
        grid.export(Format::Excel, window, cx);
    }))
}

/// A sentence in the middle of an empty area.
fn hint(text: impl Into<SharedString>) -> Div {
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
        if query.results.sets.len() == 1 {
            query.results.tab = Tab::Results;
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
        query.results.drawn.entry(at).or_insert_with(|| {
            let grid = Grid::new(set, view, window);
            let grid = cx.new(|cx| {
                TableState::new(grid, window, cx)
                    .cell_selectable(true)
                    .row_header(false)
                    .row_selectable(false)
                    .col_selectable(false)
                    .col_movable(false)
            });
            let filter = Filter::new(id, at, window, cx);
            Drawn { grid, filter }
        });
        cx.notify();
    }

    fn copy_cell(&mut self, _: &CopyCell, _: &mut Window, cx: &mut Context<Self>) {
        let Some(grid) = self.query().results.grid().cloned() else {
            return;
        };
        grid.update(cx, |grid, cx| {
            if let Some((row, column)) = grid.selected_cell() {
                grid.delegate().copy(row, column, cx);
            }
        });
    }

    pub(super) fn render_results(&self, cx: &mut Context<Self>) -> Div {
        let query = self.query();
        let results = &query.results;
        let view = cx.weak_entity();
        let tabs = ui::segmented(
            "database-results-tabs",
            &[t("Results"), t("Messages")],
            TABS.iter().position(|tab| *tab == results.tab),
            move |at, _, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.query_mut().results.tab = TABS[*at];
                    cx.notify();
                });
            },
        );
        let body = match results.tab {
            Tab::Results => match results.grid() {
                Some(grid) => div()
                    .size_full()
                    .key_context(GRID)
                    .on_action(cx.listener(Self::copy_cell))
                    .on_action(cx.listener(Self::find_rows))
                    .child(DataTable::new(grid).xsmall().bordered(false))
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
        };
        v_flex()
            .size_full()
            .min_h_0()
            .child(
                h_flex()
                    .flex_none()
                    .px_3()
                    .py_1()
                    .gap_2()
                    .map(|bar| match self.is_tight() {
                        // In two lines: the buttons never fall out of it.
                        true => bar.flex_wrap(),
                        false => bar.overflow_hidden(),
                    })
                    .child(tabs)
                    .when(results.tab == Tab::Results, |d| {
                        d.children(self.render_picker(cx))
                    })
                    .child(div().flex_1())
                    .when(results.tab == Tab::Results, |d| {
                        d.children(self.render_filter(cx))
                    })
                    .child(self.render_status(cx))
                    .when(results.tab == Tab::Results, |d| {
                        d.child(self.render_share(cx))
                    }),
            )
            .child(
                div().flex_1().min_h_0().px_3().pb_2().child(
                    div()
                        .size_full()
                        .rounded_lg()
                        .overflow_hidden()
                        .bg(ui::well())
                        .child(body),
                ),
            )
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
        let cut = set.truncated().then(|| {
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
        let row = div()
            .id(("database-message", at))
            .w_full()
            .px_2()
            .py_1()
            .rounded_md()
            .font_family(ui::mono())
            .text_size(ui::code_rems(12.));
        match self.query().results.messages.get(at) {
            None => row.into_any_element(),
            Some(Entry::Affected(rows)) => row
                .text_color(ui::muted())
                .child(affected(*rows))
                .into_any_element(),
            Some(Entry::Said(message)) => {
                let line = message.line.filter(|_| message.error);
                row.text_color(if message.error {
                    ui::danger()
                } else {
                    ui::fg()
                })
                .children(heading(message).filter(|_| message.error))
                .child(div().child(SharedString::from(message.text.clone())))
                .when_some(line, |row, line| {
                    row.debug_selector(move || format!("database-message-{at}"))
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

    /// How the last run went, or goes.
    fn render_status(&self, cx: &App) -> Div {
        let query = self.query();
        let results = &query.results;
        let bar = h_flex()
            .debug_selector(|| "database-status".into())
            .flex_none()
            .gap_2()
            .text_xs()
            .text_color(ui::muted());
        let bar = if let Some(run) = &query.run {
            let seconds = run.started.elapsed().as_secs() * 1000;
            bar.child(Spinner::new().xsmall())
                .child(t(if run.stopping {
                    "Stopping…"
                } else {
                    "Running…"
                }))
                .child(ui::format_duration(seconds))
                .child(ui::each_second())
        } else if let Some(finished) = &results.finished {
            let (icon, tone) = if finished.cancelled {
                (IconName::Ban, ui::warning())
            } else if finished.failed {
                (IconName::CircleAlert, ui::danger())
            } else {
                (IconName::CircleCheck, ui::success())
            };
            bar.child(Icon::new(icon).xsmall().text_color(tone)).child({
                let text = outcome(finished, results, cx);
                div().debug_selector(|| text.clone()).child(text)
            })
        } else {
            bar
        };
        bar.when(query.open_transaction, |bar| {
            let what = t("COMMIT to keep the changes or ROLLBACK to undo them");
            bar.child(
                ui::chip(t("Open transaction"), ui::warning())
                    .id("database-open-transaction")
                    .debug_selector(|| "database-open-transaction".into())
                    .flex_none()
                    .tooltip(move |window, cx| ui::tooltip(what).build(window, cx)),
            )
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

/// "10 rows · 0.04 s"
pub(super) fn outcome(finished: &Finished, results: &Results, cx: &App) -> String {
    let left = results.part(cx).filter(|_| results.tab == Tab::Results);
    let left = left.and_then(|part| Some((part.rows?.len(), part.set.rows.len())));
    let rows = match left {
        Some((left, all)) => Some(
            t("{shown} of {count} rows")
                .replace("{shown}", &left.to_string())
                .replace("{count}", &all.to_string()),
        ),
        None => (!results.sets.is_empty()).then(|| rows_label(results.rows())),
    };
    let ended = if finished.cancelled {
        Some(t("Cancelled"))
    } else if finished.failed {
        Some(t("Finished with errors"))
    } else {
        rows.is_none().then(|| t("Finished"))
    };
    let elapsed = seconds(finished.elapsed.as_millis() as u64);
    let parts = [ended.map(str::to_owned), rows, Some(elapsed)];
    parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}
