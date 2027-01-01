//! The object explorer: the server's tree beside the script, read on a
//! connection of its own so that a running script never blocks it. Nothing
//! here changes the server: its menus write text in the editor or open a form.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use async_channel::Receiver;
use gentle_core::i18n::Language;
use gentle_core::sql::catalog::{self, Children, Folder, Kind, Node, Script, ScriptAs};
use gentle_core::sql::results::ResultSet;
use gentle_core::sql::scripts::Securable;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;

use super::driver::{self, Driver, Event, Problem};
use super::forms::Form;
use super::view::{DatabaseView, warn};
use crate::shared::i18n::{Message, language, sync_placeholder, t};

mod render;
pub(super) use render::icon;
#[cfg(test)]
mod tests;

actions!(
    database_explorer,
    [SelectPrev, SelectNext, Fold, Unfold, OpenSelected]
);

const CONTEXT: &str = "GentleDatabaseExplorer";
/// The column's limits: px, and its share of the screen.
const MIN_WIDTH: f32 = 180.;
const MAX_SHARE: f32 = 0.6;
/// Under this width, in px at 100 %, the screen starts without the column.
const NARROW: f32 = 640.;
/// The rows of "Select top" and of "Edit top".
const TOP: u32 = 1000;
const EDITED: u32 = 200;
const FILTER: &str = "Filter objects";

pub(super) fn bind_keys(cx: &mut App) {
    let context = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("up", SelectPrev, context),
        KeyBinding::new("down", SelectNext, context),
        KeyBinding::new("left", Fold, context),
        KeyBinding::new("right", Unfold, context),
        KeyBinding::new("enter", OpenSelected, context),
    ]);
}

/// A node with its key, which names it across refreshes.
struct Entry {
    node: Node,
    key: String,
}

impl Entry {
    fn all(nodes: Vec<Node>) -> Vec<Rc<Self>> {
        let entry = |node: Node| {
            let key = node.key();
            Rc::new(Self { node, key })
        };
        nodes.into_iter().map(entry).collect()
    }

    fn text(&self) -> String {
        match self.node.kind() {
            Kind::Folder(folder) => t(folder.label()).into(),
            _ => self.node.label(),
        }
    }

    fn opens(&self) -> bool {
        self.node.children() != Children::None
    }

    /// Double-click and Enter write its rows' query instead of opening it.
    fn has_rows(&self) -> bool {
        self.node.select_top(1).is_some()
    }
}

/// What a folder's query found.
#[derive(Default)]
struct Branch {
    /// The last answer, or the server's error; kept while it is read again.
    found: Option<Result<Vec<Rc<Entry>>, String>>,
    /// Dropping it ignores the answer.
    reading: Option<Task<()>>,
}

enum Item {
    Node(Rc<Entry>),
    Loading,
    Empty,
    /// Why its parent couldn't be read.
    Failed(String),
}

struct Row {
    item: Item,
    depth: usize,
    parent: Option<Rc<Entry>>,
}

impl Row {
    fn entry(&self) -> Option<&Rc<Entry>> {
        match &self.item {
            Item::Node(entry) => Some(entry),
            _ => None,
        }
    }

    fn is_system(&self) -> bool {
        let system = Kind::Folder(Folder::SystemDatabases);
        (self.parent.as_ref()).is_some_and(|parent| parent.node.kind() == system)
    }
}

/// Something to select in the tree, whose folders may be closed or not read.
#[derive(Clone)]
pub(super) struct Reveal {
    database: String,
    object: Object,
}

#[derive(Clone)]
struct Object {
    kind: Kind,
    schema: String,
    name: String,
    /// What it is a part of, and its folder there.
    parent: Option<(Box<Object>, Folder)>,
}

impl Object {
    fn of(node: &Node) -> Option<Self> {
        let parent = match &node.parent {
            Some(parent) => Some((Box::new(Self::of(parent)?), part_folder(node.kind())?)),
            None => None,
        };
        Some(Self {
            kind: node.kind(),
            schema: node.schema.clone(),
            name: node.name.clone(),
            parent,
        })
    }

    fn is(&self, node: &Node) -> bool {
        (node.kind(), &node.schema, &node.name) == (self.kind, &self.schema, &self.name)
            && match (&self.parent, &node.parent) {
                (None, None) => true,
                (Some((parent, _)), Some(of)) => parent.is(of),
                _ => false,
            }
    }

