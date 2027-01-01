//! The third step: what is going to happen, what was found, what isn't copied
//! and the script. Nothing of the new database exists yet.

use std::collections::BTreeSet;
use std::rc::Rc;

use gentle_core::attachments::human_size;
use gentle_core::sql::anonymize::Rule;
use gentle_core::sql::anonymize::run::{Review, Run};
use gentle_core::sql::anonymize::script::{Decision, Phase, Problem, Trouble};
use gentle_core::sql::catalog::use_database;
use gentle_core::sql::dump::structure::{Effect, NotCopied};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::forms::confirm;
use super::super::results::preview;
use super::columns::left_out;
use super::parts::{self, button, counted, grouped, heading, line, title, two};
use super::work::Engine;
use super::{Anonymizer, words};
use crate::shared::i18n::t;
use crate::shared::ui;

/// The height of a line of a list, and how many are seen at once.
const ROW: f32 = 24.;
const SEEN: usize = 8;
/// The height of what isn't copied, in two lines under its name.
const LEFT: f32 = 60.;

/// The things of one kind that were found.
struct Group {
    trouble: Trouble,
    found: Vec<(Problem, u64)>,
    scroll: UniformListScrollHandle,
}

pub(super) struct Reviewed {
    review: Review,
    groups: Vec<Group>,
    /// The groups the person has said to have read, by their place.
    seen: BTreeSet<usize>,
    /// Columns that change, and that stay.
    counts: [usize; 2],
    tables: usize,
    rows: u64,
    /// The script, a line each.
    script: Rc<Vec<SharedString>>,
    scroll: UniformListScrollHandle,
    left: UniformListScrollHandle,
}

/// Whether deciding its columns again is what solves it.
fn is_leak(trouble: Trouble) -> bool {
    matches!(
        trouble,
        Trouble::RealValue
            | Trouble::EmailInside
            | Trouble::NameInside
            | Trouble::NumberInside
            | Trouble::WordInside
    )
}

/// What leaks goes first.
fn rank(trouble: Trouble) -> u8 {
    match trouble {
        trouble if is_leak(trouble) => 0,
        Trouble::InCode => 1,
        Trouble::Broken => 2,
        _ => 3,
    }
}

/// The batches as a script, each after what it is for.
fn script(run: &Run) -> Vec<SharedString> {
    let (mut lines, mut database) = (Vec::new(), String::new());
    for batch in run.script().unwrap_or_default() {
        let place = match &*batch.place {
            "" => String::new(),
            place => format!(" · {place}"),
        };
        let (phase, purpose) = (t(batch.phase.label()), t(batch.purpose));
        lines.push(format!("-- {phase} · {purpose}{place}").into());
        if batch.database != database {
            lines.push(use_database(&batch.database).trim_end().to_owned().into());
            lines.push("GO".into());
            database = batch.database;
        }
        lines.extend(batch.sql.lines().map(|line| line.to_owned().into()));
        lines.push("GO".into());
    }
    lines
}

impl Reviewed {
    pub(super) fn new(run: &Run, review: Review) -> Self {
        let mut groups: Vec<Group> = Vec::new();
        for (problem, times) in &review.found {
            let found = (problem.clone(), *times);
            match groups.iter_mut().find(|one| one.trouble == problem.trouble) {
                Some(group) => group.found.push(found),
                None => groups.push(Group {
                    trouble: problem.trouble,
                    found: vec![found],
                    scroll: UniformListScrollHandle::new(),
                }),
            }
        }
        groups.sort_by_key(|group| rank(group.trouble));
        let copied = run.copied();
        let tables = run
            .tables()
            .iter()
            .zip(&copied)
            .filter(|(_, copied)| **copied);
        let decisions = run.decisions().iter().zip(run.findings()).zip(&copied);
        let mut counts = [0; 2];
        for ((table, findings), _) in decisions.filter(|(_, copied)| **copied) {
            for (own, found) in table.iter().zip(findings) {
                let leads = found
                    .follows
                    .and_then(|id| run.decisions()[id.table][id.column].as_ref());
                match own.as_ref().or(leads) {
                    Some(Decision::Rule(Rule::Keep)) | None => counts[1] += 1,
                    Some(_) => counts[0] += 1,
                }
            }
        }
        Self {
            counts,
            tables: tables.clone().count(),
            rows: tables.map(|(table, _)| table.rows).sum(),
            script: Rc::new(script(run)),
            groups,
            review,
            seen: BTreeSet::new(),
            scroll: UniformListScrollHandle::new(),
            left: UniformListScrollHandle::new(),
        }
    }

