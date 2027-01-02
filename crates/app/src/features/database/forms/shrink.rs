//! Giving the disk what a database's files don't use. A shrink that falls
//! short gives no error: what is told is always the sizes read again after it.
//! `logs` is the same for the logs of the whole server, `words` what both say.

use gentle_core::sql::properties::{
    Backups, Facts, File, FileKind, Part, backups_query, facts_query, parse_backups, parse_facts,
    parse_space, space_query,
};
use gentle_core::sql::scripts::shrink::{
    self, FileShrink, MB, Needs, Oldest, Tied, To, Wait, data_size, fell_short, log_size,
    needs_query, oldest_query, parse_needs, parse_oldest,
};
use gentle_core::sql::scripts::{Recovery, Secret};
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use self::words::{allowed, came, kept, size, sized};
use super::Form;
use super::fields::{check, choice, line, suggest, text};
use super::runner::{Page, Runner, explain};
use crate::shared::i18n::t;
use crate::shared::ui;

pub(super) mod logs;
mod words;

/// The width of a number, and of the field for a size.
const NUMBER: Rems = rems(76. / 16.);
const TYPED: Rems = rems(96. / 16.);

/// The size a file will have.
pub(super) struct Target {
    name: String,
    /// In MB.
    pub(super) typed: Entity<InputState>,
    suggested: String,
}

/// What the last run was asked, to compare with what came of it.
struct Ran {
    /// As they were read before it.
    before: Vec<File>,
    files: Vec<FileShrink>,
    simple: bool,
}

pub(super) struct Shrink {
    database: String,
    production: bool,
    facts: Option<Facts>,
    files: Vec<File>,
    /// `None`: not known, and then `SIMPLE` isn't offered.
    needs: Option<Needs>,
    backups: Option<Part<Backups>>,
    oldest: Option<Oldest>,
    /// The sizes are on their way.
    reading: bool,
    pub(super) targets: Vec<Target>,
    /// The data files and not the log.
    pub(super) data: bool,
    /// Move data too, not only give back the free end.
    pub(super) moves: bool,
    rebuild: bool,
    simple: bool,
    ran: Option<Ran>,
}

impl Shrink {
    pub(super) fn new(database: String, production: bool) -> Self {
        Self {
            database,
            production,
            facts: None,
            files: Vec::new(),
            needs: None,
            backups: None,
            oldest: None,
            reading: true,
            targets: Vec::new(),
            data: false,
            moves: false,
            rebuild: false,
            simple: false,
            ran: None,
        }
    }

    /// Everything the form says of the database; the sizes last.
    fn read(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        let database = runner.form.database.clone();
        runner.form.reading = true;
        runner.unread = None;
        let backups = backups_query(&database);
        runner.ask_either(backups, window, cx, |this, answer, _, _| {
            this.form.backups = answer.ok().map(|set| parse_backups(&set));
        });
        let needs = needs_query(&database);
        runner.ask_either(needs, window, cx, |this, answer, _, _| {
            this.form.needs = answer.ok().and_then(|set| parse_needs(&set));
        });
        // Only with permission.
        let oldest = oldest_query(&database);
        runner.ask_either(oldest, window, cx, |this, answer, _, _| {
            this.form.oldest = answer.ok().and_then(|set| parse_oldest(&set));
        });
        runner.ask(facts_query(&database), window, cx, |this, set, _, _| {
            this.form.facts = parse_facts(&set);
        });
        let space = space_query(&database);
        runner.ask(
            space,
            window,
            cx,
            |this, set, window, cx| match parse_space(&set) {
                Part::Known(space) => {
                    this.form.files = space.files;
                    this.form.reading = false;
                    Self::propose(this, window, cx);
                }
                Part::Denied(permission) => this.unread = Some(permission.into()),
                _ => this.unread = Some(t("the sizes of its files").into()),
            },
        );
    }

