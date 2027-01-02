//! How the form to attach a database is drawn.

use gentle_core::sessions::relative_time_in;
use gentle_core::sql::scripts::{AttachTrouble, DatabaseFile, attach_trouble, grant_commands};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::super::driver::Message;
use super::super::fields::{check, field, labelled, line, said, typed, words};
use super::super::folders;
use super::super::runner::Runner;
use super::{Attach, NOT_FOUND, Other, There};
use crate::features::usage::now_ms;
use crate::shared::i18n::{language, t};
use crate::shared::ui;

fn path_field(state: &Entity<InputState>, busy: bool) -> Div {
    ui::field()
        .font_family(ui::mono())
        .child(Input::new(state).appearance(false).small().disabled(busy))
}

fn files(count: usize) -> String {
    let text = if count == 1 {
        "{count} file"
    } else {
        "{count} files"
    };
    t(text).replace("{count}", &count.to_string())
}

/// What `trouble` means, in plain words.
fn meaning(trouble: AttachTrouble) -> (&'static str, &'static str) {
    match trouble {
        AttachTrouble::Denied => (
            "The server isn't allowed to open the file.",
            "Give full control of the files to the account SQL Server runs as, on the server, and try again.",
        ),
        AttachTrouble::InUse => (
            "Another program has the file open.",
            "It may be another SQL Server instance that already has it attached, an antivirus or a backup of the disk. Close it on the server and try again.",
        ),
        AttachTrouble::NotFound => (
            "The server can't find a file.",
            "One of them isn't where the script says, or the account the server runs as can't see it.",
        ),
        AttachTrouble::Newer => (
            "The database is from a newer SQL Server than this one.",
            "A database can't go back to an earlier version. Attach it on a server of its version or a later one.",
        ),
        AttachTrouble::Taken => (
            "There is already a database with that name on the server.",
            "Type another name to attach it as.",
        ),
    }
}

/// Over the server's own words, which are in `message` if nothing else shows
/// them.
fn trouble_card(trouble: AttachTrouble, commands: String, message: Option<&Message>) -> Div {
    let (title, mut what) = meaning(trouble);
    let commands = (trouble == AttachTrouble::Denied && !commands.is_empty()).then_some(commands);
    if commands.is_some() {
        what = "It often happens after detaching a database: Windows leaves its files only to who detached it. On the server, in a command prompt (cmd) as administrator, give full control to the account SQL Server runs as and try again:";
    }
    let copied = commands.clone();
    ui::card()
        .debug_selector(|| "database-form-trouble".into())
        .p_3()
        .gap_2()
        .border_color(ui::danger().opacity(0.35))
        .child(
            said(IconName::CircleAlert, t(title), ui::danger()).font_weight(FontWeight::SEMIBOLD),
        )
        .child(line(t(what), ui::fg()))
        .children(commands.map(|commands| ui::well_box().px_3().py_2().child(commands)))
        .children(copied.map(|commands| {
            let copy = Button::new("database-form-copy-commands")
                .debug_selector(|| "database-form-copy-commands".into())
                .outline()
                .xsmall()
                .icon(Icon::new(IconName::Copy))
                .label(t("Copy"))
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(commands.clone()));
                });
            h_flex().child(copy)
        }))
        .children(message.map(words))
}

