//! Looking for a path in the server's folders, and why the server can't open
//! one: it goes there as its own account, not as the person.

use gentle_core::sql::results::ResultSet;
use gentle_core::sql::scripts::{
    DiskTrouble, FolderEntry, disk_trouble, file_exists_query, folder_way, goes_as_computer,
    instance_query, parse_file_exists, parse_folder, parse_instance, parse_service_account,
    service_account_query,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::driver::Message;
use super::fields::{line, said, words};
use super::runner::{Page, Runner};
use crate::shared::i18n::t;
use crate::shared::ui;

/// The height of what a folder has.
const LIST: Rems = rems(226. / 16.);

/// What a form's browsing says, by the files it looks for.
pub(super) struct Says {
    pub(super) empty: &'static str,
    pub(super) shown: &'static str,
    pub(super) blind: &'static str,
    pub(super) home: &'static str,
}

/// For backups, whose files the server opens by itself.
pub(super) const BACKUPS: Says = Says {
    empty: "There are no folders or .bak files here.",
    shown: "Only the server's folders and .bak files are shown.",
    blind: "This login can't see the server's folders. Type the file's whole path, ending in .bak.",
    home: "This server keeps its backups in",
};

/// Under the field of a backup's path.
pub(super) const SHARED: &str = "It can also be in a network folder that the server can reach: \\\\computer\\folder\\backup.bak";

/// A form with a path that can be looked for.
pub(super) trait Browses: Page {
    const SAYS: Says;
    /// Say why there is nothing in a folder, and start at the drives if the
    /// server's own isn't there.
    const EXPLAINS: bool = true;
    /// A folder can be chosen, and not only a file.
    const TAKES_FOLDERS: bool = false;

    fn folders(&self) -> &Folders;
    fn folders_mut(&mut self) -> &mut Folders;
    fn path(&self) -> &Entity<InputState>;

    /// What a folder has, for `parse_folder`.
    fn query(folder: &str) -> String;

    /// Where the browsing starts.
    fn start(&self, cx: &App) -> String;

    /// A file was chosen, and its path is in the field.
    fn take_file(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>);

    fn take_folder(_: &mut Runner<Self>, _: String, _: &mut Window, _: &mut Context<Runner<Self>>) {
    }

    /// Whose a file already is: it can't be chosen.
    fn owner(&self, _: &str) -> Option<&str> {
        None
    }
}

#[derive(Default)]
pub(super) struct Folders {
    open: Option<Browse>,
    /// The server's own folder for these files, as it says it.
    pub(super) home: String,
    /// Whether this login is an administrator, once asked.
    pub(super) sysadmin: Option<bool>,
    /// This login was shown what a folder has.
    sees: bool,
    /// The account the server runs as, once asked: `None` if it isn't told.
    account: Option<Option<String>>,
}

/// A folder of the server; empty: its drives.
struct Browse {
    folder: String,
    /// `None` until read.
    found: Option<Vec<FolderEntry>>,
    /// This login can't see the server's folders.
    refused: bool,
    trouble: Option<DiskTrouble>,
    /// The server's own folder couldn't be opened, and this is instead of it.
    instead: bool,
}

impl Folders {
    pub(super) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub(super) fn close(&mut self) {
        self.open = None;
    }

    /// Of the server's own folder, without what may end it.
    pub(super) fn home(&self) -> String {
        let way = folder_way(&self.home).pop();
        way.map(|(_, folder)| folder).unwrap_or_default()
    }

    /// Its drives; on Linux, its root.
    fn top(&self) -> &'static str {
        match self.home.starts_with('/') {
            true => "/",
            false => "",
        }
    }

    fn account(&self) -> Option<&str> {
        self.account.as_ref()?.as_deref()
    }
}

/// Ask who the server runs as, once.
pub(super) fn ask_account<F: Browses>(
    runner: &mut Runner<F>,
    window: &mut Window,
    cx: &mut Context<Runner<F>>,
) {
    let folders = runner.form.folders_mut();
    if folders.account.is_some() {
        return;
    }
    folders.account = Some(None);
    // Whoever may not know it is refused.
    runner.ask_either(service_account_query(), window, cx, |this, answer, _, _| {
        let account = answer.ok().and_then(|set| parse_service_account(&set));
        this.form.folders_mut().account = Some(account);
    });
}

