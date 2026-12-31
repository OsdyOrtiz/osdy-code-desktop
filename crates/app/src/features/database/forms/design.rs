//! Making the changes to a table's design: what they can cause, from the
//! design alone and from its data, and the script, the only one that runs.
//!
//! The data is looked at on a connection of its own whose database is
//! `master`, where every type converts as in a new one. A question without an
//! answer is said as such, never as nothing found.

use std::rc::Rc;
use std::time::Duration;

use gentle_core::sql::design::{
    Changes, Check, Design, Finding, Meaning, Problem, SCANNED, Severity, Warning, checks, script,
    warnings,
};
use gentle_core::sql::library::Outcome;
use gentle_core::sql::scripts::Secret;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::*;

use super::super::design::{grouped, say_warning};
use super::super::edits::Apart;
use super::super::view::{DatabaseView, Origin};
use super::fields::{check, field, line, text};
use super::runner::{Ended, Page, Runner, open_on};
use crate::shared::i18n::t;
use crate::shared::ui;

/// Who to tell how the script ended, with its text.
type Made = Rc<dyn Fn(String, Outcome, Duration, &mut Window, &mut App)>;

/// How a question to the data is going.
enum Is {
    Looking,
    Found(Finding),
    /// Why there is no answer.
    Failed(String),
    /// The person didn't wait.
    Stopped,
}

struct Look {
    check: Check,
    is: Is,
}

impl Look {
    /// `None` while nobody knows. Without an answer, that of what it was
    /// looking for.
    fn severity(&self) -> Option<Severity> {
        let feared = || Finding {
            column: String::new(),
            meaning: self.check.meaning,
            count: 1,
            longest: None,
            whole: false,
        };
        match &self.is {
            Is::Looking => None,
            Is::Found(finding) => Some(finding.severity()),
            Is::Failed(_) | Is::Stopped => Some(feared().severity()),
        }
    }
}

pub(in super::super) struct DesignChanges {
    design: Rc<Design>,
    changes: Changes,
    looks: Vec<Look>,
    /// Dropping it closes its connection and stops the questions.
    looking: Option<Task<()>>,
    /// The table's name, typed to confirm that data goes.
    confirmed: Entity<InputState>,
    /// It never runs twice.
    made: bool,
    ended: Made,
}

pub(in super::super) fn open_design_changes(
    design: Rc<Design>,
    changes: Changes,
    ended: Made,
    origin: &Origin,
    window: &mut Window,
    cx: &mut Context<DatabaseView>,
) {
    let (to, master) = (origin.at(&design.database), origin.clone());
    let form = move |window: &mut Window, cx: &mut Context<Runner<DesignChanges>>| {
        DesignChanges::new(design, changes, ended, &master, window, cx)
    };
    open_on(to, form, window, cx);
}

impl DesignChanges {
    fn new(
        design: Rc<Design>,
        changes: Changes,
        ended: Made,
        origin: &Origin,
        window: &mut Window,
        cx: &mut Context<Runner<Self>>,
    ) -> Self {
        let found = checks(&design, &changes);
        let looking = (!found.is_empty()).then(|| {
            let apart = Apart::open(origin, "master");
            look(apart, found.clone(), window, cx)
        });
        let looks = found.into_iter().map(|check| Look {
            check,
            is: Is::Looking,
        });
        Self {
            looks: looks.collect(),
            looking,
            confirmed: text("", "", window, cx),
            design,
            changes,
            made: false,
            ended,
        }
    }

    fn is_looking(&self) -> bool {
        self.looks.iter().any(|look| matches!(look.is, Is::Looking))
    }

    fn stop_looking(&mut self) {
        self.looking = None;
        for look in &mut self.looks {
            if matches!(look.is, Is::Looking) {
                look.is = Is::Stopped;
            }
        }
    }

    fn has(&self, severity: Severity) -> bool {
        let known = warnings(&self.design, &self.changes);
        known.iter().any(|warning| warning.severity() == severity)
            || (self.looks.iter()).any(|look| look.severity() == Some(severity))
    }

    fn index(&self, column: &str) -> Option<usize> {
        let mut columns = self.design.columns.iter();
        columns.position(|other| other.name == column)
    }

    fn fills(&self, column: usize) -> bool {
        (self.changes.edit(column)).is_some_and(|edit| edit.fill_nulls)
    }

    /// What the rows with `NULL` would get, if they were given the default.
    fn filling(&self, column: usize) -> Option<String> {
        let mut changes = self.changes.clone();
        changes.fill_nulls(&self.design, column, true);
        let name = &self.design.columns[column].name;
        let found = warnings(&self.design, &changes);
        found.into_iter().find_map(|warning| match warning {
            Warning::FillsNulls { column, value } if column == *name => Some(value),
            _ => None,
        })
    }