impl Attach {
    pub(super) fn render_fields(runner: &Runner<Self>, cx: &mut Context<Runner<Self>>) -> Div {
        let form = &runner.form;
        let done = form.done.is_some();
        let busy = runner.is_running() || done;
        let typed = typed(&form.path, cx);
        let main = labelled(
            t("Main file of the database (.mdf)"),
            path_field(&form.path, busy).debug_selector(|| "database-form-path".into()),
        )
        .child(line(
            t("The path is on the server's disk, not on this computer."),
            ui::muted(),
        ))
        .when(!done, |column| column.child(form.render_actions(busy, cx)));
        let owner = form.owner(&typed).filter(|_| form.is_read(cx));
        let is_read = form.answer.is_some() && form.is_read(cx) && !form.folders.is_open();
        v_flex()
            .gap_3()
            .child(main)
            .children(folders::render(runner, cx))
            .when(typed.is_empty() && !form.folders.is_open(), |fields| {
                fields.children(form.render_recent(cx))
            })
            .children(owner.map(|name| {
                let text = t("That file is already of “{name}”, which is on this server.");
                said(IconName::CircleAlert, text.replace("{name}", name), ui::danger())
                    .debug_selector(|| "database-form-owned".into())
            }))
            .when(is_read, |fields| {
                let fields = fields.children(form.render_refused(cx));
                if form.trouble() == NOT_FOUND {
                    return fields;
                }
                fields
                    .children(form.render_others(busy, cx))
                    .when(form.lacks_log() && !done, |fields| fields.child(form.render_rebuild(cx)))
                    .child(field("Attach as", &form.name, busy))
                    .children(form.upgrade.as_ref().map(|(from, to)| {
                        let text = t("The database is from {from}. Attaching it upgrades it to {to}, this server's, and it can't be attached to an earlier one any more.");
                        let text = text.replace("{from}", from).replace("{to}", to);
                        said(IconName::TriangleAlert, text, ui::warning())
                            .debug_selector(|| "database-form-upgrade".into())
                    }))
            })
    }

    fn render_actions(&self, busy: bool, cx: &mut Context<Runner<Self>>) -> Div {
        let read = Button::new("database-form-read")
            .debug_selector(|| "database-form-read".into())
            .outline()
            .small()
            .label(t("Read the file"))
            .disabled(busy || !self.can_read(cx))
            .on_click(cx.listener(|this, _, window, cx| Self::read_file(this, window, cx)));
        let reads = matches!(self.answer, Some(super::Answer::Files));
        let read_it = (reads && self.is_read(cx) && !self.folders.is_open()).then(|| {
            let text = t("Read: “{name}”, {files}")
                .replace("{name}", &self.named)
                .replace("{files}", &files(self.others.len() + 1));
            said(IconName::CircleCheck, text, ui::success())
                .flex_1()
                .min_w_0()
        });
        h_flex()
            .gap_2()
            .pt_1()
            .child(read)
            .child(folders::button(busy, cx))
            .children(read_it)
    }

    /// Why the file couldn't be read, and that the rest can be typed.
    fn render_refused(&self, cx: &App) -> Option<Div> {
        let super::Answer::Refused(error) = self.answer.as_ref()? else {
            return None;
        };
        let trouble = self.trouble();
        if trouble == NOT_FOUND {
            let text = "The server can't find that file, or the account it runs as can't see it.";
            let text = said(IconName::CircleAlert, t(text), ui::danger());
            return Some(text.debug_selector(|| "database-form-not-found".into()));
        }
        let by_hand = line(
            t("Its other files couldn't be read from it: type where they are."),
            ui::warning(),
        );
        Some(
            v_flex()
                .debug_selector(|| "database-form-by-hand".into())
                .gap_2()
                .children(match (trouble, error) {
                    (Some(trouble), error) => {
                        let commands = grant_commands(&self.files(cx), &self.instance.instance);
                        Some(trouble_card(trouble, commands, error.as_ref()))
                    }
                    (None, error) => error.as_ref().map(words),
                })
                .child(by_hand),
        )
    }

