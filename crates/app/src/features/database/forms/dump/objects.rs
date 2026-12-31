//! The objects to choose from: what the database has, by kind.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use gentle_core::sql::catalog::{Folder, Kind, Node};
use gentle_core::sql::dump::Size;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::InputState;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;

use super::super::fields::line;
use super::Dumper;
use super::parts::{button, size};
use crate::features::database::design::grouped;
use crate::shared::i18n::t;
use crate::shared::ui;

/// In the order they are listed.
const KINDS: [(Kind, Folder); 9] = [
    (Kind::Table, Folder::Tables),
    (Kind::View, Folder::Views),
    (Kind::Procedure, Folder::Procedures),
    (Kind::Function, Folder::Functions),
    (Kind::Trigger, Folder::Triggers),
    (Kind::DatabaseTrigger, Folder::DatabaseTriggers),
    (Kind::Sequence, Folder::Sequences),
    (Kind::Synonym, Folder::Synonyms),
    (Kind::Type, Folder::Types),
];

/// The height of a row, in px at 100 %.
const ROW: f32 = 26.;

pub(super) struct Objects {
    /// By kind, in the order of [`KINDS`].
    pub(super) all: Vec<Node>,
    names: Vec<String>,
    /// By their place in `all`.
    pub(super) chosen: HashSet<usize>,
    /// Of the tables, by schema and name; empty until the server says.
    pub(super) sizes: HashMap<(String, String), Size>,
    pub(super) search: Entity<InputState>,
    rows: Rc<Vec<Row>>,
    scroll: UniformListScrollHandle,
}

#[derive(Clone)]
enum Row {
    /// The kind, and the ones of it that are listed.
    Kind(Folder, Range<usize>, Rc<Vec<usize>>),
    One(usize),
}

impl Objects {
    pub(super) fn new(search: Entity<InputState>) -> Self {
        Self {
            all: Vec::new(),
            names: Vec::new(),
            chosen: HashSet::new(),
            sizes: HashMap::new(),
            search,
            rows: Rc::default(),
            scroll: UniformListScrollHandle::new(),
        }
    }

    /// What the server has, with the ones of `chosen` marked.
    pub(super) fn fill(&mut self, found: Vec<Node>, chosen: &[Node]) {
        let keys: HashSet<_> = chosen.iter().map(Node::key).collect();
        let place = |node: &Node| KINDS.iter().position(|(kind, _)| *kind == node.kind());
        let mut all: Vec<_> = (found.into_iter())
            .filter_map(|node| Some((place(&node)?, node)))
            .collect();
        // Stable: inside each kind, the server's order.
        all.sort_by_key(|(place, _)| *place);
        self.all = all.into_iter().map(|(_, node)| node).collect();
        self.names = self.all.iter().map(name).collect();
        let chosen = self.all.iter().enumerate();
        let chosen = chosen.filter(|(_, node)| keys.contains(&node.key()));
        self.chosen = chosen.map(|(at, _)| at).collect();
    }

    /// List the ones that have what was searched.
    pub(super) fn search(&mut self, text: &str) {
        let text = text.trim().to_lowercase();
        let listed = |at: &usize| self.names[*at].to_lowercase().contains(&text);
        let listed: Rc<Vec<_>> = Rc::new((0..self.all.len()).filter(listed).collect());
        let mut rows = Vec::new();
        for (kind, folder) in KINDS {
            let is = |at: &usize| self.all[*at].kind() == kind;
            let Some(from) = listed.iter().position(is) else {
                continue;
            };
            let count = listed[from..].iter().take_while(|at| is(at)).count();
            let range = from..from + count;
            rows.push(Row::Kind(folder, range.clone(), listed.clone()));
            rows.extend(listed[range].iter().copied().map(Row::One));
        }
        self.rows = Rc::new(rows);
    }

    pub(super) fn nodes(&self) -> Vec<Node> {
        let mut places: Vec<_> = self.chosen.iter().copied().collect();
        places.sort_unstable();
        places.into_iter().map(|at| self.all[at].clone()).collect()
    }

    /// The chosen tables' rows and bytes, near the real ones; `None` when some
    /// table's aren't known.
    pub(super) fn weight(&self) -> Option<(u64, u64)> {
        let tables = self.chosen.iter().map(|at| &self.all[*at]);
        let tables = tables.filter(|node| node.kind() == Kind::Table);
        let mut all = (0, 0);
        for node in tables {
            let size = self.size(node)?;
            all = (all.0 + size.rows, all.1 + size.bytes);
        }
        Some(all)
    }

    fn size(&self, node: &Node) -> Option<&Size> {
        self.sizes.get(&(node.schema.clone(), node.name.clone()))
    }