    /// The type a column will have, and what its length counts.
    fn becomes(&self, column: &str) -> (String, bool) {
        let edit = self.index(column).and_then(|at| self.changes.edit(at));
        let to = edit.and_then(|edit| Some(edit.declared.as_ref()?.text.clone()));
        let to = to.unwrap_or_default();
        let alias = self.design.aliases.iter().find(|alias| {
            let whole = format!("{}.{}", alias.schema, alias.name);
            whole == to || alias.name == to
        });
        let base = alias.map_or(&*to, |alias| &*alias.base);
        let characters = base.starts_with("nchar") || base.starts_with("nvarchar");
        (to, characters)
    }

    /// What a question looks for, as the words of its answer.
    fn words(&self, look: &Look) -> String {
        let column = &look.check.for_column;
        let (to, characters) = self.becomes(column);
        let fill = |text: &'static str| {
            let limit = match look.check.meaning {
                Meaning::TooLong(limit) => grouped(limit.into()),
                _ => String::new(),
            };
            t(text)
                .replace("{column}", column)
                .replace("{limit}", &limit)
                .replace("{type}", &to)
        };
        let finding = match &look.is {
            Is::Found(finding) => finding,
            is => {
                let what = fill(match (look.check.meaning, characters) {
                    (Meaning::Null, _) => "{column}, rows with NULL",
                    (Meaning::TooLong(_), true) => {
                        "{column}, values longer than {limit} characters"
                    }
                    (Meaning::TooLong(_), false) => "{column}, values longer than {limit} bytes",
                    (Meaning::DoesNotConvert, _) => "{column}, values that aren't a {type}",
                    (Meaning::Changes, _) => "{column}, values that change as a {type}",
                    (Meaning::Blank, _) => "{column}, empty texts",
                });
                return match is {
                    Is::Failed(why) => {
                        t("{what}: it couldn't be checked, so it isn't known. {error}")
                            .replace("{what}", &what)
                            .replace("{error}", why)
                    }
                    Is::Stopped => {
                        t("{what}: it wasn't checked, so it isn't known.").replace("{what}", &what)
                    }
                    _ => what,
                };
            }
        };
        let (one, many, none) = match (look.check.meaning, characters) {
            (Meaning::Null, _) => (
                "{column}: {count} row has NULL.",
                "{column}: {count} rows have NULL.",
                "{column}: no row has NULL.",
            ),
            (Meaning::TooLong(_), true) => (
                "{column}: {count} value is longer than {limit} characters; it has {longest}.",
                "{column}: {count} values are longer than {limit} characters; the longest has {longest}.",
                "{column}: no value is longer than {limit} characters.",
            ),
            (Meaning::TooLong(_), false) => (
                "{column}: {count} value is longer than {limit} bytes; it has {longest}.",
                "{column}: {count} values are longer than {limit} bytes; the longest has {longest}.",
                "{column}: no value is longer than {limit} bytes.",
            ),
            (Meaning::DoesNotConvert, _) => (
                "{column}: {count} value can't be a {type}.",
                "{column}: {count} values can't be a {type}.",
                "{column}: every value can be a {type}.",
            ),
            (Meaning::Changes, _) => (
                "{column}: {count} value would be kept as something else in a {type}, and what it was is lost.",
                "{column}: {count} values would be kept as something else in a {type}, and what they were is lost.",
                "{column}: every value stays the same as a {type}.",
            ),
            (Meaning::Blank, _) => (
                "{column}: {count} empty text would become 0 or 1900-01-01.",
                "{column}: {count} empty texts would become 0 or 1900-01-01.",
                "{column}: there are no empty texts.",
            ),
        };
        let mut words = fill(match finding.count {
            0 => none,
            1 => one,
            _ => many,
        })
        .replace("{count}", &grouped(finding.count))
        .replace("{longest}", &grouped(finding.longest.unwrap_or_default()));
        let filled =
            finding.meaning == Meaning::Null && self.index(column).is_some_and(|at| self.fills(at));
        if finding.count > 0 && finding.severity() == Severity::Careful && !filled {
            let refused = t("The server would refuse the change, and nothing would be written.");
            words = format!("{words} {refused}");
        }
        if !finding.whole {
            let text = match finding.count {
                0 => fill("{column}: nothing found"),
                _ => words,
            };
            let only =
                t("Only the first {rows} rows were looked at: there can be more in the rest.");
            words =
                format!("{text}. {}", only.replace("{rows}", &grouped(SCANNED))).replace("..", ".");
        }
        words
    }

    /// The choice of giving the default to the rows with `NULL`.
    fn render_fill(&self, look: &Look, cx: &mut Context<Runner<Self>>) -> Option<AnyElement> {
        let nothing = matches!(&look.is, Is::Found(found) if found.count == 0 && found.whole);
        if look.check.meaning != Meaning::Null || nothing {
            return None;
        }
        let at = self.index(&look.check.for_column)?;
        let Some(value) = self.filling(at) else {
            let text = t("Give the column a default to be able to put it in those rows.");
            return Some(line(text, ui::muted()).into_any_element());
        };
        let label = t("Give {value} to the rows with NULL").replace("{value}", &value);
        let set = move |form: &mut Self, on| {
            let design = form.design.clone();
            form.changes.fill_nulls(&design, at, on);
        };
        let choice = check(("database-design-fill", at), label, self.fills(at), cx, set);
        Some(
            div()
                .debug_selector(move || format!("database-design-fill-{at}"))
                .child(choice)
                .into_any_element(),
        )
    }

    /// The way to what still says a name that changes.
    fn render_uses(&self, warning: &Warning, cx: &mut Context<Runner<Self>>) -> Option<Div> {
        let old = match warning {
            Warning::Renames { column, .. } => column,
            Warning::RenamesTable { .. } => &self.design.table,
            _ => return None,
        };
        let (database, old) = (self.design.database.clone(), old.clone());
        let id = format!("database-design-uses-{old}");
        let selector = id.clone();
        let search = Button::new(SharedString::from(id))
            .debug_selector(move || selector)
            .outline()
            .xsmall()
            .icon(Icon::new(IconName::CodeXml))
            .label(t("Search where it is used"))
            .on_click(cx.listener(move |this, _, window, cx| {
                let (database, old) = (Some(database.clone()), Some(old.clone()));
                this.leave_for(
                    move |view, window, cx| view.open_search(database, old, window, cx),
                    window,
                    cx,
                );
            }));
        Some(h_flex().child(search))
    }

    /// What was found of a severity, the data's own first.
    fn render_group(
        &self,
        severity: Severity,
        known: &[Warning],
        cx: &mut Context<Runner<Self>>,
    ) -> Option<Div> {
        let (icon, tone, title, selector) = match severity {
            Severity::Blocked => (
                IconName::Ban,
                ui::danger(),
                "It can't be done",
                "database-design-blocked",
            ),
            Severity::LosesData => (
                IconName::TriangleAlert,
                ui::danger(),
                "Data is lost",
                "database-design-loses",
            ),
            Severity::Careful => (
                IconName::CircleAlert,
                ui::warning(),
                "Careful",
                "database-design-careful",
            ),
            Severity::Info => (
                IconName::Info,
                ui::muted(),
                "Good to know",
                "database-design-info",
            ),
        };
        let mut items = Vec::new();
        for look in &self.looks {
            if look.severity() == Some(severity) {
                let item = v_flex().gap_1().child(line(self.words(look), ui::fg()));
                items.push(item.children(self.render_fill(look, cx)));
            }
        }
        for warning in known.iter().filter(|known| known.severity() == severity) {
            // The data has answered that one.
            let asked = |column: &String| {
                let mut looks = self.looks.iter();
                looks.any(|look| {
                    look.check.meaning == Meaning::Null && look.check.for_column == *column
                })
            };
            if matches!(warning, Warning::ForbidsNull { column } if asked(column)) {
                continue;
            }
            let item = v_flex().gap_1().child(line(say_warning(warning), ui::fg()));
            items.push(item.children(self.render_uses(warning, cx)));
        }
        if items.is_empty() {
            return None;
        }
        let head = h_flex()
            .gap_1p5()
            .text_xs()
            .font_weight(FontWeight::MEDIUM)
            .text_color(tone)
            .child(Icon::new(icon).xsmall())
            .child(t(title));
        Some(
            v_flex()
                .debug_selector(move || selector.into())
                .gap_1()
                .child(head)
                .child(v_flex().pl(rems(20. / 16.)).gap_1().children(items)),
        )
    }

    fn render_looking(&self, cx: &mut Context<Runner<Self>>) -> Option<Div> {
        if !self.is_looking() {
            return None;
        }
        let waiting = self.looks.iter().filter(|look| look.severity().is_none());
        let stop = Button::new("database-design-stop-looking")
            .debug_selector(|| "database-design-stop-looking".into())
            .ghost()
            .xsmall()
            .label(t("Stop looking"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.form.stop_looking();
                this.changed(window, cx);
            }));
        let head = h_flex()
            .gap_1p5()
            .text_xs()
            .text_color(ui::muted())
            .child(Spinner::new().xsmall())
            .child(div().flex_1().child(t("Looking at the table's data…")))
            .child(stop);
        let waiting = waiting.map(|look| line(self.words(look), ui::muted()));
        Some(
            v_flex()
                .debug_selector(|| "database-design-looking".into())
                .gap_1()
                .child(head)
                .child(v_flex().pl(rems(20. / 16.)).gap_1().children(waiting)),
        )
    }
}

