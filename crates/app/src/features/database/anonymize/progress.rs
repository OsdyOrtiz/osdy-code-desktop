//! The fourth step: how far it is. Of a table that is being filled the server
//! says nothing until it ends, so only the finished ones count.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gentle_core::sql::anonymize::run::{Progress, Run, Step};
use gentle_core::sql::anonymize::script::{Batch, Phase};
use gentle_core::sql::qualified;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::progress::Progress as Bar;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::parts::{self, button, grouped, heading, line, title, two};
use super::review::is_before_new;
use super::work::Engine;
use super::{Anonymizer, remains, words};
use crate::shared::i18n::t;
use crate::shared::ui;

/// The height of a table, in px at 100 %.
const ROW: f32 = 30.;

#[derive(Default)]
pub(super) struct Filling {
    started: Option<Instant>,
    /// What is filled, from the smallest: as they are written, and their rows.
    tables: Rc<Vec<(String, u64)>>,
    /// How long each one took.
    done: HashMap<String, Duration>,
    /// In the order they were done.
    order: Vec<String>,
    /// When the first table began.
    first: Option<Instant>,
    scroll: UniformListScrollHandle,
}

/// Whether a batch writes the rows of a table.
fn fills(batch: &Batch) -> bool {
    batch.phase == Phase::Fill && batch.purpose == "Rows"
}

impl Filling {
    pub(super) fn new(run: &Run) -> Self {
        let copied = run.copied();
        let tables = run.tables().iter().zip(copied);
        let tables = tables.filter(|(_, copied)| *copied);
        let mut tables: Vec<_> = tables
            .map(|(table, _)| (qualified(&table.schema, &table.name), table.rows))
            .collect();
        tables.sort_by_key(|(_, rows)| *rows);
        Self {
            started: Some(Instant::now()),
            tables: Rc::new(tables),
            ..Self::default()
        }
    }

    pub(super) fn starts(&mut self, batch: &Batch) {
        if fills(batch) && self.first.is_none() {
            self.first = Some(Instant::now());
        }
    }

    pub(super) fn did(&mut self, step: &Step, took: Duration) {
        if let Step::Run(batch) = step
            && fills(batch)
            && self.done.insert(batch.place.clone(), took).is_none()
        {
            self.order.push(batch.place.clone());
        }
    }

    /// Of all of it: the tables, their rows and the time.
    pub(super) fn took(&self) -> (usize, u64, Duration) {
        let rows = self.tables.iter().map(|(_, rows)| rows).sum();
        let took = self.started.map(|at| at.elapsed()).unwrap_or_default();
        (self.tables.len(), rows, took)
    }

    /// The tables that are done, and all of them.
    pub(super) fn counts(&self) -> (usize, usize) {
        (self.done.len(), self.tables.len())
    }

    /// The rows that are written, and all of them.
    fn rows(&self) -> (u64, u64) {
        let all = self.tables.iter().map(|(_, rows)| rows).sum();
        let done = self
            .tables
            .iter()
            .filter(|(name, _)| self.done.contains_key(name));
        (done.map(|(_, rows)| rows).sum(), all)
    }

    /// From what it really took, once it says something.
    fn remaining(&self) -> Option<Duration> {
        let (done, all) = self.rows();
        let spent: Duration = self.done.values().sum();
        if done == 0 || done < all / 20 {
            return None;
        }
        Some(spent.mul_f64((all - done) as f64 / done as f64))
    }
}

/// The parts of it, as they are drawn.
const PARTS: [(&str, &[Phase]); 5] = [
    ("New database", &[Phase::Read, Phase::Create, Phase::Tables]),
    ("Fill the tables", &[Phase::Fill]),
    ("Indexes, keys and code", &[Phase::Rest]),
    ("Check it", &[Phase::Check]),
    ("Drop the temporary copy", &[Phase::Drop, Phase::Open]),
];

