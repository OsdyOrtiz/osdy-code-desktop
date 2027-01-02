//! Importing a spreadsheet or a delimited file into a table: the file, where
//! it goes, what doesn't fit, the script and its run. What runs is what was
//! reviewed: any change makes it be checked again. The file's rows aren't
//! logged nor go to the history.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gentle_core::sql::catalog::{Kind, Node};
use gentle_core::sql::dump::{objects_query, parse_objects};
use gentle_core::sql::import::{
    self, Check, Existing, Import, Table, columns_query, preview, propose_as,
};
use gentle_core::sql::results::ResultSet;
use gentle_core::sql::scripts::{parse_names, schemas_query};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{EditorState, InputEvent, InputState};
use gpui_kit::*;

use super::super::view::{DatabaseView, Origin, warn};
use super::dump::parts::{Link, Sheet, ask, follow, show, unfollow};
use super::fields::suggest;
use super::runner::confirm;
use crate::shared::i18n::t;
use crate::shared::sql_colors;

mod reading;
mod render;
mod sending;
mod target;
#[cfg(test)]
mod tests;
mod words;

use self::reading::{Choices, Read, read};
use self::sending::{Ended, How, Job, send};
use self::target::{Primary, Target, size_of, sized};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    File,
    Destination,
    Check,
    Review,
}

/// An import as it was checked: the only one that runs.
struct Checked {
    check: Check,
    /// Its first rows, to read; `None` while something keeps it from going in.
    script: Option<String>,
    import: Arc<Import>,
    table: Arc<Table>,
}

struct Run {
    stop: Arc<AtomicBool>,
    stopping: bool,
    started: Instant,
    /// The rows the server took so far.
    rows: usize,
    total: usize,
}

pub(super) struct Importer {
    view: WeakEntity<DatabaseView>,
    link: Link,
    /// Why something it needs of the server couldn't be read.
    unread: Option<String>,
    step: Step,
    path: Option<PathBuf>,
    choices: Choices,
    /// A newer one drops the older with its answer.
    reading: Option<Task<()>>,
    read: Option<Read>,
    /// Why the file isn't read.
    refused: Option<String>,
    /// The database's; `None` until read.
    tables: Option<Vec<Node>>,
    search: Entity<InputState>,
    target: Target,
    /// Columns whose type is being found again.
    typing: HashMap<usize, Task<()>>,
    checking: Option<Task<()>>,
    checked: Option<Checked>,
    preview: Entity<EditorState>,
    run: Option<Run>,
    ended: Option<(Ended, Duration)>,
    columns_scroll: UniformListScrollHandle,
    tables_scroll: UniformListScrollHandle,
}

/// `table`: the one to import into, if it was opened on one.
pub(super) fn open(
    view: &DatabaseView,
    database: String,
    table: Option<Node>,
    window: &mut Window,
    cx: &mut Context<DatabaseView>,
) -> Option<WeakEntity<Importer>> {
    let link = Link::open::<Importer>(view, database, window, cx)?;
    let pane = cx.weak_entity();
    let sheet = cx.new(|cx| Importer::new(pane, link, table, window, cx));
    let weak = sheet.downgrade();
    show(sheet, 940., window, cx);
    Some(weak)
}

impl Sheet for Importer {
    fn link(&mut self) -> &mut Link {
        &mut self.link
    }

    fn connection(&self) -> &Origin {
        &self.link.origin
    }

    fn title(&self) -> String {
        t("Import data into “{name}”").replace("{name}", &self.link.database)
    }

    fn connected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let database = self.link.database.clone();
        let sql = objects_query(&database);
        ask(self, sql, window, cx, |this, answer, _, _| match answer {
            Ok(set) => {
                let found = parse_objects(&this.link.database, &set).into_iter();
                let tables = found.filter(|node| node.kind() == Kind::Table);
                this.tables = Some(tables.collect());
            }
            Err(why) => this.unread = Some(why),
        });
        let sql = schemas_query(&database);
        ask(self, sql, window, cx, |this, answer, _, _| {
            if let Ok(set) = answer {
                this.target.schemas = parse_names(&set);
            }
        });
        if let Some(node) = self.target.table.clone() {
            self.pick_table(node, window, cx);
        }
    }

    fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.run.is_none() {
            return true;
        }
        let this = cx.weak_entity();
        confirm(
            t("Stop the import and close?"),
            vec![t("What it wrote so far is undone.").into()],
            t("Stop and close"),
            move |window, cx| {
                let _ = this.update(cx, |this, cx| this.stop(cx));
                window.close_dialog(cx);
            },
            window,
            cx,
        );
        false
    }
}

