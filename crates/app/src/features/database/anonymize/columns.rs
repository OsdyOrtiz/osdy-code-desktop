//! The second step: what is done with each column. Thousands of them go in a
//! virtual list; what is decided is in [`Choices`]. The examples are real
//! values, read from the run each time they are drawn.
//!
//! The check of a column is its decision: checked, it changes. A table's and
//! the header's are of all of theirs that the list shows.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use gentle_core::attachments::human_size;
use gentle_core::sql::anonymize::run::Run;
use gentle_core::sql::anonymize::script::Decision;
use gentle_core::sql::anonymize::{ColumnId, DataType, Example, Kind, Rule, Sample, example, told};
use gentle_core::sql::dump::structure::{Effect, NotCopied};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::results::preview;
use super::choices::{self, Choices, Offer, Tab, can_change, finding};
use super::kept::{File, Kept};
use super::parts::{self, button, grouped, line, title};
use super::work::Engine;
use super::{Anonymizer, words};
use crate::shared::i18n::t;
use crate::shared::ui;

const SEARCH: &str = "Filter by table, column or type";
/// The width of what is done with a column, and of what it seems.
const RULE: Rems = rems(232. / 16.);
const SEEMS: Rems = rems(168. / 16.);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Row {
    /// A table, with the listed columns of it that can be chosen.
    Table(usize, Rc<Vec<ColumnId>>),
    Column(ColumnId),
    Detail(ColumnId),
    Left(usize),
}

pub(super) struct Columns {
    pub(super) choices: Choices,
    types: Vec<Vec<String>>,
    pub(super) tab: Tab,
    /// The ones of the tab when it was opened: one that is decided stays in
    /// sight until then.
    listed: Vec<ColumnId>,
    /// The row the keyboard is at.
    cursor: Option<usize>,
    /// The list's own: a click in it leaves the arrows there.
    pub(super) focus: FocusHandle,
    pub(super) kept: Kept,
    open: Option<ColumnId>,
    offer: Option<Offer>,
    rows: Rc<Vec<Row>>,
    list: ListState,
    included: BTreeSet<String>,
    /// So that an example is always the same while the page is open.
    salt: u64,
    pub(super) search: Option<Entity<InputState>>,
    searched: String,
    fixed: Option<Entity<InputState>>,
    /// The bytes the lists may take and the free ones, once all is decided.
    room: Option<(u64, Option<u64>)>,
    whole: bool,
    _typed: Vec<Subscription>,
}

/// What could be wrong goes first: texts, then whole numbers as long as a
/// phone or an identity.
fn rank(run: &Run, id: ColumnId) -> u8 {
    let column = &run.tables()[id.table].columns[id.column];
    let long = |sample: &Sample| {
        let values = sample.values();
        let mut values = values.iter();
        values.any(|value| (7..=14).contains(&value.len()))
    };
    match column.data {
        DataType::Text(_) => 0,
        DataType::Integer(_) | DataType::Decimal { scale: 0, .. } if long(&column.sample) => 1,
        _ => 2,
    }
}

impl Columns {
    pub(super) fn new(run: &Run, file: File, cx: &mut Context<Anonymizer>) -> Self {
        let mut columns = Self {
            choices: Choices::new(run),
            types: run.types(),
            tab: Tab::All,
            listed: Vec::new(),
            cursor: None,
            focus: cx.focus_handle().tab_stop(true),
            kept: Kept::new(file),
            open: None,
            offer: None,
            rows: Rc::default(),
            list: ListState::new(0, ListAlignment::Top, px(400.)),
            included: BTreeSet::new(),
            salt: getrandom::u64().unwrap_or_default(),
            search: None,
            searched: String::new(),
            fixed: None,
            room: None,
            whole: false,
            _typed: Vec::new(),
        };
        columns.show(run, Tab::All);
        columns.use_saved(run);
        cx.notify();
        columns
    }