impl Anonymizer {
    pub(super) fn render_progress(&self, cx: &mut Context<Self>) -> AnyElement {
        let now = self.engine.as_ref().and_then(Engine::progress);
        let before = self.place == super::Place::Review
            || now.as_ref().is_some_and(|now| is_before_new(now.phase));
        let (_, new) = self.source.ways().unwrap_or_default();
        let (name, lead) = if before {
            (
                t("Inventing the new values and looking for the real ones").to_owned(),
                t(
                    "Nothing of the new database exists yet: what is found now can still be decided in another way.",
                ),
            )
        } else {
            (
                t("Filling “{name}”").replace("{name}", new),
                t("You can go on working in other tabs. If you close the app, it stops."),
            )
        };
        let body = v_flex()
            .gap_5()
            .child(title(name, lead))
            .child(self.render_now(now.as_ref(), before))
            .when(!before, |body| {
                let parts = self.render_parts(now.as_ref());
                let narrow = self.is_narrow();
                let tables = self.render_tables(now.as_ref());
                body.child(match narrow {
                    true => two(true, parts, tables),
                    false => h_flex()
                        .items_start()
                        .gap_8()
                        .child(parts.w(rems(250. / 16.)).flex_none())
                        .child(tables.flex_1().min_w_0()),
                })
            });
        let stop = button("database-anonymize-stop", "Stop")
            .danger()
            .outline()
            .icon(Icon::new(IconName::Square))
            .disabled(self.stopping || self.cutting)
            .on_click(cx.listener(|_, _, window, cx| {
                let page = cx.entity();
                window.defer(cx, move |window, cx| {
                    remains::ask_to_stop(&page, window, cx);
                });
            }));
        let status = if self.stopping {
            parts::busy(t("Stopping… The server undoes what it was doing.").into())
        } else {
            let text = "When you stop it, you are asked what to do with what is left halfway.";
            line(t(text), ui::muted()).truncate().into_any_element()
        };
        parts::page(
            body,
            parts::footer(None, status, vec![stop.into_any_element()]),
        )
    }

