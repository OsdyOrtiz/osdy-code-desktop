//! Bringing back a database from its files, all of them on the server. What its
//! primary file says of the others only saves typing them: a login that can't
//! read it can still attach it.

use std::path::PathBuf;
use std::time::Duration;

use gentle_core::sql::connection::Connection;
use gentle_core::sql::scripts::{
    self, AttachTrouble, DatabaseFile, DefaultPaths, FolderEntry, Instance, Secret, attach_trouble,
    attached_files_query, databases_query, default_paths_query, file_exists_query, folder_query,
    folder_way, instance_query, parse_attached_files, parse_default_paths, parse_file_exists,
    parse_folder, parse_instance, parse_names, parse_primary_files, parse_primary_name,
    primary_files_query, primary_name_query, same_path,
};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;

use super::super::driver::Message;
use super::super::store::{self, Detached};
use super::fields::{suggest, text, typed};
use super::runner::{Page, Runner, explain};
use crate::shared::i18n::t;

mod render;

/// What is typed is looked for once it is left alone.
const PAUSE: Duration = Duration::from_millis(400);

pub(super) struct Attach {
    /// Where what was detached is kept, and through which connection.
    file: Option<PathBuf>,
    connection: Connection,
    recent: Vec<Detached>,
    /// The primary file's.
    pub(super) path: Entity<InputState>,
    /// The path that `answer` and `others` are about.
    read: String,
    /// `None` until the server says.
    answer: Option<Answer>,
    /// The database's other files.
    pub(super) others: Vec<Other>,
    /// From an older server to this one.
    upgrade: Option<(String, String)>,
    pub(super) name: Entity<InputState>,
    /// The name it had.
    named: String,
    suggested: String,
    pub(super) rebuild: bool,
    /// The server's; `None` until read.
    databases: Option<Vec<String>>,
    /// Each with one of its files.
    attached: Vec<(String, String)>,
    folders: DefaultPaths,
    instance: Instance,
    browse: Option<Browse>,
    /// This login was shown what a folder has.
    sees_folders: bool,
    done: Option<Done>,
    _enter: Subscription,
}

/// What came of reading the primary file.
enum Answer {
    Files,
    /// Without an error, it said nothing: the files are typed by hand.
    Refused(Option<Message>),
}

pub(super) struct Other {
    is_log: bool,
    pub(super) path: Entity<InputState>,
    /// The path that `there` is about.
    asked: String,
    there: There,
    _look: Option<Task<()>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum There {
    Asking,
    Found,
    Missing,
    /// This login can't know.
    Unknown,
}

/// A folder of the server; empty: its drives.
struct Browse {
    folder: String,
    /// `None` until read.
    found: Option<Vec<FolderEntry>>,
    /// This login can't see the server's folders.
    refused: bool,
}

/// The database is on the server.
struct Done {
    name: String,
    files: usize,
    rebuilt: bool,
    /// What ran.
    script: String,
}

/// A file's name without its folder nor its extension.
fn stem(path: &str) -> &str {
    let name = path.rsplit(['\\', '/']).next().unwrap_or_default();
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

impl Attach {
    pub(super) fn new(
        file: Option<PathBuf>,
        connection: Connection,
        window: &mut Window,
        cx: &mut Context<Runner<Self>>,
    ) -> Self {
        let recent = file.as_ref().map(|file| {
            // One that can't be read only offers nothing.
            store::recently_detached(file, &connection)
        });
        let path = text("", "", window, cx);
        let _enter = cx.subscribe_in(&path, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) && this.form.can_read(cx) {
                Self::read_file(this, window, cx);
            }
        });
        Self {
            file,
            connection,
            recent: recent.unwrap_or_default(),
            path,
            read: String::new(),
            answer: None,
            others: Vec::new(),
            upgrade: None,
            name: text("", "", window, cx),
            named: String::new(),
            suggested: String::new(),
            rebuild: false,
            databases: None,
            attached: Vec::new(),
            folders: DefaultPaths::default(),
            instance: Instance::default(),
            browse: None,
            sees_folders: false,
            done: None,
            _enter,
        }
    }