    /// What needs the window, and what goes with what was decided.
    pub(super) fn sync(
        &mut self,
        run: &mut Run,
        window: &mut Window,
        cx: &mut Context<Anonymizer>,
    ) {
        if self.search.is_none() {
            let search = cx.new(|cx| InputState::new(window, cx).placeholder(t(SEARCH)));
            let fixed = cx.new(|cx| InputState::new(window, cx));
            self._typed = vec![
                cx.subscribe(&search, |this, input, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let typed = input.read(cx).value().trim().to_lowercase();
                        this.with_columns(cx, |columns, run| {
                            columns.searched = typed;
                            columns.list_again(run);
                        });
                    }
                }),
                cx.subscribe(&fixed, |this, input, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let text = input.read(cx).value().to_string();
                        this.with_columns(cx, |columns, run| {
                            let open = columns.open.filter(|id| {
                                let shown = columns.choices.shown(run, *id);
                                matches!(shown, Some(Decision::Fixed(now)) if *now != text)
                            });
                            if let Some(id) = open {
                                columns.choices.decide(run, &[id], &Decision::Fixed(text));
                            }
                        });
                    }
                }),
            ];
            (self.search, self.fixed) = (Some(search), Some(fixed));
        }
        // The open one's text is in its field.
        if let (Some(id), Some(input)) = (self.open, &self.fixed)
            && let Some(Decision::Fixed(text)) = self.choices.shown(run, id)
            && input.read(cx).value() != *text
        {
            let text = text.clone();
            input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
        let whole = self.choices.is_whole(run);
        if whole != self.whole {
            self.whole = whole;
            self.room = None;
            if whole {
                self.choices.tell(run);
                self.room = run.lists_room();
            }
        }
    }

    pub(super) fn is_whole(&self, run: &Run) -> bool {
        self.choices.is_whole(run)
    }

    pub(super) fn tell(&self, run: &mut Run) {
        self.choices.tell(run);
    }

    /// Lists the ones of `tab` as they are now.
    pub(super) fn show(&mut self, run: &Run, tab: Tab) {
        self.tab = tab;
        let asked = self.choices.asked.iter().copied();
        self.listed = match tab {
            // With the ones that go with another.
            Tab::New => self.all_news().copied().collect(),
            tab => asked
                .filter(|id| self.choices.in_tab(run, tab, *id))
                .collect(),
        };
        if tab == Tab::Stay {
            let ranked = self.listed.iter().map(|id| (*id, rank(run, *id)));
            let mut ranked: Vec<_> = ranked.collect();
            let mut first = BTreeMap::new();
            for (id, rank) in &ranked {
                let first = first.entry(id.table).or_insert(*rank);
                *first = (*first).min(*rank);
            }
            // Each table once, by the first of its own.
            ranked.sort_by_key(|(id, rank)| (first[&id.table], id.table, *rank, *id));
            self.listed = ranked.into_iter().map(|(id, _)| id).collect();
        } else {
            // The ones that go with one that changes are seen beside their
            // table's.
            let follows = |id: &ColumnId| self.choices.followers.get(id).into_iter().flatten();
            let more: Vec<_> = self.listed.iter().flat_map(follows).copied().collect();
            self.listed.extend(more);
            self.listed.sort_unstable();
            self.listed.dedup();
        }
        (self.open, self.offer, self.cursor) = (None, None, None);
        self.list_again(run);
    }

    /// What the saved configuration didn't know of it, in a word.
    fn news(&self, id: ColumnId) -> Option<&'static str> {
        let fit = self.kept.fit.as_ref()?;
        if fit.new.contains(&id) {
            return Some("New one");
        }
        if fit.tied.contains(&id) {
            return Some("It goes with another now");
        }
        fit.changed.contains(&id).then_some("Changed type")
    }

    fn all_news(&self) -> impl Iterator<Item = &ColumnId> {
        let fit = self.kept.fit.iter();
        fit.flat_map(|fit| fit.new.iter().chain(&fit.changed).chain(&fit.tied))
    }

    /// Whether the saved one had a fixed text for it, still to be written.
    fn is_unwritten(&self, run: &Run, id: ColumnId) -> bool {
        let empty = Decision::Fixed(String::new());
        let mut saved = self.kept.fit.iter().flat_map(|fit| &fit.ways);
        self.choices.shown(run, id) == Some(&empty)
            && saved.any(|(one, way)| *one == id && *way == Some(empty.clone()))
    }

    fn list_again(&mut self, run: &Run) {
        let rows = match self.tab {
            Tab::Left => {
                let has = |one: &NotCopied| {
                    self.searched.is_empty()
                        || format!("{} {}", one.name, one.what)
                            .to_lowercase()
                            .contains(&self.searched)
                };
                let all = run.not_copied().iter().enumerate();
                all.filter(|(_, one)| has(one))
                    .map(|(at, _)| Row::Left(at))
                    .collect()
            }
            _ => self.column_rows(run),
        };
        let top = self.list.logical_scroll_top();
        let same = rows.len() == self.rows.len();
        let at = self.cursor.and_then(|at| self.rows.get(at));
        self.cursor = at.and_then(|at| rows.iter().position(|row| row == at));
        self.rows = Rc::new(rows);
        self.list.reset(self.rows.len());
        if same {
            self.list.scroll_to(top);
        }
    }

    fn column_rows(&self, run: &Run) -> Vec<Row> {
        let shown = self.listed.iter().filter(|id| self.is_found(run, **id));
        let shown: Vec<_> = shown.copied().collect();
        let mut rows = Vec::new();
        for group in shown.chunk_by(|a, b| a.table == b.table) {
            let own = group.iter().copied();
            let own = own.filter(|id| finding(run, *id).follows.is_none());
            rows.push(Row::Table(group[0].table, Rc::new(own.collect())));
            for id in group {
                rows.push(Row::Column(*id));
                if self.open == Some(*id) {
                    rows.push(Row::Detail(*id));
                }
            }
        }
        rows
    }

    /// Each table that is drawn, with how many columns are under its check.
    #[cfg(test)]
    pub(super) fn tables(&self) -> Vec<(usize, usize)> {
        let rows = self.rows.iter().filter_map(|row| match row {
            Row::Table(table, own) => Some((*table, own.len())),
            _ => None,
        });
        rows.collect()
    }

    fn is_found(&self, run: &Run, id: ColumnId) -> bool {
        if self.searched.is_empty() {
            return true;
        }
        let table = &run.tables()[id.table];
        let text = format!(
            "{}.{}.{} {} {}",
            table.schema,
            table.name,
            table.columns[id.column].name,
            self.types[id.table][id.column],
            t(finding(run, id).kind.label())
        );
        text.to_lowercase().contains(&self.searched)
    }

    fn toggle(&mut self, run: &Run, id: ColumnId) {
        self.open = (self.open != Some(id)).then_some(id);
        self.list_again(run);
    }

    /// What the check of these says.
    fn check(&mut self, run: &Run, ids: &[ColumnId], on: bool) {
        self.choices.check(run, ids, on);
        self.offer = match ids {
            [id] => self.choices.offer(run, *id),
            _ => None,
        };
        self.list.remeasure();
    }

    /// What the person chose for one.
    fn choose(&mut self, run: &Run, id: ColumnId, rule: Rule) {
        self.choices.decide(run, &[id], &choices::chosen(rule));
        if rule == Rule::Fixed && self.open != Some(id) {
            self.toggle(run, id);
        }
        self.offer = self.choices.offer(run, id);
        self.list.remeasure();
    }

    /// The row after the one the keyboard is at, or before it. What is under a
    /// column isn't one.
    fn step(&mut self, forward: bool) {
        let is_row = |at: &usize| !matches!(self.rows[*at], Row::Detail(_));
        let (last, at) = (self.rows.len(), self.cursor);
        let next = match (forward, at) {
            (true, at) => (at.map_or(0, |at| at + 1)..last).find(is_row),
            (false, at) => (0..at.unwrap_or(0)).rev().find(is_row),
        };
        if let Some(next) = next.or(at) {
            self.cursor = Some(next);
            self.list.scroll_to_reveal_item(next);
        }
    }

    fn same(&mut self, run: &Run, offer: &Offer) {
        self.choices.decide(run, &offer.columns, &offer.decision);
    }

    pub(super) fn included(&mut self, run: &Run, name: &str, yes: bool) {
        if yes {
            self.included.insert(name.into());
        } else {
            self.included.remove(name);
        }
        self.choices.ask(run);
        self.list_again(run);
    }

    /// Nobody has decided these any more: they are shown.
    pub(super) fn ask_again(
        &mut self,
        run: &Run,
        found: &[(gentle_core::sql::anonymize::script::Problem, u64)],
    ) {
        if !found.is_empty() {
            self.choices.ask_again(run, found);
        }
        self.show(run, Tab::Undecided);
    }

    /// Whether it can be brought in, or left out again.
    fn may_come(&self, one: &NotCopied) -> bool {
        one.effect == Effect::Asks || self.included.contains(&one.name)
    }

    fn rule_name(decision: &Decision) -> &'static str {
        t(match decision {
            Decision::Rule(rule) => rule.label(),
            Decision::Fixed(_) => Rule::Fixed.label(),
        })
    }
}

