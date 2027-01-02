//! The last step: the new database is ready, what was done and what nobody has
//! to forget. Its report has names and numbers, and no value.

use std::time::Duration;

use gentle_core::sql::anonymize::Rule;
use gentle_core::sql::anonymize::run::{By, Report};
use gentle_core::sql::anonymize::script::{NO_MATCHES, Trouble};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::forms::Form;
use super::columns::{by_rule, left_out};
use super::parts::{self, button, counted, grouped, heading, line, noted, title, two};
use super::{Anonymizer, words};
use crate::shared::i18n::t;
use crate::shared::ui;

/// What the checks at the end prove of the rows, and no more.
const ROWS: &str = "Every table has as many rows as the original. They were compared with the expected ones, without how many times an equal one is repeated and without the columns that were emptied or that the server writes. The server checked the foreign keys it had checked in the original.";

/// How many of a list are drawn: the report has them all.
const SHOWN: usize = 12;

pub(super) struct Finished {
    pub(super) report: Report,
    tables: usize,
    rows: u64,
    took: Duration,
    copied: bool,
}

/// How to delete a file of the server, by its path: on Windows or not.
fn remove(path: &str) -> String {
    if path.starts_with('/') {
        format!("rm '{}'", path.replace('\'', r"'\''"))
    } else {
        format!("Remove-Item -LiteralPath '{}'", path.replace('\'', "''"))
    }
}

/// Who decided it, in words.
fn by(by: By) -> &'static str {
    t(match by {
        By::Proposal => "proposed by the app and confirmed",
        By::Person => "chosen by you",
        By::Key => "by its foreign key",
        By::Server => "the server writes it",
    })
}

impl Finished {
    pub(super) fn new(report: Report, (tables, rows, took): (usize, u64, Duration)) -> Self {
        Self {
            report,
            tables,
            rows,
            took,
            copied: false,
        }
    }

    fn changed(&self) -> usize {
        let columns = self.report.columns.iter();
        columns.filter(|one| one.rule != Rule::Keep).count()
    }

    fn accepted(&self, trouble: Trouble) -> usize {
        let accepted = self.report.accepted.iter();
        accepted.filter(|(one, _)| one.trouble == trouble).count()
    }

    /// As a text, with all that isn't a value: not even the fixed texts.
    pub(super) fn text(&self, person: &str) -> String {
        let report = &self.report;
        let mut text = format!(
            "{}\n\n",
            t("Anonymized copy: {name}").replace("{name}", &report.new)
        );
        let mut line = |line: String| {
            text.push_str(&line);
            text.push('\n');
        };
        if let Some(path) = &report.backup {
            line(
                t("From the backup {path}, which still has the real data.").replace("{path}", path),
            );
        }
        line(self.summary());
        line(t("Decided by {person}.").replace("{person}", person));
        line(String::new());
        line(self.checked());
        line(t(ROWS).into());
        line(words::looked(&report.coverage));
        line(
            t(if report.accepted.is_empty() {
                NO_MATCHES
            } else {
                "What was found, and you let be:"
            })
            .into(),
        );
        for (problem, times) in &report.accepted {
            let place = words::plain(&problem.place);
            line(format!(
                "- {place}: {} ({})",
                t(problem.trouble.text()),
                grouped(*times)
            ));
        }
        for name in &report.coverage.sampled {
            let text = t("- {name}: only a million rows were looked at inside its texts.");
            line(text.replace("{name}", &words::plain(name)));
        }
        line(format!("\n{}", t("Columns")));
        for one in &report.columns {
            let place = words::plain(&one.place);
            line(format!(
                "- {place}: {} ({})",
                t(one.rule.label()),
                by(one.by)
            ));
        }
        line(format!("\n{}", t("Not copied, or not as it was")));
        for one in &report.not_copied {
            let what = match gentle_core::sql::anonymize::told(&one.what) {
                Some(told) => t(told.text).replace("{name}", told.name),
                None => one.what.clone(),
            };
            line(format!("- {} {what}", words::plain(&one.name)).replace("-  ", "- "));
        }
        for failed in &report.failed {
            line(format!("- {}", words::failure(failed)));
        }
        line(format!("\n{}", t("What this doesn't guarantee")));
        for limit in words::LIMITS {
            line(format!("- {}", t(limit)));
        }
        text
    }

    fn summary(&self) -> String {
        format!(
            "{}, {}. {}. {}",
            words::count(self.tables, "{count} table", "{count} tables"),
            words::rows(self.rows),
            ui::format_duration(self.took.as_millis() as u64),
            t("The temporary copy was dropped.")
        )
    }

