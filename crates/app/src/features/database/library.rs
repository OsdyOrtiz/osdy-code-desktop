//! The history and the favorites: the scripts a person ran, and the ones they
//! named, on this computer only. Core masks their passwords before they are
//! kept. `files` has them on disk, `panel` lists them over the queries and
//! `naming` is the dialog that names one.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use gentle_core::i18n::Language;
use gentle_core::sql::connection::Connection;
use gentle_core::sql::library::{Entry, Favorite, Favorites, History, Outcome};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use serde::Serialize;

use super::driver::Finished;
use super::results;
use super::script::{Encoding, Script};
use super::view::{DatabaseView, warn};
use crate::features::usage::now_ms;
use crate::shared::i18n::{Message, language, sync_placeholder, t};

mod files;
mod naming;
mod panel;
#[cfg(test)]
mod tests;

pub(super) use files::save as save_private;
pub(super) use panel::bind_keys;

const SEARCH: &str = "Search scripts";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    History,
    Favorites,
}

const TABS: [Tab; 2] = [Tab::History, Tab::Favorites];

/// A run the person asked for, as it was sent.
#[derive(Debug, Clone, Default)]
pub(super) struct Sent {
    pub(super) sql: String,
    server: String,
    database: String,
    /// Unix milliseconds.
    started: i64,
}

impl Sent {
    pub(super) fn now(sql: String, connection: &Connection, database: Option<&str>) -> Self {
        Self {
            sql,
            server: address(connection),
            database: database.unwrap_or_default().into(),
            started: now_ms(),
        }
    }

    /// One that just ended, apart from the queries.
    pub(super) fn past(
        sql: String,
        connection: &Connection,
        database: &str,
        elapsed: Duration,
    ) -> Self {
        let mut sent = Self::now(sql, connection, Some(database));
        sent.started -= elapsed.as_millis() as i64;
        sent
    }
}

/// The server as the history names it: `Ventas · db.example.com`.
fn address(connection: &Connection) -> String {
    match connection.title() {
        title if title == connection.server => title.into(),
        title => format!("{title} · {}", connection.server),
    }
}

/// Whether a run's server is this connection's, by whatever name.
fn is_at(server: &str, connection: &Connection) -> bool {
    let rest = server.strip_suffix(&connection.server);
    rest.is_some_and(|rest| rest.is_empty() || rest.ends_with(" · "))
}

/// How a run ended, from what it said and the rows of its results, if it had
/// any.
pub(super) fn outcome(
    finished: &Finished,
    said: &[results::Entry],
    rows: Option<usize>,
) -> Outcome {
    if finished.lost {
        return Outcome::Lost;
    }
    if finished.cancelled {
        return Outcome::Cancelled;
    }
    if finished.failed {
        let number = said.iter().find_map(|entry| match entry {
            results::Entry::Said(message) if message.error => Some(message.number),
            _ => None,
        });
        return Outcome::Failed {
            number: number.unwrap_or_default(),
        };
    }
    done(said, rows)
}

pub(super) fn done(said: &[results::Entry], rows: Option<usize>) -> Outcome {
    let affected = said.iter().filter_map(|entry| match entry {
        results::Entry::Affected(rows) => Some(*rows),
        results::Entry::Said(_) => None,
    });
    let affected = affected.reduce(|all, rows| all + rows);
    Outcome::Done {
        rows: rows.map(|rows| rows as u64).or(affected),
    }
}

/// One of the files, and what it had when it was last read or written.
struct Kept<T> {
    file: &'static str,
    parse: files::Parse<T>,
    /// `None` until it is read; else, or why it couldn't be.
    read: Option<Result<Arc<T>, String>>,
}

impl<T> Kept<T> {
    fn new(file: &'static str, parse: files::Parse<T>) -> Self {
        Self {
            file,
            parse,
            read: None,
        }
    }
}

/// What the search leaves, by its place in the list it was looked for in.
enum Found {
    History(Arc<History>, Vec<usize>),
    Favorites(Arc<Favorites>, Vec<usize>),
}

