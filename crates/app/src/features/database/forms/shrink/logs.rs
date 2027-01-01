//! The logs of the whole server, with most to give back first: one or several
//! at once.

use std::collections::HashMap;

use gentle_core::sql::scripts::Secret;
use gentle_core::sql::scripts::shrink::{
    self, Log, Wait, fell_short, log_size, logs_query, parse_logs,
};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::fields::{check, line, text};
use super::super::runner::{Page, Runner, explain};
use super::TYPED;
use super::words::{self, allowed, came, kept, size, sized, why};
use crate::shared::i18n::t;
use crate::shared::ui;

/// How tall the list can be before it scrolls.
const LIST: Rems = rems(300. / 16.);
const MODEL: Rems = rems(84. / 16.);
/// Narrower than in a database's own form, to leave the names their room.
const NUMBER: Rems = rems(66. / 16.);

pub(in super::super) struct Row {
    log: Log,
    chosen: bool,
    /// In MB; only for one that can be chosen.
    pub(in super::super) typed: Option<Entity<InputState>>,
}

/// A log that the last run had to shrink.
struct Ran {
    database: String,
    before: u64,
    target: u64,
}

pub(in super::super) struct ShrinkLogs {
    pub(in super::super) rows: Vec<Row>,
    /// Every database of the server is there.
    complete: bool,
    reading: bool,
    ran: Vec<Ran>,
}

impl ShrinkLogs {
    pub(in super::super) fn new() -> Self {
        Self {
            rows: Vec::new(),
            complete: true,
            reading: true,
            ran: Vec::new(),
        }
    }

    fn read(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        runner.form.reading = true;
        runner.unread = None;
        runner.ask(logs_query(), window, cx, |this, set, window, cx| {
            let logs = parse_logs(&set);
            let rows = logs.found.into_iter().map(|log| {
                let can = log.spare() > 0 && log.file.is_some();
                let proposed = log_size(log.used).to_string();
                Row {
                    chosen: false,
                    typed: can.then(|| text(proposed, "", window, cx)),
                    log,
                }
            });
            this.form.rows = rows.collect();
            this.form.complete = logs.complete;
            this.form.reading = false;
        });
    }

    /// The chosen ones, with the size to leave each at.
    fn chosen(&self, cx: &App) -> Result<Vec<(&Log, u64)>, String> {
        let mut chosen = Vec::new();
        for row in self.rows.iter().filter(|row| row.chosen) {
            let Some(typed) = &row.typed else {
                continue;
            };
            let (log, typed) = (&row.log, typed.read(cx).value());
            match sized(&log.database, &typed, log.used, log.size)? {
                Some(size) => chosen.push((log, size)),
                None => {
                    let text = t("“{file}”: type a size smaller than it has now.");
                    return Err(text.replace("{file}", &log.database));
                }
            }
        }
        Ok(chosen)
    }

    fn render_row(&self, at: usize, busy: bool, cx: &mut Context<Runner<Self>>) -> Div {
        let Row { log, chosen, typed } = &self.rows[at];
        let can = typed.is_some();
        let tone = if can { ui::fg() } else { ui::muted() };
        let number = |bytes: u64| line(size(bytes), tone).w(NUMBER).flex_none().text_right();
        let pick = check(
            ("database-form-log", at),
            log.database.clone(),
            *chosen,
            cx,
            move |form: &mut Self, on| form.rows[at].chosen = on,
        );
        let field = typed.as_ref().filter(|_| *chosen).map(|typed| {
            ui::field().child(Input::new(typed).appearance(false).small().disabled(busy))
        });
        let proposed = (can && field.is_none())
            .then(|| line(log_size(log.used).to_string(), ui::muted()).px_2());
        let note = match &log.file {
            None if log.spare() > 0 => Some(
                t("Its log has several files, or this login can't see them: shrink it from its own menu.")
                    .to_owned(),
            ),
            _ if can && log.wait != Wait::Nothing => Some(why(&log.wait)),
            _ => None,
        };
        v_flex()
            .py_0p5()
            .child(
                h_flex()
                    .gap_2()
                    .min_h(rems(34. / 16.))
                    .child(
                        div()
                            .debug_selector(move || format!("database-form-log-{at}"))
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .child(pick.disabled(!can)),
                    )
                    .child(number(log.size))
                    .child(number(log.used))
                    .child(number(log.spare()))
                    .child(
                        line(log.recovery.clone(), tone)
                            .w(MODEL)
                            .flex_none()
                            .truncate(),
                    )
                    .child(
                        div()
                            .w(TYPED)
                            .flex_none()
                            .children(field)
                            .children(proposed),
                    ),
            )
            .children(note.map(|note| line(note, ui::muted()).pl_6()))
    }