/// Show the folders, or hide them.
fn toggle<F: Browses>(runner: &mut Runner<F>, window: &mut Window, cx: &mut Context<Runner<F>>) {
    if runner.form.folders_mut().open.take().is_some() {
        return runner.changed(window, cx);
    }
    if F::EXPLAINS {
        ask_account(runner, window, cx);
    }
    if F::EXPLAINS && runner.form.folders().sysadmin.is_none() {
        runner.ask_either(instance_query(), window, cx, |this, answer, _, _| {
            let sysadmin = answer.is_ok_and(|set| parse_instance(&set).sysadmin);
            this.form.folders_mut().sysadmin = Some(sysadmin);
        });
    }
    let start = runner.form.start(cx);
    open(runner, start, false, window, cx);
}

fn open<F: Browses>(
    runner: &mut Runner<F>,
    folder: String,
    instead: bool,
    window: &mut Window,
    cx: &mut Context<Runner<F>>,
) {
    runner.form.folders_mut().open = Some(Browse {
        folder: folder.clone(),
        found: None,
        refused: false,
        trouble: None,
        instead,
    });
    runner.ask_either(
        F::query(&folder),
        window,
        cx,
        move |this, answer, window, cx| {
            listed(this, folder, answer, window, cx);
        },
    );
    runner.changed(window, cx);
}

fn listed<F: Browses>(
    runner: &mut Runner<F>,
    folder: String,
    answer: Result<ResultSet, Message>,
    window: &mut Window,
    cx: &mut Context<Runner<F>>,
) {
    let folders = runner.form.folders_mut();
    let Some(browse) = folders.open.as_mut().filter(|one| one.folder == folder) else {
        return;
    };
    let found = match answer {
        Ok(set) => parse_folder(&folder, &set),
        Err(why) => match disk_trouble(why.number, &why.text).filter(|_| F::EXPLAINS) {
            Some(trouble) => return lost(runner, &folder, trouble, window, cx),
            None => {
                browse.refused = true;
                browse.found = Some(Vec::new());
                return;
            }
        },
    };
    // Everyone sees the drives.
    folders.sees |= !found.is_empty() && !folder.is_empty();
    // Nothing is also what the server tells who may not look.
    let blind = folders.sysadmin != Some(true) && !folders.sees;
    browse.refused = found.is_empty() && blind;
    if !F::EXPLAINS || !found.is_empty() || blind || folder.is_empty() {
        browse.found = Some(found);
        return;
    }
    // And what it tells of a folder that isn't there.
    let query = file_exists_query(&folder);
    runner.ask_either(query, window, cx, move |this, answer, window, cx| {
        let there = answer.ok().and_then(|set| parse_file_exists(&set));
        if there == Some(false) {
            let trouble = match folder.starts_with("\\\\") {
                true => DiskTrouble::Network,
                false => DiskTrouble::NotFound,
            };
            return lost(this, &folder, trouble, window, cx);
        }
        let open = this.form.folders_mut().open.as_mut();
        if let Some(browse) = open.filter(|one| one.folder == folder) {
            browse.found = Some(Vec::new());
        }
    });
}

/// The server can't open `folder`.
fn lost<F: Browses>(
    runner: &mut Runner<F>,
    folder: &str,
    trouble: DiskTrouble,
    window: &mut Window,
    cx: &mut Context<Runner<F>>,
) {
    let folders = runner.form.folders_mut();
    let (is_home, top) = (folders.home() == folder, folders.top());
    let Some(browse) = folders.open.as_mut().filter(|one| one.folder == folder) else {
        return;
    };
    if is_home && folder != top {
        return open(runner, top.to_owned(), true, window, cx);
    }
    browse.trouble = Some(trouble);
    browse.found = Some(Vec::new());
}

pub(super) fn button<F: Browses>(busy: bool, cx: &mut Context<Runner<F>>) -> Button {
    Button::new("database-form-browse")
        .debug_selector(|| "database-form-browse".into())
        .outline()
        .small()
        .icon(Icon::new(IconName::Folder))
        .label(t("Browse the server"))
        .disabled(busy)
        .on_click(cx.listener(|this, _, window, cx| toggle(this, window, cx)))
}

