//! What a database's page shows: what needs attention, its files, its backups,
//! its facts and its largest tables, each with its own way of not being known.

use gentle_core::sql::properties::{Backup, Backups, FileKind, State};
use gentle_core::sql::scripts::{BackupKind, Recovery};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;

use super::super::design::grouped;
use super::super::view::Link;
use super::words::{self, Way, percent, size};
use super::*;
use crate::shared::ui;

/// Under these widths of the page, in px at 100 %: the side column goes under
/// the files, and its two parts one under the other.
const ONE_COLUMN: f32 = 900.;
const NARROW: f32 = 560.;
const SIDE: f32 = 320.;
/// Under these the tables of files and of tables scroll sideways.
const LEAST_FILES: f32 = 620.;
const LEAST_TABLES: f32 = 600.;

fn wide(width: f32) -> Div {
    div().flex_none().w(rems(width / 16.))
}

fn grow(share: f32) -> Div {
    div().flex_basis(px(0.)).flex_grow(share).min_w_0()
}

fn small(text: impl Into<SharedString>) -> Div {
    div()
        .text_xs()
        .text_color(ui::muted())
        .truncate()
        .child(text.into())
}

fn indexes() -> Hsla {
    ui::panel().blend(ui::accent().opacity(0.48))
}

/// The title of a part, with what it comes to.
fn heading(title: &'static str, sum: Option<String>, bad: bool, about: Option<String>) -> Div {
    v_flex()
        .flex_1()
        .min_w_0()
        .child(ui::section_label(t(title)))
        .children(sum.map(|sum| {
            div()
                .mt_0p5()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .when(bad, |sum| sum.text_color(ui::danger()))
                .child(sum)
        }))
        .children(about.map(|about| div().text_xs().text_color(ui::muted()).child(about)))
}

fn boxed() -> Div {
    div().rounded_xl().bg(ui::popover_bg()).overflow_hidden()
}

/// Why a part isn't there, and what it takes.
fn why(icon: IconName, title: String, text: impl Into<SharedString>) -> Div {
    boxed()
        .p_3()
        .flex()
        .gap_2()
        .text_size(rems(13. / 16.))
        .child(
            Icon::new(icon)
                .small()
                .mt_0p5()
                .flex_none()
                .text_color(ui::muted()),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(title)
                .child(div().text_xs().text_color(ui::muted()).child(text.into())),
        )
}

fn waiting(what: &'static str) -> Div {
    boxed()
        .debug_selector(move || format!("database-properties-waiting: {what}"))
        .p_3()
        .child(
            h_flex()
                .gap_2()
                .text_xs()
                .text_color(ui::muted())
                .child(Spinner::new().xsmall())
                .child(t("Reading…")),
        )
}

/// What is there of a part, or why there is nothing; `what` names it in the
/// tests and `closed` is what to say of a database that isn't open.
fn part<'a, T>(
    slot: &'a Slot<Part<T>>,
    what: &'static str,
    denied: String,
    closed: impl FnOnce() -> Div,
) -> Result<&'a T, AnyElement> {
    let missing = match slot {
        Slot::Read(Part::Known(found)) => return Ok(found),
        Slot::Waiting => return Err(waiting(what).into_any_element()),
        Slot::Failed(error) => why(
            IconName::CircleAlert,
            t("This part couldn't be read").into(),
            error.clone(),
        ),
        Slot::Read(Part::Denied(permission)) => why(
            IconName::Lock,
            denied,
            t("This login needs {permission}.").replace("{permission}", permission),
        ),
        Slot::Read(Part::Closed) => closed(),
        Slot::Read(Part::Managed) => why(
            IconName::Cloud,
            t("The service makes its backups by itself").into(),
            t("This server keeps no history of them to read."),
        ),
        Slot::Read(Part::Unknown) => why(
            IconName::CircleAlert,
            t("This part couldn't be read").into(),
            t("The server's answer isn't one this app knows."),
        ),
    };
    let missing = missing.debug_selector(move || format!("database-properties-missing: {what}"));
    Err(missing.into_any_element())
}