    /// A size for each file, in place of the one proposed before.
    fn propose(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        for file in &runner.form.files {
            let used = file.used.unwrap_or(file.size);
            let proposed = match file.kind {
                FileKind::Data => data_size(used),
                FileKind::Log => log_size(used),
                FileKind::Other => continue,
            };
            // One that is about that size already stays as it is.
            let proposed = match fell_short(file.size, proposed) {
                true => proposed,
                false => file.size.div_ceil(MB),
            };
            let proposed = proposed.to_string();
            let targets = &mut runner.form.targets;
            let at = targets.iter().position(|target| target.name == file.name);
            let at = at.unwrap_or_else(|| {
                targets.push(Target {
                    name: file.name.clone(),
                    typed: text("", "", window, cx),
                    suggested: String::new(),
                });
                targets.len() - 1
            });
            let Target {
                typed, suggested, ..
            } = &mut targets[at];
            suggest(typed, suggested, proposed, window, cx);
        }
    }

    /// The files of what is chosen: the log's or the data ones.
    fn chosen(&self) -> impl Iterator<Item = &File> {
        let kind = match self.data {
            true => FileKind::Data,
            false => FileKind::Log,
        };
        self.files.iter().filter(move |file| file.kind == kind)
    }

    /// Whether each file has a size to type.
    fn has_sizes(&self) -> bool {
        !self.data || self.moves
    }

    fn is_simple(&self) -> bool {
        (self.facts.as_ref()).is_some_and(|facts| facts.recovery == Recovery::Simple)
    }

    /// Whether `SIMPLE` is there to choose: never on production.
    fn offers_simple(&self) -> bool {
        let free = self.needs.is_some_and(|needs| needs.tied().is_none());
        !self.production && !self.data && self.facts.is_some() && !self.is_simple() && free
    }

    /// What to do to each file, but for the ones that stay as they are.
    fn shrinks(&self, cx: &App) -> Result<Vec<FileShrink>, String> {
        let mut shrinks = Vec::new();
        for file in self.chosen() {
            let used = file.used.unwrap_or(file.size);
            let to = if self.has_sizes() {
                let target = self.targets.iter().find(|target| target.name == file.name);
                let typed = target.map(|target| target.typed.read(cx).value());
                match sized(&file.name, &typed.unwrap_or_default(), used, file.size)? {
                    Some(size) => To::Size(size),
                    None => continue,
                }
            } else {
                To::Tail
            };
            let name = file.name.clone();
            shrinks.push(FileShrink { name, used, to });
        }
        Ok(shrinks)
    }

    fn what(&self, files: Vec<FileShrink>) -> shrink::Shrink {
        shrink::Shrink {
            database: self.database.clone(),
            to_simple: self.simple && self.offers_simple(),
            is_simple: !self.data && self.is_simple(),
            files,
            rebuild: self.data && self.moves && self.rebuild,
        }
    }

    fn wait(&self) -> Wait {
        let wait = self.facts.as_ref().map(|facts| facts.log_wait.as_str());
        Wait::of(wait.unwrap_or_default())
    }

    fn render_files(&self, busy: bool) -> Div {
        let head = |text: &'static str| {
            line(t(text), ui::muted())
                .w(NUMBER)
                .flex_none()
                .text_right()
        };
        let number = |bytes: u64| {
            line(size(bytes), ui::fg())
                .w(NUMBER)
                .flex_none()
                .text_right()
        };
        let sizes = self.has_sizes();
        let rows = self.chosen().map(|file| {
            let target = self.targets.iter().find(|target| target.name == file.name);
            let typed = target.filter(|_| sizes).map(|target| {
                let selector = format!("database-form-size-{}", file.name);
                ui::field()
                    .debug_selector(move || selector)
                    .w(TYPED)
                    .flex_none()
                    .child(
                        Input::new(&target.typed)
                            .appearance(false)
                            .small()
                            .disabled(busy),
                    )
            });
            h_flex()
                .gap_3()
                .child(
                    line(file.name.clone(), ui::fg())
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
                .child(number(file.size))
                .child(number(file.used.unwrap_or(file.size)))
                .child(number(file.free_inside().unwrap_or_default()))
                .children(typed)
        });
        v_flex()
            .gap_1p5()
            .child(
                h_flex()
                    .gap_3()
                    .child(line(t("File"), ui::muted()).flex_1())
                    .child(head("It takes"))
                    .child(head("In use"))
                    .child(head("Free"))
                    .when(sizes, |row| {
                        row.child(
                            line(t("Leave it at (MB)"), ui::muted())
                                .w(TYPED)
                                .flex_none(),
                        )
                    }),
            )
            .children(rows)
    }