    /// The listed ones, all or none.
    fn mark(&mut self, places: &[usize], on: bool) {
        for at in places {
            if on {
                self.chosen.insert(*at);
            } else {
                self.chosen.remove(at);
            }
        }
    }

    fn listed(&self) -> Vec<usize> {
        let rows = self.rows.iter();
        rows.filter_map(|row| match row {
            Row::One(at) => Some(*at),
            Row::Kind(..) => None,
        })
        .collect()
    }
}

/// `dbo.Orders`; a trigger's, with its table.
fn name(node: &Node) -> String {
    match &node.parent {
        Some(parent) => format!("{} · {}", node.name, parent.label()),
        None => node.label(),
    }
}

pub(super) fn rows_of(rows: u64) -> String {
    t(if rows == 1 {
        "{count} row"
    } else {
        "{count} rows"
    })
    .replace("{count}", &grouped(rows))
}

impl Dumper {
    fn mark_listed(&mut self, on: bool, cx: &mut Context<Self>) {
        let listed = self.objects.listed();
        self.objects.mark(&listed, on);
        cx.notify();
    }

    pub(super) fn render_objects(&self, cx: &mut Context<Self>) -> Div {
        let objects = &self.objects;
        let count = t("{chosen} of {count} chosen")
            .replace("{chosen}", &grouped(objects.chosen.len() as u64))
            .replace("{count}", &grouped(objects.all.len() as u64));
        let head = h_flex()
            .gap_1()
            .child(line(count, ui::muted()).flex_1().min_w_0())
            .child(
                button("database-dump-all", "Select all")
                    .ghost()
                    .xsmall()
                    .on_click(cx.listener(|this, _, _, cx| this.mark_listed(true, cx))),
            )
            .child(
                button("database-dump-none", "Select none")
                    .ghost()
                    .xsmall()
                    .on_click(cx.listener(|this, _, _, cx| this.mark_listed(false, cx))),
            );
        let rows = objects.rows.len();
        let list = uniform_list(
            "database-dump-objects",
            rows,
            cx.processor(|this, range: Range<usize>, _, cx| {
                range.map(|at| this.render_object(at, cx)).collect()
            }),
        );
        let empty = match objects.all.is_empty() {
            true => "This database has nothing to script.",
            false => "Nothing matches.",
        };
        let body = ui::well_box()
            .font_family(cx.theme().font_family.clone())
            .h(rems(230. / 16.))
            .child(ui::search_well(&objects.search))
            .child(if rows == 0 {
                line(t(empty), ui::muted()).px_3().into_any_element()
            } else {
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list.size_full().px_2().track_scroll(&objects.scroll))
                    .vertical_scrollbar(&objects.scroll)
                    .into_any_element()
            });
        v_flex().gap_1().child(head).child(body)
    }

    fn render_object(&self, at: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let objects = &self.objects;
        let row = h_flex()
            .id(("database-dump-row", at))
            .debug_selector(move || format!("database-dump-row-{at}"))
            .w_full()
            .h(rems(ROW / 16.))
            .gap_2()
            .px_2()
            .rounded_md()
            .text_xs()
            .hover(|row| row.bg(ui::surface_hover()));
        let (label, places, count) = match &objects.rows[at] {
            Row::Kind(folder, range, listed) => {
                let places = listed[range.clone()].to_vec();
                let chosen = places.iter().filter(|at| objects.chosen.contains(at));
                let count = format!(
                    "{}/{}",
                    grouped(chosen.count() as u64),
                    grouped(places.len() as u64)
                );
                (t(folder.label()).to_owned(), places, count)
            }
            Row::One(place) => {
                let size = objects
                    .size(&objects.all[*place])
                    .map(|of| format!("{} · {}", rows_of(of.rows), size(of.bytes)));
                let name = objects.names[*place].clone();
                (name, vec![*place], size.unwrap_or_default())
            }
        };
        let is_kind = matches!(objects.rows[at], Row::Kind(..));
        let on = places.iter().all(|at| objects.chosen.contains(at));
        let row = if is_kind {
            row.text_color(ui::muted())
                .font_weight(FontWeight::SEMIBOLD)
        } else {
            row.pl_6().text_color(ui::fg())
        };
        row.child(
            Checkbox::new(("database-dump-check", at))
                .small()
                .checked(on)
                .on_click(cx.listener({
                    let places = places.clone();
                    move |this, on: &bool, _, cx| {
                        cx.stop_propagation();
                        this.objects.mark(&places, *on);
                        cx.notify();
                    }
                })),
        )
        .child(div().flex_1().min_w_0().truncate().child(label))
        .child(
            div()
                .flex_none()
                .text_color(ui::muted())
                .font_weight(FontWeight::NORMAL)
                .child(count),
        )
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.objects.mark(&places, !on);
            cx.notify();
        }))
    }
}