    /// What is typed hasn't been read.
    fn can_read(&self, cx: &App) -> bool {
        let path = typed(&self.path, cx);
        self.done.is_none() && !path.is_empty() && path != self.read
    }

    /// Whether the fields are about the path that is typed now.
    fn is_read(&self, cx: &App) -> bool {
        !self.read.is_empty() && typed(&self.path, cx) == self.read
    }

    /// The server's database that has this file.
    fn owner(&self, path: &str) -> Option<&str> {
        let mut attached = self.attached.iter();
        let found = attached.find(|(_, file)| same_path(file, path));
        found.map(|(database, _)| database.as_str())
    }

    /// Whether a database already has this name.
    fn taken(&self, name: &str) -> bool {
        let databases = self.databases.iter().flatten();
        let mut names = databases.map(|taken| taken.trim_end().to_lowercase());
        names.any(|taken| taken == name.to_lowercase())
    }

    fn by_hand(&self) -> bool {
        matches!(self.answer, Some(Answer::Refused(_))) && self.trouble() != NOT_FOUND
    }

    /// Why the primary file couldn't be read.
    fn trouble(&self) -> Option<AttachTrouble> {
        match &self.answer {
            Some(Answer::Refused(Some(error))) => attach_trouble(error.number, &error.text),
            _ => None,
        }
    }

    /// Its log isn't where it was, or nobody knows: it can be made again.
    fn lacks_log(&self) -> bool {
        let sure = |other: &Other| matches!(other.there, There::Asking | There::Found);
        (self.others.iter()).any(|other| other.is_log && !sure(other))
    }

    fn rebuilds(&self) -> bool {
        self.rebuild && self.lacks_log()
    }

    /// The files of the script, the primary one first.
    fn files(&self, cx: &App) -> Vec<String> {
        let rebuilds = self.rebuilds();
        let others = self.others.iter();
        // The server makes the log that isn't named.
        let others = others.filter(|o| !(rebuilds && o.is_log) || o.there == There::Found);
        let others = others.map(|other| typed(&other.path, cx));
        let others = others.filter(|path| !path.is_empty());
        std::iter::once(self.read.clone()).chain(others).collect()
    }

    /// Ask the primary file for the others. What was detached from here is
    /// known without it.
    fn read_file(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        let form = &mut runner.form;
        let path = typed(&form.path, cx);
        form.read = path.clone();
        form.answer = None;
        form.others.clear();
        form.upgrade = None;
        form.named.clear();
        form.rebuild = false;
        form.browse = None;
        if path.is_empty() || form.owner(&path).is_some() {
            return runner.changed(window, cx);
        }
        let query = primary_files_query(&path);
        runner.ask_either(query, window, cx, move |this, answer, window, cx| {
            if this.form.read != path {
                return;
            }
            let mut recent = this.form.recent.iter();
            let recent = recent.find(|one| same_path(one.primary(), &path)).cloned();
            let (answer, mut files) = match answer {
                Ok(set) => match parse_primary_files(&set) {
                    files if files.is_empty() => (Answer::Refused(None), files),
                    files => (Answer::Files, files),
                },
                Err(error) => (Answer::Refused(Some(error)), Vec::new()),
            };
            let reads = matches!(answer, Answer::Files);
            this.form.answer = Some(answer);
            if this.form.trouble() == NOT_FOUND {
                return;
            }
            let (named, known) = match recent {
                Some(recent) => (recent.database, recent.files),
                None => (stem(&path).to_owned(), Vec::new()),
            };
            this.form.named = named;
            if !reads {
                files = known;
            }
            let mut others: Vec<_> = files.into_iter().skip(1).collect();
            if others.is_empty() && !reads {
                let path = String::new();
                others.push(DatabaseFile { path, is_log: true });
            }
            for other in others {
                Self::add(this, other, window, cx);
            }
            if reads {
                // Not every server says it: then it is its file's.
                let query = primary_name_query(&path);
                this.ask_either(query, window, cx, move |this, answer, _, _| {
                    if let Ok(set) = answer
                        && this.form.read == path
                    {
                        let found = parse_primary_name(&set);
                        this.form.upgrade = found.upgrade;
                        if !found.name.is_empty() {
                            this.form.named = found.name;
                        }
                    }
                });
            }
        });
        runner.changed(window, cx);
    }