/// The folder that is open, if one is.
pub(super) fn render<F: Browses>(runner: &Runner<F>, cx: &mut Context<Runner<F>>) -> Option<Div> {
    let folders = runner.form.folders();
    let browse = folders.open.as_ref()?;
    if browse.refused {
        return Some(render_blind(runner, cx));
    }
    let way = folder_way(&browse.folder);
    // On Linux the server's own step is the root.
    let server = (
        runner.origin().connection.server.clone(),
        folders.top().to_owned(),
    );
    let way = way.into_iter().filter(|(_, folder)| folder != "/");
    let steps: Vec<_> = std::iter::once(server).chain(way).collect();
    let last = steps.len() - 1;
    let steps = steps.into_iter().enumerate().map(|(at, (name, folder))| {
        h_flex()
            .when(at > 0, |step| {
                step.child(
                    Icon::new(IconName::ChevronRight)
                        .xsmall()
                        .text_color(ui::muted()),
                )
            })
            .child(
                Button::new(("database-form-step", at))
                    .debug_selector(move || format!("database-form-step-{at}"))
                    .ghost()
                    .xsmall()
                    .label(name)
                    .when(at == last, |step| step.font_weight(FontWeight::SEMIBOLD))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        open(this, folder.clone(), false, window, cx);
                    })),
            )
    });
    let close = Button::new("database-form-browse-close")
        .ghost()
        .xsmall()
        .icon(Icon::new(IconName::X))
        .tooltip(t("Close"))
        .on_click(cx.listener(|this, _, window, cx| {
            this.form.folders_mut().close();
            this.changed(window, cx);
        }));
    let is_empty = browse.found.as_ref().is_some_and(Vec::is_empty) && browse.trouble.is_none();
    let note = match &browse.found {
        None => Some("Reading the folder…"),
        Some(_) if is_empty => Some(F::SAYS.empty),
        Some(_) => None,
    };
    let rows: Vec<_> = (browse.found.iter().flatten().enumerate())
        .map(|(at, entry)| render_entry(&runner.form, at, entry, cx))
        .collect();
    let list = v_flex()
        .p_1p5()
        .gap_1()
        .rounded_lg()
        .bg(ui::well())
        .debug_selector(|| "database-form-folder".into())
        .child(
            h_flex()
                .items_start()
                .child(h_flex().flex_1().min_w_0().flex_wrap().children(steps))
                .child(close),
        )
        .child(
            v_flex()
                .id("database-form-folder")
                .h(LIST)
                .overflow_y_scroll()
                .children(note.map(|note| line(t(note), ui::muted()).p_2()))
                .when(
                    is_empty && F::EXPLAINS && !browse.folder.is_empty(),
                    |list| {
                        let text = "If it has some, the server may not be allowed to look in it.";
                        let who = render_account(&browse.folder, folders);
                        list.child(
                            v_flex()
                                .px_2()
                                .gap_1()
                                .child(line(t(text), ui::muted()))
                                .child(who),
                        )
                    },
                )
                .children((browse.trouble).map(|trouble| {
                    div()
                        .p_1()
                        .child(trouble_card(trouble, &browse.folder, folders, None))
                }))
                .children(rows),
        );
    let here = F::TAKES_FOLDERS.then(|| {
        let folder = browse.folder.clone();
        let off = folder.is_empty() || browse.found.is_none() || browse.trouble.is_some();
        Button::new("database-form-save-here")
            .debug_selector(|| "database-form-save-here".into())
            .outline()
            .xsmall()
            .label(t("Save in this folder"))
            .disabled(off)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.form.folders_mut().close();
                F::take_folder(this, folder.clone(), window, cx);
                this.changed(window, cx);
            }))
    });
    Some(
        v_flex()
            .gap_1p5()
            .children(browse.instead.then(|| {
                let text = t("The server's folder for backups doesn't exist, or the server can't open it: {folder}. These are its drives.");
                let text = text.replace("{folder}", &folders.home());
                said(IconName::TriangleAlert, text, ui::warning())
                    .debug_selector(|| "database-form-lost-home".into())
            }))
            .child(list)
            .child(
                h_flex()
                    .gap_2()
                    .child(line(t(F::SAYS.shown), ui::muted()).flex_1().min_w_0())
                    .children(here),
            ),
    )
}

fn render_entry<F: Browses>(
    form: &F,
    at: usize,
    entry: &FolderEntry,
    cx: &Context<Runner<F>>,
) -> Stateful<Div> {
    let owner = form.owner(&entry.path).filter(|_| entry.is_file);
    let (path, is_file) = (entry.path.clone(), entry.is_file);
    let icon = if is_file {
        IconName::File
    } else {
        IconName::Folder
    };
    h_flex()
        .id(("database-form-entry", at))
        .debug_selector(move || format!("database-form-entry-{at}"))
        .w_full()
        .gap_2()
        .px_2()
        .py_1()
        .rounded_lg()
        .text_size(rems(13. / 16.))
        .child(Icon::new(icon).small().text_color(ui::muted()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(entry.name.clone()),
        )
        .when(!is_file, |row| {
            row.child(
                Icon::new(IconName::ChevronRight)
                    .xsmall()
                    .text_color(ui::muted()),
            )
        })
        .map(|row| match owner {
            Some(name) => {
                let text = t("already of “{name}”").replace("{name}", name);
                row.opacity(0.6).child(line(text, ui::muted()).flex_none())
            }
            None => row
                .cursor_pointer()
                .hover(|row| row.bg(ui::surface_hover()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if !is_file {
                        return open(this, path.clone(), false, window, cx);
                    }
                    this.form.folders_mut().close();
                    let input = this.form.path().clone();
                    input.update(cx, |input, cx| input.set_value(path.clone(), window, cx));
                    F::take_file(this, window, cx);
                })),
        })
}