    fn render_recent(&self, cx: &mut Context<Runner<Self>>) -> Option<Div> {
        let offered = self.recent.iter();
        // Attached again from elsewhere.
        let offered = offered.filter(|one| self.owner(one.primary()).is_none());
        let rows: Vec<_> = offered
            .enumerate()
            .map(|(at, one)| {
                let path = one.primary().to_owned();
                h_flex()
                    .id(("database-form-recent", at))
                    .debug_selector(move || format!("database-form-recent-{at}"))
                    .w_full()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .rounded_lg()
                    .bg(ui::surface())
                    .cursor_pointer()
                    .hover(|row| row.bg(ui::surface_hover()))
                    .child(
                        Icon::new(IconName::Database)
                            .small()
                            .text_color(ui::muted()),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(rems(13. / 16.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(one.database.clone()),
                            )
                            .child(
                                line(path.clone(), ui::muted())
                                    .truncate()
                                    .font_family(ui::mono()),
                            ),
                    )
                    .child(
                        v_flex()
                            .flex_none()
                            .items_end()
                            .child(line(
                                relative_time_in(language(), now_ms(), one.at),
                                ui::muted(),
                            ))
                            .child(line(files(one.files.len()), ui::muted())),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        Self::choose(this, path.clone(), window, cx);
                    }))
            })
            .collect();
        (!rows.is_empty()).then(|| {
            v_flex()
                .gap_1p5()
                .child(line(
                    t("Detached recently from this app, on this server"),
                    ui::muted(),
                ))
                .children(rows)
        })
    }

    fn render_others(&self, busy: bool, cx: &mut Context<Runner<Self>>) -> Option<Div> {
        let by_hand = self.by_hand();
        if self.others.is_empty() && !by_hand {
            return None;
        }
        let add = by_hand.then(|| {
            Button::new("database-form-add-file")
                .debug_selector(|| "database-form-add-file".into())
                .ghost()
                .xsmall()
                .icon(Icon::new(IconName::Plus))
                .label(t("Add a data file"))
                .disabled(busy)
                .on_click(cx.listener(|this, _, window, cx| {
                    let file = DatabaseFile {
                        path: String::new(),
                        is_log: false,
                    };
                    Self::add(this, file, window, cx);
                    this.changed(window, cx);
                }))
        });
        Some(
            v_flex()
                .gap_1p5()
                .child(line(
                    t("The other files the database needs, on the server"),
                    ui::muted(),
                ))
                .children(
                    self.others
                        .iter()
                        .enumerate()
                        .map(|(at, other)| other.render(at, busy)),
                )
                .children(add.map(|add| h_flex().child(add))),
        )
    }

    fn render_rebuild(&self, cx: &mut Context<Runner<Self>>) -> Div {
        let rebuild = check(
            "database-form-rebuild",
            t("Make a new log"),
            self.rebuild,
            cx,
            |form: &mut Self, on| form.rebuild = on,
        );
        ui::card()
            .p_3()
            .gap_2()
            .border_color(ui::warning().opacity(0.35))
            .child(
                div()
                    .debug_selector(|| "database-form-rebuild-box".into())
                    .self_start()
                    .child(rebuild),
            )
            .child(line(
                t("It only works if the database was closed cleanly, as detaching it does. What was only in the lost log doesn't come back, and the database can't be restored to a point in time until a full backup is made."),
                ui::warning(),
            ))
    }

    pub(super) fn render_told(
        runner: &Runner<Self>,
        cx: &mut Context<Runner<Self>>,
    ) -> Option<Div> {
        let form = &runner.form;
        if let Some(done) = &form.done {
            let text = t("“{name}” is on the server now, with {files}.")
                .replace("{name}", &done.name)
                .replace("{files}", &files(done.files));
            let backup = "Make a full backup now: the earlier ones can't be continued any more.";
            return Some(
                v_flex()
                    .debug_selector(|| "database-form-attached".into())
                    .gap_1()
                    .child(line(text, ui::fg()))
                    .when(done.rebuilt, |told| {
                        told.child(line(t(backup), ui::warning()))
                    }),
            );
        }
        if runner.is_running() {
            return None;
        }
        let trouble = (runner.errors()).find_map(|e| attach_trouble(e.number, &e.text))?;
        let commands = grant_commands(&form.files(cx), &form.instance.instance);
        Some(trouble_card(trouble, commands, None))
    }
}

impl Other {
    fn render(&self, at: usize, busy: bool) -> Div {
        let (icon, tone, text) = match self.there {
            There::Found => (IconName::CircleCheck, ui::success(), "Found"),
            There::Missing => (IconName::TriangleAlert, ui::warning(), "Not there"),
            There::Asking => (IconName::Search, ui::muted(), "Looking…"),
            There::Unknown => (IconName::CircleAlert, ui::muted(), "Not checked"),
        };
        h_flex()
            .gap_2()
            .child(
                line(t(if self.is_log { "Log" } else { "Data" }), ui::muted())
                    .w(rems(76. / 16.))
                    .flex_none(),
            )
            .child(
                path_field(&self.path, busy)
                    .debug_selector(move || format!("database-form-other-{at}"))
                    .flex_1()
                    .min_w_0(),
            )
            .child(
                h_flex()
                    .w(rems(104. / 16.))
                    .flex_none()
                    .when(!self.asked.is_empty(), |status| {
                        status.child(said(icon, t(text), tone))
                    }),
            )
    }
}