    /// What goes with the reason a log keeps what it has: whose transaction it
    /// is, and the way to back it up.
    fn render_way(&self, cx: &mut Context<Runner<Self>>) -> Div {
        let wait = self.wait();
        let oldest = self.oldest.as_ref().filter(|_| wait == Wait::Transaction);
        let whose = oldest.map(|oldest| {
            let who = [&oldest.login, &oldest.host, &oldest.program];
            let who = who.into_iter().map(|part| part.trim());
            let who: Vec<_> = who.filter(|part| !part.is_empty()).collect();
            t("Since {since}, session {session}: {who}.")
                .replace("{since}", &oldest.since)
                .replace("{session}", &oldest.session.to_string())
                .replace("{who}", &who.join(" · "))
        });
        let database = self.database.clone();
        let backup = (wait == Wait::LogBackup).then(|| {
            Button::new("database-form-back-up-log")
                .debug_selector(|| "database-form-back-up-log".into())
                .outline()
                .xsmall()
                .label(t("Back up its log…"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let form = Form::BackupLog {
                        database: database.clone(),
                    };
                    this.leave_for(|view, w, cx| view.open_form(form, w, cx), window, cx);
                }))
        });
        v_flex()
            .gap_1()
            .children(whose.map(|whose| line(whose, ui::fg())))
            .children(backup.map(|backup| h_flex().child(backup)))
    }

    /// Why it may not shrink yet.
    fn render_wait(&self, cx: &mut Context<Runner<Self>>) -> Option<Div> {
        let wait = self.wait();
        let text = (wait != Wait::Nothing).then(|| kept(&wait))?;
        let selector = format!("database-form-wait: {text}");
        Some(
            v_flex()
                .gap_1()
                .child(line(text, ui::warning()).debug_selector(move || selector))
                .child(self.render_way(cx)),
        )
    }

    /// The way out of a log that only grows, apart and with its price.
    fn render_simple(&self, cx: &mut Context<Runner<Self>>) -> Option<Div> {
        if self.production || self.data || self.is_simple() || self.facts.is_none() {
            return None;
        }
        let Some(needs) = self.needs else {
            let text = "Who needs its log couldn't be read, so changing it to SIMPLE recovery isn't offered.";
            return (!self.reading).then(|| line(t(text), ui::muted()));
        };
        if let Some(tied) = needs.tied() {
            let text = match tied {
                Tied::Group => {
                    "It is in an availability group, which needs its log: it can't change to SIMPLE recovery."
                }
                Tied::Mirror => {
                    "It is mirrored, which needs its log: it can't change to SIMPLE recovery."
                }
                Tied::Shipping => {
                    "Its log is shipped to another server, whose copy would stop: changing to SIMPLE recovery isn't offered."
                }
                Tied::Unseen => {
                    "This login can't see whether its log is shipped to another server, whose copy would stop: changing to SIMPLE recovery isn't offered."
                }
            };
            return Some(line(t(text), ui::muted()).debug_selector(|| "database-form-tied".into()));
        }
        let mut notes: Vec<(String, Hsla)> = vec![(
            t("Its log empties by itself and stops being backed up. What is lost: the database can't be restored to a moment in time any more, only to its last full or differential backup.").into(),
            ui::warning(),
        )];
        notes.push(match &self.backups {
            Some(Part::Known(Backups { log: Some(log), .. })) => (
                t("Its log was backed up on {at}. Whatever makes those backups will fail from now on.")
                    .replace("{at}", &log.finished.at),
                ui::warning(),
            ),
            Some(Part::Known(_)) => (
                t("This server has no backups of its log.").into(),
                ui::muted(),
            ),
            _ => (
                t("This login can't see whether its log is backed up. Ask before changing it.").into(),
                ui::warning(),
            ),
        });
        if needs.replication {
            let text = "It has replication or change data capture. They go on, and keep the log until they read it.";
            notes.push((t(text).into(), ui::muted()));
        }
        let check = check(
            "database-form-simple",
            t("Change it to SIMPLE recovery first"),
            self.simple,
            cx,
            |form: &mut Self, on| form.simple = on,
        );
        let notes = notes.into_iter().map(|(text, tone)| line(text, tone));
        Some(
            ui::card()
                .p_3()
                .gap_1p5()
                .child(
                    div()
                        .debug_selector(|| "database-form-simple-box".into())
                        .self_start()
                        .child(check),
                )
                .children(notes),
        )
    }

    fn render_data(&self, cx: &mut Context<Runner<Self>>) -> Div {
        let how = choice(
            "database-form-moves",
            &[t("Only the free end"), t("Move data to free more")],
            Some(usize::from(self.moves)),
            cx,
            |form: &mut Self, at| form.moves = at == 1,
        );
        let text = match self.moves {
            false => {
                "Gives back what is free at the end of each file, at once and without moving anything."
            }
            true => {
                "Moves what is at the end of each file to the gaps before it. It is slow, writes a lot in the log and leaves the indexes out of order, which makes queries slower. A file that will grow again isn't worth it."
            }
        };
        let tone = match self.moves {
            true => ui::warning(),
            false => ui::muted(),
        };
        v_flex()
            .gap_1p5()
            .child(how)
            .child(line(t(text), tone))
            .when(self.moves, |column| {
                let rebuild = check(
                    "database-form-rebuild-indexes",
                    t("Rebuild its indexes after"),
                    self.rebuild,
                    cx,
                    |form: &mut Self, on| form.rebuild = on,
                );
                column
                    .child(
                        div()
                            .debug_selector(|| "database-form-rebuild-box".into())
                            .self_start()
                            .child(rebuild),
                    )
                    .child(line(
                        t("Puts them in order again, table by table. It needs room, and the file may grow with it."),
                        ui::muted(),
                    ))
            })
    }

    /// Why it didn't get to what was asked; nothing if it did.
    fn short(&self, ran: &Ran) -> Option<String> {
        let now = |name: &str| self.files.iter().find(|file| file.name == name);
        let short = ran.files.iter().any(|file| match file.to {
            To::Size(size) => now(&file.name).is_some_and(|now| fell_short(now.size, size)),
            To::Tail => false,
        });
        let is = |kind| {
            (ran.files.first())
                .and_then(|file| now(&file.name))
                .map(|f| f.kind)
                == Some(kind)
        };
        // Changed to SIMPLE to empty it, something may keep it all the same.
        let full = ran.files.is_empty() && self.is_simple() && self.wait() != Wait::Nothing;
        if full || short && is(FileKind::Log) {
            return Some(kept(&self.wait()));
        }
        if short {
            return Some(
                t("The server moved what it could. Running it again may move more.").into(),
            );
        }
        let same = ran.files.iter().all(|file| {
            let before = ran.before.iter().find(|before| before.name == file.name);
            before.map(|file| file.size) == now(&file.name).map(|file| file.size)
        });
        (same && is(FileKind::Data)).then(|| {
            t("There was nothing free at the end of the file. To give back more, data has to be moved.").into()
        })
    }
}