    /// Where its database has it, from the nearest.
    fn folders(&self) -> &'static [Folder] {
        match self.kind {
            Kind::Table => &[Folder::Tables],
            Kind::View => &[Folder::Views],
            Kind::Procedure => &[Folder::Procedures, Folder::Programmability],
            Kind::Function => &[Folder::Functions, Folder::Programmability],
            Kind::DatabaseTrigger => &[Folder::DatabaseTriggers, Folder::Programmability],
            _ => &[],
        }
    }
}

/// The folder of a table, a view or a routine that lists such a part.
fn part_folder(kind: Kind) -> Option<Folder> {
    match kind {
        Kind::Column => Some(Folder::Columns),
        Kind::Trigger => Some(Folder::Triggers),
        Kind::Parameter => Some(Folder::Parameters),
        _ => None,
    }
}

impl Reveal {
    pub(super) fn of(node: &Node) -> Option<Self> {
        Some(Self {
            database: node.database.clone()?,
            object: Object::of(node)?,
        })
    }

    /// A column or a parameter of `node`.
    pub(super) fn part(node: &Node, kind: Kind, name: &str) -> Option<Self> {
        let Self { database, object } = Self::of(node)?;
        let object = Object {
            kind,
            schema: node.schema.clone(),
            name: name.to_owned(),
            parent: Some((Box::new(object), part_folder(kind)?)),
        };
        Some(Self { database, object })
    }
}

pub(super) struct Explorer {
    /// Its connection to the server, with the task that follows it.
    link: Option<(Driver, Task<()>)>,
    /// Its `@@SPID`, once connected.
    server_id: Option<i32>,
    /// Why its connection ended, or didn't open.
    trouble: Option<Problem>,
    /// By the key of their folder.
    branches: HashMap<String, Branch>,
    expanded: HashSet<String>,
    selected: Option<String>,
    /// What the list draws: the open part of the tree, filtered.
    rows: Rc<Vec<Row>>,
    filter: Entity<InputState>,
    filter_language: Language,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    width: Pixels,
    /// The person's choice; until then, as the screen's width allows.
    shown: Option<bool>,
    /// On the way to be selected.
    reveal: Option<Reveal>,
    _filtered: Subscription,
}