    /// Whether the person has read all that was found.
    pub(super) fn is_seen(&self) -> bool {
        self.seen.len() == self.groups.len()
    }

    pub(super) fn found(&self, group: usize) -> Option<Vec<(Problem, u64)>> {
        self.groups.get(group).map(|group| group.found.clone())
    }

    /// The code that is copied has real values: then so does the script.
    fn has_values_in_code(&self) -> bool {
        self.groups
            .iter()
            .any(|group| group.trouble == Trouble::InCode)
    }

    #[cfg(test)]
    pub(super) fn text(&self) -> String {
        let lines = self.script.iter().map(|line| line.to_string());
        lines.collect::<Vec<_>>().join("\n")
    }
}

/// As tall as its rows, up to some of them.
fn short(rows: usize) -> Rems {
    rems(ROW * rows.min(SEEN) as f32 / 16.)
}

impl Anonymizer {
    pub(super) fn render_review(&self, cx: &mut Context<Self>) -> AnyElement {
        let (Some(reviewed), Some(run)) =
            (&self.review, self.engine.as_ref().and_then(Engine::run))
        else {
            return div().into_any_element();
        };
        let (_, new) = self.source.ways().unwrap_or_default();
        let wide = v_flex()
            .gap_5()
            .child(self.render_plan(reviewed, new))
            .children(self.render_found(reviewed, cx))
            .child(self.render_script(reviewed, cx));
        let [changed, stays] = reviewed.counts;
        let columns = v_flex()
            .gap_1()
            .child(heading(t("Columns")))
            .child(counted(t("They change"), grouped(changed as u64)))
            .child(counted(t("They stay as they are"), grouped(stays as u64)))
            .child(counted(t("In all"), grouped((changed + stays) as u64)).text_color(ui::muted()));
        let side = v_flex()
            .gap_5()
            .child(columns)
            .children(self.render_space(reviewed))
            .child(self.render_coverage(reviewed))
            .child(self.render_not_copied(reviewed, run.not_copied(), cx))
            .child(words::limits());
        let body = v_flex()
            .gap_5()
            .child(title(
                t("This is what is going to happen"),
                t("Until now there is only the temporary copy. When it starts, neither the backup nor the original database is touched."),
            ))
            .child(two(self.is_narrow(), wide, side));
        let back = button("database-anonymize-back", "Back to the columns")
            .ghost()
            .on_click(cx.listener(|this, _, _, cx| this.back(None, cx)));
        let editor = (!reviewed.has_values_in_code()).then(|| {
            button("database-anonymize-to-editor", "Open in the editor")
                .ghost()
                .on_click(cx.listener(|this, _, window, cx| this.send_script(window, cx)))
                .into_any_element()
        });
        let start = button("database-anonymize-begin", "Begin it")
            .primary()
            .icon(Icon::new(IconName::Play))
            .disabled(!reviewed.is_seen() || self.busy)
            .on_click(cx.listener(|this, _, _, cx| this.go_on(cx)));
        let status = match reviewed.is_seen() {
            true => "",
            false => t("Mark as read what was found."),
        };
        let last = editor.into_iter().chain([start.into_any_element()]);
        parts::page(
            body,
            parts::footer(
                Some(back.into_any_element()),
                line(status, ui::muted()).truncate().into_any_element(),
                last.collect(),
            ),
        )
    }