impl Page for Shrink {
    const MEASURED: bool = true;

    fn title(&self) -> String {
        t("Shrink “{name}”").replace("{name}", &self.database)
    }

    fn database(&self, _: &App) -> Option<String> {
        Some(self.database.clone())
    }

    fn load(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        Self::read(runner, window, cx);
    }

    fn script(&self, _: Secret, cx: &App) -> Result<String, String> {
        if self.reading || self.facts.is_none() {
            return Err(t("Reading how much its files take…").into());
        }
        let what = self.what(self.shrinks(cx)?);
        if what.files.is_empty() && !what.to_simple {
            return Err(t("With these sizes there is nothing to give back.").into());
        }
        what.script().map_err(explain)
    }

    fn if_stopped(&self, _: &App) -> String {
        t("What was already given back stays, and no data is lost by stopping.").into()
    }

    fn ran(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        let form = &mut runner.form;
        let files = form.shrinks(cx).unwrap_or_default();
        let simple = form.what(Vec::new()).to_simple;
        form.ran = Some(Ran {
            before: form.files.clone(),
            files,
            simple,
        });
        form.simple = false;
        Self::read(runner, window, cx);
    }

    fn fields(runner: &Runner<Self>, cx: &mut Context<Runner<Self>>) -> Div {
        let (form, busy) = (&runner.form, runner.is_running());
        let what = choice(
            "database-form-what",
            &[t("Its log"), t("The database")],
            Some(usize::from(form.data)),
            cx,
            |form: &mut Self, at| form.data = at == 1,
        );
        let read = !form.files.is_empty() && form.facts.is_some();
        v_flex()
            .gap_3()
            .child(what)
            .when(!read && runner.unread.is_none(), |fields| {
                fields.child(line(t("Reading how much its files take…"), ui::muted()))
            })
            .when(read, |fields| {
                fields
                    .when(form.data, |fields| fields.child(form.render_data(cx)))
                    .child(form.render_files(busy))
                    .when(!form.data, |fields| {
                        fields
                            .children(form.render_wait(cx).filter(|_| form.ran.is_none()))
                            .children(form.render_simple(cx))
                    })
            })
            .child(line(t(allowed()), ui::muted()))
    }