/// What a field changes, once someone types in it.
type Typed = fn(&mut Importer, String);

impl Importer {
    fn new(
        view: WeakEntity<DatabaseView>,
        link: Link,
        table: Option<Node>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut field = |value: &'static str, hint: &'static str, set: Typed| {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(hint)
                    .default_value(value)
            });
            cx.subscribe_in(&input, window, move |this, input, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = input.read(cx).value().to_string();
                    set(this, text);
                    cx.notify();
                }
            })
            .detach();
            input
        };
        // These are read when they are needed.
        let name = field("", "", |this, _| this.changed());
        let id_name = field("Id", "", |this, _| this.changed());
        let search = field("", t("Search tables"), |_, _| {});
        let column = field("", "", |this, text| {
            let at = this.target.at;
            if let Some(draft) = this.target.drafts.get_mut(at) {
                draft.name = text;
            }
            this.changed();
        });
        let size = field("", "", |this, text| {
            let at = this.target.at;
            if let Some(draft) = this.target.drafts.get_mut(at) {
                draft.kind = sized(draft.kind, &text);
            }
            this.changed();
        });
        let preview = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .line_number(true)
                .soft_wrap(false)
                .language("sql");
            sql_colors::follow(&mut state, cx);
            state
        });
        Self {
            view,
            link,
            unread: None,
            step: Step::File,
            path: None,
            choices: Choices::default(),
            reading: None,
            read: None,
            refused: None,
            tables: None,
            search,
            target: Target {
                existing: table.is_some(),
                schema: "dbo".into(),
                schemas: Vec::new(),
                name,
                suggested: String::new(),
                headers: Vec::new(),
                drafts: Vec::new(),
                id: false,
                id_name,
                primary: Primary::None,
                table,
                to: None,
                fills: Vec::new(),
                at: 0,
                column,
                size,
            },
            typing: HashMap::new(),
            checking: None,
            checked: None,
            preview,
            run: None,
            ended: None,
            columns_scroll: UniformListScrollHandle::new(),
            tables_scroll: UniformListScrollHandle::new(),
        }
    }

    /// What was checked isn't what is chosen any more.
    fn changed(&mut self) {
        self.checking = None;
        self.checked = None;
    }

    /// It was written, or may have been: it never runs twice.
    fn is_spent(&self) -> bool {
        let how = self.ended.as_ref().map(|(ended, _)| ended.how);
        matches!(how, Some(How::Written | How::Unknown))
    }

    fn pick_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("Choose the file").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            if let Some(path) = paths.into_iter().next() {
                let _ = this.update_in(cx, |this, window, cx| this.load(path, window, cx));
            }
        })
        .detach();
    }

    fn load(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.run.is_none() && !self.is_spent() {
            self.path = Some(path);
            self.read_as(Choices::default(), window, cx);
        }
    }

    /// Read the file, from the start, as `choices` say. Until it is, there is
    /// nothing to go on with.
    fn read_as(&mut self, choices: Choices, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        self.choices = choices;
        self.read = None;
        self.refused = None;
        self.typing.clear();
        self.changed();
        self.step = Step::File;
        let work = cx.background_spawn(async move { read(&path, choices) });
        self.reading = Some(cx.spawn_in(window, async move |this, cx| {
            let read = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.reading = None;
                match read {
                    Ok(read) => this.was_read(read, window, cx),
                    Err(why) => this.refused = Some(why),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn was_read(&mut self, read: Read, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(sheet) = read.sheets.get(self.choices.sheet) {
            let target = &mut self.target;
            let name = sheet.name.clone();
            suggest(&target.name, &mut target.suggested, name, window, cx);
        }
        if self.target.refill(&read) || self.target.fills.is_empty() {
            (self.target).match_columns(&self.link.database, Some(&read));
        }
        self.read = Some(read);
        self.show_column(self.target.at, window, cx);
    }

    fn pick_table(&mut self, node: Node, window: &mut Window, cx: &mut Context<Self>) {
        let sql = columns_query(&self.link.database, &node.schema, &node.name);
        let asked = node.clone();
        self.target.table = Some(node);
        self.target.to = None;
        self.target.fills.clear();
        self.unread = None;
        self.changed();
        ask(self, sql, window, cx, move |this, answer, window, cx| {
            // Another one was chosen meanwhile.
            if this.target.table.as_ref() != Some(&asked) {
                return;
            }
            match answer.map(|set| Existing::parse(&set)) {
                Ok(Some(to)) => {
                    this.target.to = Some(to);
                    let read = this.read.as_ref();
                    this.target.match_columns(&this.link.database, read);
                    this.changed();
                    this.show_column(0, window, cx);
                }
                Ok(None) => {
                    let text = t("The table isn't there, or this login can't see its columns.");
                    this.unread = Some(text.into());
                }
                Err(why) => this.unread = Some(why),
            }
        });
        cx.notify();
    }

    /// Show the settings of one of the destination's columns.
    fn show_column(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.target.at = at;
        self.columns_scroll
            .scroll_to_item(at, ScrollStrategy::Nearest);
        if let Some(draft) = self.target.drafts.get(at) {
            let (name, size) = (draft.name.clone(), size_of(draft.kind));
            let size = size.map(|(_, size)| size).unwrap_or_default();
            let (column, sizes) = (self.target.column.clone(), self.target.size.clone());
            column.update(cx, |input, cx| input.set_value(name, window, cx));
            sizes.update(cx, |input, cx| input.set_value(size, window, cx));
        }
        cx.notify();
    }

    /// Someone said how a column reads: its type comes from all of its values.
    fn answer(&mut self, at: usize, option: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.changed();
        self.typing.remove(&at);
        let Some(reading) = self.target.answer(at, option) else {
            return self.show_column(at, window, cx);
        };
        let Some(table) = self.read.as_ref().map(|read| read.table.clone()) else {
            return;
        };
        let work = cx.background_spawn(async move { propose_as(&table, at, reading) });
        let typing = cx.spawn_in(window, async move |this, cx| {
            let proposal = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.target.typed(at, proposal);
                this.typing.remove(&at);
                if this.target.at == at {
                    this.show_column(at, window, cx);
                }
                cx.notify();
            });
        });
        self.typing.insert(at, typing);
        cx.notify();
    }

    /// What keeps someone in the step they are in, in words; without them when
    /// it is only waiting, or said in its place.
    fn missing(&self) -> Option<&'static str> {
        match self.step {
            Step::File => match (&self.read, &self.path) {
                (Some(read), _) if read.table.rows.is_empty() => {
                    Some("The file has no rows to import.")
                }
                (Some(_), _) => None,
                (None, None) => Some("Choose a file."),
                (None, Some(_)) => Some(""),
            },
            Step::Destination if self.target.existing && self.target.to.is_none() => {
                Some("Choose the table.")
            }
            Step::Destination if self.target.unanswered().is_some() => {
                Some("Some columns read in two ways: say how before going on.")
            }
            Step::Destination if !self.typing.is_empty() => Some(""),
            Step::Check => match &self.checked {
                Some(checked) if checked.script.is_some() => None,
                Some(_) => Some("Correct what doesn't fit before importing."),
                None => Some(""),
            },
            Step::Destination | Step::Review => None,
        }
    }

    /// Back to a step that was left, with what was chosen in it.
    fn back_to(&mut self, step: Step, cx: &mut Context<Self>) {
        if step < self.step && self.run.is_none() && !self.is_spent() {
            self.step = step;
            self.ended = None;
            cx.notify();
        }
    }

    fn next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.missing().is_some() || self.run.is_some() {
            return;
        }
        self.step = match self.step {
            Step::File => Step::Destination,
            Step::Destination => {
                self.check(window, cx);
                Step::Check
            }
            Step::Check | Step::Review => Step::Review,
        };
        cx.notify();
    }

    /// Every value against its column, unless what is chosen already was.
    fn check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.checked.is_some() || self.checking.is_some() {
            return;
        }
        let import = self.target.import(&self.link.database, cx).map(Arc::new);
        let table = self.read.as_ref().map(|read| read.table.clone());
        let (Some(import), Some(table)) = (import, table) else {
            return;
        };
        let work = cx.background_spawn(async move {
            let check = import::check(&table, &import);
            let script = if check.is_ok() {
                preview(&table, &import).ok()
            } else {
                None
            };
            Checked {
                check,
                script,
                import,
                table,
            }
        });
        self.checking = Some(cx.spawn_in(window, async move |this, cx| {
            let checked = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.checking = None;
                let script = checked.script.clone().unwrap_or_default();
                this.preview.update(cx, |preview, cx| {
                    preview.replace_all(script, window, cx);
                });
                this.checked = Some(checked);
                cx.notify();
            });
        }));
    }

    /// Go to the settings of the column that something is about.
    fn correct(&mut self, target: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.step = Step::Destination;
        let at = self.target.place(target);
        self.show_column(at, window, cx);
    }

    fn can_import(&self) -> bool {
        let checked = self.checked.as_ref();
        self.step == Step::Review
            && self.run.is_none()
            && !self.is_spent()
            && self.link.ready().is_some()
            && checked.is_some_and(|checked| checked.script.is_some())
    }

    /// Import; on a production connection, once confirmed.
    fn ask_to_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_import() {
            return;
        }
        if !self.link.origin.connection.production {
            return self.start(window, cx);
        }
        let lines = vec![
            t("Server {server}, database {database}.")
                .replace("{server}", &self.link.origin.connection.server)
                .replace("{database}", &self.link.database),
            t("This connection is marked as production, and the script doesn't only read.").into(),
        ];
        let this = cx.weak_entity();
        confirm(
            t("Import into this table?"),
            lines,
            t("Import anyway"),
            move |window, cx| {
                let _ = this.update(cx, |this, cx| this.start(window, cx));
            },
            window,
            cx,
        );
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (true, Some(checked), Some(driver)) =
            (self.can_import(), &self.checked, self.link.ready().cloned())
        else {
            return;
        };
        let stop = Arc::new(AtomicBool::new(false));
        let (progress, told) = async_channel::unbounded();
        let job = Job {
            driver,
            events: self.link.events.clone(),
            table: checked.table.clone(),
            import: checked.import.clone(),
            stop: stop.clone(),
            progress,
        };
        let started = Instant::now();
        self.ended = None;
        self.run = Some(Run {
            stop,
            stopping: false,
            started,
            rows: 0,
            total: checked.table.rows.len(),
        });
        // What the connection says is for the import until it ends.
        unfollow(&mut self.link);
        let creates = !self.target.existing;
        let title = self.target.title(cx);
        let work = cx.background_spawn(send(job));
        let view = self.view.clone();
        // Until it ends, so that quitting asks.
        let at_work = (self.view.upgrade()).map(|view| view.read(cx).forms_at_work.clone());
        // It goes on without the dialog: a stopped one still has to be undone.
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(rows) = told.recv().await {
                let _ = this.update(cx, |this, cx| {
                    if let Some(run) = &mut this.run {
                        run.rows = rows;
                        cx.notify();
                    }
                });
            }
            let ended = work.await;
            drop(at_work);
            let how = ended.how;
            if creates && matches!(how, How::Written | How::Unknown) {
                let _ = view.update(cx, |view, cx| view.explorer_changed(cx));
            }
            let elapsed = started.elapsed();
            let told = this.update_in(cx, |this, window, cx| {
                this.end(ended, elapsed, window, cx);
            });
            // The dialog was closed, which stopped it: only another end is news.
            if told.is_err() && how != How::Stopped {
                let text = format!("{title}: {}", said(how));
                let _ = view.update_in(cx, |_, window, cx| warn(text, window, cx));
            }
        })
        .detach();
        cx.notify();
    }

    fn end(
        &mut self,
        ended: Ended,
        elapsed: Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run = None;
        if let Some(problem) = ended.lost.clone() {
            self.link.lost(problem);
        } else if ended.how == How::Unknown {
            // Closing it undoes what it may still have open.
            self.link.driver = None;
        } else {
            follow(self, window, cx);
        }
        self.ended = Some((ended, elapsed));
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = &mut self.run
            && !run.stopping
        {
            run.stopping = true;
            run.stop.store(true, Ordering::SeqCst);
            if let Some(driver) = &self.link.driver {
                driver.cancel();
            }
            cx.notify();
        }
    }

    /// Write in the editor what shows the table's first rows.
    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let node = match self.target.table.clone() {
            Some(node) if self.target.existing => Some(node),
            _ => {
                let name = self.target.name.read(cx).value().trim().to_owned();
                let mut new = ResultSet::default();
                let row = ["Tables".to_owned(), self.target.schema.clone(), name];
                new.push(row.map(Some).into());
                parse_objects(&self.link.database, &new).pop()
            }
        };
        let Some(script) = node.and_then(|node| node.select_top(1000)) else {
            return;
        };
        window.close_dialog(cx);
        let _ = self.view.update(cx, |view, cx| {
            view.insert_script(script, window, cx);
        });
    }
}

/// How an import ended.
fn said(how: How) -> &'static str {
    t(match how {
        How::Written => "All of its rows were written.",
        How::Stopped => "Stopped: nothing was written.",
        How::Failed => "It failed: nothing was written.",
        How::Unknown => {
            "It isn't known whether it was written: look at the table before importing again."
        }
    })
}