/// Rows of a name and what it has.
fn facts_box(rows: impl IntoIterator<Item = (SharedString, Div)>) -> Div {
    boxed()
        .px_3()
        .py_1()
        .children(rows.into_iter().enumerate().map(|(at, (name, value))| {
            h_flex()
                .items_start()
                .justify_between()
                .gap_3()
                .py_2()
                .text_size(rems(13. / 16.))
                .when(at > 0, |row| row.border_t_1().border_color(ui::border()))
                .child(div().flex_none().text_color(ui::muted()).child(name))
                .child(value.min_w_0().text_right())
        }))
}

/// A bar of `share` of its lane, with its parts one after another.
fn bar(share: f64, parts: impl IntoIterator<Item = (f64, Hsla)>, rest: Option<Hsla>) -> Div {
    let track = h_flex()
        .h(rems(8. / 16.))
        .w(relative(share.clamp(0., 1.) as f32))
        .min_w(px(2.))
        .overflow_hidden()
        .when(rest.is_some(), |track| track.rounded_full().min_w(px(20.)))
        .when(rest.is_none(), |track| track.rounded_xs())
        .when_some(rest, |track, rest| track.bg(rest));
    track.children(parts.into_iter().map(|(part, color)| {
        div()
            .h_full()
            .w(relative(part.clamp(0., 1.) as f32))
            .bg(color)
    }))
}

impl DatabaseView {
    pub(in super::super) fn render_properties(
        &self,
        page: &Properties,
        cx: &mut Context<Self>,
    ) -> Div {
        let width = self.width - self.column_width() - 52.;
        let body = match &page.failed {
            Some(error) if page.reading.is_none() => self.render_unread(error, cx),
            _ => self.render_parts(page, width, cx),
        };
        div()
            .debug_selector(|| "database-properties".into())
            .relative()
            .flex_1()
            .min_h_0()
            .track_focus(&page.focus)
            .children(self.watch_properties(page, cx))
            .child(
                v_flex()
                    .id(("database-properties-page", page.id))
                    .size_full()
                    .overflow_y_scroll()
                    .px_5()
                    .pt_3()
                    .pb_6()
                    .child(self.render_properties_header(page, cx))
                    .child(body),
            )
    }

    fn render_unread(&self, error: &str, cx: &mut Context<Self>) -> Div {
        v_flex()
            .debug_selector(|| "database-properties-failed".into())
            .items_start()
            .gap_2()
            .child(why(
                IconName::CircleAlert,
                t("The database's properties couldn't be read.").into(),
                error.to_owned(),
            ))
            .child(
                Button::new("database-properties-retry")
                    .debug_selector(|| "database-properties-retry".into())
                    .outline()
                    .xsmall()
                    .label(t("Retry"))
                    .on_click(cx.listener(|this, _, _, cx| this.read_shown_properties(cx))),
            )
    }

    fn read_shown_properties(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.shown_properties().map(|page| page.id) {
            self.read_properties(id, cx);
        }
    }

