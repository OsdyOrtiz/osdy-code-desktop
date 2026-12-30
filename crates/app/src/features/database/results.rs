//! What a run answered: the grid of each result, the messages and the status
//! line.

use std::sync::Arc;

use gentle_core::sql::results::ResultSet;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableState};
use gpui_kit::component::{Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::driver::{self, Finished};
use super::view::{CopyCell, DatabaseView, GRID};
use crate::shared::i18n::{self, t};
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
    pub(super) grid: Option<Entity<TableState<Grid>>>,
    pub(super) messages: Vec<Entry>,
    list: ListState,
    pub(super) finished: Option<Finished>,
}

impl Results {
    pub(super) fn new() -> Self {
        Self {
            tab: Tab::Results,
            sets: Vec::new(),
            shown: 0,
            grid: None,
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

    fn rows(&self) -> usize {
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
                .chain([name.chars().count()])
                .max();
            let (least, most) = COLUMN_CHARS;
            let chars = chars.unwrap_or_default().clamp(least, most);
            column(at.to_string(), preview(name).into(), chars)
        }));
        Self {
            set,
            columns,
            in_header: false,
            view,
        }
    }

    /// The whole value of the grid's cell; `None` for the row's number.
    pub(super) fn value(&self, row: usize, column: usize) -> Option<&str> {
        let value = self.set.rows.get(row)?.get(column.checked_sub(1)?)?;
        Some(value.as_deref().unwrap_or("NULL"))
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
        self.set.rows.len()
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
        cell()
            .bg(ui::popover_bg())
            .text_color(ui::muted())
            .child(div().truncate().child(self.columns[column].name.clone()))
    }

    fn render_td(
        &mut self,
        row: usize,
        column: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        self.in_header = false;
        let Some(at) = column.checked_sub(1) else {
            let number = cell().text_color(ui::faint()).child((row + 1).to_string());
            return number.into_any_element();
        };
        let value = self.set.rows[row][at].as_deref();
        let state = cx.weak_entity();
        cell()
            .id(("database-cell", row * self.columns.len() + column))
            .debug_selector(move || format!("database-cell-{row}-{column}"))
            .text_color(if value.is_some() {
                ui::fg()
            } else {
                ui::faint()
            })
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
        hint(t("No rows."))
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
        let text = grid.set.tsv(row..row + 1, false);
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }))
    .item(item("Copy all with headers", |grid, _, _, _, cx| {
        let set = grid.set.clone();
        let text = cx.background_spawn(async move { set.tsv(0..set.rows.len(), true) });
        cx.spawn(async move |cx| {
            let text = text.await;
            cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(text)));
        })
        .detach();
    }))
    .separator()
    .item(item("Export CSV…", |grid, _, _, window, cx| {
        let set = grid.set.clone();
        let _ = (grid.view).update(cx, |view, cx| view.export_csv(set, window, cx));
    }))
}