    fn told(runner: &Runner<Self>, cx: &mut Context<Runner<Self>>) -> Option<Div> {
        let form = &runner.form;
        let ran = form.ran.as_ref().filter(|_| !runner.is_running())?;
        if form.reading {
            return Some(words::not_read(runner.unread.is_some() || runner.is_gone()));
        }
        let rows = ran.files.iter().filter_map(|file| {
            let of = |files: &[File]| {
                files
                    .iter()
                    .find(|one| one.name == file.name)
                    .map(|f| f.size)
            };
            Some(came(&file.name, of(&ran.before)?, of(&form.files)?))
        });
        let model = ran.simple.then(|| {
            // Full, its log could only be emptied; now it can be shrunk.
            let emptied = ran.files.is_empty() && form.wait() == Wait::Nothing;
            let (text, tone) = match (form.is_simple(), emptied) {
                (true, false) => ("It is in SIMPLE recovery now.", ui::fg()),
                (true, true) => (
                    "It is in SIMPLE recovery now, and its log empty. Run it again to shrink it.",
                    ui::fg(),
                ),
                (false, _) => ("Its recovery model didn't change.", ui::warning()),
            };
            let selector = format!("database-form-model: {text}");
            line(t(text), tone).debug_selector(move || selector)
        });
        // After an error or a stop, that is why.
        let short = form.short(ran).filter(|_| runner.went_well());
        let way = (short.is_some() && !form.data).then(|| form.render_way(cx));
        let short = short.map(|text| {
            let selector = format!("database-form-short: {text}");
            line(text, ui::warning()).debug_selector(move || selector)
        });
        Some(
            v_flex()
                .gap_1()
                .children(rows)
                .children(model)
                .children(short)
                .children(way),
        )
    }
}