    fn render_properties_header(&self, page: &Properties, cx: &mut Context<Self>) -> Div {
        let server = match &self.link {
            Link::On { connection, .. } => connection.title().to_owned(),
            _ => String::new(),
        };
        let facts = page.facts.read();
        let about = match facts {
            Some(facts) => {
                // By the server's clock, as every other date here.
                let when = words::moment(&facts.read_at, "");
                t("{server} · read on {when}")
                    .replace("{server}", &server)
                    .replace("{when}", &when)
            }
            None => server,
        };
        let chip = facts.map(|facts| {
            let (icon, color) = match facts.state {
                State::Online => (IconName::Check, ui::success()),
                State::Offline => (IconName::Power, ui::warning()),
                _ => (IconName::TriangleAlert, ui::warning()),
            };
            let (surface, text) = (ui::wash(color), words::state(&facts.state));
            let ink = ui::ink_on(color, surface);
            let selector = format!("database-properties-state: {text}");
            ui::chip(text, ink)
                .debug_selector(move || selector)
                .flex_none()
                .flex()
                .flex_row_reverse()
                .items_center()
                .gap_1()
                .bg(surface)
                .child(Icon::new(icon).size(rems(11. / 16.)))
        });
        h_flex()
            .flex_none()
            .gap_3()
            .mb_4()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        h_flex()
                            .gap_2()
                            .min_w_0()
                            .child(
                                Icon::new(IconName::Database)
                                    .small()
                                    .text_color(ui::champagne()),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(page.database.clone()),
                            )
                            .children(chip),
                    )
                    .child(small(about)),
            )
            .child(
                Button::new("database-properties-refresh")
                    .debug_selector(|| "database-properties-refresh".into())
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::RefreshCw))
                    .label(t("Refresh"))
                    .loading(page.reading.is_some())
                    .disabled(page.reading.is_some())
                    .on_click(cx.listener(|this, _, _, cx| this.read_shown_properties(cx))),
            )
    }

    fn render_parts(&self, page: &Properties, width: f32, cx: &mut Context<Self>) -> Div {
        let issues = page.issues();
        let files = self.render_files(page, &issues);
        let copies = self.render_backups(page, &issues, cx);
        let (facts, tables) = (self.render_facts(page), self.render_largest(page, cx));
        let body = match width {
            ONE_COLUMN.. => h_flex()
                .items_start()
                .gap_7()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_6()
                        .child(files)
                        .child(tables),
                )
                .child(
                    wide(SIDE)
                        .flex()
                        .flex_col()
                        .gap_6()
                        .child(copies)
                        .child(facts),
                ),
            NARROW.. => v_flex()
                .gap_6()
                .child(files)
                .child(
                    h_flex()
                        .items_start()
                        .gap_7()
                        .child(grow(1.).child(copies))
                        .child(grow(1.).child(facts)),
                )
                .child(tables),
            _ => v_flex()
                .gap_6()
                .child(files)
                .child(copies)
                .child(facts)
                .child(tables),
        };
        v_flex()
            .children(self.render_issues(page, &issues, width < NARROW, cx))
            .child(body)
    }

    fn render_issues(
        &self,
        page: &Properties,
        issues: &[Issue],
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let facts = page.facts.read()?;
        // A log that is full for want of a backup says that already.
        let waits = issues.iter().any(
            |issue| matches!(issue, Issue::LogNearlyFull { wait, .. } if wait == "LOG_BACKUP"),
        );
        let said = |issue: &&Issue| waits && matches!(issue, Issue::NoLogBackups { .. });
        let issues: Vec<_> = issues.iter().filter(|issue| !said(issue)).collect();
        let urgent = issues.first()?.urgent();
        let color = if urgent { ui::danger() } else { ui::warning() };
        let rows = issues.into_iter().enumerate().map(|(at, issue)| {
            let tone = if issue.urgent() {
                ui::danger()
            } else {
                ui::warning()
            };
            let said = words::issue(issue, facts, known(&page.backups));
            let selector = format!("database-properties-issue: {}", said.title);
            let database = page.database.clone();
            let button = said.way.map(|(label, way)| {
                let button = Button::new(("database-properties-way", at))
                    .debug_selector(move || format!("database-properties-way-{at}"))
                    .small()
                    .label(t(label));
                let button = match at == 0 && urgent {
                    true => button.primary(),
                    false => button,
                };
                div()
                    .flex_none()
                    .child(button.on_click(cx.listener(move |this, _, window, cx| {
                        this.take_way(&way, &database, window, cx);
                    })))
            });
            h_flex()
                .debug_selector(move || selector)
                .gap_3()
                .py_2p5()
                .when(narrow, |row| row.flex_wrap())
                .when(at > 0, |row| {
                    row.border_t_1().border_color(color.opacity(0.22))
                })
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .small()
                        .flex_none()
                        .text_color(tone),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w(rems(200. / 16.))
                        .text_size(rems(13. / 16.))
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(said.title))
                        .child(div().max_w(rems(40.)).child(said.text)),
                )
                .children(button)
        });
        Some(
            v_flex()
                .debug_selector(|| "database-properties-issues".into())
                .mb_5()
                .px_3()
                .py_1()
                .rounded_xl()
                .bg(ui::panel().blend(color.opacity(0.1)))
                .children(rows),
        )
    }

    fn take_way(&mut self, way: &Way, database: &str, window: &mut Window, cx: &mut Context<Self>) {
        match way {
            Way::Backup(kind) => self.open_backup(database.to_owned(), *kind, window, cx),
            Way::Form(form) => self.open_form(form.clone(), window, cx),
            Way::Activity => self.open_activity(window, cx),
        }
    }

    fn render_files(&self, page: &Properties, issues: &[Issue]) -> Div {
        let section = v_flex().gap_2p5();
        let closed = || {
            why(
                IconName::Power,
                t("Its files can't be seen while it isn't open").into(),
                "",
            )
        };
        let denied = t("Its files can't be seen").to_owned();
        let space = match part(&page.space, "space", denied, closed) {
            Ok(space) => space,
            Err(missing) => {
                return section
                    .child(heading("Space", None, false, None))
                    .child(missing);
            }
        };
        let files = &space.files;
        let largest = files.iter().map(|file| file.size).max().unwrap_or(1);
        let total: u64 = files.iter().map(|file| file.size).sum();
        // Only if it is known of every one.
        let free: Option<u64> = files.iter().map(|file| file.free_inside()).sum();
        let sum = match (files.len(), free) {
            (1, Some(_)) => "{size} in {count} file, {free} free inside",
            (_, Some(_)) => "{size} in {count} files, {free} free inside",
            (1, None) => "{size} in {count} file",
            (_, None) => "{size} in {count} files",
        };
        let sum = t(sum)
            .replace("{size}", &size(total))
            .replace("{count}", &files.len().to_string())
            .replace("{free}", &size(free.unwrap_or_default()));
        let right = |width| wide(width).flex().flex_col().items_end();
        let unknown = || div().text_color(ui::muted()).child(t("not known"));
        let head = h_flex()
            .gap_4()
            .px_3()
            .pt_2()
            .pb_1p5()
            .text_xs()
            .text_color(ui::muted())
            .child(grow(1.).child(t("File")))
            .child(grow(1.2).child(match free {
                Some(_) => t("In use"),
                None => t("Size"),
            }))
            .child(right(78.).child(t("Free inside")))
            .child(right(104.).child(t("Free in the disk")))
            .child(right(104.).child(t("Grows by")));
        let rows = files.iter().enumerate().map(|(at, file)| {
            let full = words::is_full(file, issues);
            let (step, limit, stopped) = words::growth(file);
            let used = file.used.map(|used| {
                let text = t("{used} of {size}")
                    .replace("{used}", &size(used))
                    .replace("{size}", &size(file.size));
                (percent(used, file.size) / 100., text)
            });
            let share = percent(file.size, largest) / 100.;
            let usage = match &used {
                Some((part, text)) => grow(1.2)
                    .child(bar(
                        share,
                        [(*part, if full { ui::danger() } else { ui::accent() })],
                        Some(ui::border_strong()),
                    ))
                    .child(
                        h_flex()
                            .mt_1()
                            .gap_1()
                            .text_xs()
                            .text_color(ui::muted())
                            .when(full, |line| {
                                line.child(
                                    Icon::new(IconName::TriangleAlert)
                                        .xsmall()
                                        .text_color(ui::danger()),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .text_color(ui::danger())
                                        .child(t("Nearly full:")),
                                )
                            })
                            .child(div().min_w_0().truncate().child(text.clone())),
                    ),
                None => grow(1.2)
                    .child(
                        div()
                            .h(rems(8. / 16.))
                            .w(relative(share as f32))
                            .min_w(px(20.))
                            .rounded_full()
                            .border_1()
                            .border_dashed()
                            .border_color(ui::input()),
                    )
                    .child(small(size(file.size)).mt_1()),
            };
            let inside = match file.free_inside() {
                Some(free) => right(78.)
                    .child(
                        div()
                            .when(full, |free| free.text_color(ui::danger()))
                            .child(size(free)),
                    )
                    .child(small(format!("{:.0} %", percent(free, file.size)))),
                None => right(78.).child(unknown()),
            };
            let disk = match &file.volume {
                Some(volume) => right(104.).child(size(volume.free)).child(small(
                    t("of {size} in {disk}")
                        .replace("{size}", &size(volume.total))
                        .replace("{disk}", volume.mount.trim_end_matches('\\')),
                )),
                None if space.volumes_denied => right(104.).child(
                    h_flex()
                        .gap_1()
                        .text_color(ui::muted())
                        .child(Icon::new(IconName::Lock).xsmall())
                        .child(t("no access")),
                ),
                None => right(104.).child(unknown()),
            };
            let path = file.path.clone();
            let kind = ui::chip(
                match file.kind {
                    FileKind::Log => t("Log"),
                    kind => words::kind(kind),
                },
                ui::muted(),
            );
            h_flex()
                .gap_4()
                .px_3()
                .py_2()
                .text_size(rems(13. / 16.))
                .when(at > 0, |row| row.border_t_1().border_color(ui::border()))
                .child(
                    grow(1.)
                        .child(
                            h_flex()
                                .gap_2()
                                .child(div().min_w_0().truncate().child(file.name.clone()))
                                .child(kind.flex_none()),
                        )
                        .child(
                            div()
                                .id(("database-properties-path", at))
                                .tooltip(move |window, cx| {
                                    ui::tooltip(path.clone()).build(window, cx)
                                })
                                .child(small(file.path.clone())),
                        ),
                )
                .child(usage)
                .child(inside)
                .child(disk)
                .child(
                    right(104.)
                        .child(
                            div()
                                .when(stopped, |step| step.text_color(ui::danger()))
                                .child(step),
                        )
                        .child(small(limit)),
                )
        });
        let table = boxed()
            .debug_selector(|| "database-properties-files".into())
            .child(
                div()
                    .id("database-properties-files")
                    .w_full()
                    .overflow_x_scroll()
                    .child(
                        v_flex()
                            .w_full()
                            .min_w(rems(LEAST_FILES / 16.))
                            .child(head)
                            .children(rows),
                    ),
            );
        section
            .child(heading("Space", Some(sum), false, None))
            .child(table)
            .when(space.volumes_denied, |section| {
                let text = t("To see the room in the disks, this login needs {permission}.");
                section.child(
                    div()
                        .text_xs()
                        .text_color(ui::muted())
                        .child(text.replace("{permission}", "VIEW SERVER STATE")),
                )
            })
    }

    fn render_backups(&self, page: &Properties, issues: &[Issue], cx: &mut Context<Self>) -> Div {
        let facts = page.facts.read();
        let open = facts.is_some_and(|facts| facts.open);
        let online = facts.is_some_and(|facts| facts.state == State::Online);
        let takes = facts.is_none_or(|facts| facts.backs_up);
        let section = v_flex().gap_2p5();
        let foot = match (facts, takes) {
            (None, _) => None,
            (_, false) => {
                Some(small(t("This kind of database isn't backed up.")).whitespace_normal())
            }
            _ if !online => Some(small(t("To be backed up it has to be online."))),
            _ if !open => None,
            _ => {
                let database = page.database.clone();
                let button = Button::new("database-properties-back-up")
                    .debug_selector(|| "database-properties-back-up".into())
                    .small()
                    .icon(Icon::new(IconName::Save))
                    .label(t("Back it up…"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_backup(database.clone(), BackupKind::Full, window, cx);
                    }));
                Some(h_flex().child(button))
            }
        };
        let denied = t("It can't be known whether it has backups").to_owned();
        let found = match part(&page.backups, "backups", denied, || waiting("backups")) {
            Ok(found) => found,
            Err(missing) => {
                return section
                    .child(heading("Backups", None, false, None))
                    .child(missing)
                    .children(foot);
            }
        };
        let head = match takes {
            true => {
                let (sum, about, bad) = words::reach(found, facts);
                heading("Backups", Some(sum), bad, Some(about))
            }
            false => heading("Backups", None, false, None),
        };
        section
            .child(head.debug_selector(|| "database-properties-reach".into()))
            .when(takes, |section| {
                section.child(facts_box(backup_rows(found, facts, issues)))
            })
            .children(foot)
    }

    fn render_facts(&self, page: &Properties) -> Div {
        let section = v_flex()
            .gap_2p5()
            .child(heading("General facts", None, false, None));
        let facts = match &page.facts {
            Slot::Read(facts) => facts,
            Slot::Waiting => return section.child(waiting("facts")),
            Slot::Failed(error) => {
                let missing = why(
                    IconName::CircleAlert,
                    t("This part couldn't be read").into(),
                    error.clone(),
                );
                return section
                    .child(missing.debug_selector(|| "database-properties-missing: facts".into()));
            }
        };
        let value = |text: Option<String>| match text {
            Some(text) => div().child(text),
            None => div().text_color(ui::muted()).child(t("not known")),
        };
        let level = match facts.product() {
            Some(product) => format!("{} · {product}", facts.level),
            None => facts.level.to_string(),
        };
        section.child(facts_box([
            (
                t("State").into(),
                value(Some(words::state(&facts.state).into())),
            ),
            (
                t("Recovery model").into(),
                value(Some(words::recovery(facts.recovery).into())),
            ),
            (t("Compatibility").into(), value(Some(level))),
            (t("Collation").into(), value(facts.collation.clone())),
            (t("Owner").into(), value(facts.owner.clone())),
            (
                t("Created").into(),
                value(Some(words::date(&facts.created))),
            ),
        ]))
    }

    fn render_largest(&self, page: &Properties, cx: &mut Context<Self>) -> Div {
        let section = v_flex().gap_2p5();
        let facts = page.facts.read();
        let closed = || match facts.map(|facts| &facts.state) {
            Some(State::Online) | None => why(
                IconName::Lock,
                t("Its tables can't be seen").into(),
                t("This login can't open {name}.").replace("{name}", &page.database),
            ),
            Some(_) => why(
                IconName::Power,
                t("Its tables can't be read while it isn't online").into(),
                t("Once it is, here is what each one takes."),
            ),
        };
        let denied = t("It can't be seen what its tables take").to_owned();
        let tables = match part(&page.tables, "tables", denied, closed) {
            Ok(tables) => tables,
            Err(missing) => {
                return section
                    .child(heading("Largest tables", None, false, None))
                    .child(missing);
            }
        };
        let share = |bytes| percent(bytes, tables.used);
        let sum = match &tables.largest[..] {
            [] => t("It has no tables").to_owned(),
            [one] => t("{first} takes {percent} % of what is in use")
                .replace("{first}", &one.name)
                .replace("{percent}", &format!("{:.0}", share(one.total))),
            [one, two, ..] => t("{first} and {second} take {percent} % of what is in use")
                .replace("{first}", &one.name)
                .replace("{second}", &two.name)
                .replace("{percent}", &format!("{:.0}", share(one.total + two.total))),
        };
        let square = |color: Hsla, text: &'static str| {
            h_flex()
                .gap_1p5()
                .text_xs()
                .text_color(ui::muted())
                .child(div().size(rems(9. / 16.)).rounded_xs().bg(color))
                .child(t(text))
        };
        let right = |width| wide(width).text_right().whitespace_nowrap();
        let line = || {
            h_flex()
                .gap_3()
                .px_3()
                .h(rems(33. / 16.))
                .text_size(rems(13. / 16.))
        };
        let head = line()
            .h(rems(30. / 16.))
            .text_xs()
            .text_color(ui::muted())
            .child(grow(1.2).child(t("Table")))
            .child(right(88.).child(t("Rows")))
            .child(right(72.).child(t("Data")))
            .child(right(72.).child(t("Indexes")))
            .child(right(72.).child(t("Total")))
            .child(grow(1.).child(t("Part of the database")));
        let largest = tables.largest.first().map_or(1, |table| table.total.max(1));
        let share_of = |bytes: u64| {
            wide(48.)
                .text_right()
                .whitespace_nowrap()
                .child(format!("{:.1} %", share(bytes)))
        };
        let rows = tables.largest.iter().enumerate().map(|(at, table)| {
            let (database, of) = (page.database.clone(), table.clone());
            let name = format!("{}.{}", table.schema, table.name);
            let selector = format!("database-properties-table: {name}");
            let parts = [
                (percent(table.data, table.total) / 100., ui::accent()),
                (percent(table.indexes(), table.total) / 100., indexes()),
            ];
            line()
                .id(("database-properties-table", at))
                .debug_selector(move || selector)
                .cursor_pointer()
                .hover(|row| row.bg(ui::surface_hover()))
                .border_t_1()
                .border_color(ui::border())
                .tooltip(|window, cx| ui::tooltip(t("Show it in the explorer")).build(window, cx))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.reveal_largest(database.clone(), &of, window, cx);
                }))
                .child(
                    grow(1.2)
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(name),
                )
                .child(right(88.).child(grouped(table.rows)))
                .child(right(72.).child(size(table.data)))
                .child(right(72.).child(size(table.indexes())))
                .child(right(72.).child(size(table.total)))
                .child(
                    grow(1.).child(
                        h_flex()
                            .gap_2()
                            .child(div().flex_1().min_w_0().child(bar(
                                table.total as f64 / largest as f64,
                                parts,
                                None,
                            )))
                            .child(share_of(table.total)),
                    ),
                )
        });
        let rest = |name: String, bytes: u64| {
            let selector = format!("database-properties-rest: {name} {}", size(bytes));
            line()
                .debug_selector(move || selector)
                .border_t_1()
                .border_color(ui::border())
                .text_color(ui::muted())
                .child(grow(1.2).truncate().child(name))
                // Under the total, past the rows, the data and the indexes.
                .children([88., 72., 72.].map(wide))
                .child(right(72.).child(size(bytes)))
                .child(grow(1.).child(h_flex().justify_end().child(share_of(bytes))))
        };
        let others = tables.count.saturating_sub(tables.largest.len() as u64);
        let others = (others > 0).then(|| {
            let text = match others {
                1 => "{count} other table",
                _ => "{count} other tables",
            };
            rest(
                t(text).replace("{count}", &grouped(others)),
                tables.other_tables(),
            )
        });
        let system = match tables.complete {
            true => "The server's own and set aside",
            false => "The server's own, and tables this login can't see",
        };
        section
            .child(
                h_flex()
                    .items_end()
                    .gap_3()
                    .child(heading("Largest tables", Some(sum), false, None))
                    .child(square(ui::accent(), "Data"))
                    .child(square(indexes(), "Indexes")),
            )
            .child(
                boxed().child(
                    div()
                        .id("database-properties-tables")
                        .w_full()
                        .overflow_x_scroll()
                        .child(
                            v_flex()
                                .w_full()
                                .min_w(rems(LEAST_TABLES / 16.))
                                .child(head)
                                .children(rows)
                                .children(others)
                                .child(rest(t(system).into(), tables.system())),
                        ),
                ),
            )
    }
}

