//! Answering the assistant's calls on the server's view shown: reading it, and
//! writing in its editor. Nothing here can run a script.

use std::ops::Range;

use gentle_core::sql::agent::{self, Answered, Known, Mode, Request, Run, Screen, Write};
use gentle_core::sql::connection::Connection;
use gentle_core::sql::edit::Edit;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::*;

use super::shares::{Place, Share, Shares};
use crate::features::database::library;
use crate::features::database::names::Names;
use crate::features::database::query::Query;
use crate::features::database::view::{DatabaseView, Link};
use crate::shared::i18n::t;
use crate::shared::ui;

/// The query the assistant last read, as it was: what it writes is for that.
pub(super) struct Seen {
    query: Place,
    /// The saved connection's id, and the database it was told.
    connection: Option<String>,
    database: Option<String>,
    script: String,
    selection: Range<usize>,
}

const NO_QUERY: &str = "The person is on the page of connections, so there is no editor to write in. Nothing was written.";
const UNREAD: &str =
    "Call db_screen first: you haven't read the query that is shown. Nothing was written.";
const MOVED: &str = "The person moved to another query since you read the screen. Nothing was written. Call db_screen again.";
const EDITED: &str = "The person changed the script or its selection since you read it. Nothing was written. Call db_screen again.";
const RUNNING: &str = "The script is running. Nothing was written. Wait until db_screen says it ended, or use mode new_query.";
const ELSEWHERE: &str = "The server or its current database isn't the one you read. Nothing was written. Call db_screen again.";

impl Seen {
    fn new(place: Place, view: &DatabaseView, cx: &App) -> Self {
        let query = view.query();
        let editor = query.script.editor.read(cx);
        Self {
            query: place,
            connection: connection_id(view),
            database: query.database.clone(),
            script: editor.text().to_string(),
            selection: editor.selected_range(),
        }
    }

    /// The server and the database are still the ones it read.
    pub(super) fn is_same_place(&self, view: &Entity<DatabaseView>, cx: &App) -> bool {
        let of = view.read(cx);
        self.query.0 == view.entity_id()
            && self.connection == connection_id(of)
            && self.database == of.query().database
    }
}

/// The connection shown, with its database once it has one; `None` on the page
/// of connections.
pub(super) fn place(view: &Entity<DatabaseView>, cx: &App) -> Option<(Connection, Option<String>)> {
    shown(view, cx)?;
    let view = view.read(cx);
    // What it is connected to: a form may have sent the saved one elsewhere.
    let connection = match &view.link {
        Link::On { connection, .. } => connection,
        _ => view.connection.as_ref()?,
    };
    Some((connection.clone(), view.query().database.clone()))
}

fn connection_id(view: &DatabaseView) -> Option<String> {
    Some(view.connection.as_ref()?.id.clone())
}

/// The shown query, unless the connections cover it.
pub(super) fn shown(view: &Entity<DatabaseView>, cx: &App) -> Option<Place> {
    let of = view.read(cx);
    (!of.picking).then(|| (view.entity_id(), of.query().id))
}

/// `None` before its first run.
fn last_run(place: Place, query: &Query, shares: &Shares) -> Option<Run> {
    let results = &query.results;
    let running = query.run.as_ref().filter(|run| !run.is_switching());
    let outcome = |finished| {
        let rows = (!results.sets.is_empty()).then(|| results.rows());
        library::outcome(finished, &results.messages, rows)
    };
    let (outcome, elapsed) = match (running, &results.finished) {
        (Some(run), _) => (None, run.started.elapsed()),
        (None, Some(finished)) => (Some(outcome(finished)), finished.elapsed),
        (None, None) => return None,
    };
    let [rows, messages] = shares.read(place, query);
    let text = |share: &Share| share.text.clone();
    let answered = results.sets.iter().enumerate().map(|(at, set)| Answered {
        columns: set.columns.clone(),
        total: set.total,
        kept: set.rows.len(),
        shared: rows.filter(|_| at == results.shown).map(text),
    });
    Some(Run {
        outcome,
        elapsed,
        results: answered.collect(),
        messages: results.messages.len(),
        shared_messages: messages.map(text),
    })
}

pub(super) fn answer(
    view: &Entity<DatabaseView>,
    request: Request,
    shares: &Shares,
    seen: &mut Option<Seen>,
    window: &mut Window,
    cx: &mut App,
) -> Result<String, String> {
    match request {
        // `DatabaseAgent` has them, which has the memory.
        Request::Start | Request::Recall(_) | Request::Remember(_) => {
            Err("The Database screen didn't take the request.".into())
        }
        Request::Screen => Ok(read(view, shares, seen, cx).text()),
        Request::Schema(lookup) => {
            let view = view.read(cx);
            let database = view.query().database.as_deref().unwrap_or_default();
            let known = match view.names(database) {
                None => Known::Unasked,
                Some(Names::Loading) => Known::Loading,
                Some(Names::Failed) => Known::Failed,
                Some(Names::Ready { schema, truncated }) => Known::Ready {
                    schema,
                    truncated: *truncated,
                    old: view.names_are_old(database),
                },
            };
            agent::schema(database, known, &lookup)
        }
        Request::Write(write) => {
            let Some(place) = shown(view, cx) else {
                return Err(NO_QUERY.into());
            };
            match write.mode {
                Mode::NewQuery => open(view, &write, seen, window, cx),
                _ => change(view, place, &write, seen, window, cx),
            }
        }
    }
}