impl Explorer {
    pub(super) fn new(window: &mut Window, cx: &mut Context<DatabaseView>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder(t(FILTER)));
        Self {
            link: None,
            server_id: None,
            trouble: None,
            branches: HashMap::new(),
            expanded: HashSet::new(),
            selected: None,
            rows: Rc::default(),
            filter_language: language(),
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            width: px(260.),
            shown: None,
            reveal: None,
            _filtered: cx.subscribe(&filter, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.update_tree(cx);
                }
            }),
            filter,
        }
    }

    pub(super) fn server_id(&self) -> Option<i32> {
        self.server_id.filter(|_| self.link.is_some())
    }

    pub(super) fn width(&self) -> Pixels {
        self.width
    }

    pub(super) fn sync_language(&mut self, window: &mut Window, cx: &mut App) {
        let seen = &mut self.filter_language;
        sync_placeholder(&self.filter, FILTER, seen, window, cx);
    }

    /// The open part of the tree, and the open folders nobody has read.
    fn flatten(&self) -> (Vec<Row>, Vec<Rc<Entry>>) {
        let (mut rows, mut unread) = (Vec::new(), Vec::new());
        let root = Entry::all(catalog::root());
        self.walk(&root, None, 0, &mut rows, &mut unread);
        (rows, unread)
    }

    fn walk(
        &self,
        entries: &[Rc<Entry>],
        parent: Option<&Rc<Entry>>,
        depth: usize,
        rows: &mut Vec<Row>,
        unread: &mut Vec<Rc<Entry>>,
    ) {
        for entry in entries {
            rows.push(Row {
                item: Item::Node(entry.clone()),
                depth,
                parent: parent.cloned(),
            });
            if !self.expanded.contains(&entry.key) {
                continue;
            }
            let children = match entry.node.children() {
                Children::None => continue,
                Children::Nodes(nodes) => Ok(Entry::all(nodes)),
                Children::Query(_) => {
                    let branch = self.branches.get(&entry.key);
                    if branch.is_none() {
                        unread.push(entry.clone());
                    }
                    match branch.and_then(|branch| branch.found.as_ref()) {
                        Some(Ok(found)) if found.is_empty() => Err(Item::Empty),
                        Some(Ok(found)) => Ok(found.clone()),
                        Some(Err(error)) => Err(Item::Failed(error.clone())),
                        None if self.link.is_some() => Err(Item::Loading),
                        // Its connection's trouble says why.
                        None => continue,
                    }
                }
            };
            match children {
                Ok(children) => self.walk(&children, Some(entry), depth + 1, rows, unread),
                Err(item) => rows.push(Row {
                    item,
                    depth: depth + 1,
                    parent: Some(entry.clone()),
                }),
            }
        }
    }

    /// Take the next step to the object that is looked for: whether it opened
    /// something, and there are other rows now. Without one to take, it waits
    /// for what is being read or gives up.
    fn go_on(&mut self, rows: &[Row]) -> bool {
        let Some(wanted) = &self.reveal else {
            return false;
        };
        let is_in = |entry: &&Rc<Entry>| entry.node.database.as_ref() == Some(&wanted.database);
        let entries = || rows.iter().filter_map(Row::entry);
        let own = || entries().filter(is_in);
        let table = own().find(|entry| wanted.object.is(&entry.node));
        if let Some(table) = table {
            self.selected = Some(table.key.clone());
            self.reveal = None;
            return false;
        }
        let folder = |of: Folder| entries().filter(move |e| e.node.kind() == Kind::Folder(of));
        let closed = |entry: &&Rc<Entry>| !self.expanded.contains(&entry.key);
        // The nearest first; a system database is a folder further.
        let mut steps: Vec<_> = Vec::new();
        let mut top = &wanted.object;
        while let Some((parent, within)) = &top.parent {
            let of = |entry: &&Rc<Entry>| entry.node.parent.as_ref().is_some_and(|p| parent.is(p));
            steps.extend(folder(*within).filter(is_in).filter(of));
            steps.extend(own().filter(|entry| parent.is(&entry.node)));
            top = parent;
        }
        for within in top.folders() {
            steps.extend(folder(*within).filter(is_in));
        }
        steps.extend(own().filter(|entry| entry.node.kind() == Kind::Database));
        steps.extend(folder(Folder::Databases));
        if top.kind != Kind::Database && !own().any(|entry| entry.node.kind() == Kind::Database) {
            steps.extend(folder(Folder::SystemDatabases));
        }
        if let Some(step) = steps.into_iter().find(closed).map(|step| step.key.clone()) {
            self.expanded.insert(step);
            return true;
        }
        // What is shown meanwhile may be from before it.
        if self
            .branches
            .values()
            .any(|branch| branch.reading.is_some())
        {
            return false;
        }
        // What it is a part of, if there is no such part.
        let database = wanted.database.clone();
        let parent = wanted.object.parent.clone();
        self.reveal = parent.map(|(parent, _)| Reveal {
            database,
            object: *parent,
        });
        self.reveal.is_some() && self.go_on(rows)
    }

    fn index(&self, key: &str) -> Option<usize> {
        let is = |row: &Row| row.entry().is_some_and(|entry| entry.key == key);
        self.rows.iter().position(is)
    }

    fn selected_row(&self) -> Option<usize> {
        self.index(self.selected.as_deref()?)
    }
}

/// The rows whose name contains `typed`, with the way to them and, for an
/// object, what is open inside it. A folder being read, or that couldn't be,
/// stays: it may hold a match.
fn filtered(rows: Vec<Row>, typed: &str) -> Vec<Row> {
    let typed = typed.trim().to_lowercase();
    if typed.is_empty() {
        return rows;
    }
    let mut keep = vec![false; rows.len()];
    // The rows over the current one, and the depth of the object it is in.
    let (mut way, mut inside): (Vec<usize>, Option<usize>) = (Vec::new(), None);
    for (at, row) in rows.iter().enumerate() {
        way.truncate(row.depth);
        way.push(at);
        inside = inside.filter(|depth| row.depth > *depth);
        let matches = match &row.item {
            Item::Node(entry) => entry.text().to_lowercase().contains(&typed),
            Item::Loading | Item::Failed(_) => true,
            Item::Empty => false,
        };
        if !matches && inside.is_none() {
            continue;
        }
        way.iter().for_each(|row| keep[*row] = true);
        if let Some(entry) = row.entry()
            && !matches!(entry.node.kind(), Kind::Folder(_) | Kind::Database)
        {
            inside = inside.or(Some(row.depth));
        }
    }
    let kept = rows.into_iter().zip(keep);
    kept.filter_map(|(row, keep)| keep.then_some(row)).collect()
}