fn backup_rows(
    found: &Backups,
    facts: Option<&Facts>,
    issues: &[Issue],
) -> Vec<(SharedString, Div)> {
    let now = facts.map_or("", |facts| facts.read_at.as_str());
    let simple = facts.is_some_and(|facts| facts.recovery == Recovery::Simple);
    let (mut old, mut no_log) = (false, false);
    for issue in issues {
        old |= matches!(issue, Issue::OldBackup(_));
        no_log |= matches!(issue, Issue::NoLogBackups { .. });
    }
    let line = |bad: bool, text: String, about: String| {
        v_flex()
            .items_end()
            .child(
                h_flex()
                    .gap_1()
                    .font_weight(FontWeight::MEDIUM)
                    .when(bad, |line| {
                        line.child(
                            Icon::new(IconName::TriangleAlert)
                                .xsmall()
                                .text_color(ui::danger()),
                        )
                    })
                    .child(text),
            )
            .child(div().text_xs().text_color(ui::muted()).child(about))
    };
    let of = |backup: &Backup, bad: bool| {
        let (text, about) = words::backup(&backup.finished, backup.bytes, now);
        line(bad, text, about)
    };
    let none =
        |bad, text: &'static str, about: &'static str| line(bad, t(text).into(), t(about).into());
    let full = match &found.full {
        Some(full) => of(full, old && found.differential.is_none()),
        None => none(true, "never", "nothing could bring it back"),
    };
    let differential = match &found.differential {
        Some(differential) => of(differential, old),
        None => none(false, "no backup", "since the last full one"),
    };
    let log = match &found.log {
        Some(log) => of(log, no_log),
        None if simple => none(false, "no backup", "with simple recovery there aren't any"),
        None => none(no_log, "never", "its recovery model needs them"),
    };
    let mut rows = vec![
        (t("Full").into(), full),
        (t("Differential").into(), differential),
        (t("Log").into(), log),
    ];
    if let Some(copy) = &found.copy_only {
        let (text, about) = words::backup(&copy.finished, copy.bytes, now);
        rows.push((t("Copy only").into(), line(false, text, about)));
    }
    rows
}