/// Ask the data, one question after the other.
fn look(
    apart: Apart,
    checks: Vec<Check>,
    window: &mut Window,
    cx: &mut Context<Runner<DesignChanges>>,
) -> Task<()> {
    cx.spawn_in(window, async move |this, cx| {
        let ready = apart.ready().await;
        for (at, check) in checks.into_iter().enumerate() {
            let answer = match &ready {
                Ok(()) => apart.ask(check.sql.clone()).await,
                Err(why) => Err(why.clone()),
            };
            let is = match answer.map(|rows| check.parse(&rows)) {
                Ok(Some(finding)) => Is::Found(finding),
                Ok(None) => Is::Failed(t("The server answered something else.").into()),
                Err(why) => Is::Failed(why),
            };
            let told = this.update_in(cx, |this, window, cx| {
                this.form.looks[at].is = is;
                this.changed(window, cx);
            });
            if told.is_err() {
                return;
            }
        }
    })
}

impl Page for DesignChanges {
    const SAYS_WRITTEN: bool = true;

    fn title(&self) -> String {
        t("Change the design of {table}").replace(
            "{table}",
            &format!("{}.{}", self.design.schema, self.design.table),
        )
    }

    fn database(&self, _: &App) -> Option<String> {
        Some(self.design.database.clone())
    }