/// Whoever can't see the folders types the path.
fn render_blind<F: Browses>(runner: &Runner<F>, cx: &mut Context<Runner<F>>) -> Div {
    let home = runner.form.folders().home.clone();
    ui::card()
        .debug_selector(|| "database-form-no-folders".into())
        .p_3()
        .gap_2()
        .border_color(ui::warning().opacity(0.35))
        .child(said(
            IconName::TriangleAlert,
            t(F::SAYS.blind),
            ui::warning(),
        ))
        .when(!home.is_empty(), |card| {
            let start = Button::new("database-form-start-there")
                .debug_selector(|| "database-form-start-there".into())
                .outline()
                .xsmall()
                .label(t("Start there"))
                .on_click({
                    let home = home.clone();
                    cx.listener(move |this, _, window, cx| {
                        this.form.folders_mut().close();
                        let path = this.form.path().clone();
                        path.update(cx, |input, cx| {
                            input.set_value(home.clone(), window, cx);
                            input.focus(window, cx);
                        });
                        this.changed(window, cx);
                    })
                });
            card.child(
                h_flex()
                    .gap_2()
                    .child(line(t(F::SAYS.home), ui::muted()).flex_none())
                    .child(
                        line(home, ui::fg())
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(ui::mono()),
                    )
                    .child(start),
            )
        })
}

/// Who it is that has to be let into `path`.
fn render_account(path: &str, folders: &Folders) -> Div {
    let account = folders.account();
    let text = match account {
        Some(name) => t("It is the account SQL Server runs as, {account}, that has to have permission there, not yours.").replace("{account}", name),
        None => t("It is the account SQL Server runs as that has to have permission there, not yours.").into(),
    };
    let as_computer = path.starts_with("\\\\") && account.is_some_and(goes_as_computer);
    let selector = format!("database-form-account: {}", account.unwrap_or_default());
    v_flex()
        .gap_1()
        .child(line(text, ui::fg()).debug_selector(move || selector))
        .children(as_computer.then(|| {
            let text = "That account only exists on the server. In a network folder the permission goes to the server's computer: DOMAIN\\COMPUTER$.";
            line(t(text), ui::fg()).debug_selector(|| "database-form-as-computer".into())
        }))
}

/// Why the server couldn't open `path`, over its own words.
pub(super) fn trouble_card(
    trouble: DiskTrouble,
    path: &str,
    folders: &Folders,
    message: Option<&Message>,
) -> Div {
    let title = match trouble {
        DiskTrouble::Denied => "The server isn't allowed to open that path.",
        DiskTrouble::NotFound => {
            "The server can't find that path on its disks, or isn't allowed to see it."
        }
        DiskTrouble::Network => "The server can't reach that network folder.",
    };
    ui::card()
        .debug_selector(move || format!("database-form-disk: {trouble:?}"))
        .p_3()
        .gap_2()
        .border_color(ui::danger().opacity(0.35))
        .child(
            said(IconName::CircleAlert, t(title), ui::danger()).font_weight(FontWeight::SEMIBOLD),
        )
        .child(render_account(path, folders))
        .children(message.map(words))
}

/// The same, of the last run. Only a backup's file is at `path`: a database's
/// has its own.
pub(super) fn told<F: Browses>(runner: &Runner<F>, path: &str) -> Option<Div> {
    // Looking for another place needs the room.
    if runner.is_running() || runner.form.folders().is_open() {
        return None;
    }
    let mut errors = runner.errors();
    let (number, trouble) =
        errors.find_map(|e| Some((e.number, disk_trouble(e.number, &e.text)?)))?;
    let path = if number < 4000 { path } else { "" };
    Some(trouble_card(trouble, path, runner.form.folders(), None))
}

/// To call when a run ends: what `told` says.
pub(super) fn ran<F: Browses>(
    runner: &mut Runner<F>,
    window: &mut Window,
    cx: &mut Context<Runner<F>>,
) {
    let refused = |e: &Message| disk_trouble(e.number, &e.text).is_some();
    if runner.errors().any(refused) {
        ask_account(runner, window, cx);
    }
}