    fn checked(&self) -> String {
        words::count(
            self.changed(),
            "In the column that changed no original value was found.",
            "In the {count} columns that changed no original value was found.",
        )
    }
}

impl Anonymizer {
    pub(super) fn render_done(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(finished) = &self.finished else {
            return div().into_any_element();
        };
        let report = &finished.report;
        let head = title(
            t("“{name}” is ready").replace("{name}", &report.new),
            finished.summary(),
        );
        let head = h_flex()
            .items_start()
            .gap_2()
            .child(
                div().pt(rems(3. / 16.)).child(
                    Icon::new(IconName::CircleCheck)
                        .small()
                        .text_color(ui::success()),
                ),
            )
            .child(head.flex_1().min_w_0());
        let wide = v_flex()
            .gap_5()
            .child(self.render_checked(finished))
            .children(self.render_accepted(finished))
            .child(self.render_rules(finished))
            .children(self.render_missing(finished));
        let side = v_flex()
            .gap_5()
            .children(self.render_backup_left(finished, cx))
            .child(words::limits())
            .child(self.render_share(cx));
        let body = v_flex()
            .debug_selector(|| "database-anonymize-done".into())
            .gap_5()
            .child(head)
            .child(two(self.is_narrow(), wide, side));
        let save = button("database-anonymize-save", "Save the report…")
            .ghost()
            .icon(Icon::new(IconName::Save))
            .on_click(cx.listener(|this, _, window, cx| this.save_report(window, cx)));
        let open = button("database-anonymize-open", "Open a query")
            .primary()
            .on_click(cx.listener(|this, _, window, cx| {
                let Some(finished) = &this.finished else {
                    return;
                };
                let new = finished.report.new.clone();
                let _ = this.view.update(cx, |view, cx| {
                    view.open_in_new_query(String::new(), Some(new), window, cx);
                });
            }));
        parts::page(
            body,
            parts::footer(
                Some(save.into_any_element()),
                div().into_any_element(),
                vec![open.into_any_element()],
            ),
        )
    }

    fn render_checked(&self, finished: &Finished) -> Div {
        let report = &finished.report;
        let fine = |text: String| noted(IconName::CircleCheck, ui::success(), text);
        let mut lines = vec![fine(finished.checked())];
        let except = [Trouble::Dealt, Trouble::MayRepeat, Trouble::Kept];
        let except: usize = except.into_iter().map(|one| finished.accepted(one)).sum();
        if except > 0 {
            lines.push(noted(
                IconName::Info,
                ui::muted(),
                t("This isn't said of the ones whose invented values may be a real one of another, nor of the values that stayed for saying nothing of anyone: they are below."),
            ));
        }
        lines.push(fine(t(ROWS).into()));
        lines.extend(words::coverage(&report.coverage, &report.accepted, true));
        v_flex()
            .gap_2()
            .child(heading(t("What was checked")))
            .children(lines)
    }

    /// What was found before starting and the person let be.
    fn render_accepted(&self, finished: &Finished) -> Option<Div> {
        let accepted = &finished.report.accepted;
        if accepted.is_empty() {
            return None;
        }
        let rows = accepted.iter().take(SHOWN).map(|(problem, times)| {
            let text = format!("{} ({})", t(problem.trouble.text()), grouped(*times));
            v_flex()
                .child(
                    div()
                        .truncate()
                        .text_xs()
                        .font_family(ui::mono())
                        .child(words::plain(&problem.place)),
                )
                .child(line(text, ui::muted()))
        });
        Some(
            v_flex()
                .gap_2()
                .child(heading(t("What was found, and you let be:")))
                .children(rows)
                .children(more(accepted.len())),
        )
    }