fn read(view: &Entity<DatabaseView>, shares: &Shares, seen: &mut Option<Seen>, cx: &App) -> Screen {
    let place = shown(view, cx);
    let view = view.read(cx);
    let (connection, version) = match &view.link {
        Link::On {
            connection,
            session,
            ..
        } => (Some(connection), Some(session.version.clone())),
        _ => (view.connection.as_ref(), None),
    };
    let mut screen = Screen {
        server: connection.map_or(String::new(), |c| c.title().to_owned()),
        production: connection.is_some_and(|c| c.production),
        version,
        ..Screen::default()
    };
    *seen = None;
    let Some(place) = place else {
        return screen;
    };
    let query = view.query();
    let now = Seen::new(place, view, cx);
    screen.database = query.database.clone();
    screen.run = last_run(place, query, shares);
    screen.plan = query.plan.shown().map(|shown| agent::Plan {
        actual: shown.plan.actual(),
        shared: (shares.read_plan(place, query)).map(|share| share.text.clone()),
    });
    screen.others = (view.queries.iter())
        .filter(|other| other.id != query.id)
        .map(Query::name)
        .collect();
    screen.query = Some(agent::Query {
        name: query.name(),
        script: now.script.clone(),
        selection: now.selection.clone(),
    });
    *seen = Some(now);
    screen
}

/// Another query, on the database the assistant was told.
fn open(
    view: &Entity<DatabaseView>,
    write: &Write,
    seen: &mut Option<Seen>,
    window: &mut Window,
    cx: &mut App,
) -> Result<String, String> {
    let read = seen.as_ref().ok_or(UNREAD)?;
    let of = view.read(cx);
    let database = read.database.clone();
    let there = |query: &Query| query.id == read.query.1 && query.database == database;
    if read.query.0 != view.entity_id()
        || read.connection != connection_id(of)
        || !of.queries.iter().any(there)
    {
        return Err(ELSEWHERE.into());
    }
    let sql = write.text();
    // The person may be writing to the assistant.
    let focused = window.focused(cx);
    view.update(cx, |view, cx| {
        view.push_query(database, window, cx);
        view.show_query(view.active, window, cx);
    });
    if let Some(focused) = focused {
        window.focus(&focused, cx);
    }
    let edit = Edit {
        range: 0..0,
        selection: 0..0,
        text: sql,
    };
    let place = (view.entity_id(), view.read(cx).query().id);
    put(view, place, edit, seen, window, cx);
    let name = view.read(cx).query().name();
    Ok(format!(
        "Written in a new query, “{name}”, now shown. It hasn't run: the person decides."
    ))
}

fn change(
    view: &Entity<DatabaseView>,
    place: Place,
    write: &Write,
    seen: &mut Option<Seen>,
    window: &mut Window,
    cx: &mut App,
) -> Result<String, String> {
    let read = seen.as_ref().ok_or(UNREAD)?;
    if read.query != place {
        return Err(MOVED.into());
    }
    if view.read(cx).query().is_running() {
        return Err(RUNNING.into());
    }
    let editor = view.read(cx).query().script.editor.read(cx);
    let (script, selection) = (editor.text().to_string(), editor.selected_range());
    // Only over what the assistant read.
    if script != read.script
        || (write.mode == Mode::ReplaceSelection && selection != read.selection)
    {
        return Err(EDITED.into());
    }
    let of = view.read(cx);
    if read.connection != connection_id(of) || read.database != of.query().database {
        return Err(ELSEWHERE.into());
    }
    let edit = write.edit(&script, selection)?;
    let written = edit.selection.clone();
    put(view, place, edit, seen, window, cx);

    let query = view.read(cx).query();
    let name = query.name();
    let lines = agent::lines(&query.script.editor.read(cx).text().to_string(), &written);
    if write.mode.replaces() {
        let undo = ui::platform_shortcut("⌘Z", "Ctrl+Z");
        let text =
            t("The assistant changed the script of “{name}”. {undo} in the editor undoes it.")
                .replace("{name}", &name)
                .replace("{undo}", undo);
        window.push_notification(Notification::info(text), cx);
    }
    Ok(format!(
        "Written in “{name}”, {lines}, and left selected. It hasn't run: the person decides."
    ))
}

/// One step of undo, left selected and in sight, in the query shown.
fn put(
    view: &Entity<DatabaseView>,
    place: Place,
    edit: Edit,
    seen: &mut Option<Seen>,
    window: &mut Window,
    cx: &mut App,
) {
    // A diagram may cover it.
    view.update(cx, |view, cx| view.uncover_query(cx));
    let editor = view.read(cx).query().script.editor.clone();
    editor.update(cx, |editor, cx| {
        editor.set_selected_range(edit.range, cx);
        editor.replace(edit.text, window, cx);
        editor.set_selected_range(edit.selection, cx);
    });
    *seen = Some(Seen::new(place, view.read(cx), cx));
}