enum Item<'a> {
    Run(&'a Entry),
    Favorite(&'a Favorite),
}

impl Item<'_> {
    fn sql(&self) -> &str {
        match self {
            Self::Run(entry) => &entry.sql,
            Self::Favorite(favorite) => &favorite.sql,
        }
    }
}

impl Found {
    fn len(&self) -> usize {
        match self {
            Self::History(_, places) | Self::Favorites(_, places) => places.len(),
        }
    }

    fn item(&self, at: usize) -> Option<Item<'_>> {
        Some(match self {
            Self::History(all, places) => Item::Run(&all.entries()[*places.get(at)?]),
            Self::Favorites(all, places) => Item::Favorite(&all.all()[*places.get(at)?]),
        })
    }
}

/// The places in `all` of the ones `found` has, in the same order.
fn places<T>(all: &[T], found: Vec<&T>) -> Vec<usize> {
    let mut found = found.into_iter().peekable();
    let places = all.iter().enumerate();
    places
        .filter_map(|(at, item)| {
            let same = found.next_if(|other| std::ptr::eq(*other, item));
            same.map(|_| at)
        })
        .collect()
}

pub(super) struct Library {
    /// Where the files are; `None` keeps nothing.
    folder: Option<PathBuf>,
    history: Kept<History>,
    favorites: Kept<Favorites>,
    /// That the history isn't kept was said.
    told: bool,
    /// The panel is over the queries.
    open: bool,
    tab: Tab,
    search: Entity<InputState>,
    search_language: Language,
    found: Option<Found>,
    /// `found` is of what was typed, or of the tab, before.
    stale: bool,
    /// Dropping it ignores the answer.
    looking: Option<Task<()>>,
    /// Among `found`.
    cursor: usize,
    scroll: UniformListScrollHandle,
    _typed: Subscription,
}

impl Library {
    pub(super) fn new(
        folder: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<DatabaseView>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t(SEARCH)));
        Self {
            folder,
            history: Kept::new("database-history.json", History::parse),
            favorites: Kept::new("database-favorites.json", Favorites::parse),
            told: false,
            open: false,
            tab: Tab::History,
            search_language: language(),
            found: None,
            stale: false,
            looking: None,
            cursor: 0,
            scroll: UniformListScrollHandle::new(),
            _typed: cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.library.cursor = 0;
                    this.library.stale = true;
                    this.look_for_scripts(cx);
                }
            }),
            search,
        }
    }

    pub(super) fn sync_language(&mut self, window: &mut Window, cx: &mut App) {
        let seen = &mut self.search_language;
        sync_placeholder(&self.search, SEARCH, seen, window, cx);
    }

    /// The panel goes with what it was over.
    pub(super) fn close(&mut self) {
        self.open = false;
        self.looking = None;
    }
}

fn history(library: &mut Library) -> &mut Kept<History> {
    &mut library.history
}

fn favorites(library: &mut Library) -> &mut Kept<Favorites> {
    &mut library.favorites
}

type Change<T> = Box<dyn FnOnce(&mut T) + Send>;
type Which<T> = fn(&mut Library) -> &mut Kept<T>;
/// What to do with a list that couldn't be read or written, and why.
type OnError = fn(&mut DatabaseView, String, &mut Window, &mut Context<DatabaseView>);

/// The panel shows it by itself.
fn quiet(_: &mut DatabaseView, _: String, _: &mut Window, _: &mut Context<DatabaseView>) {}

fn tell(_: &mut DatabaseView, error: String, window: &mut Window, cx: &mut Context<DatabaseView>) {
    let text = "The scripts weren't saved: {error}";
    warn(Message::with_error(text, error).render(), window, cx);
}

/// Every run would say it again.
fn tell_once(
    this: &mut DatabaseView,
    error: String,
    window: &mut Window,
    cx: &mut Context<DatabaseView>,
) {
    if !std::mem::replace(&mut this.library.told, true) {
        let text = "The history of scripts isn't being kept: {error}";
        warn(Message::with_error(text, error).render(), window, cx);
    }
}

