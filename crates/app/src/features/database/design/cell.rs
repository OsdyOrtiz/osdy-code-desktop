//! What happens in a cell of a design: typing in it, the types it offers, and
//! the columns that go and come.

use gentle_core::sql::design::{Added, Alias, Declared, types, valid_type};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;

use super::super::edits::Tone;
use super::super::view::DatabaseView;
use super::{Locks, TableDesign, stopped, words};
use crate::shared::i18n::t;

actions!(
    database_design,
    [
        CellUp,
        CellDown,
        CellLeft,
        CellRight,
        OpenCell,
        KeepCell,
        NextCell,
        PreviousCell,
        LeaveCell,
        NextType,
        PreviousType
    ]
);

pub(super) const CONTEXT: &str = "GentleDatabaseDesign";

pub(in super::super) fn bind_keys(cx: &mut App) {
    let grid = Some(CONTEXT);
    // The field has the keyboard, and its own meaning for some of these.
    let cell = Some("GentleDatabaseDesign > Input");
    cx.bind_keys([
        KeyBinding::new("up", CellUp, grid),
        KeyBinding::new("down", CellDown, grid),
        KeyBinding::new("left", CellLeft, grid),
        KeyBinding::new("right", CellRight, grid),
        KeyBinding::new("enter", OpenCell, grid),
        KeyBinding::new("enter", KeepCell, cell),
        KeyBinding::new("tab", NextCell, cell),
        KeyBinding::new("shift-tab", PreviousCell, cell),
        KeyBinding::new("escape", LeaveCell, cell),
        KeyBinding::new("up", PreviousType, cell),
        KeyBinding::new("down", NextType, cell),
    ]);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Line {
    Table,
    Column(usize),
    /// By the number `Changes::add` gave it.
    Added(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Field {
    Name,
    Type,
    Null,
    Default,
}

const FIELDS: [Field; 4] = [Field::Name, Field::Type, Field::Null, Field::Default];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Cell {
    pub(super) line: Line,
    pub(super) field: Field,
}

pub(super) struct Typing {
    pub(super) cell: Cell,
    pub(super) input: Entity<InputState>,
    /// Something was typed.
    pub(super) touched: bool,
    /// The offered type the arrows are on.
    pub(super) offered: Option<usize>,
    _events: Subscription,
}

/// The types to pick from for what is typed: the usual ones and the
/// database's own.
pub(super) fn offers(typed: &str, aliases: &[Alias]) -> Vec<String> {
    let typed = typed.trim().to_lowercase();
    let usual = types().iter().map(|kind| (*kind).to_owned());
    let own = aliases
        .iter()
        .map(|alias| format!("{}.{}", alias.schema, alias.name));
    let mut found: Vec<_> = usual
        .chain(own)
        .filter(|kind| kind.to_lowercase().contains(&typed))
        .collect();
    found.sort_by_key(|kind| !kind.to_lowercase().starts_with(&typed));
    found
}

impl TableDesign {
    pub(super) fn lines(&self) -> Vec<Line> {
        let columns = self
            .design
            .iter()
            .flat_map(|design| 0..design.columns.len());
        let added = self.changes.added().map(|(at, _)| Line::Added(at));
        columns.map(Line::Column).chain(added).collect()
    }

    fn added(&self, at: usize) -> Option<&Added> {
        let mut added = self.changes.added();
        added
            .find(|(other, _)| *other == at)
            .map(|(_, column)| column)
    }

    /// What a line is called in what is said of it.
    pub(super) fn name_of(&self, line: Line) -> String {
        let name = self.text(Cell {
            line,
            field: Field::Name,
        });
        match name.trim() {
            "" => t("the new column").into(),
            _ => name,
        }
    }

    pub(super) fn is_dropped(&self, line: Line) -> bool {
        match line {
            Line::Column(at) => self.changes.edit(at).is_some_and(|edit| edit.dropped),
            _ => false,
        }
    }

    /// The text of a cell with its changes; `Null` has none.
    pub(super) fn text(&self, cell: Cell) -> String {
        if let (Field::Type, Some((typed, _))) = (cell.field, self.bad.get(&cell.line)) {
            return typed.clone();
        }
        match cell.line {
            Line::Table => (self.changes.table_name())
                .unwrap_or(&self.table)
                .to_owned(),
            Line::Column(at) => {
                let edit = self.changes.edit(at);
                let changed = match cell.field {
                    Field::Name => edit.and_then(|edit| edit.name.clone()),
                    Field::Type => edit.and_then(|edit| Some(edit.declared.as_ref()?.text.clone())),
                    Field::Default => edit
                        .and_then(|edit| edit.default.clone())
                        .map(Option::unwrap_or_default),
                    Field::Null => None,
                };
                changed.unwrap_or_else(|| self.before(cell))
            }
            Line::Added(at) => {
                let Some(column) = self.added(at) else {
                    return String::new();
                };
                match cell.field {
                    Field::Name => column.name.clone(),
                    Field::Type => column.declared.text.clone(),
                    Field::Default => column.default.clone().unwrap_or_default(),
                    Field::Null => String::new(),
                }
            }
        }
    }

    /// What the server has in a cell.
    pub(super) fn before(&self, cell: Cell) -> String {
        let (Some(design), Line::Column(at)) = (&self.design, cell.line) else {
            return match cell.line {
                Line::Table => self.table.clone(),
                _ => String::new(),
            };
        };
        let Some(column) = design.columns.get(at) else {
            return String::new();
        };
        match cell.field {
            Field::Name => column.name.clone(),
            Field::Type => column.declared.text.clone(),
            Field::Null => t(if column.nullable { "NULL" } else { "NOT NULL" }).into(),
            Field::Default => {
                let default = column.default.as_ref();
                default
                    .and_then(|default| default.definition.clone())
                    .unwrap_or_default()
            }
        }
    }

    pub(super) fn is_nullable(&self, line: Line) -> bool {
        match line {
            Line::Table => false,
            Line::Column(at) => {
                let edit = self.changes.edit(at).and_then(|edit| edit.nullable);
                let was = || Some(self.design.as_ref()?.columns.get(at)?.nullable);
                edit.or_else(was).unwrap_or_default()
            }
            Line::Added(at) => self.added(at).is_some_and(|column| column.nullable),
        }
    }

    /// Whether a cell has a change: an added column is one whole.
    pub(super) fn is_cell_changed(&self, cell: Cell) -> bool {
        if cell.field == Field::Type && self.bad.contains_key(&cell.line) {
            return true;
        }
        match cell.line {
            Line::Table => self.changes.table_name().is_some(),
            Line::Added(_) => false,
            Line::Column(at) => self.changes.edit(at).is_some_and(|edit| match cell.field {
                Field::Name => edit.name.is_some(),
                Field::Type => edit.declared.is_some(),
                Field::Null => edit.nullable.is_some(),
                Field::Default => edit.default.is_some(),
            }),
        }
    }

    fn locks(&self, line: Line) -> Option<&Locks> {
        match line {
            Line::Column(at) => self.locks.get(at),
            _ => None,
        }
    }

    /// Why a cell can't be changed.
    pub(super) fn lock(&self, cell: Cell) -> Option<String> {
        let lock = match (cell.line, cell.field) {
            (Line::Table, _) => self.table_lock.as_ref(),
            (line, field) => self.locks(line).and_then(|locks| {
                let lock = match field {
                    Field::Name => &locks.name,
                    Field::Type => &locks.kind,
                    Field::Null => &locks.null,
                    Field::Default => &locks.default,
                };
                lock.as_ref()
            }),
        };
        lock.map(words::warning)
    }

    /// Why a column can't be dropped. What depends on it may be going too.
    pub(super) fn drop_lock(&self, line: Line) -> Option<String> {
        self.locks(line)?.drop.as_ref()?;
        let (Line::Column(column), Some(design)) = (line, &self.design) else {
            return None;
        };
        let lock = stopped(design, |changes| {
            let columns = 0..design.columns.len();
            for at in columns.filter(|at| *at == column || self.is_dropped(Line::Column(*at))) {
                changes.drop_column(design, at);
            }
        });
        lock.as_ref().map(words::warning)
    }

    pub(super) fn point_at(&mut self, text: String, cell: Cell) {
        self.say(text, Tone::Bad);
        self.wrong = Some(cell);
        self.go_to(cell);
    }

    fn go_to(&mut self, cell: Cell) {
        self.cursor = Some(cell);
        if let Some(at) = self.lines().iter().position(|line| *line == cell.line) {
            self.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
        }
    }

    /// The last change was undone or replaced: nothing of it stays said.
    fn changed(&mut self) {
        self.note = None;
        self.wrong = None;
    }

    /// Take what was typed in a cell.
    fn keep(&mut self, cell: Cell, typed: &str) {
        let Some(design) = self.design.clone() else {
            return;
        };
        self.changed();
        let (line, text) = (cell.line, typed.trim());
        if cell.field == Field::Type {
            match valid_type(text, &design.aliases) {
                Ok(declared) => {
                    self.bad.remove(&line);
                    self.set_type(line, declared);
                }
                Err(why) => {
                    self.bad.insert(line, (text.to_owned(), why));
                    let text = words::bad_type(&self.name_of(line), why);
                    self.say(text, Tone::Bad);
                }
            }
            return;
        }
        let default = || (!text.is_empty()).then(|| text.to_owned());
        match (line, cell.field) {
            (Line::Table, _) => self.changes.rename_table(&design, text),
            (Line::Column(at), Field::Name) => self.changes.rename(&design, at, text),
            (Line::Column(at), _) => self.changes.set_default(&design, at, default()),
            (Line::Added(at), field) => {
                if let Some(column) = self.changes.added_mut(at) {
                    match field {
                        Field::Name => column.name = text.to_owned(),
                        _ => column.default = default(),
                    }
                }
            }
        }
    }

    fn set_type(&mut self, line: Line, declared: Declared) {
        let Some(design) = self.design.clone() else {
            return;
        };
        match line {
            Line::Table => {}
            Line::Column(at) => self.changes.set_type(&design, at, declared),
            Line::Added(at) => {
                if let Some(column) = self.changes.added_mut(at) {
                    column.declared = declared;
                }
            }
        }
    }

    /// The types offered to the open cell.
    pub(super) fn offered(&self, cx: &App) -> Vec<String> {
        let (Some(typing), Some(design)) = (&self.typing, &self.design) else {
            return Vec::new();
        };
        if typing.cell.field != Field::Type {
            return Vec::new();
        }
        // Until something is typed, all of them.
        let typed = match typing.touched {
            true => typing.input.read(cx).value(),
            false => SharedString::default(),
        };
        offers(&typed, &design.aliases)
    }
}

impl DatabaseView {
    /// Let a cell be typed in, or turn its `NULL`; or say why not.
    pub(super) fn open_design_cell(
        &mut self,
        cell: Cell,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_design_cell(true, window, cx);
        let Some(design) = self.design_mut() else {
            return;
        };
        design.go_to(cell);
        cx.notify();
        if design.is_dropped(cell.line) || !design.can_change() {
            return;
        }
        if let Some(why) = design.lock(cell) {
            return design.say(why, Tone::Quiet);
        }
        if cell.field == Field::Null {
            return self.turn_null(cell.line, cx);
        }
        let text = design.text(cell);
        let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
        let events = cx.subscribe_in(
            &input,
            window,
            |this, input, event: &InputEvent, window, cx| {
                // The one before may still say that it lost the keyboard.
                let typing = this.design_mut().and_then(|design| design.typing.as_mut());
                let Some(typing) = typing.filter(|typing| typing.input == *input) else {
                    return;
                };
                match event {
                    InputEvent::Change => {
                        (typing.touched, typing.offered) = (true, None);
                        cx.notify();
                    }
                    InputEvent::Blur => this.leave_design_cell(true, window, cx),
                    _ => {}
                }
            },
        );
        input.update(cx, |input, cx| {
            input.set_selected_range(0..input.text().len(), cx);
            input.focus(window, cx);
        });
        if let Some(design) = self.design_mut() {
            design.typing = Some(Typing {
                cell,
                input,
                touched: false,
                offered: None,
                _events: events,
            });
        }
    }

    fn turn_null(&mut self, line: Line, cx: &mut Context<Self>) {
        let Some(tab) = self.design_mut() else {
            return;
        };
        tab.changed();
        let nullable = !tab.is_nullable(line);
        match (line, tab.design.clone()) {
            (Line::Column(at), Some(design)) => tab.changes.set_nullable(&design, at, nullable),
            (Line::Added(at), _) => {
                if let Some(column) = tab.changes.added_mut(at) {
                    column.nullable = nullable;
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// What was typed is the cell's from now on, if `keep`.
    pub(super) fn leave_design_cell(
        &mut self,
        keep: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(design) = self.design_mut() else {
            return;
        };
        let Some(typing) = design.typing.take() else {
            return;
        };
        if typing.input.focus_handle(cx).is_focused(window) {
            design.focus.focus(window, cx);
        }
        if keep && typing.touched {
            let typed = typing.input.read(cx).value();
            design.keep(typing.cell, &typed);
        }
        cx.notify();
    }

    /// Take the offered type the arrows are on, or what was typed.
    fn keep_design_cell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let offered = self.design().and_then(|design| {
            let at = design.typing.as_ref()?.offered?;
            design.offered(cx).into_iter().nth(at)
        });
        match offered {
            Some(kind) => self.choose_type(&kind, window, cx),
            None => self.leave_design_cell(true, window, cx),
        }
    }

    pub(super) fn choose_type(&mut self, kind: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(design) = self.design_mut() else {
            return;
        };
        let Some(cell) = design.typing.as_ref().map(|typing| typing.cell) else {
            return;
        };
        design.keep(cell, kind);
        self.leave_design_cell(false, window, cx);
    }

    fn move_in_types(&mut self, down: bool, cx: &mut Context<Self>) {
        let count = self.design().map_or(0, |design| design.offered(cx).len());
        let typing = self.design_mut().and_then(|design| design.typing.as_mut());
        let Some(typing) = typing.filter(|_| count > 0) else {
            return;
        };
        typing.offered = Some(match (typing.offered, down) {
            (None, true) => 0,
            (None, false) => count - 1,
            (Some(at), true) => (at + 1) % count,
            (Some(at), false) => (at + count - 1) % count,
        });
        cx.notify();
    }

    /// Move the keyboard's cell; whether there was somewhere to go.
    fn move_in_design(&mut self, down: isize, right: isize, cx: &mut Context<Self>) -> bool {
        let Some(design) = self.design_mut() else {
            return false;
        };
        let lines = design.lines();
        let now = design.cursor.and_then(|cell| {
            let row = lines.iter().position(|line| *line == cell.line)?;
            let field = FIELDS.iter().position(|field| *field == cell.field)?;
            Some(row * FIELDS.len() + field)
        });
        let to = match now {
            None => Some(0),
            Some(now) => now.checked_add_signed(down * FIELDS.len() as isize + right),
        };
        let Some(to) = to.filter(|to| *to < lines.len() * FIELDS.len()) else {
            return false;
        };
        design.go_to(Cell {
            line: lines[to / FIELDS.len()],
            field: FIELDS[to % FIELDS.len()],
        });
        cx.notify();
        true
    }

    /// Keep what was typed and open the next cell to type in.
    fn keep_and_open(&mut self, right: isize, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_design_cell(window, cx);
        while self.move_in_design(0, right, cx) {
            let Some(design) = self.design() else {
                return;
            };
            let Some(cell) = design.cursor else {
                return;
            };
            // Going by must not turn it, nor stop where nothing can be typed.
            let typed = cell.field != Field::Null && !design.is_dropped(cell.line);
            if typed && design.lock(cell).is_none() {
                // What was wrong with the last one is still said.
                let note = self.design_mut().and_then(|design| design.note.take());
                self.open_design_cell(cell, window, cx);
                if let Some(design) = self.design_mut() {
                    design.note = note;
                }
                return;
            }
        }
    }

    /// Mark a column to be dropped or, when it already is, bring it back. An
    /// added one just goes.
    pub(super) fn drop_in_design(
        &mut self,
        line: Line,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_design_cell(false, window, cx);
        let Some(tab) = self.design_mut().filter(|design| design.can_change()) else {
            return;
        };
        if tab.is_dropped(line) {
            return self.undo_in_design(line, window, cx);
        }
        tab.changed();
        tab.bad.remove(&line);
        match (line, tab.design.clone()) {
            (Line::Column(at), Some(design)) => tab.changes.drop_column(&design, at),
            (Line::Added(at), _) => tab.changes.undo_added(at),
            _ => {}
        }
        cx.notify();
    }

    /// A line as the server has it.
    pub(super) fn undo_in_design(
        &mut self,
        line: Line,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_design_cell(false, window, cx);
        let Some(tab) = self.design_mut().filter(|design| design.can_change()) else {
            return;
        };
        tab.changed();
        tab.bad.remove(&line);
        match (line, tab.design.clone()) {
            (Line::Table, Some(design)) => tab.changes.rename_table(&design, &design.table),
            (Line::Column(at), _) => tab.changes.undo_column(at),
            (Line::Added(at), _) => tab.changes.undo_added(at),
            _ => {}
        }
        cx.notify();
    }

    /// A column at the end, with its name to type.
    pub(super) fn add_in_design(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_design_cell(true, window, cx);
        let Some(tab) = self.design_mut().filter(|design| design.can_change()) else {
            return;
        };
        let Ok(declared) = valid_type("nvarchar(50)", &[]) else {
            return;
        };
        let at = tab.changes.add(Added {
            name: String::new(),
            declared,
            nullable: true,
            default: None,
        });
        let cell = Cell {
            line: Line::Added(at),
            field: Field::Name,
        };
        self.open_design_cell(cell, window, cx);
    }

    /// The keyboard over the grid and in its cells.
    pub(super) fn design_keys(&self, grid: Div, cx: &mut Context<Self>) -> Div {
        grid.key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &CellUp, _, cx| {
                this.move_in_design(-1, 0, cx);
            }))
            .on_action(cx.listener(|this, _: &CellDown, _, cx| {
                this.move_in_design(1, 0, cx);
            }))
            .on_action(cx.listener(|this, _: &CellLeft, _, cx| {
                this.move_in_design(0, -1, cx);
            }))
            .on_action(cx.listener(|this, _: &CellRight, _, cx| {
                this.move_in_design(0, 1, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenCell, window, cx| {
                match this.design().and_then(|design| design.cursor) {
                    Some(cell) => this.open_design_cell(cell, window, cx),
                    None => cx.propagate(),
                }
            }))
            .on_action(cx.listener(|this, _: &KeepCell, window, cx| {
                this.keep_design_cell(window, cx);
            }))
            .on_action(cx.listener(|this, _: &NextCell, window, cx| {
                this.keep_and_open(1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousCell, window, cx| {
                this.keep_and_open(-1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &LeaveCell, window, cx| {
                this.leave_design_cell(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NextType, _, cx| this.move_in_types(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousType, _, cx| {
                this.move_in_types(false, cx);
            }))
    }
}