/// `value` changed as `decision` says, drawn; `None` if nobody decided.
fn changed(
    run: &Run,
    id: ColumnId,
    decision: Option<&Decision>,
    value: &str,
    salt: u64,
) -> Option<(String, bool)> {
    let column = &run.tables()[id.table].columns[id.column];
    Some(match example(decision?, column, value, salt) {
        Example::Same => (t("stays").into(), false),
        Example::Null => ("NULL".into(), true),
        Example::Text(text) if text.is_empty() => ("''".into(), true),
        Example::Text(text) => (preview(&text), true),
    })
}

impl Anonymizer {
    /// `then`, with the columns and the run they are of.
    pub(super) fn with_columns(
        &mut self,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Columns, &Run),
    ) {
        if let Some(columns) = &mut self.columns
            && let Some(Engine::Run(run)) = &self.engine
        {
            then(columns, run);
            // What was told to it isn't so any more.
            columns.whole = false;
        }
        cx.notify();
    }

    /// The arrows go by the rows, and open and close one; the space bar is its
    /// check. Only from the page or the list: a field has its own.
    pub(super) fn columns_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(columns), Some(run)) =
            (&self.columns, self.engine.as_ref().and_then(Engine::run))
        else {
            return;
        };
        let here = self.focus.is_focused(window) || columns.focus.is_focused(window);
        if !here || !self.shows_columns() || event.keystroke.modifiers.modified() {
            return;
        }
        let row = columns.cursor.and_then(|at| columns.rows.get(at)).cloned();
        match (event.keystroke.key.as_str(), row) {
            (key @ ("up" | "down"), _) => {
                let forward = key == "down";
                self.with_columns(cx, |columns, _| columns.step(forward));
            }
            (key @ ("left" | "right"), Some(Row::Column(id))) => {
                if (columns.open == Some(id)) == (key == "left") {
                    self.with_columns(cx, |columns, run| columns.toggle(run, id));
                }
            }
            ("space", Some(Row::Left(at))) => {
                let one = run.not_copied().get(at);
                if let Some(one) = one.filter(|one| columns.may_come(one)) {
                    let (name, on) = (one.name.clone(), !columns.included.contains(&one.name));
                    self.include(&name, on, cx);
                }
            }
            ("space", Some(row)) => {
                let ids = match row {
                    Row::Table(_, own) => own.to_vec(),
                    Row::Column(id) if finding(run, id).follows.is_none() => vec![id],
                    _ => Vec::new(),
                };
                let on = columns.choices.all_change(run, &ids) != Some(true);
                self.with_columns(cx, |columns, run| columns.check(run, &ids, on));
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    pub(super) fn render_columns(&self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (Some(columns), Some(run)) =
            (&self.columns, self.engine.as_ref().and_then(Engine::run))
        else {
            return div().into_any_element();
        };
        let counts = columns.choices.counts(run);
        let head = v_flex()
            .flex_none()
            .px_4()
            .pt_2()
            .gap_3()
            .child(title(
                t("Decide what happens to each column"),
                t("The same value gives always the same result in every table, so the relations go on working. The examples are real data: they are read to be shown here and aren't saved."),
            ))
            .child(self.render_tabs(columns, run, counts, cx))
            .children(self.render_personal(columns, run))
            .children(self.render_note(columns, run, counts, cx))
            .children(columns.kept.render());
        let list = self.render_list(columns, run, cx);
        let status = if counts[0] == 0 {
            let all = counts.iter().sum::<usize>() as u64;
            let short = |(need, free): (u64, Option<u64>)| free.is_some_and(|free| free < need);
            let tone = match columns.room.is_some_and(short) {
                true => ui::warning(),
                false => ui::success(),
            };
            let text = t("The {count} columns are decided").replace("{count}", &grouped(all));
            let room = columns.room.map(|(need, free)| {
                let text = match free {
                    Some(free) => {
                        t("the lists of invented values may take {need} of the {free} free")
                            .replace("{free}", &human_size(free))
                    }
                    None => t("the lists of invented values may take {need}").into(),
                };
                text.replace("{need}", &human_size(need))
            });
            let text = [Some(text), room].into_iter().flatten().collect::<Vec<_>>();
            line(text.join(" · "), tone).truncate().into_any_element()
        } else {
            let text = words::count(counts[0], "{count} undecided", "{count} undecided ones");
            let text = format!("{} {text}", t("Missing:"));
            line(text, ui::muted()).truncate().into_any_element()
        };
        let go = button("database-anonymize-to-review", "Review it")
            .primary()
            .disabled(counts[0] > 0 || self.busy)
            .on_click(cx.listener(|this, _, _, cx| this.go_on(cx)));
        v_flex()
            .flex_1()
            .min_h_0()
            .child(head)
            .child(list)
            .child(parts::footer(
                Some(self.render_cancel(cx)),
                status,
                vec![go.into_any_element()],
            ))
            .into_any_element()
    }

    fn render_tabs(
        &self,
        columns: &Columns,
        run: &Run,
        counts: [usize; 3],
        cx: &mut Context<Self>,
    ) -> Div {
        let left = run.not_copied().len();
        let news = columns.all_news().count();
        // What each is found by stays when one comes or goes.
        let tabs = [
            (0_usize, Tab::All, "All of them", counts.iter().sum()),
            (1, Tab::Undecided, "Undecided", counts[0]),
            (2, Tab::Change, "Change", counts[1]),
            (3, Tab::Stay, "Stay as is", counts[2]),
            (5, Tab::New, "New or changed", news),
            (4, Tab::Left, "Not copied", left),
        ];
        let tabs = tabs
            .into_iter()
            .filter(|(_, tab, ..)| *tab != Tab::New || news > 0)
            .map(|(at, tab, name, count)| {
                let active = columns.tab == tab;
                h_flex()
                    .id(("database-anonymize-tab", at))
                    .debug_selector(move || format!("database-anonymize-tab-{at}"))
                    .px_2p5()
                    .py_1()
                    .gap_1p5()
                    .rounded_md()
                    .cursor_pointer()
                    .text_xs()
                    .whitespace_nowrap()
                    .when(active, |tab| tab.bg(ui::raised()).text_color(ui::fg()))
                    .when(!active, |tab| {
                        tab.text_color(ui::muted())
                            .hover(|tab| tab.text_color(ui::fg()))
                    })
                    .child(t(name))
                    .child(grouped(count as u64))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.with_columns(cx, |columns, run| columns.show(run, tab));
                    }))
            });
        let tabs = h_flex()
            .flex_wrap()
            .p(px(2.))
            .gap(px(2.))
            .rounded_lg()
            .bg(ui::well())
            .border_1()
            .border_color(ui::border())
            .children(tabs);
        let search = columns.search.as_ref().map(|search| {
            ui::field()
                .debug_selector(|| "database-anonymize-search".into())
                .flex_1()
                .min_w(rems(160. / 16.))
                .max_w(rems(280. / 16.))
                .child(Icon::new(IconName::Search).xsmall().text_color(ui::faint()))
                .child(super::source::input(search, false).cleanable(true))
        });
        h_flex().flex_wrap().gap_2().child(tabs).child(
            h_flex()
                .flex_1()
                .min_w(rems(320. / 16.))
                .gap_2()
                .justify_end()
                .children(search)
                .child(self.render_kept_menu(columns, cx)),
        )
    }

    /// The ones left real that may be somebody's, whatever the list shows.
    fn render_personal(&self, columns: &Columns, run: &Run) -> Option<Div> {
        let personal = columns.choices.personal(run);
        let text = words::count(
            personal,
            "{count} column that may be personal stays with its real data. The review asks for it again.",
            "{count} columns that may be personal stay with their real data. The review asks for them again.",
        );
        let told = warned(text).debug_selector(|| "database-anonymize-personal".into());
        (personal > 0).then_some(told)
    }

    /// What the list needs, or what was just decided gives to do.
    fn render_note(
        &self,
        columns: &Columns,
        run: &Run,
        counts: [usize; 3],
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if let Some(offer) = &columns.offer {
            let count = offer.columns.len();
            let text = words::count(
                count,
                "Another column is called “{name}”.",
                "{count} more columns are called “{name}”.",
            );
            let yes = words::count(
                count,
                "{rule} in that one too",
                "{rule} in those {count} too",
            );
            let bar = bar()
                .child(said(text.replace("{name}", &offer.name)))
                .child(
                    Button::new("database-anonymize-same")
                        .debug_selector(|| "database-anonymize-same".into())
                        .small()
                        .outline()
                        .label(yes.replace("{rule}", Columns::rule_name(&offer.decision)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.with_columns(cx, |columns, run| {
                                if let Some(offer) = columns.offer.take() {
                                    columns.same(run, &offer);
                                }
                            });
                        })),
                )
                .child(
                    Button::new("database-anonymize-no-same")
                        .ghost()
                        .small()
                        .icon(Icon::new(IconName::X))
                        .tooltip(t("No, thanks"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.with_columns(cx, |columns, _| columns.offer = None);
                        })),
                );
            return Some(bar);
        }
        let text = t(match columns.tab {
            Tab::All | Tab::Undecided if counts[0] > 0 => {
                let text = words::count(
                    counts[0],
                    "The app can't decide one of them: it doesn't see what it has inside, or it isn't sure. Check it to change it, or choose what is done. Nothing starts without your decision.",
                    "The app can't decide {count} of them: it doesn't see what they have inside, or it isn't sure. Check them to change them, or choose what is done. Nothing starts without your decision.",
                );
                return Some(warned(text));
            }
            Tab::Undecided => {
                let fine = h_flex()
                    .gap_2()
                    .text_color(ui::success())
                    .child(Icon::new(IconName::CircleCheck).xsmall())
                    .child(t("None is left undecided."));
                return Some(bar().child(fine));
            }
            // What stays is told already, and better.
            Tab::All | Tab::Stay if columns.choices.personal(run) > 0 => return None,
            Tab::All => {
                "The checked ones change, and the others go as they are to the new database."
            }
            Tab::Change if counts[1] == 0 => "No column changes.",
            Tab::Change => {
                "What is proposed comes from their name and from a sample of their rows. Uncheck the ones that have to stay as they are."
            }
            Tab::Stay if counts[2] == 0 => "No column stays as it is.",
            Tab::Stay => {
                "Their data go as they are to the new database: numbers, dates and codes that don't look like people's."
            }
            Tab::New => {
                "The saved configuration didn't have these, or had them with another type: they come as the app proposes them, or undecided."
            }
            Tab::Left => {
                "What isn't copied, or not as it was. What reaches out of the database is left out unless you bring it in."
            }
        });
        Some(bar().child(said(text.into())))
    }

    fn render_list(&self, columns: &Columns, run: &Run, cx: &mut Context<Self>) -> Div {
        let body = v_flex()
            .flex_1()
            .min_h_0()
            .mx_4()
            .my_3()
            .rounded_lg()
            .bg(ui::well())
            .overflow_hidden();
        let header = (columns.tab != Tab::Left).then(|| self.render_header(columns, run, cx));
        if columns.rows.is_empty() {
            let text = match (columns.searched.is_empty(), columns.tab) {
                (false, _) => "Nothing matches.",
                (true, Tab::Undecided) => "You have decided all of them.",
                (true, Tab::Left) => "Everything is copied.",
                _ => "There are no columns here.",
            };
            return body.child(div().p_6().child(line(t(text), ui::muted())));
        }
        let rows = columns.rows.clone();
        let list = list(
            columns.list.clone(),
            cx.processor(move |this, at: usize, _, cx| match rows.get(at) {
                Some(row) => this.render_row(row, at, cx),
                None => div().into_any_element(),
            }),
        );
        body.children(header).child(
            div()
                .debug_selector(|| "database-anonymize-list".into())
                .track_focus(&columns.focus)
                .relative()
                .flex_1()
                .min_h_0()
                .child(list.size_full())
                .vertical_scrollbar(&columns.list),
        )
    }

    fn render_header(&self, columns: &Columns, run: &Run, cx: &mut Context<Self>) -> Div {
        let rows = columns.rows.iter().filter_map(|row| match row {
            Row::Table(_, own) => Some(own.iter().copied()),
            _ => None,
        });
        let all: Vec<_> = rows.flatten().collect();
        let all_id = "database-anonymize-select-all";
        let check = self.check_box(all_id, columns, run, all, None, cx);
        let head = |text: &'static str| line(t(text), ui::muted());
        let narrow = self.is_narrow();
        frame()
            .h(rems(34. / 16.))
            .bg(ui::surface())
            .child(check)
            .child(head("Column").flex_1().min_w_0())
            .when(!narrow, |row| {
                row.child(head("What it seems").w(SEEMS).flex_none()).child(
                    head(match columns.tab {
                        Tab::Undecided => "Example",
                        _ => "Before and after",
                    })
                    .flex_1()
                    .min_w_0(),
                )
            })
            .child(head("What is done").w(RULE).flex_none())
    }

    /// Whether these change, and the way to say it. Neither way while nobody
    /// decided, or when only some do.
    fn check_box(
        &self,
        id: impl Into<ElementId>,
        columns: &Columns,
        run: &Run,
        ids: Vec<ColumnId>,
        row: Option<usize>,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = id.into();
        let (selector, some) = (id.to_string(), format!("{id}-some"));
        let place = div().debug_selector(move || selector).flex_none();
        let place = place.relative().w(rems(20. / 16.));
        let Some(first) = ids.first() else {
            return place;
        };
        let change = columns.choices.all_change(run, &ids);
        // One that goes with another is checked there.
        let own = finding(run, *first).follows.is_none();
        let off = !own || !ids.iter().any(|id| can_change(run, *id));
        let tone = match ids.len() {
            1 => ui::warning(),
            _ => ui::accent(),
        };
        let dash = change.is_none().then(|| {
            div()
                .debug_selector(move || some)
                .absolute()
                .left(rems(3. / 16.))
                .top(rems(6. / 16.))
                .w(rems(8. / 16.))
                .h(rems(2. / 16.))
                .rounded_full()
                .bg(tone)
        });
        let check = Checkbox::new(id)
            .small()
            .checked(change == Some(true))
            .disabled(off)
            // The list has one stop, and its arrows; the header is another.
            .tab_stop(row.is_none())
            .on_click(cx.listener(move |this, on: &bool, window, cx| {
                this.with_columns(cx, |columns, run| {
                    columns.check(run, &ids, *on);
                    columns.cursor = row.or(columns.cursor);
                });
                if let Some(columns) = this.columns.as_ref().filter(|_| row.is_some()) {
                    window.focus(&columns.focus, cx);
                }
            }));
        place.child(check).children(dash)
    }

    fn render_row(&mut self, row: &Row, at: usize, cx: &mut Context<Self>) -> AnyElement {
        let (Some(columns), Some(run)) =
            (&self.columns, self.engine.as_ref().and_then(Engine::run))
        else {
            return div().into_any_element();
        };
        let drawn = match row {
            Row::Table(table_at, own) => {
                let Some(table) = run.tables().get(*table_at) else {
                    return div().into_any_element();
                };
                let first = own.first().map_or(0, |id| id.column);
                let id = format!("database-anonymize-table-{table_at}-{first}");
                let id = SharedString::from(id);
                let own = own.to_vec();
                let rows = words::rows(table.rows);
                frame()
                    .h(rems(38. / 16.))
                    .child(self.check_box(id, columns, run, own, Some(at), cx))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("{}.{}", table.schema, table.name)),
                    )
                    .child(line(rows, ui::muted()).flex_none())
                    .into_any_element()
            }
            Row::Column(id) => self.render_column(columns, run, *id, at, cx),
            Row::Detail(id) => self.render_detail(columns, run, *id, cx),
            Row::Left(left) => match run.not_copied().get(*left) {
                Some(one) => self.render_left_out(columns, one, *left, cx),
                None => div().into_any_element(),
            },
        };
        let here = columns.cursor == Some(at);
        div()
            .when(here, |row| row.bg(ui::selected()))
            .child(drawn)
            .into_any_element()
    }

    fn render_column(
        &self,
        columns: &Columns,
        run: &Run,
        id: ColumnId,
        at: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let table = &run.tables()[id.table];
        let column = &table.columns[id.column];
        let found = finding(run, id);
        let decision = columns.choices.of(run, id);
        let open = columns.open == Some(id);
        let key = found.follows.is_some() || table.unique.contains(&vec![id.column]);
        let name = format!("{}.{}", table.name, column.name);
        let (select, selector) = (
            format!("database-anonymize-check-{name}"),
            format!("database-anonymize-column-{name}"),
        );
        let select = SharedString::from(select);
        let check = self.check_box(select, columns, run, vec![id], Some(at), cx);
        let narrow = self.is_narrow();
        let troubled = columns.choices.troubles.contains_key(&id);
        let hides = matches!(
            found.kind,
            Kind::FreeText | Kind::Json | Kind::Xml | Kind::Binary | Kind::Opaque
        );
        let stays = decision == Some(&Decision::Rule(Rule::Keep));
        let alert = hides || troubled || stays && found.may_be_personal();
        let news = columns.news(id);
        let chip = if columns.is_unwritten(run, id) {
            let selector = format!("database-anonymize-unwritten-{name}");
            Some(ui::chip(t("Write its text"), ui::warning()).debug_selector(|| selector))
        } else {
            let selector = format!("database-anonymize-news-{name}");
            news.map(|news| ui::chip(t(news), ui::info()).debug_selector(|| selector))
        };
        let chip = chip.map(|chip| chip.flex_none());
        let what = h_flex()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .flex_1()
            .min_w_0()
            .gap_1p5()
            .cursor_pointer()
            .child(
                Icon::new(if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .xsmall()
                .text_color(ui::faint()),
            )
            // Without what it seems beside it, this is all there is to see of it.
            .when(narrow && alert, |row| {
                let icon = Icon::new(IconName::TriangleAlert).xsmall();
                row.child(icon.text_color(ui::warning()))
            })
            .when(key, |row| {
                row.child(
                    Icon::new(IconName::KeyRound)
                        .xsmall()
                        .text_color(ui::champagne()),
                )
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .child(column.name.clone()),
            )
            // The name keeps its room before the type does.
            .when(!narrow || chip.is_none(), |row| {
                row.child(
                    line(columns.types[id.table][id.column].clone(), ui::muted())
                        .min_w_0()
                        .flex_shrink(8.)
                        .truncate()
                        .font_family(ui::mono()),
                )
            })
            .children(chip)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.with_columns(cx, |columns, run| {
                    columns.cursor = Some(at);
                    columns.toggle(run, id);
                });
            }));
        let kind = t(found.kind.label());
        let kind = match choices::is_doubtful(found) && decision.is_none() {
            true => t("{kind}?").replace("{kind}", kind),
            false => kind.into(),
        };
        let tone = if alert { ui::warning() } else { ui::fg() };
        let seems = h_flex()
            .w(SEEMS)
            .flex_none()
            .gap_1p5()
            .text_xs()
            .text_color(tone)
            .when(alert, |seems| {
                seems.child(Icon::new(IconName::TriangleAlert).xsmall())
            })
            .child(div().min_w_0().truncate().child(kind));
        let values = column.sample.values();
        // Not always the first: all of a table's are of the same row.
        let value = match values.len() {
            0 => None,
            count => values.get(id.column % count),
        };
        let shown = value.map(|value| {
            let after = changed(run, id, decision, value, columns.salt);
            sample_line(value, after, found.may_be_personal())
        });
        let sample = div()
            .flex_1()
            .min_w_0()
            .child(shown.unwrap_or_else(|| line("—", ui::faint())));
        frame()
            .h(rems(40. / 16.))
            .child(check)
            .child(what)
            .when(!narrow, |row| row.child(seems).child(sample))
            .child(
                div()
                    .w(RULE)
                    .flex_none()
                    .child(self.render_rule(columns, run, id, cx)),
            )
            .into_any_element()
    }

    /// What is done with it, to be changed unless it goes with another.
    fn render_rule(
        &self,
        columns: &Columns,
        run: &Run,
        id: ColumnId,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let table = &run.tables()[id.table];
        let found = finding(run, id);
        if let Some(leader) = found.follows {
            let to = &run.tables()[leader.table];
            let name = format!("{}.{}", to.name, to.columns[leader.column].name);
            return h_flex()
                .gap_1p5()
                .text_xs()
                .text_color(ui::muted())
                .child(Icon::new(IconName::Link).xsmall())
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(t("Same as {name}").replace("{name}", &name)),
                )
                .into_any_element();
        }
        let chosen = columns.choices.shown(run, id);
        let now = chosen.map(|decision| match decision {
            Decision::Rule(rule) => *rule,
            Decision::Fixed(_) => Rule::Fixed,
        });
        let unique = table.unique.contains(&vec![id.column]);
        let suggested = chosen
            .is_none()
            .then(|| choices::suggested(found))
            .flatten();
        let rules = Rule::ALL.iter().map(|rule| {
            let why = (!found.rules.contains(rule)).then(|| {
                t(match rule {
                    Rule::Empty | Rule::Fixed | Rule::Date if unique => "it is unique",
                    _ => "not its type",
                })
            });
            (*rule, why, suggested == Some(*rule))
        });
        let name = format!(
            "database-anonymize-rule-{}.{}",
            table.name, table.columns[id.column].name
        );
        let selector = name.clone();
        let button = Button::new(SharedString::from(name))
            .debug_selector(move || selector)
            .outline()
            .small()
            .w_full()
            .label(chosen.map_or_else(|| t("Choose…"), Columns::rule_name))
            .when(columns.choices.of(run, id).is_none(), |button| {
                button.text_color(ui::warning()).border_color(ui::warning())
            });
        self.rule_menu(button, (id, now), rules.collect(), cx)
            .into_any_element()
    }

    /// `rules`: each with why it can't be, or whether it is suggested.
    fn rule_menu(
        &self,
        button: Button,
        (id, now): (ColumnId, Option<Rule>),
        rules: Vec<(Rule, Option<&'static str>, bool)>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let page = cx.weak_entity();
        button
            .dropdown_caret(true)
            .dropdown_menu(move |menu: PopupMenu, _, _| {
                rules.iter().fold(menu, |menu, (rule, why, suggested)| {
                    let (page, rule) = (page.clone(), *rule);
                    let mut label = t(rule.label()).to_owned();
                    if let Some(why) = why {
                        label = format!("{label} · {why}");
                    } else if *suggested {
                        label = format!("{label} · {}", t("suggested"));
                    }
                    let item = PopupMenuItem::new(label)
                        .checked(now == Some(rule))
                        .disabled(why.is_some())
                        .on_click(move |_, _, cx| {
                            let _ = page.update(cx, |this, cx| {
                                this.with_columns(cx, |columns, run| columns.choose(run, id, rule));
                            });
                        });
                    menu.item(item)
                })
            })
    }

    fn render_detail(
        &self,
        columns: &Columns,
        run: &Run,
        id: ColumnId,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let found = finding(run, id);
        let table = &run.tables()[id.table];
        let column = &table.columns[id.column];
        let decision = columns.choices.of(run, id);
        let mut facts: Vec<(&'static str, String)> = Vec::new();
        // Its row has no room for it.
        if self.is_narrow() {
            facts.push(("What it seems", t(found.kind.label()).into()));
        }
        if let Some(troubles) = columns.choices.troubles.get(&id) {
            let troubles = troubles
                .iter()
                .map(|(trouble, times)| format!("{} ({})", t(trouble.text()), grouped(*times)));
            facts.push((
                "Why it is asked again",
                troubles.collect::<Vec<_>>().join(" "),
            ));
        }
        if columns.is_unwritten(run, id) {
            let why = t("Its fixed text isn't saved: write it again.");
            facts.push(("Why it is asked again", why.into()));
        }
        let mut why = t(found.reason.text()).to_owned();
        if found.matched > 0 && found.kind != Kind::Nothing {
            why.push(' ');
            why.push_str(
                &t("{count} of the {all} values looked at.")
                    .replace("{count}", &grouped(found.matched as u64))
                    .replace("{all}", &grouped(found.values as u64)),
            );
        }
        facts.push(("Why it is here", why));
        let unique = table.unique.contains(&vec![id.column]);
        let followers = columns.choices.followers.get(&id);
        let mut relation = Vec::new();
        if unique {
            relation.push(t("It isn't repeated, and neither are its new values: that is why it can't be emptied nor have a fixed text.").to_owned());
        }
        if let Some(followers) = followers {
            let names = followers.iter().take(5).map(|id| {
                let table = &run.tables()[id.table];
                format!(
                    "{}.{}.{}",
                    table.schema, table.name, table.columns[id.column].name
                )
            });
            let names = names.collect::<Vec<_>>().join(", ");
            let more = followers.len().saturating_sub(5);
            let names = match more {
                0 => names,
                more => format!("{names}… (+{more})"),
            };
            relation.push(
                t("These change together with it, by their foreign keys: {names}.")
                    .replace("{names}", &names),
            );
        }
        if found.follows.is_some() {
            relation.push(t("It is a foreign key: it takes the rule of the column it points to and gives the same values.").into());
        }
        if !relation.is_empty() {
            facts.push(("Relation", relation.join(" ")));
        }
        if let Some(text) = decision.and_then(words::about_rule) {
            facts.push(("Rule", t(text).into()));
        }
        let dates = table.columns.iter().enumerate().filter(|(at, _)| {
            let id = ColumnId { column: *at, ..id };
            let shifted = Some(&Decision::Rule(Rule::Date));
            columns.choices.of(run, id) == shifted
        });
        if decision == Some(&Decision::Rule(Rule::Date)) && dates.count() > 1 {
            facts.push((
                "Other dates",
                t("Each date moves on its own: the time between two dates of a row isn't kept.")
                    .into(),
            ));
        }
        let fixed = matches!(columns.choices.shown(run, id), Some(Decision::Fixed(_)));
        let fixed = columns
            .fixed
            .as_ref()
            .filter(|_| fixed && found.follows.is_none());
        let fixed = fixed.map(|input| {
            v_flex()
                .gap_1()
                .child(line(t("Fixed text"), ui::muted()))
                .child(
                    parts::field("database-anonymize-fixed", input, false, false)
                        .max_w(rems(280. / 16.)),
                )
                .when(decision.is_none(), |field| {
                    field.child(line(t("Type the text."), ui::warning()))
                })
        });
        let facts = facts.into_iter().map(|(name, text)| {
            v_flex()
                .gap_0p5()
                .child(line(t(name), ui::muted()))
                .child(line(text, ui::fg()))
        });
        let samples = column.sample.values().into_iter().take(3).map(|value| {
            let after = changed(run, id, decision, value, columns.salt);
            sample_line(value, after, found.may_be_personal())
        });
        let samples: Vec<_> = samples.collect();
        let none = samples.is_empty();
        let side = v_flex()
            .gap_1p5()
            .child(line(t("Rows of the sample"), ui::muted()))
            .when(none, |side| {
                side.child(line(t("The sample has no values."), ui::muted()))
            })
            .children(samples);
        let _ = cx;
        let about = v_flex().gap_2().children(facts).children(fixed);
        div()
            .debug_selector(|| "database-anonymize-detail".into())
            .pl(rems(48. / 16.))
            .pr_4()
            .pb_3()
            .child(match self.is_narrow() {
                true => v_flex().gap_3().child(about).child(side),
                false => h_flex()
                    .items_start()
                    .gap_6()
                    .child(about.flex_1().min_w_0())
                    .child(side.flex_1().min_w_0()),
            })
            .into_any_element()
    }

    fn render_left_out(
        &self,
        columns: &Columns,
        one: &NotCopied,
        at: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = one.name.clone();
        let included = columns.included.contains(&name);
        let can = columns.may_come(one);
        let bring = can.then(|| {
            div()
                .debug_selector(move || format!("database-anonymize-include-{at}"))
                .flex_none()
                .child(
                    Checkbox::new(("database-anonymize-include", at))
                        .small()
                        .checked(included)
                        .label(t("Bring it in"))
                        .on_click(cx.listener(move |this, on: &bool, _, cx| {
                            this.include(&name, *on, cx);
                        })),
                )
        });
        let (icon, tone) = match one.effect {
            Effect::Absent => (IconName::X, ui::warning()),
            Effect::Asks => (IconName::TriangleAlert, ui::warning()),
            Effect::Without | Effect::AsIs => (IconName::Info, ui::muted()),
        };
        h_flex()
            .w_full()
            .px_3()
            .py_2()
            .gap_3()
            .child(left_out(one, icon, tone).flex_1().min_w_0())
            .children(bring)
            .into_any_element()
    }
}

fn bar() -> Div {
    h_flex()
        .min_h(rems(40. / 16.))
        .px_3()
        .py_1p5()
        .gap_2()
        .rounded_lg()
        .bg(ui::surface())
        .text_sm()
}

fn said(text: String) -> Div {
    div().flex_1().min_w_0().child(text)
}

fn warned(text: String) -> Div {
    let icon = Icon::new(IconName::TriangleAlert).xsmall();
    bar()
        .child(icon.text_color(ui::warning()))
        .child(said(text))
}

/// Something that isn't copied, in words.
pub(super) fn left_out(one: &NotCopied, icon: IconName, tone: Hsla) -> Div {
    let text = match told(&one.what) {
        Some(told) => t(told.text).replace("{name}", told.name),
        None => one.what.clone(),
    };
    h_flex()
        .items_start()
        .gap_2()
        .child(
            div()
                .flex_none()
                .pt(rems(1. / 16.))
                .child(Icon::new(icon).xsmall().text_color(tone)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .when(!one.name.is_empty(), |row| {
                    row.child(
                        div()
                            .truncate()
                            .text_xs()
                            .font_family(ui::mono())
                            .child(one.name.clone()),
                    )
                })
                .child(line(text, ui::muted())),
        )
}

fn frame() -> Div {
    h_flex().w_full().px_3().gap_3().overflow_hidden()
}

/// A value and what it would be, on one line. `personal`: it is worth a
/// warning that it stays.
fn sample_line(value: &str, after: Option<(String, bool)>, personal: bool) -> Div {
    let changes = matches!(after, Some((_, true)));
    let stays = if personal { ui::warning() } else { ui::muted() };
    h_flex()
        .min_w_0()
        .gap_2()
        .text_xs()
        .font_family(ui::mono())
        .child(
            div()
                .min_w_0()
                .truncate()
                .when(changes, |value| value.text_color(ui::muted()))
                .child(preview(value)),
        )
        .children(after.map(|(text, changes)| {
            h_flex()
                .min_w_0()
                .flex_shrink(0.6)
                .gap_2()
                .child(
                    Icon::new(IconName::ArrowRight)
                        .xsmall()
                        .text_color(ui::faint()),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .when(!changes, |text| text.text_color(stays))
                        .child(text),
                )
        }))
}

/// How many columns have each rule, the most first.
pub(super) fn by_rule(rules: impl Iterator<Item = Rule>) -> Vec<(Rule, usize)> {
    let mut all: BTreeMap<&'static str, (Rule, usize)> = BTreeMap::new();
    for rule in rules {
        all.entry(rule.label()).or_insert((rule, 0)).1 += 1;
    }
    let mut all: Vec<_> = all.into_values().collect();
    all.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    all
}