    /// Another file of the database, and whether it is there.
    fn add(
        runner: &mut Runner<Self>,
        file: DatabaseFile,
        window: &mut Window,
        cx: &mut Context<Runner<Self>>,
    ) {
        let blank = file.path.is_empty();
        runner.form.others.push(Other {
            is_log: file.is_log,
            path: text(file.path.clone(), "", window, cx),
            asked: file.path.clone(),
            there: if blank { There::Unknown } else { There::Asking },
            _look: None,
        });
        if !blank {
            Self::look_for(runner, file.path, window, cx);
        }
    }

    fn look_for(
        runner: &mut Runner<Self>,
        path: String,
        window: &mut Window,
        cx: &mut Context<Runner<Self>>,
    ) {
        let query = file_exists_query(&path);
        runner.ask_either(query, window, cx, move |this, answer, _, _| {
            let there = match answer.ok().and_then(|set| parse_file_exists(&set)) {
                Some(true) => There::Found,
                Some(false) => There::Missing,
                None => There::Unknown,
            };
            for other in &mut this.form.others {
                if other.asked == path {
                    other.there = there;
                }
            }
        });
    }

    /// Take `path`, chosen instead of typed, and read it.
    fn choose(
        runner: &mut Runner<Self>,
        path: String,
        window: &mut Window,
        cx: &mut Context<Runner<Self>>,
    ) {
        let input = runner.form.path.clone();
        input.update(cx, |input, cx| input.set_value(path, window, cx));
        Self::read_file(runner, window, cx);
    }

    fn open_folder(
        runner: &mut Runner<Self>,
        folder: String,
        window: &mut Window,
        cx: &mut Context<Runner<Self>>,
    ) {
        let query = folder_query(&folder);
        runner.form.browse = Some(Browse {
            folder: folder.clone(),
            found: None,
            refused: false,
        });
        runner.ask_either(query, window, cx, move |this, answer, _, _| {
            let form = &mut this.form;
            let Some(browse) = &mut form.browse else {
                return;
            };
            if browse.folder != folder {
                return;
            }
            let failed = answer.is_err();
            let found = answer.map_or_else(|_| Vec::new(), |set| parse_folder(&folder, &set));
            // Everyone sees the drives.
            form.sees_folders |= !found.is_empty() && !folder.is_empty();
            // Nothing is also what the server tells who may not look.
            let blind = !form.instance.sysadmin && !form.sees_folders;
            browse.refused = failed || found.is_empty() && blind;
            browse.found = Some(found);
        });
        runner.changed(window, cx);
    }

    /// The server's own folder for data, where the browsing starts.
    fn start(&self) -> String {
        let way = folder_way(&self.folders.data).pop();
        way.map(|(_, folder)| folder).unwrap_or_default()
    }
}

const NOT_FOUND: Option<AttachTrouble> = Some(AttachTrouble::NotFound);

impl Page for Attach {
    const SHOWS_NO_SCRIPT: bool = false;

    fn title(&self) -> String {
        t("Attach a database").into()
    }

    fn database(&self, cx: &App) -> Option<String> {
        Some(typed(&self.name, cx))
    }