    fn render_list(&self, busy: bool, cx: &mut Context<Runner<Self>>) -> Div {
        let head = |text: &'static str| {
            line(t(text), ui::muted())
                .w(NUMBER)
                .flex_none()
                .text_right()
        };
        let rows: Vec<_> = (0..self.rows.len())
            .map(|at| self.render_row(at, busy, cx))
            .collect();
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .pr_2()
                    .child(line(t("Database"), ui::muted()).flex_1())
                    .child(head("Log"))
                    .child(head("In use"))
                    .child(head("To give back"))
                    .child(line(t("Recovery"), ui::muted()).w(MODEL).flex_none())
                    .child(
                        line(t("Leave it at (MB)"), ui::muted())
                            .w(TYPED)
                            .flex_none(),
                    ),
            )
            .child(
                v_flex()
                    .id("database-form-logs")
                    .max_h(LIST)
                    .pr_2()
                    .overflow_y_scroll()
                    .children(rows),
            )
    }
}

impl Page for ShrinkLogs {
    const MEASURED: bool = true;
    const SHOWS_NO_SCRIPT: bool = false;

    fn title(&self) -> String {
        t("Shrink logs").into()
    }

    /// The ones the question of a production server has to name.
    fn database(&self, _: &App) -> Option<String> {
        let chosen = self.rows.iter().filter(|row| row.chosen);
        let names: Vec<_> = chosen.map(|row| row.log.database.as_str()).collect();
        Some(names.join(", "))
    }

    fn load(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        Self::read(runner, window, cx);
    }

    fn script(&self, _: Secret, cx: &App) -> Result<String, String> {
        if self.reading {
            // The list says it.
            return Err(String::new());
        }
        let chosen = self.chosen(cx)?;
        if chosen.is_empty() {
            return Err(t("Choose at least one database.").into());
        }
        let shrinks = chosen.iter().filter_map(|(log, size)| log.shrink(*size));
        shrink::script(&shrinks.collect::<Vec<_>>()).map_err(explain)
    }

    fn if_stopped(&self, _: &App) -> String {
        t("The ones already shrunk stay so, and no data is lost by stopping. The rest stay as they were.")
            .into()
    }

    fn ran(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        let form = &mut runner.form;
        let chosen = form.chosen(cx).unwrap_or_default();
        let ran = chosen.into_iter().map(|(log, target)| Ran {
            database: log.database.clone(),
            before: log.size,
            target,
        });
        form.ran = ran.collect();
        Self::read(runner, window, cx);
    }

    fn fields(runner: &Runner<Self>, cx: &mut Context<Runner<Self>>) -> Div {
        let (form, busy) = (&runner.form, runner.is_running());
        v_flex()
            .gap_3()
            .child(line(
                t("The logs with most to give back first. The size proposed for each leaves it room to work without growing again at once."),
                ui::fg(),
            ))
            .when(form.reading && form.rows.is_empty() && runner.unread.is_none(), |fields| {
                fields.child(line(t("Reading the server's logs…"), ui::muted()))
            })
            .when(!form.reading && form.rows.is_empty(), |fields| {
                fields.child(line(
                    t("This login can't see any database whose log could be shrunk."),
                    ui::muted(),
                ))
            })
            .when(!form.rows.is_empty(), |fields| fields.child(form.render_list(busy, cx)))
            .when(!form.complete, |fields| {
                let text = "This login can't see the whole server: only the databases it can enter are here.";
                fields.child(
                    line(t(text), ui::warning())
                        .debug_selector(|| "database-form-partial".into()),
                )
            })
            .child(line(t(allowed()), ui::muted()))
    }

    fn told(runner: &Runner<Self>, _: &mut Context<Runner<Self>>) -> Option<Div> {
        let form = &runner.form;
        if form.ran.is_empty() || runner.is_running() {
            return None;
        }
        if form.reading {
            return Some(words::not_read(runner.unread.is_some() || runner.is_gone()));
        }
        let now: HashMap<_, _> = (form.rows.iter())
            .map(|row| (row.log.database.as_str(), &row.log))
            .collect();
        let rows = form.ran.iter().filter_map(|ran| {
            let log = now.get(ran.database.as_str())?;
            // After an error or a stop, that is why.
            let short = runner.went_well() && fell_short(log.size, ran.target);
            let short = short.then(|| {
                let text = kept(&log.wait);
                let selector = format!("database-form-short: {text}");
                line(text, ui::warning()).debug_selector(move || selector)
            });
            Some(
                v_flex()
                    .child(came(&ran.database, ran.before, log.size))
                    .children(short),
            )
        });
        Some(v_flex().gap_1().children(rows))
    }
}