/// A sentence in the middle of an empty area.
fn hint(text: &'static str) -> Div {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .text_sm()
        .text_color(ui::muted())
        .child(text)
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

fn rows_label(rows: usize) -> String {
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
        set: ResultSet,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.results.sets.push(Arc::new(set));
        if self.results.sets.len() == 1 {
            self.results.tab = Tab::Results;
            self.show_result(0, window, cx);
        }
    }

    pub(super) fn show_result(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(set) = self.results.sets.get(at).cloned() else {
            return;
        };
        let grid = Grid::new(set, cx.weak_entity(), window);
        self.results.shown = at;
        self.results.grid = Some(cx.new(|cx| {
            TableState::new(grid, window, cx)
                .cell_selectable(true)
                .row_header(false)
                .row_selectable(false)
                .col_selectable(false)
                .col_movable(false)
        }));
        cx.notify();
    }

    fn copy_cell(&mut self, _: &CopyCell, _: &mut Window, cx: &mut Context<Self>) {
        let Some(grid) = self.results.grid.clone() else {
            return;
        };
        grid.update(cx, |grid, cx| {
            if let Some((row, column)) = grid.selected_cell() {
                grid.delegate().copy(row, column, cx);
            }
        });
    }

    /// UTF-8 with its mark: Excel reads accents wrong without it.
    pub(super) fn export_csv(
        &mut self,
        set: Arc<ResultSet>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let picked = cx.prompt_for_new_path(&self.folder(), Some("results.csv"));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = picked.await else {
                return;
            };
            let (path, written) = cx
                .background_executor()
                .spawn(async move {
                    let written = std::fs::write(&path, format!("\u{feff}{}", set.csv()));
                    (path.display().to_string(), written)
                })
                .await;
            let _ = this.update_in(cx, |_, window, cx| {
                let note = match written {
                    Ok(()) => Notification::success(
                        i18n::Message::with("Saved {path}", [("{path}", path)]).render(),
                    ),
                    Err(error) => Notification::warning(
                        i18n::Message::with(
                            "Couldn't save {path}: {error}",
                            [("{path}", path), ("{error}", error.to_string())],
                        )
                        .render(),
                    ),
                };
                window.push_notification(note, cx);
            });
        })
        .detach();
    }

    pub(super) fn render_results(&self, cx: &mut Context<Self>) -> Div {
        let results = &self.results;
        let view = cx.weak_entity();
        let tabs = ui::segmented(
            "database-results-tabs",
            &[t("Results"), t("Messages")],
            TABS.iter().position(|tab| *tab == results.tab),
            move |at, _, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.results.tab = TABS[*at];
                    cx.notify();
                });
            },
        );
        let body = match results.tab {
            Tab::Results => match &results.grid {
                Some(grid) => div()
                    .size_full()
                    .key_context(GRID)
                    .on_action(cx.listener(Self::copy_cell))
                    .child(DataTable::new(grid).xsmall().bordered(false))
                    .into_any_element(),
                None if self.run.is_some() => hint(t("Waiting for results…")).into_any_element(),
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
                    .overflow_hidden()
                    .child(tabs)
                    .when(results.tab == Tab::Results, |d| {
                        d.children(self.render_picker(cx))
                    }),
            )
            .child(div().flex_1().min_h_0().px_2().child(body))
            .child(self.render_status())
    }

    /// Which result of several, and what of it is missing.
    fn render_picker(&self, cx: &mut Context<Self>) -> Option<Div> {
        let results = &self.results;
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
                                        this.show_result(at, window, cx);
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
        match self.results.messages.get(at) {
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

    fn render_status(&self) -> Div {
        let results = &self.results;
        let bar = h_flex()
            .flex_none()
            .px_3()
            .py_1()
            .gap_3()
            .overflow_hidden()
            .text_xs()
            .text_color(ui::muted());
        let bar = if let Some(run) = &self.run {
            let seconds = run.started.elapsed().as_secs() * 1000;
            bar.child(
                h_flex()
                    .gap_1p5()
                    .child(Spinner::new().xsmall())
                    .child(t(if run.stopping {
                        "Stopping…"
                    } else {
                        "Running…"
                    }))
                    .child(ui::each_second()),
            )
            .child(ui::format_duration(seconds))
        } else if let Some(finished) = &results.finished {
            let (icon, tone, text) = if finished.cancelled {
                (IconName::Ban, ui::warning(), "Cancelled")
            } else if finished.failed {
                (IconName::CircleAlert, ui::danger(), "Finished with errors")
            } else {
                (IconName::CircleCheck, ui::success(), "Finished")
            };
            bar.child(
                h_flex()
                    .gap_1p5()
                    .text_color(tone)
                    .child(Icon::new(icon).xsmall())
                    .child(t(text)),
            )
            .child(ui::format_duration(finished.elapsed.as_millis() as u64))
        } else {
            bar
        };
        bar.when(!results.sets.is_empty(), |bar| {
            bar.child(rows_label(results.rows()))
        })
        .when(self.has_open_transaction(), |bar| {
            let what = t("COMMIT to keep the changes or ROLLBACK to undo them");
            bar.child(
                div()
                    .id("database-open-transaction")
                    .debug_selector(|| "database-open-transaction".into())
                    .flex_none()
                    .text_color(ui::warning())
                    .child(t("Open transaction"))
                    .tooltip(move |window, cx| ui::tooltip(what).build(window, cx)),
            )
        })
        .child(div().flex_1())
        .when_some(self.link.session(), |bar, session| {
            bar.child(div().truncate().child(session.database.clone()))
        })
    }
}