    fn load(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        runner.ask(databases_query(), window, cx, |this, set, _, _| {
            this.form.databases = Some(parse_names(&set));
        });
        runner.ask(attached_files_query(), window, cx, |this, set, _, _| {
            this.form.attached = parse_attached_files(&set);
        });
        runner.ask(instance_query(), window, cx, |this, set, _, _| {
            this.form.instance = parse_instance(&set);
        });
        runner.ask(default_paths_query(), window, cx, |this, set, _, _| {
            this.form.folders = parse_default_paths(&set);
        });
    }

    fn settle(&mut self, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        let named = self.named.clone();
        suggest(&self.name, &mut self.suggested, named, window, cx);
        for other in &mut self.others {
            let path = typed(&other.path, cx);
            if path == other.asked {
                continue;
            }
            other.asked.clone_from(&path);
            other.there = There::Unknown;
            other._look = None;
            if path.is_empty() {
                continue;
            }
            other.there = There::Asking;
            other._look = Some(cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(PAUSE).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    Self::look_for(this, path, window, cx);
                });
            }));
        }
    }

    fn script(&self, _: Secret, cx: &App) -> Result<String, String> {
        // The form shows why.
        let nothing = Err(String::new());
        let path = typed(&self.path, cx);
        if self.done.is_some() || self.browse.is_some() || path.is_empty() {
            return nothing;
        }
        if !self.is_read(cx) {
            return Err(t("Read the file to know which others it needs.").into());
        }
        if self.owner(&path).is_some() || self.trouble() == NOT_FOUND {
            return nothing;
        }
        if self.answer.is_none() {
            return Err(t("Reading the file…").into());
        }
        if self.others.iter().any(|other| other.there == There::Asking) {
            return Err(t("Looking for its files on the server…").into());
        }
        let blank = |other: &Other| other.asked.is_empty();
        let lost = |other: &Other| other.there == There::Missing || blank(other);
        let mut data = self.others.iter().filter(|other| !other.is_log);
        // One added by hand may be left empty.
        if data.any(|other| lost(other) && !(self.by_hand() && blank(other))) {
            return Err(t("A data file is missing: without it the database can't be attached. Type where it is now.").into());
        }
        let mut logs = self.others.iter().filter(|other| other.is_log);
        if logs.any(lost) && !self.rebuild {
            return Err(t(
                "The log is missing: type where it is now, or check that a new one is made.",
            )
            .into());
        }
        let name = typed(&self.name, cx);
        if self.databases.is_none() {
            return Err(t("Reading the server's databases…").into());
        }
        if self.taken(&name) {
            let text = t("There is already a database “{name}” on the server: type another name.");
            return Err(text.replace("{name}", &name));
        }
        let attach = scripts::Attach {
            name,
            files: self.files(cx),
            rebuild_log: self.rebuilds(),
        };
        attach.script().map_err(explain)
    }

    fn draft(&self) -> String {
        let ran = self.done.as_ref().map(|done| done.script.clone());
        ran.unwrap_or_default()
    }

    fn if_stopped(&self, _: &App) -> String {
        t("If it is stopped or fails, nothing is attached.").into()
    }

    fn done(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        let form = &mut runner.form;
        let (name, rebuilt) = (typed(&form.name, cx), form.rebuilds());
        if let Some(file) = &form.file {
            // One that stays isn't offered while the server has its file.
            let _ = store::forget_detached(file, &form.connection, &name, &form.read);
        }
        form.done = Some(Done {
            name: name.clone(),
            files: form.files(cx).len() + usize::from(rebuilt),
            rebuilt,
            script: runner.preview.read(cx).value().to_string(),
        });
        runner.in_view(
            |view, window, cx| view.reveal_database(name, window, cx),
            window,
            cx,
        );
    }

    fn fields(runner: &Runner<Self>, cx: &mut Context<Runner<Self>>) -> Div {
        Self::render_fields(runner, cx)
    }

    fn told(runner: &Runner<Self>, cx: &mut Context<Runner<Self>>) -> Option<Div> {
        Self::render_told(runner, cx)
    }
}