    fn render_rules(&self, finished: &Finished) -> Div {
        let columns = &finished.report.columns;
        let changed = by_rule(
            columns
                .iter()
                .map(|one| one.rule)
                .filter(|one| *one != Rule::Keep),
        );
        let kept = |who: By| {
            let kept = columns
                .iter()
                .filter(move |one| one.rule == Rule::Keep && one.by == who);
            kept.count()
        };
        let by_app = kept(By::Proposal) + kept(By::Key) + kept(By::Server);
        let mine: Vec<_> = (columns.iter())
            .filter(|one| one.rule == Rule::Keep && one.by == By::Person)
            .collect();
        let person = words::person(&self.origin.connection);
        v_flex()
            .gap_5()
            .child(
                v_flex().child(heading(t("What changed"))).children(
                    changed
                        .into_iter()
                        .map(|(rule, count)| counted(t(rule.label()), grouped(count as u64))),
                ),
            )
            .child(
                v_flex()
                    .child(heading(t("What stayed as it was")))
                    .child(counted(
                        v_flex()
                            .child(t("Without signs of personal data"))
                            .child(line(
                                t("Proposed by the app, confirmed all at once by {person}")
                                    .replace("{person}", &person),
                                ui::muted(),
                            )),
                        grouped(by_app as u64),
                    ))
                    .children(mine.iter().take(SHOWN).map(|one| {
                        counted(
                            v_flex()
                                .child(
                                    div()
                                        .truncate()
                                        .text_xs()
                                        .font_family(ui::mono())
                                        .child(words::plain(&one.place)),
                                )
                                .child(line(
                                    t("decided by {person}").replace("{person}", &person),
                                    ui::muted(),
                                )),
                            "",
                        )
                        .py_1()
                    }))
                    .children(more(mine.len())),
            )
    }

    /// What the server didn't create, and what isn't copied.
    fn render_missing(&self, finished: &Finished) -> Option<Div> {
        let report = &finished.report;
        if report.failed.is_empty() && report.not_copied.is_empty() {
            return None;
        }
        let failed = report.failed.iter().take(SHOWN).map(|failed| {
            noted(
                IconName::TriangleAlert,
                ui::warning(),
                words::failure(failed),
            )
        });
        let left = report.not_copied.iter().take(SHOWN);
        Some(
            v_flex()
                .gap_2()
                .when(!report.failed.is_empty(), |list| {
                    list.child(heading(t("The server didn't create this code")))
                })
                .children(failed)
                .children(more(report.failed.len()))
                .child(heading(t("Not copied, or not as it was")))
                .children(left.map(|one| left_out(one, IconName::X, ui::muted())))
                .children(more(report.not_copied.len())),
        )
    }

    fn render_backup_left(&self, finished: &Finished, cx: &mut Context<Self>) -> Option<Div> {
        let path = finished.report.backup.as_ref()?;
        let command = remove(path);
        let copied = command.clone();
        let copy = Button::new("database-anonymize-copy")
            .debug_selector(|| "database-anonymize-copy".into())
            .outline()
            .small()
            .icon(Icon::new(IconName::Copy))
            .label(t(if finished.copied { "Copied" } else { "Copy" }))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                if let Some(finished) = &mut this.finished {
                    finished.copied = true;
                }
                cx.notify();
            }));
        Some(
            ui::card()
                .debug_selector(|| "database-anonymize-backup-left".into())
                .p_3()
                .gap_2()
                .border_color(ui::warning().opacity(0.35))
                .child(
                    noted(
                        IconName::TriangleAlert,
                        ui::warning(),
                        t("The backup still has the real data"),
                    )
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ui::warning()),
                )
                .child(line(
                    t("It is on this server, with the data of all your customers, and this app doesn't delete backup files. If you don't need it here any more, delete it on the server:"),
                    ui::fg(),
                ))
                .child(ui::well_box().px_3().py_2().child(command))
                .child(h_flex().child(copy))
                .child(line(
                    t("If it went through another computer before getting here, delete it there too."),
                    ui::muted(),
                )),
        )
    }

    fn render_share(&self, cx: &mut Context<Self>) -> Div {
        let new = self.finished.as_ref().map(|one| one.report.new.clone());
        let new = new.unwrap_or_default();
        let text = t("Make the backup of “{name}”, not of the original.").replace("{name}", &new);
        let backup = button("database-anonymize-make-backup", "Make a backup…")
            .outline()
            .on_click(cx.listener(move |this, _, window, cx| {
                let form = Form::Backup {
                    database: new.clone(),
                };
                let _ = this
                    .view
                    .update(cx, |view, cx| view.open_form(form, window, cx));
            }));
        v_flex()
            .gap_2()
            .child(heading(t("To share it")))
            .child(line(text, ui::fg()))
            .child(h_flex().child(backup))
    }

    fn save_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(finished) = &self.finished else {
            return;
        };
        let text = finished.text(&words::person(&self.origin.connection));
        let _ = self.view.update(cx, |view, cx| {
            let made = move || Ok((text.into_bytes(), Vec::new()));
            view.save_as("txt", made, window, cx);
        });
    }
}

fn more(count: usize) -> Option<Div> {
    let more = count.checked_sub(SHOWN).filter(|more| *more > 0)?;
    let text = words::count(
        more,
        "… and {count} more, in the report",
        "… and {count} more ones, in the report",
    );
    Some(line(text, ui::muted()))
}