/// One of the things in a database's menu.
#[derive(Debug, PartialEq)]
enum Choice {
    Open(&'static str, Form),
    NewQuery,
    Use,
    ScriptAs,
    /// The submenu of [`tasks`].
    Tasks,
    Anonymize,
    Diagram,
    Search,
    Copy,
    Refresh,
    Properties,
}

/// A database's menu, by groups. What it doesn't take as it is now isn't
/// there, which may leave a group empty.
fn choices(node: &Node, system: bool) -> [Vec<Choice>; 7] {
    use Choice::*;
    let open = node.use_script().is_some();
    let mut first = vec![Open("New database…", Form::CreateDatabase)];
    if open {
        first.extend([NewQuery, Use]);
    }
    if !node.script_as().is_empty() {
        first.push(ScriptAs);
    }
    let look = if open { vec![Diagram, Search] } else { vec![] };
    let people = if open && !system {
        let user = Form::CreateUser {
            database: node.name.clone(),
        };
        let permissions = Form::Permissions {
            on: Securable::Database(node.name.clone()),
            principal: None,
        };
        vec![Open("New user…", user), Open("Permissions…", permissions)]
    } else {
        vec![]
    };
    let mut tasks = vec![Tasks];
    if open && !system {
        tasks.push(Anonymize);
    }
    [
        first,
        tasks,
        look,
        people,
        vec![Copy],
        vec![Refresh],
        vec![Properties],
    ]
}

/// The "Tasks" of a database, by groups, and whether it takes each as it is
/// now. A system database can only be read.
fn tasks(node: &Node, system: bool) -> [Vec<(&'static str, Form, bool)>; 4] {
    let of = || node.name.clone();
    let open = node.use_script().is_some();
    let own = open && !system;
    let offline = !system && node.detail == "OFFLINE";
    let state = |offline| Form::SetState {
        database: of(),
        offline,
    };
    let detach = Form::Detach {
        database: of(),
        offline,
    };
    let restore = Form::Restore {
        database: Some(of()),
    };
    let scripts = Form::Dump {
        database: of(),
        objects: Vec::new(),
    };
    let import = Form::Import {
        database: of(),
        table: None,
    };
    [
        // Another one is attached: whatever this one is.
        vec![
            ("Detach…", detach, own || offline),
            ("Attach…", Form::Attach, true),
        ],
        vec![
            ("Take offline…", state(true), own),
            ("Bring online…", state(false), offline),
            ("Shrink…", Form::Shrink { database: of() }, own),
        ],
        vec![
            ("Back up…", Form::Backup { database: of() }, own),
            ("Restore…", restore, own),
        ],
        vec![
            // Reading one is as good as any other.
            ("Generate scripts…", scripts, open),
            ("Import data…", import, own),
        ],
    ]
}

/// The forms a node opens, with their labels; a database's are in its
/// [`choices`].
fn forms(node: &Node) -> Vec<(&'static str, Form)> {
    const PROPERTIES: &str = "Properties…";
    let permissions = |on, principal| ("Permissions…", Form::Permissions { on, principal });
    let name = || node.name.clone();
    let scripts = |database: &str, objects| {
        let database = database.to_owned();
        ("Generate scripts…", Form::Dump { database, objects })
    };
    let import = |database: &str, table| {
        let database = database.to_owned();
        ("Import data…", Form::Import { database, table })
    };
    match (node.kind(), node.database.clone()) {
        (Kind::Folder(Folder::Databases), _) => vec![
            ("New database…", Form::CreateDatabase),
            ("Attach…", Form::Attach),
            ("Restore…", Form::Restore { database: None }),
            ("Shrink logs…", Form::ShrinkLogs),
        ],
        (Kind::Folder(Folder::Logins), _) => vec![("New login…", Form::CreateLogin)],
        (Kind::Login, _) => vec![
            (PROPERTIES, Form::Login { login: name() }),
            permissions(Securable::Server, Some(name())),
        ],
        (Kind::Folder(Folder::Users), Some(database)) => {
            vec![("New user…", Form::CreateUser { database })]
        }
        (Kind::User, Some(database)) => {
            let on = Securable::Database(database.clone());
            let user = name();
            vec![
                (PROPERTIES, Form::User { database, user }),
                permissions(on, Some(name())),
            ]
        }
        (Kind::Role, Some(database)) => {
            vec![permissions(Securable::Database(database), Some(name()))]
        }
        (Kind::Schema, Some(database)) => {
            let name = name();
            vec![permissions(Securable::Schema { database, name }, None)]
        }
        (Kind::Table | Kind::View | Kind::Procedure | Kind::Function, Some(database)) => {
            let mut forms = vec![scripts(&database, vec![node.clone()])];
            // The server's own databases aren't to write to.
            let own = ["master", "model", "msdb", "tempdb"].contains(&database.as_str());
            if node.kind() == Kind::Table && !own {
                forms.push(import(&database, Some(node.clone())));
            }
            let on = Securable::Object {
                database,
                schema: node.schema.clone(),
                name: name(),
            };
            forms.push(permissions(on, None));
            forms
        }
        _ => vec![],
    }
}

impl DatabaseView {
    /// The view connected: start over, with the databases open.
    pub(super) fn open_explorer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_explorer();
        let explorer = &mut self.explorer;
        explorer.selected = None;
        let databases = |entry: &Rc<Entry>| entry.node.kind() == Kind::Folder(Folder::Databases);
        let root = Entry::all(catalog::root()).into_iter().filter(databases);
        explorer.expanded = root.map(|entry| entry.key.clone()).collect();
        let filter = explorer.filter.clone();
        filter.update(cx, |filter, cx| filter.set_value("", window, cx));
        self.connect_explorer(cx);
    }

    /// The view disconnected, and with it the explorer.
    pub(super) fn close_explorer(&mut self) {
        self.explorer.link = None;
        self.explorer.trouble = None;
        self.explorer.branches.clear();
        self.explorer.reveal = None;
        self.names.clear();
    }

    /// Never by itself after a failure: only the view or the person asks.
    pub(super) fn has_explorer(&self) -> bool {
        self.explorer.link.is_some()
    }

    pub(super) fn connect_explorer(&mut self, cx: &mut Context<Self>) {
        let Some((driver, events)) = self.dial_again() else {
            return;
        };
        let work = cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                if let Event::Connected(session) = &event {
                    let id = session.id;
                    let _ = this.update(cx, |this, _| this.explorer.server_id = Some(id));
                }
                if let Event::Refused(problem) | Event::Lost(problem) = event {
                    let _ = this.update(cx, |this, cx| this.explorer_lost(problem, cx));
                    return;
                }
            }
        });
        // What is asked before it connects waits in the driver.
        self.explorer.link = Some((driver, work));
        self.explorer.server_id = None;
        self.explorer.trouble = None;
        self.refresh_explorer(None, cx);
    }

    /// What was read stays; the script goes on.
    fn explorer_lost(&mut self, problem: Problem, cx: &mut Context<Self>) {
        self.explorer.link = None;
        self.explorer.trouble = Some(problem);
        self.explorer.branches.retain(|_, branch| {
            branch.reading = None;
            branch.found.is_some()
        });
        self.update_tree(cx);
    }

    /// A form changed the server: read the open folders again.
    pub(super) fn explorer_changed(&mut self, cx: &mut Context<Self>) {
        self.properties_changed(cx);
        self.refresh_explorer(None, cx);
    }

    /// Read again the open folders, or only those from `under` down; of a
    /// database, also the folder that says how it is. The closed ones are
    /// forgotten, so opening them reads them.
    fn refresh_explorer(&mut self, under: Option<&str>, cx: &mut Context<Self>) {
        if self.explorer.link.is_none() {
            return;
        }
        let (rows, _) = self.explorer.flatten();
        let (mut open, mut again) = (HashSet::new(), Vec::new());
        // The depth of `under`, while its rows go by.
        let mut inside = None;
        for row in &rows {
            let Some(entry) = row.entry() else {
                continue;
            };
            inside = inside.filter(|depth| row.depth > *depth);
            if under == Some(entry.key.as_str()) {
                inside = Some(row.depth);
                if entry.node.kind() == Kind::Database {
                    again.extend(row.parent.clone());
                }
            }
            if self.explorer.expanded.contains(&entry.key) {
                open.insert(entry.key.clone());
                if under.is_none() || inside.is_some() {
                    again.push(entry.clone());
                }
            }
        }
        (self.explorer.branches).retain(|key, _| open.contains(key));
        for entry in again {
            self.read(entry, cx);
        }
        if under.is_none() {
            self.refresh_names(cx);
        }
        self.update_tree(cx);
    }

    /// Ask for what is in `folder`; a newer question replaces this one.
    fn read(&mut self, folder: Rc<Entry>, cx: &mut Context<Self>) {
        let (Some((driver, _)), Children::Query(sql)) =
            (&self.explorer.link, folder.node.children())
        else {
            return;
        };
        let answer = driver.query(sql);
        let key = folder.key.clone();
        let reading = cx.spawn(async move |this, cx| {
            // Without an answer the connection died, and says so itself.
            let Ok(answer) = answer.recv().await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let found = match answer {
                    Ok(rows) => Ok(Entry::all(folder.node.parse(&rows))),
                    Err(error) => Err(error.text),
                };
                let branch = Branch {
                    found: Some(found),
                    reading: None,
                };
                this.explorer.branches.insert(folder.key.clone(), branch);
                this.update_tree(cx);
            });
        });
        self.explorer.branches.entry(key).or_default().reading = Some(reading);
    }

    /// Draw the tree as it is now, reading the open folders that nobody has.
    fn update_tree(&mut self, cx: &mut Context<Self>) {
        let looking = self.explorer.reveal.is_some();
        let rows = loop {
            let (rows, unread) = self.explorer.flatten();
            for folder in unread {
                self.read(folder, cx);
            }
            if !self.explorer.go_on(&rows) {
                break rows;
            }
        };
        let typed = self.explorer.filter.read(cx).value();
        self.explorer.rows = Rc::new(filtered(rows, &typed));
        // Found, maybe after reading some folders.
        if looking
            && self.explorer.reveal.is_none()
            && let Some(at) = self.explorer.selected_row()
        {
            let nearest = ScrollStrategy::Nearest;
            self.explorer.scroll.scroll_to_item(at, nearest);
        }
        cx.notify();
    }

    /// Open the way to a table and select it, reading what isn't read.
    pub(super) fn reveal_table(
        &mut self,
        database: String,
        schema: String,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reveal_object(database, Kind::Table, schema, name, window, cx);
    }

    /// The same, to a table or a view.
    pub(super) fn reveal_object(
        &mut self,
        database: String,
        kind: Kind,
        schema: String,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let object = Object {
            kind,
            schema,
            name,
            parent: None,
        };
        self.reveal(Reveal { database, object }, window, cx);
    }

    /// The same, to a database.
    pub(super) fn reveal_database(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let object = Object {
            kind: Kind::Database,
            schema: String::new(),
            name: name.clone(),
            parent: None,
        };
        let database = name;
        self.reveal(Reveal { database, object }, window, cx);
    }

    /// The same, to anything.
    pub(super) fn reveal(&mut self, to: Reveal, window: &mut Window, cx: &mut Context<Self>) {
        self.explorer.shown = Some(true);
        self.explorer.reveal = Some(to);
        self.filter_explorer("", window, cx);
        self.update_tree(cx);
    }

    pub(super) fn filter_explorer(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let filter = self.explorer.filter.clone();
        filter.update(cx, |filter, cx| {
            filter.set_value(text.to_owned(), window, cx)
        });
    }

    #[cfg(test)]
    pub(super) fn selected_node(&self) -> Option<&Node> {
        let at = self.explorer.selected_row()?;
        Some(&self.explorer.rows[at].entry()?.node)
    }

    fn toggle(&mut self, entry: &Entry, cx: &mut Context<Self>) {
        let explorer = &mut self.explorer;
        if !explorer.expanded.remove(&entry.key) {
            if entry.opens() {
                explorer.expanded.insert(entry.key.clone());
            }
        } else if let Some(branch) = explorer.branches.get(&entry.key)
            && (branch.reading.is_some() || !matches!(branch.found, Some(Ok(_))))
        {
            // Opening it again asks again.
            explorer.branches.remove(&entry.key);
        }
        self.update_tree(cx);
    }

    fn retry(&mut self, folder: &Entry, cx: &mut Context<Self>) {
        self.explorer.branches.remove(&folder.key);
        self.update_tree(cx);
    }

    fn select_row(&mut self, at: usize, cx: &mut Context<Self>) {
        let explorer = &mut self.explorer;
        if let Some(entry) = explorer.rows.get(at).and_then(Row::entry) {
            explorer.selected = Some(entry.key.clone());
            explorer.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn select_prev(&mut self, _: &SelectPrev, _: &mut Window, cx: &mut Context<Self>) {
        let rows = &self.explorer.rows;
        let end = self.explorer.selected_row().unwrap_or(rows.len());
        if let Some(at) = rows[..end].iter().rposition(|row| row.entry().is_some()) {
            self.select_row(at, cx);
        }
    }

    fn select_next(&mut self, _: &SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        let rows = &self.explorer.rows;
        let from = self.explorer.selected_row().map_or(0, |at| at + 1);
        if let Some(at) = rows[from..].iter().position(|row| row.entry().is_some()) {
            self.select_row(from + at, cx);
        }
    }

    /// ←: fold what is open, else go to its folder.
    fn fold(&mut self, _: &Fold, _: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.explorer.selected_row() else {
            return;
        };
        let rows = self.explorer.rows.clone();
        let row = &rows[at];
        match (row.entry(), &row.parent) {
            (Some(entry), _) if self.explorer.expanded.contains(&entry.key) => {
                self.toggle(entry, cx);
            }
            (_, Some(parent)) => {
                if let Some(at) = self.explorer.index(&parent.key) {
                    self.select_row(at, cx);
                }
            }
            _ => {}
        }
    }

    /// →: unfold, else step inside.
    fn unfold(&mut self, _: &Unfold, _: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.explorer.selected_row() else {
            return;
        };
        let rows = self.explorer.rows.clone();
        let Some(entry) = rows[at].entry() else {
            return;
        };
        if !self.explorer.expanded.contains(&entry.key) {
            self.toggle(entry, cx);
        } else if (rows.get(at + 1)).is_some_and(|row| row.depth > rows[at].depth) {
            self.select_row(at + 1, cx);
        }
    }

    fn open_selected(&mut self, _: &OpenSelected, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.explorer.selected_row() else {
            return;
        };
        let rows = self.explorer.rows.clone();
        let Some(entry) = rows[at].entry() else {
            return;
        };
        if entry.has_rows() {
            self.select_top(&entry.node, window, cx);
        } else {
            self.toggle(entry, cx);
        }
    }

    fn click_row(
        &mut self,
        entry: &Entry,
        clicks: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.explorer.selected = Some(entry.key.clone());
        match clicks {
            1 if !entry.has_rows() => self.toggle(entry, cx),
            2 if entry.has_rows() => {
                self.select_top(&entry.node, window, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    fn select_top(&mut self, node: &Node, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(sql) = node.select_top(TOP) {
            self.insert_script(sql, window, cx);
        }
    }

    /// Write a node's script in the editor, never run it.
    fn script_node(
        &mut self,
        node: &Node,
        what: ScriptAs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sql = match node.script_for(what) {
            Script::Ready(text) => return self.insert_script(text, window, cx),
            Script::Definition(sql) | Script::Columns(sql) => sql,
        };
        let Some((driver, _)) = &self.explorer.link else {
            return;
        };
        let (answer, node) = (driver.query(sql), node.clone());
        cx.spawn_in(window, async move |this, cx| {
            let Ok(answer) = answer.recv().await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let text = match answer {
                    Ok(rows) => node.finish_as(what, &rows).ok_or_else(|| {
                        let why = "“{name}” can't be scripted: its definition is encrypted or not visible to this login.";
                        Message::with(why, [("{name}", node.label())]).render()
                    }),
                    Err(error) => Err(error.text),
                };
                match text {
                    Ok(text) => this.insert_script(text, window, cx),
                    Err(why) => warn(why, window, cx),
                }
            });
        })
        .detach();
    }

    /// What `sql` answers on the explorer's connection, opened again if it was
    /// lost.
    pub(super) fn ask_explorer(
        &mut self,
        sql: String,
        cx: &mut Context<Self>,
    ) -> Option<Receiver<Result<ResultSet, driver::Message>>> {
        if self.explorer.link.is_none() {
            self.connect_explorer(cx);
        }
        self.query_explorer(sql)
    }

    /// The same, only while it has a connection.
    pub(super) fn query_explorer(
        &self,
        sql: String,
    ) -> Option<Receiver<Result<ResultSet, driver::Message>>> {
        let (driver, _) = self.explorer.link.as_ref()?;
        Some(driver.query(sql))
    }

    /// In the query that is shown.
    fn use_database(&mut self, node: &Node, cx: &mut Context<Self>) {
        if let Some(sql) = node.use_script() {
            self.run_quietly(self.query().id, &sql, cx);
        }
    }
}