    /// The bar, and what is being done.
    fn render_now(&self, now: Option<&Progress>, before: bool) -> Div {
        let filling = &self.filling;
        let phase = now.map(|now| now.phase);
        let (head, more, percent) = if phase == Some(Phase::Fill) {
            let (done, all) = filling.rows();
            let text = t("{done} of {all} tables")
                .replace("{done}", &grouped(filling.done.len() as u64))
                .replace("{all}", &grouped(filling.tables.len() as u64));
            let rows = t("{done} of {all} rows")
                .replace("{done}", &grouped(done))
                .replace("{all}", &grouped(all));
            (text, rows, done as f32 / all.max(1) as f32)
        } else {
            let text = now.map_or("Looking at the server", |now| now.phase.label());
            let (done, all) = now.map_or((0, None), |now| (now.done, now.total));
            let count = all.map(|all| {
                t("{done} of {all}")
                    .replace("{done}", &grouped(done as u64))
                    .replace("{all}", &grouped(all as u64))
            });
            let part = all.map_or(0., |all| done as f32 / all.max(1) as f32);
            (t(text).to_owned(), count.unwrap_or_default(), part)
        };
        let time = filling.started.filter(|_| !before).map(|at| {
            let spent = ui::format_duration(at.elapsed().as_secs() * 1000);
            let left = filling.remaining().filter(|_| phase == Some(Phase::Fill));
            match left {
                Some(left) => {
                    let left = ui::format_duration(left.as_secs().max(1) * 1000);
                    format!(
                        "{spent} · {}",
                        t("about {time} left").replace("{time}", &left)
                    )
                }
                None => spent,
            }
        });
        let doing = now.map(|now| match &*now.place {
            "" => t(now.purpose).to_owned(),
            place => format!("{} · {}", t(now.purpose), words::place(place)),
        });
        v_flex()
            .debug_selector(|| "database-anonymize-now".into())
            .p_3()
            .gap_2()
            .rounded_lg()
            .bg(ui::surface())
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        div()
                            .flex_none()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_sm()
                            .child(head),
                    )
                    .child(line(more, ui::muted()).flex_1().min_w_0().truncate())
                    .children(time.map(|time| line(time, ui::muted()).flex_none())),
            )
            .child(
                Bar::new("database-anonymize-progress")
                    .small()
                    .value(percent * 100.),
            )
            .children(doing.map(|doing| line(doing, ui::muted()).truncate()))
    }

    fn render_parts(&self, now: Option<&Progress>) -> Div {
        let phase = now.map(|now| now.phase);
        let at = PARTS
            .iter()
            .position(|(_, phases)| phase.is_some_and(|phase| phases.contains(&phase)));
        let first = std::iter::once((t("Temporary copy"), true, false));
        let parts = PARTS.iter().enumerate().map(|(part, (name, _))| {
            let at = at.unwrap_or_default();
            (t(name), part < at, part == at)
        });
        let rows = first
            .chain(parts)
            .enumerate()
            .map(|(at, (name, done, now))| {
                h_flex()
                    .min_h(rems(32. / 16.))
                    .gap_3()
                    .text_sm()
                    .child(match now {
                        true => div()
                            .flex_none()
                            .size(rems(20. / 16.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Spinner::new().xsmall()),
                        false => parts::mark(at + 1, done, false),
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .when(now, |name| name.font_weight(FontWeight::SEMIBOLD))
                            .when(!done && !now, |name| name.text_color(ui::muted()))
                            .child(name),
                    )
                    .when(done, |row| row.child(line(t("Finished step"), ui::muted())))
            });
        v_flex().gap_1().child(heading(t("Steps"))).children(rows)
    }

    /// The one in course, the finished ones, the last first, and the rest.
    fn render_tables(&self, now: Option<&Progress>) -> Div {
        let filling = &self.filling;
        let current = now.filter(|now| now.phase == Phase::Fill);
        let current = current.map(|now| now.place.clone());
        let rows_of: HashMap<&str, u64> = (filling.tables.iter())
            .map(|(name, rows)| (name.as_str(), *rows))
            .collect();
        let row = |name: &str, state: State| {
            let rows = rows_of.get(name).copied().unwrap_or_default();
            (SharedString::from(name.to_owned()), rows, state)
        };
        let mut rows: Vec<_> = (current.iter())
            .filter(|name| !filling.done.contains_key(*name))
            .map(|name| row(name, State::Now))
            .collect();
        let done = filling.order.iter().rev();
        rows.extend(done.map(|name| row(name, State::Done(filling.done[name]))));
        let waiting = filling
            .tables
            .iter()
            .filter(|(name, _)| !filling.done.contains_key(name) && Some(name) != current.as_ref());
        rows.extend(waiting.map(|(name, _)| row(name, State::Waiting)));
        let count = rows.len();
        let list =
            uniform_list("database-anonymize-tables", count, move |range, _, _| {
                range
                    .map(|at| {
                        let (name, rows, state) = &rows[at];
                        let waits = matches!(state, State::Waiting);
                        h_flex()
                            .w_full()
                            .h(rems(ROW / 16.))
                            .gap_3()
                            .text_sm()
                            .when(waits, |row| row.text_color(ui::muted()))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .when(matches!(state, State::Now), |name| {
                                        name.font_weight(FontWeight::SEMIBOLD)
                                    })
                                    .child(words::plain(name)),
                            )
                            .child(
                                div()
                                    .w(rems(110. / 16.))
                                    .flex_none()
                                    .text_right()
                                    .child(grouped(*rows)),
                            )
                            .child(
                                h_flex()
                                    .w(rems(110. / 16.))
                                    .flex_none()
                                    .justify_end()
                                    .gap_1p5()
                                    .text_xs()
                                    .map(|cell| match state {
                                        State::Now => {
                                            cell.child(Spinner::new().xsmall()).child(t("Copying"))
                                        }
                                        State::Done(took) => cell
                                            .child(
                                                Icon::new(IconName::CircleCheck)
                                                    .xsmall()
                                                    .text_color(ui::success()),
                                            )
                                            .child(div().text_color(ui::muted()).child(
                                                ui::format_duration(took.as_millis() as u64),
                                            )),
                                        State::Waiting => cell.child(t("Waiting")),
                                    }),
                            )
                    })
                    .collect()
            });
        v_flex().gap_1().child(heading(t("Tables"))).child(
            div()
                .relative()
                .h(rems(ROW * count.clamp(1, 12) as f32 / 16.))
                .child(list.size_full().pr_3().track_scroll(&filling.scroll))
                .vertical_scrollbar(&filling.scroll),
        )
    }
}

enum State {
    Now,
    Done(Duration),
    Waiting,
}