impl DatabaseView {
    /// Read a list again or, with a `change`, change it as it is on disk now.
    fn keep<T: Default + Serialize + Send + Sync + 'static>(
        &mut self,
        which: Which<T>,
        change: Option<Change<T>>,
        on_error: OnError,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = &self.library.folder else {
            return;
        };
        let folder = folder.clone();
        let list = which(&mut self.library);
        let (path, parse) = (folder.join(list.file), list.parse);
        cx.spawn_in(window, async move |this, cx| {
            let kept = cx.background_executor().spawn(async move {
                match change {
                    Some(change) => files::update(&path, parse, change),
                    None => files::load(&path, parse),
                }
            });
            let kept = kept.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let kept = kept.map(Arc::new).map_err(|error| format!("{error:#}"));
                let error = kept.as_ref().err().cloned();
                which(&mut this.library).read = Some(kept);
                if let Some(error) = error {
                    on_error(this, error, window, cx);
                }
                this.look_for_scripts(cx);
            });
        })
        .detach();
    }

    /// A run ended, or was lost.
    pub(super) fn keep_run(
        &mut self,
        sent: Sent,
        elapsed: Duration,
        outcome: Outcome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = new_id() else {
            return;
        };
        let entry = Entry {
            id,
            sql: sent.sql,
            server: sent.server,
            database: sent.database,
            started: sent.started,
            elapsed_ms: elapsed.as_millis() as u64,
            outcome,
        };
        let add = Box::new(move |history: &mut History| {
            history.add(entry);
        });
        self.keep(history, Some(add), tell_once, window, cx);
    }

    /// The runs that end with their connections, which the person closes.
    pub(super) fn keep_stopped(
        &mut self,
        id: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let which = |query: &&mut super::query::Query| id.is_none_or(|id| query.id == id);
        let runs = self.queries.iter_mut().filter(which);
        let runs: Vec<_> = runs.filter_map(|query| query.run.take()).collect();
        for run in runs {
            if let Some(sent) = run.sent {
                let elapsed = run.started.elapsed();
                self.keep_run(sent, elapsed, Outcome::Cancelled, window, cx);
            }
        }
    }

    fn change_favorites(
        &mut self,
        change: impl FnOnce(&mut Favorites) + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.keep(favorites, Some(Box::new(change)), tell, window, cx);
    }

    /// Bring what the panel lists up to date with the search and the files.
    fn look_for_scripts(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let library = &mut self.library;
        // What it was looking for, or was going to open, isn't wanted any more.
        library.looking = None;
        if !library.open {
            return;
        }
        let typed = library.search.read(cx).value();
        let look: Box<dyn FnOnce() -> Found + Send> = match library.tab {
            Tab::History => {
                let Some(Ok(all)) = library.history.read.clone() else {
                    library.found = None;
                    return;
                };
                Box::new(move || {
                    let found = places(all.entries(), all.search(&typed));
                    Found::History(all, found)
                })
            }
            Tab::Favorites => {
                let Some(Ok(all)) = library.favorites.read.clone() else {
                    library.found = None;
                    return;
                };
                Box::new(move || {
                    let found = places(all.all(), all.search(&typed));
                    Found::Favorites(all, found)
                })
            }
        };
        library.looking = Some(cx.spawn(async move |this, cx| {
            let found = cx.background_executor().spawn(async move { look() }).await;
            let _ = this.update(cx, |this, cx| {
                let library = &mut this.library;
                library.cursor = library.cursor.min(found.len().saturating_sub(1));
                library.found = Some(found);
                library.stale = false;
                cx.notify();
            });
        }));
    }

    /// A script of the library in a query of its own, which never runs it.
    pub(super) fn open_in_new_query(
        &mut self,
        sql: String,
        database: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.library.close();
        let database = database.or_else(|| self.query().database.clone());
        let id = self.push_query(database, window, cx);
        let script = Script::new(id, sql, None, Encoding::default(), window, cx);
        self.query_mut().script = script;
        self.show_query(self.active, window, cx);
    }
}

fn new_id() -> Option<String> {
    Some(format!("{:016x}", getrandom::u64().ok()?))
}