    fn opens_in(&self) -> Option<&str> {
        Some(&self.design.database)
    }

    fn script(&self, _: Secret, cx: &App) -> Result<String, String> {
        if self.made {
            return Err(t("The changes are made.").into());
        }
        let script = script(&self.design, &self.changes).map_err(|problem| {
            t(match problem {
                Problem::Blocked(_) => {
                    "There is no script while something can't be done. Close and take that change back."
                }
                _ => "The changes can't be made as they are. Close and check them.",
            })
            .to_owned()
        })?;
        if self.is_looking() {
            return Err(t("Wait for the data to be looked at, or stop looking.").into());
        }
        let name = &self.design.table;
        if self.has(Severity::LosesData) && self.confirmed.read(cx).value() != *name {
            let text = t("Type “{name}” to confirm that its data is lost.");
            return Err(text.replace("{name}", name));
        }
        Ok(script)
    }

    fn draft(&self) -> String {
        match self.made {
            true => String::new(),
            false => script(&self.design, &self.changes).unwrap_or_default(),
        }
    }

    fn if_stopped(&self, _: &App) -> String {
        t("It isn't known whether the changes were made: read the design again to see what the server has.")
            .into()
    }

    fn ended(&self) -> Option<Ended> {
        let sql = script(&self.design, &self.changes).ok()?;
        let ended = self.ended.clone();
        Some(Rc::new(move |outcome, elapsed, window, cx| {
            ended(sql.clone(), outcome, elapsed, window, cx);
        }))
    }

    fn done(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        runner.form.made = true;
        if runner.said_nothing() {
            // Not while the dialog is being updated.
            window.defer(cx, |window, cx| window.close_dialog(cx));
        }
    }

    fn fields(runner: &Runner<Self>, cx: &mut Context<Runner<Self>>) -> Div {
        let form = &runner.form;
        let place = t("Server {server}, database {database}.")
            .replace("{server}", &runner.origin().connection.server)
            .replace("{database}", &form.design.database);
        let counts = form.changes.counts();
        let counts = t("Columns changed: {changed} · dropped: {dropped} · added: {added}. All of it is done, or nothing.")
            .replace("{changed}", &counts.changed.to_string())
            .replace("{dropped}", &counts.dropped.to_string())
            .replace("{added}", &counts.added.to_string());
        let head = v_flex()
            .gap_1()
            .child(line(place, ui::fg()))
            .child(line(counts, ui::muted()));
        if form.made {
            return head;
        }
        let known = warnings(&form.design, &form.changes);
        let groups = [
            Severity::Blocked,
            Severity::LosesData,
            Severity::Careful,
            Severity::Info,
        ];
        let asks = form.has(Severity::LosesData) && !form.has(Severity::Blocked);
        let mut found = Vec::new();
        for severity in groups {
            found.extend(form.render_group(severity, &known, cx));
            // Under what is lost: the rest may not fit on the screen.
            if severity == Severity::LosesData && asks {
                found.push(field(
                    "Type the table's name to confirm",
                    &form.confirmed,
                    runner.is_running(),
                ));
            }
        }
        v_flex()
            .gap_3()
            .child(head)
            .children(form.render_looking(cx))
            .children(found)
    }
}

#[cfg(test)]
mod tests;