    fn render_plan(&self, reviewed: &Reviewed, new: &str) -> Div {
        let temporary = self.databases();
        let real = temporary.iter().filter(|(_, real)| *real);
        let real: Vec<_> = real.map(|(name, _)| name.as_str()).collect();
        let tables = words::count(reviewed.tables, "{count} table", "{count} tables");
        let steps = [
            (
                t("The temporary copy").to_owned(),
                t("{names}, with the real data.").replace("{names}", &real.join(", ")),
                t("Finished step").to_owned(),
            ),
            (
                t("Create “{name}”").replace("{name}", new),
                t("Empty and closed to others, with the same tables, keys, views and procedures.").into(),
                String::new(),
            ),
            (
                t("Fill it table by table, already changed").into(),
                t("The real values of the columns that change are never written in the new database: neither in its files nor in its log.").into(),
                format!("{tables}\n{}", words::rows(reviewed.rows)),
            ),
            (
                t("Check it").into(),
                t("It counts the rows of each table, compares them one by one with what was expected, checks the foreign keys and looks for original values.").into(),
                String::new(),
            ),
            (
                t("Drop the temporary copy").into(),
                t("Only then is the new one opened. If something fails before, you are asked what to do with it.").into(),
                String::new(),
            ),
        ];
        let steps = steps
            .into_iter()
            .enumerate()
            .map(|(at, (name, text, side))| {
                h_flex()
                    .items_start()
                    .gap_3()
                    .child(parts::mark(at + 1, at == 0, false))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(heading(name))
                            .child(line(text, ui::muted())),
                    )
                    .child(
                        line(side, ui::muted())
                            .flex_none()
                            .text_right()
                            .max_w(rems(140. / 16.)),
                    )
            });
        v_flex().gap_4().children(steps)
    }

    /// What was found, by kind, each to be marked as read.
    fn render_found(&self, reviewed: &Reviewed, cx: &mut Context<Self>) -> Option<Div> {
        if reviewed.groups.is_empty() {
            return None;
        }
        let groups = reviewed.groups.iter().enumerate().map(|(at, group)| {
            let seen = reviewed.seen.contains(&at);
            let leak = is_leak(group.trouble) || group.trouble == Trouble::InCode;
            let tone = if leak { ui::warning() } else { ui::muted() };
            let rows: Rc<Vec<(SharedString, String)>> = Rc::new(
                (group.found.iter())
                    .map(|(problem, times)| (problem.place.clone().into(), grouped(*times)))
                    .collect(),
            );
            let count = rows.len();
            let list = uniform_list(("database-anonymize-found-rows", at), count, {
                move |range, _, _| {
                    range
                        .map(|at| {
                            let (place, times) = &rows[at];
                            h_flex()
                                .w_full()
                                .h(rems(ROW / 16.))
                                .gap_3()
                                .text_xs()
                                .font_family(ui::mono())
                                .child(div().flex_1().min_w_0().truncate().child(place.clone()))
                                .child(div().flex_none().child(times.clone()))
                        })
                        .collect()
                }
            });
            let text = words::found(group.trouble, count);
            let read = Checkbox::new(("database-anonymize-found", at))
                .small()
                .checked(seen)
                .label(t(if leak {
                    "I have read it: leave it so"
                } else {
                    "I have read it"
                }))
                .on_click(cx.listener(move |this, on: &bool, _, cx| {
                    if let Some(reviewed) = &mut this.review {
                        match on {
                            true => reviewed.seen.insert(at),
                            false => reviewed.seen.remove(&at),
                        };
                    }
                    cx.notify();
                }));
            let again = is_leak(group.trouble).then(|| {
                let id = ("database-anonymize-again", at);
                gpui_kit::component::button::Button::new(id)
                    .debug_selector(move || format!("database-anonymize-again-{at}"))
                    .outline()
                    .xsmall()
                    .label(t("Decide them again"))
                    .on_click(cx.listener(move |this, _, _, cx| this.back(Some(at), cx)))
            });
            ui::card()
                .p_3()
                .gap_2()
                .when(leak && !seen, |card| {
                    card.border_color(ui::warning().opacity(0.35))
                })
                .child(parts::noted(IconName::TriangleAlert, tone, text))
                .child(
                    div()
                        .pl(rems(20. / 16.))
                        .child(list.h(short(count)).track_scroll(&group.scroll)),
                )
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_3()
                        .pl(rems(20. / 16.))
                        .child(
                            div()
                                .debug_selector(move || format!("database-anonymize-found-{at}"))
                                .child(read),
                        )
                        .children(again),
                )
        });
        Some(
            v_flex()
                .gap_2()
                .child(heading(t("What was found")))
                .children(groups),
        )
    }

    fn render_script(&self, reviewed: &Reviewed, cx: &mut Context<Self>) -> Div {
        let lines = reviewed.script.clone();
        let _ = cx;
        let wide = lines.len().to_string().len() as f32;
        let list = uniform_list(
            "database-anonymize-script",
            lines.len(),
            move |range, _, _| {
                range
                    .map(|at| {
                        let text = &lines[at];
                        let tone = match text.trim_start().starts_with("--") {
                            true => ui::muted(),
                            false => ui::fg(),
                        };
                        h_flex()
                            .w_full()
                            .h(ui::code_rems(18.))
                            .gap_3()
                            .whitespace_nowrap()
                            .child(
                                div()
                                    .flex_none()
                                    .w(ui::code_rems(wide * 8. + 4.))
                                    .text_right()
                                    .text_color(ui::faint())
                                    .child((at + 1).to_string()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .text_color(tone)
                                    .child(preview(text)),
                            )
                    })
                    .collect()
            },
        );
        v_flex()
            .gap_2()
            .child(heading(t("The script that is going to run")))
            .child(line(
                t(if reviewed.has_values_in_code() {
                    "It has the fixed texts you typed and the code of your database, with the real values that were found in it: that is why it can't go to the editor."
                } else {
                    "It has the code of your database and the fixed texts you typed, and none of the values that were read. Each batch checks first which database it is in."
                }),
                ui::muted(),
            ))
            .child(
                div()
                    .debug_selector(|| "database-anonymize-script".into())
                    .relative()
                    .h(rems(250. / 16.))
                    .py_2()
                    .rounded_lg()
                    .bg(ui::well())
                    .overflow_hidden()
                    .font_family(ui::mono())
                    .text_size(ui::code_rems(12.))
                    .child(list.size_full().px_2().track_scroll(&reviewed.scroll))
                    .vertical_scrollbar(&reviewed.scroll),
            )
    }

    fn render_space(&self, reviewed: &Reviewed) -> Option<Div> {
        let need = reviewed.review.need?;
        let text = match reviewed.review.free {
            Some(free) => t("Up to {need} more are needed, by an estimate; there are {free} free.")
                .replace("{free}", &human_size(free)),
            None => t("Up to {need} more are needed, by an estimate. This login can't see how much is free.").into(),
        };
        let short = reviewed.review.free.is_some_and(|free| free < need);
        let tone = if short { ui::warning() } else { ui::fg() };
        Some(
            v_flex()
                .gap_1p5()
                .child(heading(t("Room on the server's disk")))
                .child(line(text.replace("{need}", &human_size(need)), tone))
                .child(line(
                    t("What the temporary copy takes comes back when it is dropped."),
                    ui::muted(),
                )),
        )
    }

    fn render_coverage(&self, reviewed: &Reviewed) -> Div {
        v_flex()
            .gap_1p5()
            .child(heading(t("What was looked at")))
            .children(words::coverage(
                &reviewed.review.coverage,
                &reviewed.review.found,
                false,
            ))
    }

    fn render_not_copied(
        &self,
        reviewed: &Reviewed,
        left: &[NotCopied],
        cx: &mut Context<Self>,
    ) -> Div {
        let asks = left.iter().any(|one| one.effect == Effect::Asks);
        let moved = reviewed.review.moved_filters.iter().map(|name| NotCopied {
            effect: Effect::AsIs,
            name: name.clone(),
            what: String::new(),
        });
        let rows: Vec<_> = left.iter().cloned().chain(moved).collect();
        let count = rows.len();
        let list = uniform_list("database-anonymize-left-out", count, move |range, _, _| {
            range
                .map(|at| {
                    let one = &rows[at];
                    let row = if one.what.is_empty() {
                        let filter = "This filtered index will have other rows: its filter compares a column that changes.";
                        parts::noted(IconName::Info, ui::muted(), format!("{} · {}", one.name, t(filter)))
                            .text_xs()
                    } else {
                        left_out(one, IconName::X, ui::muted())
                    };
                    row.w_full().h(rems(LEFT / 16.)).overflow_hidden()
                })
                .collect()
        });
        let bring = asks.then(|| {
            button("database-anonymize-bring", "Bring some in…")
                .outline()
                .xsmall()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.back(None, cx);
                    this.show_left_out(cx);
                }))
        });
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .child(heading(t("Not copied, or not as it was")))
                    .child(line(grouped(count as u64), ui::muted())),
            )
            .child(
                div()
                    .relative()
                    .h(rems(LEFT * count.min(4) as f32 / 16.))
                    .child(list.size_full().pr_3().track_scroll(&reviewed.left))
                    .vertical_scrollbar(&reviewed.left),
            )
            .child(h_flex().children(bring))
    }

    /// To read it, not to run it: its proofs are of no database. In an editor
    /// it is a script as any other, and the assistant can read it.
    fn send_script(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        confirm(
            t("Open the script in the editor?"),
            vec![
                t("It is to read it: the server refuses it if you run it.").into(),
                t("It has the code of your database and the fixed texts you typed. Once in the editor, the assistant can read it as any script.").into(),
            ],
            t("Open in the editor"),
            move |window, cx| {
                let _ = this.update(cx, |this, cx| {
                    let Some(reviewed) = &this.review else {
                        return;
                    };
                    let lines = reviewed.script.iter().map(|line| line.as_ref());
                    let text = lines.collect::<Vec<_>>().join("\n");
                    let _ = this.view.update(cx, |view, cx| {
                        view.open_in_new_query(text, Some("master".into()), window, cx);
                    });
                });
            },
            window,
            cx,
        );
    }
}

/// Where a run is among what is drawn of it.
pub(super) fn is_before_new(phase: Phase) -> bool {
    matches!(phase, Phase::Lists | Phase::Search)
}
