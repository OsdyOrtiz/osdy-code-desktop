//! The object explorer: the server's lazy tree, as in Management Studio, and
//! the scripts its context menu writes. A node either knows its children or
//! gives the query that finds them; the app runs it and hands the rows back.
//!
//! The connection can be in any database, so every catalog view is read by its
//! three-part name and joined for its names: `OBJECT_NAME()` and the like only
//! see the current database.
//!
//! A renamed module (`sp_rename`) is scripted as the server keeps it, with its
//! old name.

use super::results::ResultSet;
use super::scripts::{
    CreateDatabase, CreateLogin, CreateUser, LoginKind, Recovery, Secret, is_system,
    set_login_enabled,
};
use super::table_script::{self, cell, data_type, flag, one_line, owner, type_columns, type_joins};
use super::tokens::tokens;
use super::{ident, literal, qualified};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Folder {
    Databases,
    SystemDatabases,
    /// The server's or, inside a database, the database's.
    Security,
    Logins,
    ServerRoles,
    Tables,
    Views,
    Synonyms,
    Programmability,
    Procedures,
    Functions,
    DatabaseTriggers,
    Types,
    Sequences,
    Users,
    Roles,
    Schemas,
    Columns,
    Keys,
    Constraints,
    Triggers,
    Indexes,
    Parameters,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Folder(Folder),
    Database,
    Login,
    ServerRole,
    Table,
    View,
    Synonym,
    Procedure,
    Function,
    DatabaseTrigger,
    Type,
    Sequence,
    User,
    Role,
    Schema,
    Column,
    Key,
    Constraint,
    Trigger,
    Index,
    Parameter,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Node {
    kind: Kind,
    /// `None` for what belongs to the server. A database's is its own name.
    pub database: Option<String>,
    /// The table, view or routine this is part of.
    pub parent: Option<Box<Node>>,
    /// Empty for what has none.
    pub schema: String,
    /// Empty for a folder.
    pub name: String,
    pub detail: String,
    /// A database that is online and lets this login in.
    open: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Children {
    None,
    Nodes(Vec<Node>),
    /// To run and give to [`Node::parse`].
    Query(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    SelectTop,
    ScriptCreate,
    ScriptAlter,
    ScriptDrop,
    ScriptInsert,
    ScriptUpdate,
    ScriptDelete,
    Execute,
}

/// What "Script as" offers, in Management Studio's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScriptAs {
    Create,
    /// A table's is a template with every statement commented out.
    Alter,
    Drop,
    DropAndCreate,
    Select,
    Insert,
    Update,
    Delete,
    Execute,
}

/// Text for the editor, or the query whose rows [`Node::finish`] or
/// [`Node::finish_as`] needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Script {
    Ready(String),
    Definition(String),
    Columns(String),
}

impl Action {
    /// The same script under its new name.
    fn script_as(self) -> Option<ScriptAs> {
        Some(match self {
            Self::ScriptCreate => ScriptAs::Create,
            Self::ScriptAlter => ScriptAs::Alter,
            Self::ScriptDrop => ScriptAs::Drop,
            Self::ScriptInsert => ScriptAs::Insert,
            Self::ScriptUpdate => ScriptAs::Update,
            Self::ScriptDelete => ScriptAs::Delete,
            Self::SelectTop | Self::Execute => return None,
        })
    }
}

impl Folder {
    /// In English, for the app to translate.
    pub fn label(self) -> &'static str {
        match self {
            Self::Databases => "Databases",
            Self::SystemDatabases => "System Databases",
            Self::Security => "Security",
            Self::Logins => "Logins",
            Self::ServerRoles => "Server Roles",
            Self::Tables => "Tables",
            Self::Views => "Views",
            Self::Synonyms => "Synonyms",
            Self::Programmability => "Programmability",
            Self::Procedures => "Stored Procedures",
            Self::Functions => "Functions",
            Self::DatabaseTriggers => "Database Triggers",
            Self::Types => "Types",
            Self::Sequences => "Sequences",
            Self::Users => "Users",
            Self::Roles => "Roles",
            Self::Schemas => "Schemas",
            Self::Columns => "Columns",
            Self::Keys => "Keys",
            Self::Constraints => "Constraints",
            Self::Triggers => "Triggers",
            Self::Indexes => "Indexes",
            Self::Parameters => "Parameters",
        }
    }

    /// What its query lists; `None` for a folder of folders.
    fn item(self) -> Option<Kind> {
        Some(match self {
            Self::Databases | Self::SystemDatabases => Kind::Database,
            Self::Security | Self::Programmability => return None,
            Self::Logins => Kind::Login,
            Self::ServerRoles => Kind::ServerRole,
            Self::Tables => Kind::Table,
            Self::Views => Kind::View,
            Self::Synonyms => Kind::Synonym,
            Self::Procedures => Kind::Procedure,
            Self::Functions => Kind::Function,
            Self::DatabaseTriggers => Kind::DatabaseTrigger,
            Self::Types => Kind::Type,
            Self::Sequences => Kind::Sequence,
            Self::Users => Kind::User,
            Self::Roles => Kind::Role,
            Self::Schemas => Kind::Schema,
            Self::Columns => Kind::Column,
            Self::Keys => Kind::Key,
            Self::Constraints => Kind::Constraint,
            Self::Triggers => Kind::Trigger,
            Self::Indexes => Kind::Index,
            Self::Parameters => Kind::Parameter,
        })
    }
}

/// Makes `database` the connection's current one, if the login can open it.
pub fn use_database(database: &str) -> String {
    format!("USE {}\n", ident(database))
}

/// The server's folders.
pub fn root() -> Vec<Node> {
    folders(None, None, &[Folder::Databases, Folder::Security])
}

fn folders(database: Option<&str>, parent: Option<&Node>, folders: &[Folder]) -> Vec<Node> {
    let node = |folder: &Folder| Node {
        kind: Kind::Folder(*folder),
        database: database.map(str::to_string),
        parent: parent.cloned().map(Box::new),
        schema: String::new(),
        name: String::new(),
        detail: String::new(),
        open: false,
    };
    folders.iter().map(node).collect()
}

/// One of a database's folders, or of a table's or view's.
pub(super) fn folder_of(database: &str, parent: Option<&Node>, folder: Folder) -> Node {
    folders(Some(database), parent, &[folder]).remove(0)
}

impl Node {
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// Unique in the tree, and the same after the server is read again.
    pub fn key(&self) -> String {
        format!(
            "{:?}{}{}{}",
            self.kind,
            self.database.as_deref().map(ident).unwrap_or_default(),
            self.parent.as_ref().map(|p| p.key()).unwrap_or_default(),
            qualified(&self.schema, &self.name)
        )
    }

    pub fn label(&self) -> String {
        match self.kind {
            Kind::Folder(folder) => folder.label().into(),
            _ if self.schema.is_empty() || self.parent.is_some() => self.name.clone(),
            _ => format!("{}.{}", self.schema, self.name),
        }
    }

    /// Its name as a script writes it, to copy; empty for a folder.
    pub fn sql_name(&self) -> String {
        match self.kind {
            Kind::Folder(_) => String::new(),
            // A variable, which is not delimited.
            Kind::Parameter => self.name.clone(),
            _ if self.schema.is_empty() || self.parent.is_some() => ident(&self.name),
            _ => self.qualified(),
        }
    }

    /// Makes an open database the connection's current one.
    pub fn use_script(&self) -> Option<String> {
        let database = self.database.as_deref().filter(|_| self.open)?;
        Some(use_database(database))
    }

    pub fn children(&self) -> Children {
        use Folder::*;
        let database = self.database.as_deref();
        let (parent, inside): (_, &[Folder]) = match self.kind {
            Kind::Folder(Security) if database.is_none() => (None, &[Logins, ServerRoles]),
            Kind::Folder(Security) => (None, &[Users, Roles, Schemas]),
            Kind::Folder(Programmability) => (
                None,
                &[Procedures, Functions, DatabaseTriggers, Types, Sequences],
            ),
            Kind::Folder(folder) => return Children::Query(self.query(folder)),
            Kind::Database if self.open => {
                (None, &[Tables, Views, Synonyms, Programmability, Security])
            }
            Kind::Table => (Some(self), &[Columns, Keys, Constraints, Triggers, Indexes]),
            Kind::View => (Some(self), &[Columns, Triggers, Indexes]),
            Kind::Procedure | Kind::Function => (Some(self), &[Parameters]),
            _ => return Children::None,
        };
        Children::Nodes(folders(database, parent, inside))
    }

    /// The query behind a folder: the schema (or `NULL`), the name and what
    /// [`detail`] reads.
    fn query(&self, folder: Folder) -> String {
        let db = &self.database.as_deref().map(ident).unwrap_or_default();
        let owner = |id: &str| {
            let parent = self.parent.as_deref();
            parent.map_or(String::new(), |p| owner(db, id, &p.schema, &p.name))
        };
        let objects = |view: &str, extra: &str, filter: &str| {
            format!(
                "SELECT s.name AS schema_name, o.name AS name{extra}\n\
                 FROM {db}.sys.{view} AS o\n\
                 JOIN {db}.sys.schemas AS s ON s.schema_id = o.schema_id\n\
                 WHERE o.is_ms_shipped = 0{filter}\n\
                 ORDER BY s.name, o.name"
            )
        };
        let databases = |filter: &str| {
            format!(
                "SELECT NULL AS schema_name, d.name AS name, d.state_desc AS state, \
                 HAS_DBACCESS(d.name) AS access\n\
                 FROM sys.databases AS d\n\
                 WHERE d.name {filter} (N'master', N'model', N'msdb', N'tempdb')\n\
                 ORDER BY d.name"
            )
        };
        // SQL, Windows, external, certificate and key principals.
        let people = "p.type IN ('S', 'U', 'G', 'E', 'X', 'C', 'K')";
        let principals = |view: &str, extra: &str, filter: &str| {
            format!(
                "SELECT NULL AS schema_name, p.name AS name{extra}\n\
                 FROM {view} AS p\nWHERE {filter}\nORDER BY p.name"
            )
        };
        match folder {
            Folder::Security | Folder::Programmability => String::new(),
            Folder::Databases => databases("NOT IN"),
            Folder::SystemDatabases => databases("IN"),
            Folder::Logins => principals(
                "sys.server_principals",
                ", CONVERT(int, p.is_disabled) AS disabled",
                people,
            ),
            Folder::ServerRoles => principals("sys.server_principals", "", "p.type = 'R'"),
            Folder::Users => principals(&format!("{db}.sys.database_principals"), "", people),
            Folder::Roles => {
                principals(&format!("{db}.sys.database_principals"), "", "p.type = 'R'")
            }
            Folder::Schemas => format!(
                "SELECT NULL AS schema_name, s.name AS name\n\
                 FROM {db}.sys.schemas AS s\nORDER BY s.name"
            ),
            Folder::Tables => objects("tables", "", ""),
            Folder::Views => objects("views", "", ""),
            Folder::Synonyms => objects("synonyms", ", o.base_object_name AS base", ""),
            Folder::Procedures => objects("procedures", "", ""),
            Folder::Functions => objects(
                "objects",
                "",
                " AND o.type IN ('FN', 'IF', 'TF', 'FS', 'FT')",
            ),
            Folder::Sequences => objects("sequences", "", ""),
            Folder::DatabaseTriggers => format!(
                "SELECT NULL AS schema_name, t.name AS name, \
                 CONVERT(int, t.is_disabled) AS disabled\n\
                 FROM {db}.sys.triggers AS t\n\
                 WHERE t.parent_class = 0 AND t.is_ms_shipped = 0\nORDER BY t.name"
            ),
            // An alias's base type is the one whose own id is its system id.
            Folder::Types => format!(
                "SELECT s.name AS schema_name, t.name AS name, NULL AS base_schema, \
                 b.name AS base, 0 AS base_user_defined, t.max_length, t.precision, t.scale, \
                 CONVERT(int, t.is_table_type) AS is_table\n\
                 FROM {db}.sys.types AS t\n\
                 JOIN {db}.sys.schemas AS s ON s.schema_id = t.schema_id\n\
                 LEFT JOIN {db}.sys.types AS b ON b.user_type_id = t.system_type_id\n\
                 WHERE t.is_user_defined = 1\nORDER BY s.name, t.name"
            ),
            Folder::Columns => format!(
                "SELECT s.name AS schema_name, c.name AS name, {},\n\
                 CONVERT(int, c.is_nullable) AS nullable,\n\
                 CASE WHEN EXISTS (SELECT 1 FROM {db}.sys.indexes AS i\n\
                 JOIN {db}.sys.index_columns AS x \
                 ON x.object_id = i.object_id AND x.index_id = i.index_id\n\
                 WHERE i.object_id = c.object_id AND i.is_primary_key = 1 \
                 AND x.column_id = c.column_id AND x.key_ordinal > 0) \
                 THEN 1 ELSE 0 END AS in_primary_key,\n\
                 f.schema_name AS referenced_schema, f.name AS referenced_table,\n\
                 CONVERT(int, c.is_identity) AS is_identity, \
                 CONVERT(int, c.is_computed) AS is_computed\n\
                 FROM {db}.sys.columns AS c\n{}\n\
                 OUTER APPLY (SELECT TOP (1) rs.name AS schema_name, r.name AS name\n\
                 FROM {db}.sys.foreign_key_columns AS fc\n\
                 JOIN {db}.sys.objects AS r ON r.object_id = fc.referenced_object_id\n\
                 JOIN {db}.sys.schemas AS rs ON rs.schema_id = r.schema_id\n\
                 WHERE fc.parent_object_id = c.object_id AND fc.parent_column_id = c.column_id\n\
                 ORDER BY fc.constraint_object_id) AS f\n{}\nORDER BY c.column_id",
                type_columns("c").join(", "),
                type_joins(db, "c"),
                owner("c.object_id")
            ),
            Folder::Keys => format!(
                "SELECT s.name AS schema_name, k.name AS name, \
                 CASE k.type WHEN 'PK' THEN N'PK' ELSE N'UQ' END AS kind, \
                 CONVERT(nvarchar(128), NULL) AS referenced_schema, \
                 CONVERT(nvarchar(128), NULL) AS referenced_table, 0 AS disabled, \
                 CASE k.type WHEN 'PK' THEN 0 ELSE 1 END AS position\n\
                 FROM {db}.sys.key_constraints AS k\n{}\n\
                 UNION ALL\n\
                 SELECT s.name, k.name, N'FK', rs.name, r.name, CONVERT(int, k.is_disabled), 2\n\
                 FROM {db}.sys.foreign_keys AS k\n\
                 LEFT JOIN {db}.sys.objects AS r ON r.object_id = k.referenced_object_id\n\
                 LEFT JOIN {db}.sys.schemas AS rs ON rs.schema_id = r.schema_id\n{}\n\
                 ORDER BY position, name",
                owner("k.parent_object_id"),
                owner("k.parent_object_id")
            ),
            Folder::Constraints => format!(
                "SELECT s.name AS schema_name, k.name AS name, N'CHECK' AS kind, \
                 CONVERT(int, k.is_disabled) AS disabled\n\
                 FROM {db}.sys.check_constraints AS k\n{}\n\
                 UNION ALL\n\
                 SELECT s.name, k.name, N'DEFAULT', 0\n\
                 FROM {db}.sys.default_constraints AS k\n{}\nORDER BY kind, name",
                owner("k.parent_object_id"),
                owner("k.parent_object_id")
            ),
            Folder::Triggers => format!(
                "SELECT s.name AS schema_name, t.name AS name, \
                 CONVERT(int, t.is_disabled) AS disabled\n\
                 FROM {db}.sys.triggers AS t\n{}\n\
                 AND t.is_ms_shipped = 0\nORDER BY t.name",
                owner("t.parent_id")
            ),
            Folder::Indexes => format!(
                "SELECT s.name AS schema_name, i.name AS name, \
                 CONVERT(int, i.is_primary_key) AS is_primary_key, \
                 CONVERT(int, i.is_unique) AS is_unique, i.type_desc\n\
                 FROM {db}.sys.indexes AS i\n{}\n\
                 AND i.type > 0 AND i.is_hypothetical = 0\nORDER BY i.name",
                owner("i.object_id")
            ),
            // Parameter 0 is what a function returns.
            Folder::Parameters => format!(
                "SELECT s.name AS schema_name, p.name AS name, {},\n\
                 CONVERT(int, p.is_output) AS is_output\n\
                 FROM {db}.sys.parameters AS p\n{}\n{}\n\
                 AND p.parameter_id > 0\nORDER BY p.parameter_id",
                type_columns("p").join(", "),
                type_joins(db, "p"),
                owner("p.object_id")
            ),
        }
    }

    /// The children in the rows of its query.
    pub fn parse(&self, rows: &ResultSet) -> Vec<Node> {
        let Kind::Folder(folder) = self.kind else {
            return Vec::new();
        };
        let Some(kind) = folder.item() else {
            return Vec::new();
        };
        let mut found = Vec::new();
        if folder == Folder::Databases {
            found = folders(None, None, &[Folder::SystemDatabases]);
        }
        found.extend(rows.rows.iter().filter_map(|row| {
            let name = cell(row, 1)?.to_string();
            let database = match kind {
                Kind::Database => Some(name.clone()),
                _ => self.database.clone(),
            };
            Some(Node {
                kind,
                database,
                parent: self.parent.clone(),
                schema: cell(row, 0).unwrap_or_default().into(),
                name,
                detail: detail(folder, row),
                open: kind == Kind::Database && cell(row, 2) == Some("ONLINE") && flag(row, 3),
            })
        }));
        found
    }

    /// What the context menu offers.
    pub fn actions(&self) -> &'static [Action] {
        use Action::*;
        match self.kind {
            Kind::Table => &[
                SelectTop,
                ScriptCreate,
                ScriptDrop,
                ScriptInsert,
                ScriptUpdate,
                ScriptDelete,
            ],
            Kind::View => &[SelectTop, ScriptCreate, ScriptAlter, ScriptDrop],
            Kind::Procedure => &[Execute, ScriptCreate, ScriptAlter, ScriptDrop],
            Kind::Function | Kind::Trigger | Kind::DatabaseTrigger => {
                &[ScriptCreate, ScriptAlter, ScriptDrop]
            }
            Kind::Synonym | Kind::Type | Kind::Sequence => &[ScriptDrop],
            _ => &[],
        }
    }

    /// One of its [`actions`](Self::actions); any other gives an empty text.
    pub fn script(&self, action: Action) -> Script {
        if !self.actions().contains(&action) {
            return Script::Ready(String::new());
        }
        match action.script_as() {
            Some(what) => self.script_for(what),
            None if action == Action::Execute => self.query_of(Folder::Parameters),
            None => Script::Ready(self.select_top(1000).unwrap_or_default()),
        }
    }

    /// The text from the rows of the query [`script`](Self::script) gave.
    /// `None` when they lack what it needs: an encrypted module, or no
    /// permission to see its definition.
    pub fn finish(&self, action: Action, rows: &ResultSet) -> Option<String> {
        if !self.actions().contains(&action) {
            return None;
        }
        match action.script_as() {
            Some(what) => self.finish_as(what, rows),
            None if action == Action::Execute => {
                Some(self.in_database(&execute(&self.qualified(), rows)))
            }
            None => None,
        }
    }

    /// The first rows of a table or a view.
    pub fn select_top(&self, rows: u32) -> Option<String> {
        let from = self.qualified();
        matches!(self.kind, Kind::Table | Kind::View)
            .then(|| self.in_database(&format!("SELECT TOP ({rows}) *\nFROM {from}\n")))
    }

    /// What "Script as" offers. Not here: table and CLR types, and creating an
    /// index that isn't a rowstore one, which would take more than what
    /// `table_script` reads.
    pub fn script_as(&self) -> &'static [ScriptAs] {
        use ScriptAs::*;
        match self.kind {
            Kind::Table => &[
                Create,
                Alter,
                Drop,
                DropAndCreate,
                Select,
                Insert,
                Update,
                Delete,
            ],
            Kind::View | Kind::Function => &[Create, Alter, Drop, DropAndCreate, Select],
            Kind::Procedure => &[Create, Alter, Drop, DropAndCreate, Execute],
            Kind::Trigger | Kind::DatabaseTrigger => &[Create, Alter, Drop, DropAndCreate],
            // Only an alias has a base type in its detail.
            Kind::Type if matches!(self.detail.as_str(), "" | "table") => &[Drop],
            Kind::Synonym | Kind::Sequence | Kind::Type => &[Create, Drop, DropAndCreate],
            Kind::Index if !self.is_rowstore() => &[Drop],
            Kind::Index | Kind::Key | Kind::Constraint => &[Create, Drop],
            Kind::Database if !self.open || is_system(&self.name) => &[],
            Kind::User | Kind::Role | Kind::ServerRole if self.is_built_in() => &[],
            Kind::Database | Kind::Login | Kind::ServerRole | Kind::User | Kind::Role => {
                &[Create, Drop]
            }
            _ => &[],
        }
    }

    /// One of [`script_as`](Self::script_as); any other gives an empty text.
    pub fn script_for(&self, what: ScriptAs) -> Script {
        use ScriptAs::*;
        if !self.script_as().contains(&what) {
            return Script::Ready(String::new());
        }
        let table = |of: &Node| {
            let database = of.database.as_deref().unwrap_or_default();
            Script::Definition(table_script::query(database, &of.schema, &of.name))
        };
        match (what, self.kind, self.parent.as_deref()) {
            // Whether it is a key's, which goes with its key, is in the rows.
            (Drop, Kind::Index, Some(parent)) => table(parent),
            (Drop, ..) => Script::Ready(self.in_database(&self.drop_statement())),
            (Create, Kind::Index | Kind::Key | Kind::Constraint, Some(parent)) => table(parent),
            (Create | Alter | DropAndCreate, Kind::Table, _) => table(self),
            (Create | Alter | DropAndCreate, ..) => Script::Definition(self.definition_query()),
            (Execute, ..) | (Select, Kind::Function, _) => Script::Columns(self.call_query()),
            (Select | Insert | Update | Delete, ..) => self.query_of(Folder::Columns),
        }
    }

    /// As [`finish`](Self::finish), for [`script_for`](Self::script_for).
    pub fn finish_as(&self, what: ScriptAs, rows: &ResultSet) -> Option<String> {
        use ScriptAs::*;
        if !self.script_as().contains(&what) {
            return None;
        }
        let name = &self.qualified();
        let text = match what {
            Create => self.create(rows)?,
            Alter if self.kind == Kind::Table => alter_table(name, rows)?,
            Alter => module(true, rows)?,
            Drop if self.kind == Kind::Index => self.drop_index(rows)?,
            Drop => return None,
            DropAndCreate => {
                let lost = match self.kind {
                    Kind::Table => {
                        "Its rows, triggers and permissions are lost: CREATE doesn't bring them back."
                    }
                    Kind::View => {
                        "Its indexes, triggers and permissions are lost: \
                         CREATE doesn't bring them back."
                    }
                    Kind::Trigger | Kind::DatabaseTrigger => {
                        "If it was disabled, it comes back enabled."
                    }
                    _ => "The permissions given on it are lost: CREATE doesn't bring them back.",
                };
                let (drop, create) = (self.drop_statement(), self.create(rows)?);
                format!("-- {lost}\n{drop}GO\n{create}")
            }
            Select if self.kind == Kind::Function => call(name, rows)?,
            Select => select(name, rows)?,
            Insert => insert(name, rows)?,
            Update => update(name, rows)?,
            Delete => format!("DELETE FROM {name}\n{}", condition(rows)?),
            Execute => execute_declared(name, rows)?,
        };
        Some(self.in_database(&text))
    }

    /// The `CREATE` in the rows [`script_for`](Self::script_for) asked for.
    fn create(&self, rows: &ResultSet) -> Option<String> {
        let name = &self.qualified();
        match self.kind {
            Kind::Table => {
                let database = self.database.as_deref()?;
                let whole = table_script::create(database, &self.schema, &self.name, rows)?;
                let text = whole.strip_prefix(&self.in_database(""))?;
                Some(text.to_string())
            }
            Kind::Index | Kind::Key | Kind::Constraint => self.create_part(rows),
            Kind::Synonym => {
                let base = cell(rows.rows.first()?, 0)?;
                Some(format!("CREATE SYNONYM {name} FOR {base}\n"))
            }
            Kind::Sequence => create_sequence(name, rows.rows.first()?),
            Kind::Type => {
                let row = rows.rows.first()?;
                let null = if flag(row, 6) { "NULL" } else { "NOT NULL" };
                let base = data_type(row, 0)?;
                Some(format!("CREATE TYPE {name} FROM {base} {null}\n"))
            }
            Kind::Database => create_database(&self.name, rows),
            Kind::Login => create_login(&self.name, rows.rows.first()?),
            Kind::User => {
                let database = self.database.as_deref()?;
                create_user(database, &self.name, rows.rows.first()?)
            }
            Kind::Role | Kind::ServerRole => {
                let owner = cell(rows.rows.first()?, 0);
                let owner = owner.map(|owner| format!(" AUTHORIZATION {}", ident(owner)));
                Some(format!(
                    "CREATE {} {}{}\n",
                    self.role_words(),
                    ident(&self.name),
                    owner.unwrap_or_default()
                ))
            }
            _ => module(false, rows),
        }
    }

    /// An index or a constraint of a table, as `table_script` writes it: what
    /// it adds to the script of a table with a single column.
    fn create_part(&self, rows: &ResultSet) -> Option<String> {
        let parent = self.parent.as_deref()?;
        let table = parent.qualified();
        let kinds: &[&str] = match self.kind {
            Kind::Index => &["primary", "unique", "index"],
            Kind::Key => &["primary", "unique", "foreign"],
            _ => &["check"],
        };
        if self.kind == Kind::Constraint {
            // A default comes with its column.
            let mut columns = rows
                .rows
                .iter()
                .filter(|row| cell(row, 0) == Some("column"));
            if let Some(row) = columns.find(|row| cell(row, 15) == Some(&self.name)) {
                let (column, default) = (ident(cell(row, 1)?), cell(row, 16)?);
                let name = ident(&self.name);
                return Some(format!(
                    "ALTER TABLE {table} ADD CONSTRAINT {name} DEFAULT {default} FOR {column}\nGO\n"
                ));
            }
        }
        let mut small = ResultSet::default();
        let column = ["column", "c", "sys", "int", "0", "4", "10", "0", "0"];
        small.push(column.map(|value| Some(value.to_string())).into());
        let script = |rows: &ResultSet| {
            let database = parent.database.as_deref()?;
            table_script::create(database, &parent.schema, &parent.name, rows)
        };
        let bare = script(&small)?;
        for row in self.rows_in(kinds, rows) {
            small.push(row.clone());
        }
        let whole = script(&small)?;
        let end = "\n)\nGO\n";
        // Not so when it says that it left the part out.
        let added = whole.strip_prefix(bare.strip_suffix(end)?)?;
        // Inside the CREATE TABLE, or after it.
        let text = match added.strip_prefix(",\n    ") {
            Some(key) => format!("ALTER TABLE {table} ADD {}\nGO\n", key.strip_suffix(end)?),
            None => added.strip_prefix(end)?.to_string(),
        };
        if text.is_empty() {
            return None;
        }
        let foreign_or_check = |row: &Vec<_>| matches!(cell(row, 0), Some("foreign" | "check"));
        Some(if !self.rows_in(kinds, rows).any(foreign_or_check) {
            format!("-- Without its filegroup, compression or other options.\n{text}")
        } else {
            text
        })
    }

    /// Its own rows of `table_script::query`.
    fn rows_in<'a>(
        &'a self,
        kinds: &'a [&str],
        rows: &'a ResultSet,
    ) -> impl Iterator<Item = &'a Vec<Option<String>>> {
        rows.rows.iter().filter(move |row| {
            cell(row, 0).is_some_and(|kind| kinds.contains(&kind))
                && cell(row, 1) == Some(&self.name)
        })
    }

    fn drop_index(&self, rows: &ResultSet) -> Option<String> {
        let (name, table) = (ident(&self.name), self.parent.as_deref()?.qualified());
        let kinds = &["primary", "unique", "index", "skipped"];
        let row = self.rows_in(kinds, rows).next()?;
        Some(match cell(row, 0) {
            Some("primary" | "unique") => format!("ALTER TABLE {table} DROP CONSTRAINT {name}\n"),
            _ => format!("DROP INDEX {name} ON {table}\n"),
        })
    }

    fn is_rowstore(&self) -> bool {
        let kind = self.detail.rsplit(", ").next();
        matches!(kind, Some("clustered" | "nonclustered"))
    }

    /// The server makes them, and doesn't let them be dropped.
    fn is_built_in(&self) -> bool {
        let names: &[&str] = match self.kind {
            Kind::User => &["dbo", "guest", "sys", "INFORMATION_SCHEMA"],
            Kind::Role => &[
                "public",
                "db_accessadmin",
                "db_backupoperator",
                "db_datareader",
                "db_datawriter",
                "db_ddladmin",
                "db_denydatareader",
                "db_denydatawriter",
                "db_owner",
                "db_securityadmin",
            ],
            _ => &[
                "public",
                "bulkadmin",
                "dbcreator",
                "diskadmin",
                "processadmin",
                "securityadmin",
                "serveradmin",
                "setupadmin",
                "sysadmin",
            ],
        };
        names.contains(&self.name.as_str()) || self.name.starts_with("##MS_")
    }

    fn role_words(&self) -> &'static str {
        match self.kind {
            Kind::ServerRole => "SERVER ROLE",
            _ => "ROLE",
        }
    }

    pub(super) fn qualified(&self) -> String {
        qualified(&self.schema, &self.name)
    }

    /// What belongs to the server, and a database itself, from `master`.
    pub(super) fn in_database(&self, text: &str) -> String {
        let database = match self.kind {
            Kind::Database | Kind::Login | Kind::ServerRole => "master",
            _ => self.database.as_deref().unwrap_or_default(),
        };
        format!("USE {}\nGO\n{text}", ident(database))
    }

    fn drop_statement(&self) -> String {
        let name = ident(&self.name);
        let what = match self.kind {
            Kind::View => "VIEW",
            Kind::Synonym => "SYNONYM",
            Kind::Procedure => "PROCEDURE",
            Kind::Function => "FUNCTION",
            Kind::Type => "TYPE",
            Kind::Sequence => "SEQUENCE",
            Kind::Trigger => "TRIGGER",
            Kind::DatabaseTrigger => {
                return format!("DROP TRIGGER {name} ON DATABASE\n");
            }
            Kind::Key | Kind::Constraint => {
                let parent = self.parent.as_deref();
                let table = parent.map(Node::qualified).unwrap_or_default();
                return format!("ALTER TABLE {table} DROP CONSTRAINT {name}\n");
            }
            Kind::Database => {
                return format!("-- Its files are deleted too.\nDROP DATABASE {name}\n");
            }
            Kind::Login => {
                return format!(
                    "-- Its users stay in each database, without a login.\nDROP LOGIN {name}\n"
                );
            }
            Kind::User => return format!("DROP USER {name}\n"),
            Kind::Role | Kind::ServerRole => {
                let role = self.role_words();
                return format!("-- Fails while it has members.\nDROP {role} {name}\n");
            }
            _ => "TABLE",
        };
        format!("DROP {what} {}\n", self.qualified())
    }

    /// The query of a folder inside this one.
    fn query_of(&self, folder: Folder) -> Script {
        let folder = &folders(self.database.as_deref(), Some(self), &[folder])[0];
        match folder.children() {
            Children::Query(sql) => Script::Columns(sql),
            _ => Script::Ready(String::new()),
        }
    }

    /// The parameters of a procedure or function, with the kind and the
    /// definition of their owner: one row for one without any.
    fn call_query(&self) -> String {
        let db = &ident(self.database.as_deref().unwrap_or_default());
        format!(
            "SELECT s.name AS schema_name, p.name AS name, {},\n\
             CONVERT(int, p.is_output) AS is_output, r.type AS kind, m.definition\n\
             FROM {db}.sys.objects AS r\n\
             LEFT JOIN {db}.sys.parameters AS p \
             ON p.object_id = r.object_id AND p.parameter_id > 0\n{}\n\
             LEFT JOIN {db}.sys.sql_modules AS m ON m.object_id = r.object_id\n{}\n\
             ORDER BY p.parameter_id",
            type_columns("p").join(", "),
            type_joins(db, "p"),
            owner(db, "r.object_id", &self.schema, &self.name)
        )
    }

    /// What [`create`](Self::create) reads, for all but a table and its parts.
    fn definition_query(&self) -> String {
        let db = &ident(self.database.as_deref().unwrap_or_default());
        let name = literal(&self.name);
        // A principal made from a certificate or a key has its `sid`.
        let mapped = |db: &str| {
            format!(
                "LEFT JOIN {db}.sys.certificates AS c ON c.sid = p.sid\n\
                 LEFT JOIN {db}.sys.asymmetric_keys AS k ON k.sid = p.sid"
            )
        };
        match self.kind {
            Kind::Synonym => format!(
                "SELECT b.base_object_name\nFROM {db}.sys.synonyms AS b\n{}",
                owner(db, "b.object_id", &self.schema, &self.name)
            ),
            // `sql_variant` numbers.
            Kind::Sequence => format!(
                "SELECT ts.name AS type_schema, ty.name AS type, \
                 CONVERT(int, ty.is_user_defined) AS user_defined, ty.max_length, \
                 q.precision, q.scale,\n\
                 CONVERT(nvarchar(40), q.start_value) AS start_value, \
                 CONVERT(nvarchar(40), q.increment) AS increment, \
                 CONVERT(nvarchar(40), q.minimum_value) AS minimum_value, \
                 CONVERT(nvarchar(40), q.maximum_value) AS maximum_value,\n\
                 CONVERT(int, q.is_cycling) AS is_cycling, \
                 CONVERT(int, q.is_cached) AS is_cached, q.cache_size, \
                 CONVERT(nvarchar(40), q.current_value) AS current_value\n\
                 FROM {db}.sys.sequences AS q\n{}\n{}",
                type_joins(db, "q"),
                owner(db, "q.object_id", &self.schema, &self.name)
            ),
            Kind::Type => format!(
                "SELECT NULL AS base_schema, b.name AS base, 0 AS base_user_defined, \
                 t.max_length, t.precision, t.scale, CONVERT(int, t.is_nullable) AS is_nullable\n\
                 FROM {db}.sys.types AS t\n\
                 JOIN {db}.sys.schemas AS s ON s.schema_id = t.schema_id\n\
                 JOIN {db}.sys.types AS b ON b.user_type_id = t.system_type_id\n\
                 WHERE s.name = {} AND t.name = {name}",
                literal(&self.schema)
            ),
            // A snapshot is created another way.
            Kind::Database => format!(
                "SELECT d.collation_name, d.recovery_model_desc, f.name, f.physical_name, \
                 f.type, f.type_desc, f.size, f.max_size, f.growth, \
                 CONVERT(int, f.is_percent_growth) AS is_percent_growth, g.name AS filegroup\n\
                 FROM sys.databases AS d\n\
                 LEFT JOIN {db}.sys.database_files AS f ON 1 = 1\n\
                 LEFT JOIN {db}.sys.filegroups AS g ON g.data_space_id = f.data_space_id\n\
                 WHERE d.name = {name} AND d.source_database_id IS NULL\n\
                 ORDER BY f.type, f.data_space_id, f.file_id"
            ),
            Kind::Login => format!(
                "SELECT p.type, p.default_database_name, \
                 CONVERT(int, p.is_disabled) AS is_disabled, \
                 CONVERT(int, l.is_policy_checked) AS is_policy_checked, \
                 CONVERT(int, l.is_expiration_checked) AS is_expiration_checked, \
                 COALESCE(c.name, k.name) AS mapped\n\
                 FROM sys.server_principals AS p\n\
                 LEFT JOIN sys.sql_logins AS l ON l.principal_id = p.principal_id\n{}\n\
                 WHERE p.name = {name} AND p.type <> 'R'",
                mapped("[master]")
            ),
            Kind::User => format!(
                "SELECT p.type, p.default_schema_name, p.authentication_type, l.name AS login, \
                 COALESCE(c.name, k.name) AS mapped\n\
                 FROM {db}.sys.database_principals AS p\n\
                 LEFT JOIN sys.server_principals AS l ON l.sid = p.sid\n{}\n\
                 WHERE p.name = {name} AND p.type <> 'R'",
                mapped(db)
            ),
            Kind::Role | Kind::ServerRole => {
                let view = match self.kind {
                    Kind::Role => format!("{db}.sys.database_principals"),
                    _ => "sys.server_principals".into(),
                };
                format!(
                    "SELECT o.name AS owner\nFROM {view} AS p\n\
                     LEFT JOIN {view} AS o ON o.principal_id = p.owning_principal_id\n\
                     WHERE p.name = {name} AND p.type = 'R'"
                )
            }
            _ => self.module_query(),
        }
    }

    fn module_query(&self) -> String {
        let db = &ident(self.database.as_deref().unwrap_or_default());
        // A database trigger has no schema and isn't in `sys.objects`.
        let from = match self.kind {
            Kind::DatabaseTrigger => format!(
                "JOIN {db}.sys.triggers AS t ON t.object_id = m.object_id\n\
                 WHERE t.parent_class = 0 AND t.name = {}",
                literal(&self.name)
            ),
            _ => owner(db, "m.object_id", &self.schema, &self.name),
        };
        format!(
            "SELECT m.definition, CONVERT(int, m.uses_ansi_nulls) AS ansi_nulls, \
             CONVERT(int, m.uses_quoted_identifier) AS quoted_identifier\n\
             FROM {db}.sys.sql_modules AS m\n{from}"
        )
    }
}

fn detail(folder: Folder, row: &[Option<String>]) -> String {
    let text = |at| cell(row, at).unwrap_or_default().to_string();
    let when = |at, word: &str| flag(row, at).then(|| word.to_string());
    let reference = |at| {
        let (schema, table) = (cell(row, at)?, cell(row, at + 1)?);
        Some(format!("FK → {schema}.{table}"))
    };
    let parts = match folder {
        Folder::Databases | Folder::SystemDatabases => match cell(row, 2) {
            Some("ONLINE") if flag(row, 3) => vec![],
            Some("ONLINE") => vec![Some("no access".into())],
            _ => vec![Some(text(2))],
        },
        Folder::Logins | Folder::DatabaseTriggers | Folder::Triggers => vec![when(2, "disabled")],
        Folder::Synonyms => vec![cell(row, 2).map(|base| format!("→ {base}"))],
        Folder::Types if flag(row, 8) => vec![Some("table".into())],
        Folder::Types => vec![data_type(row, 2)],
        Folder::Columns => {
            let null = cell(row, 8).map(|null| if null == "1" { "null" } else { "not null" });
            vec![
                when(9, "PK"),
                reference(10),
                data_type(row, 2),
                null.map(str::to_string),
            ]
        }
        Folder::Keys => vec![reference(3).or(Some(text(2))), when(5, "disabled")],
        Folder::Constraints => vec![Some(text(2)), when(3, "disabled")],
        Folder::Indexes => vec![
            when(2, "PK").or(when(3, "unique")),
            Some(text(4).to_lowercase()),
        ],
        Folder::Parameters => vec![data_type(row, 2), when(8, "output")],
        _ => vec![],
    };
    let parts = parts.into_iter().flatten().filter(|part| !part.is_empty());
    parts.collect::<Vec<_>>().join(", ")
}

fn module(alter: bool, rows: &ResultSet) -> Option<String> {
    let row = rows.rows.first()?;
    let mut definition = cell(row, 0)?.trim_end().to_string();
    if alter {
        let tokens = tokens(&definition);
        let at = tokens.iter().position(|token| token.is("CREATE"))?;
        let mut last = tokens[at];
        if let [or, alter, ..] = tokens[at + 1..]
            && or.is("OR")
            && alter.is("ALTER")
        {
            last = alter;
        }
        let own = tokens[at].start..last.start + last.text.len();
        definition.replace_range(own, "ALTER");
    }
    let on = |at| if flag(row, at) { "ON" } else { "OFF" };
    Some(format!(
        "SET ANSI_NULLS {}\nGO\nSET QUOTED_IDENTIFIER {}\nGO\n{definition}\n",
        on(1),
        on(2)
    ))
}

/// The columns' names with their types, from the rows of [`Folder::Columns`].
fn columns(
    rows: &ResultSet,
    keep: impl Fn(&[Option<String>], &str) -> bool,
) -> Vec<(String, String)> {
    let column = |row: &Vec<Option<String>>| {
        let name = ident(cell(row, 1)?);
        let kind = data_type(row, 2).unwrap_or("value".into());
        keep(row, &kind).then_some((name, kind))
    };
    rows.rows.iter().filter_map(column).collect()
}

/// Not an identity, computed or `rowversion` column.
fn takes_a_value(row: &[Option<String>], kind: &str) -> bool {
    !flag(row, 12) && !flag(row, 13) && kind != "timestamp"
}

fn select(from: &str, rows: &ResultSet) -> Option<String> {
    rows.rows.first()?;
    let columns = columns(rows, |_, _| true);
    let names: Vec<_> = columns.iter().map(|(name, _)| name.as_str()).collect();
    Some(format!(
        "SELECT\n    {}\nFROM {from}\n",
        names.join(",\n    ")
    ))
}

/// From the rows of `table_script::query`, which has the collation: a column
/// altered without its own takes the database's.
fn alter_table(table: &str, rows: &ResultSet) -> Option<String> {
    let (mut alter, mut drop) = (String::new(), String::new());
    for row in &rows.rows {
        if cell(row, 0) != Some("column") {
            continue;
        }
        let name = ident(cell(row, 1)?);
        let kind = data_type(row, 2)?;
        // The server alters neither a computed column nor a `rowversion`.
        if !flag(row, 11) && kind != "timestamp" {
            // An alias type doesn't take one.
            let collation = cell(row, 17).filter(|_| !flag(row, 4));
            let collation = collation.map(|name| format!(" COLLATE {name}"));
            alter.push_str(&format!(
                "ALTER TABLE {table} ALTER COLUMN {name} {kind}{} {};\n",
                collation.unwrap_or_default(),
                if flag(row, 8) { "NULL" } else { "NOT NULL" }
            ));
        }
        drop.push_str(&format!("ALTER TABLE {table} DROP COLUMN {name};\n"));
    }
    if drop.is_empty() {
        return None;
    }
    let add = format!("ALTER TABLE {table} ADD <column> <type> NULL;\n");
    let constraint = format!("ALTER TABLE {table} ADD CONSTRAINT <name>");
    let constraints = format!(
        "{constraint} CHECK (<condition>);\n\
         {constraint} DEFAULT <value> FOR <column>;\n\
         {constraint} FOREIGN KEY (<column>) REFERENCES <schema>.<table> (<column>);\n"
    );
    let mut text = "-- Nothing here runs as it is: uncomment what you need.\n".to_string();
    for statements in [add, alter, drop, constraints] {
        if let Some(statements) = statements.strip_suffix('\n') {
            text.push_str(&format!("\n{}\n", commented(statements)));
        }
    }
    Some(text)
}

/// `text` with each of its lines as a comment: a name can have a line break,
/// and uncommenting has to give it back.
fn commented(text: &str) -> String {
    let mut out = "-- ".to_string();
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        out.push(c);
        if c == '\n' || (c == '\r' && rest.peek() != Some(&'\n')) {
            out.push_str("-- ");
        }
    }
    out
}

fn create_sequence(name: &str, row: &[Option<String>]) -> Option<String> {
    let kind = data_type(row, 0)?;
    let numbers: Option<Vec<_>> = (6..10).map(|at| cell(row, at)).collect();
    let [start, increment, minimum, maximum] = numbers?[..] else {
        return None;
    };
    let cycle = if flag(row, 10) { "CYCLE" } else { "NO CYCLE" };
    let cache = match cell(row, 12) {
        _ if !flag(row, 11) => "NO CACHE".into(),
        Some(size) => format!("CACHE {size}"),
        None => "CACHE".to_string(),
    };
    let mut text = String::new();
    if let Some(current) = cell(row, 13) {
        text = format!("-- The one it comes from is at {current}: this one starts again.\n");
    }
    text.push_str(&format!(
        "CREATE SEQUENCE {name}\n    AS {kind}\n    START WITH {start}\n    \
         INCREMENT BY {increment}\n    MINVALUE {minimum}\n    MAXVALUE {maximum}\n    \
         {cycle}\n    {cache}\n"
    ));
    Some(text)
}

fn create_database(name: &str, rows: &ResultSet) -> Option<String> {
    let first = rows.rows.first()?;
    let mut skipped = String::new();
    // The files under what goes before them, in the order they came.
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for row in &rows.rows {
        let (Some(file), Some(path)) = (cell(row, 2), cell(row, 3)) else {
            continue;
        };
        let group = match (cell(row, 4), cell(row, 10)) {
            (Some("0"), Some(group)) if group != "PRIMARY" => {
                format!(",\nFILEGROUP {}", ident(group))
            }
            (Some("0"), _) => "\nON PRIMARY".into(),
            (Some("1"), _) => "\nLOG ON".into(),
            _ => {
                let kind = cell(row, 5).unwrap_or_default();
                let what = one_line(&format!("{} ({kind})", ident(file)));
                skipped.push_str(&format!("-- Not scripted: {what}\n"));
                continue;
            }
        };
        let text = database_file(file, path, row)?;
        match groups.last_mut() {
            Some((last, files)) if *last == group => files.push(text),
            _ => groups.push((group, vec![text])),
        }
    }
    let files: String = groups
        .iter()
        .map(|(group, files)| format!("{group}\n    {}", files.join(",\n    ")))
        .collect();
    let paths = if files.is_empty() {
        "Its files aren't visible to this login: these go where the server puts new ones."
    } else {
        "With the paths of the one it comes from: for another on the same server, change them."
    };
    let new = CreateDatabase {
        name: name.into(),
        collation: cell(first, 0).unwrap_or_default().into(),
        recovery: match cell(first, 1) {
            Some("FULL") => Some(Recovery::Full),
            Some("SIMPLE") => Some(Recovery::Simple),
            Some("BULK_LOGGED") => Some(Recovery::BulkLogged),
            _ => None,
        },
    };
    let script = new.script_with(&files).ok()?;
    Some(format!("-- {paths}\n{skipped}{script}\n"))
}

fn database_file(name: &str, path: &str, row: &[Option<String>]) -> Option<String> {
    let number = |at| cell(row, at)?.parse::<i64>().ok();
    // The catalog counts pages of 8 KB; past an `int` the server wants a
    // bigger unit.
    let size = |pages: i64| match pages * 8 {
        kb if kb > i64::from(i32::MAX) => format!("{}MB", (kb + 1023) / 1024),
        kb => format!("{kb}KB"),
    };
    let max = match number(7)? {
        -1 => "MAXSIZE = UNLIMITED, ".into(),
        // It doesn't grow.
        0 => String::new(),
        pages => format!("MAXSIZE = {}, ", size(pages)),
    };
    let growth = match number(8)? {
        percent if flag(row, 9) => format!("{percent}%"),
        pages => size(pages),
    };
    Some(format!(
        "(NAME = {}, FILENAME = {}, SIZE = {}, {max}FILEGROWTH = {growth})",
        literal(name),
        literal(path),
        size(number(6)?)
    ))
}

/// Goes with `Secret::ToType`.
const TYPE_THE_PASSWORD: &str =
    "-- Its password can't be read: type one in its place, between quotes.\n";

/// What a principal of this type is made from, other than a password or a
/// login; `mapped` is its certificate or key. `None` when that isn't visible.
fn source(kind: &str, mapped: Option<&str>) -> Option<String> {
    Some(match kind {
        "C" => format!("CERTIFICATE {}", ident(mapped?)),
        "K" => format!("ASYMMETRIC KEY {}", ident(mapped?)),
        _ => "EXTERNAL PROVIDER".into(),
    })
}

fn create_login(name: &str, row: &[Option<String>]) -> Option<String> {
    let kind = match cell(row, 0)?.trim_end() {
        "S" => LoginKind::Sql {
            password: "*".into(),
            // The server's default when it isn't visible.
            enforce_policy: cell(row, 3) != Some("0"),
            must_change: false,
        },
        "U" | "G" => LoginKind::Windows,
        other => {
            let from = source(other, cell(row, 5))?;
            return Some(format!("CREATE LOGIN {}\nFROM {from};\n", ident(name)));
        }
    };
    let comment = match kind {
        LoginKind::Sql { .. } => TYPE_THE_PASSWORD,
        LoginKind::Windows => "",
    };
    let login = CreateLogin {
        name: name.into(),
        kind,
        default_database: cell(row, 1).unwrap_or_default().into(),
    };
    let mut text = format!("{comment}{}\n", login.script(Secret::ToType).ok()?);
    let mut after = Vec::new();
    if flag(row, 4) {
        after.push(format!(
            "ALTER LOGIN {} WITH CHECK_EXPIRATION = ON;",
            ident(name)
        ));
    }
    if flag(row, 2) {
        after.push(set_login_enabled(name, false));
    }
    if !after.is_empty() {
        text.push_str(&format!(
            "-- Not to a login that already had this name.\nIF @@ERROR = 0\nBEGIN\n    {}\nEND;\n",
            after.join("\n    ")
        ));
    }
    Some(text)
}

fn create_user(database: &str, name: &str, row: &[Option<String>]) -> Option<String> {
    let user = ident(name);
    let schema = cell(row, 1).map(|schema| format!("DEFAULT_SCHEMA = {}", ident(schema)));
    let with = schema.as_ref().map(|schema| format!(" WITH {schema}"));
    let with = with.unwrap_or_default();
    let kind = cell(row, 0)?.trim_end();
    if matches!(kind, "C" | "K") {
        let from = source(kind, cell(row, 4))?;
        return Some(format!("CREATE USER {user} FOR {from};\n"));
    }
    if let Some(login) = cell(row, 3) {
        let new = CreateUser {
            database: database.into(),
            name: name.into(),
            login: login.into(),
            default_schema: cell(row, 1).unwrap_or_default().into(),
            roles: Vec::new(),
        };
        let script = new.script().ok()?;
        let text = script.strip_prefix(&format!("USE {}\nGO\n", ident(database)))?;
        return Some(format!("{text}\n"));
    }
    // `authentication_type`: 0 is none, 2 its own password in the database.
    Some(match (kind, cell(row, 2)) {
        ("E" | "X", _) => {
            let from = source(kind, None)?;
            format!("CREATE USER {user} FROM {from}{with};\n")
        }
        // Its name is the Windows account's.
        ("U" | "G", _) => format!("CREATE USER {user}{with};\n"),
        (_, Some("0")) => format!("CREATE USER {user} WITHOUT LOGIN{with};\n"),
        (_, Some("2")) => {
            let schema = schema.map(|schema| format!(", {schema}"));
            format!(
                "{TYPE_THE_PASSWORD}CREATE USER {user} WITH PASSWORD = <password>{};\n",
                schema.unwrap_or_default()
            )
        }
        _ => format!(
            "-- Its login isn't there, or isn't visible to this one.\n\
             CREATE USER {user} FOR LOGIN <login>{with};\n"
        ),
    })
}

fn insert(table: &str, rows: &ResultSet) -> Option<String> {
    rows.rows.first()?;
    let columns = columns(rows, takes_a_value);
    if columns.is_empty() {
        return Some(format!("INSERT INTO {table} DEFAULT VALUES\n"));
    }
    let names: Vec<_> = columns.iter().map(|(name, _)| name.as_str()).collect();
    let values: Vec<_> = columns
        .iter()
        .map(|(name, kind)| format!("<{name} {kind}>"))
        .collect();
    Some(format!(
        "INSERT INTO {table} (\n    {}\n)\nVALUES (\n    {}\n)\n",
        names.join(",\n    "),
        values.join(",\n    ")
    ))
}

fn update(table: &str, rows: &ResultSet) -> Option<String> {
    let condition = condition(rows)?;
    let columns = columns(rows, |row, kind| takes_a_value(row, kind) && !flag(row, 9));
    let mut set = assignments(&columns).join(",\n    ");
    if set.is_empty() {
        set = "<column> = <value>".into();
    }
    Some(format!("UPDATE {table}\nSET {set}\n{condition}"))
}

/// `WHERE` on the primary key.
fn condition(rows: &ResultSet) -> Option<String> {
    rows.rows.first()?;
    let mut key = assignments(&columns(rows, |row, _| flag(row, 9))).join("\n    AND ");
    if key.is_empty() {
        key = "<condition>".into();
    }
    Some(format!("WHERE {key}\n"))
}

fn assignments(columns: &[(String, String)]) -> Vec<String> {
    let assignment = |(name, kind): &(String, String)| format!("{name} = <{kind}>");
    columns.iter().map(assignment).collect()
}

fn execute(procedure: &str, rows: &ResultSet) -> String {
    let mut text = format!("EXEC {procedure}\n");
    let parameters: Vec<_> = rows
        .rows
        .iter()
        .filter_map(|row| Some((cell(row, 1)?, row)))
        .collect();
    for (at, (name, row)) in parameters.iter().enumerate() {
        let value = if flag(row, 8) {
            "<variable> OUTPUT"
        } else {
            "<value>"
        };
        let comma = if at + 1 < parameters.len() { "," } else { "" };
        let kind = one_line(&data_type(row, 2).unwrap_or_default());
        text.push_str(&format!("    {name} = {value}{comma} -- {kind}\n"));
    }
    text
}

/// A row of [`Node::call_query`].
struct Parameter<'a> {
    name: &'a str,
    kind: String,
    output: bool,
    default: Option<String>,
}

fn parameters(rows: &ResultSet) -> Vec<Parameter<'_>> {
    let parameter = |row| {
        let name = cell(row, 1)?;
        Some(Parameter {
            name,
            kind: data_type(row, 2).unwrap_or("type".into()),
            output: flag(row, 8),
            default: cell(row, 10).and_then(|definition| default(definition, name)),
        })
    };
    rows.rows.iter().filter_map(|row| parameter(row)).collect()
}

/// The default that a module's own text gives a parameter: the catalog only
/// keeps those of CLR modules.
fn default(definition: &str, parameter: &str) -> Option<String> {
    let tokens = tokens(definition);
    let at = tokens.iter().position(|token| token.text == parameter)?;
    let mut depth = 0;
    let mut value: Option<String> = None;
    for (after, token) in tokens[at + 1..].iter().enumerate() {
        if token.symbol("(") {
            depth += 1;
        } else if token.symbol(")") {
            depth -= 1;
        }
        // `@a AS int` declares its type.
        let ends = token.symbol(",") && depth == 0
            || token.is_any(&["OUT", "OUTPUT", "READONLY", "WITH", "FOR", "RETURNS"])
            || token.is("AS") && after > 0;
        if ends || depth < 0 {
            break;
        }
        match &mut value {
            Some(value) => value.push_str(token.text),
            None if token.symbol("=") => value = Some(String::new()),
            None => {}
        }
    }
    value.filter(|value| !value.is_empty())
}

/// A function in a `SELECT`: as a value, or in the `FROM` if it gives a table.
fn call(function: &str, rows: &ResultSet) -> Option<String> {
    let kind = cell(rows.rows.first()?, 9)?.trim_end();
    let values: Vec<_> = parameters(rows)
        .iter()
        .map(|parameter| {
            // A function's argument can't be left out.
            let default = parameter.default.as_ref();
            let default = default.map(|value| format!(", or DEFAULT: {value}"));
            let default = default.unwrap_or_default();
            format!("<{} {}{default}>", parameter.name, parameter.kind)
        })
        .collect();
    let from = match kind {
        "IF" | "TF" | "FT" => " *\nFROM",
        _ => "",
    };
    Some(format!("SELECT{from} {function}({})\n", values.join(", ")))
}

/// A call that shows what the procedure gives back.
fn execute_declared(procedure: &str, rows: &ResultSet) -> Option<String> {
    rows.rows.first()?;
    let parameters = parameters(rows);
    let mut result = "@return_value".to_string();
    while parameters
        .iter()
        .any(|parameter| parameter.name.eq_ignore_ascii_case(&result))
    {
        result.push('_');
    }
    let mut declared = vec![format!("{result} int")];
    let mut shown = vec![format!("{result} AS [return value]")];
    for parameter in parameters.iter().filter(|parameter| parameter.output) {
        let name = parameter.name;
        declared.push(format!("{name} {}", parameter.kind));
        shown.push(format!("{name} AS {}", ident(name)));
    }
    let mut text = format!(
        "DECLARE {}\n\nEXEC {result} = {procedure}\n",
        declared.join(",\n    ")
    );
    for (at, parameter) in parameters.iter().enumerate() {
        let name = parameter.name;
        let value = if parameter.output {
            format!("{name} OUTPUT")
        } else {
            format!("<{}>", parameter.kind)
        };
        let comma = if at + 1 < parameters.len() { "," } else { "" };
        let default = parameter.default.as_deref().map(one_line);
        let default = default.map(|value| format!(" -- default: {value}"));
        let default = default.unwrap_or_default();
        text.push_str(&format!("    {name} = {value}{comma}{default}\n"));
    }
    text.push_str(&format!("\nSELECT {}\n", shown.join(",\n    ")));
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows as the queries return them, `NULL` for `None`.
    fn set(rows: &[&[&str]]) -> ResultSet {
        let mut set = ResultSet::default();
        for row in rows {
            set.push(
                row.iter()
                    .map(|value| (*value != "NULL").then(|| value.to_string()))
                    .collect(),
            );
        }
        set
    }

    fn nodes(node: &Node) -> Vec<Node> {
        match node.children() {
            Children::Nodes(nodes) => nodes,
            other => panic!("{other:?}"),
        }
    }

    fn sql(node: &Node) -> String {
        match node.children() {
            Children::Query(sql) => sql,
            other => panic!("{other:?}"),
        }
    }

    fn labels(nodes: &[Node]) -> Vec<String> {
        nodes.iter().map(Node::label).collect()
    }

    fn find(node: &Node, folder: Folder) -> Option<Node> {
        let Children::Nodes(children) = node.children() else {
            return None;
        };
        children.into_iter().find_map(|child| {
            if child.kind() == Kind::Folder(folder) {
                Some(child)
            } else {
                find(&child, folder)
            }
        })
    }

    /// The folder under `node`, however deep among its folders.
    fn folder(node: &Node, folder: Folder) -> Node {
        find(node, folder).unwrap()
    }

    fn database() -> Node {
        root()[0].parse(&set(&[&["NULL", "d]b", "ONLINE", "1"]]))[1].clone()
    }

    fn object(kind: Folder) -> Node {
        folder(&database(), kind).parse(&set(&[&["s'x", "o]y"]]))[0].clone()
    }

    fn ready(node: &Node, action: Action) -> String {
        match node.script(action) {
            Script::Ready(text) => text,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_tree_has_the_folders_of_management_studio() {
        assert_eq!(labels(&root()), ["Databases", "Security"]);
        assert_eq!(labels(&nodes(&root()[1])), ["Logins", "Server Roles"]);
        let database = database();
        assert_eq!(
            labels(&nodes(&database)),
            ["Tables", "Views", "Synonyms", "Programmability", "Security"]
        );
        assert_eq!(
            labels(&nodes(&folder(&database, Folder::Programmability))),
            [
                "Stored Procedures",
                "Functions",
                "Database Triggers",
                "Types",
                "Sequences"
            ]
        );
        assert_eq!(
            labels(&nodes(&folder(&database, Folder::Security))),
            ["Users", "Roles", "Schemas"]
        );
        assert_eq!(
            labels(&nodes(&object(Folder::Tables))),
            ["Columns", "Keys", "Constraints", "Triggers", "Indexes"]
        );
        assert_eq!(
            labels(&nodes(&object(Folder::Views))),
            ["Columns", "Triggers", "Indexes"]
        );
        for kind in [Folder::Procedures, Folder::Functions] {
            assert_eq!(labels(&nodes(&object(kind))), ["Parameters"]);
        }
    }

    #[test]
    fn every_folder_reads_its_own_views_and_gives_its_own_kind() {
        let database = database();
        let table = object(Folder::Tables);
        let procedure = object(Folder::Procedures);
        for (parent, kind, view, item) in [
            (&database, Folder::Tables, "tables", Kind::Table),
            (&database, Folder::Views, "views", Kind::View),
            (&database, Folder::Synonyms, "synonyms", Kind::Synonym),
            (&database, Folder::Procedures, "procedures", Kind::Procedure),
            (&database, Folder::Functions, "objects", Kind::Function),
            (
                &database,
                Folder::DatabaseTriggers,
                "triggers",
                Kind::DatabaseTrigger,
            ),
            (&database, Folder::Types, "types", Kind::Type),
            (&database, Folder::Sequences, "sequences", Kind::Sequence),
            (&database, Folder::Users, "database_principals", Kind::User),
            (&database, Folder::Roles, "database_principals", Kind::Role),
            (&database, Folder::Schemas, "schemas", Kind::Schema),
            (&table, Folder::Columns, "columns", Kind::Column),
            (&table, Folder::Keys, "key_constraints", Kind::Key),
            (
                &table,
                Folder::Constraints,
                "check_constraints",
                Kind::Constraint,
            ),
            (&table, Folder::Triggers, "triggers", Kind::Trigger),
            (&table, Folder::Indexes, "indexes", Kind::Index),
            (
                &procedure,
                Folder::Parameters,
                "parameters",
                Kind::Parameter,
            ),
        ] {
            let folder = folder(parent, kind);
            let sql = sql(&folder);
            assert!(sql.contains(&format!("FROM [d]]b].sys.{view} AS")), "{sql}");
            // The connection may be in any database.
            let own = sql.matches("[d]]b].sys.").count();
            assert_eq!(sql.matches("sys.").count(), own, "{sql}");
            if parent.kind() != Kind::Database {
                let owner = "s.name = N's''x' AND o.name = N'o]y'";
                assert!(sql.contains(owner), "{sql}");
            }
            let found = folder.parse(&set(&[&["a", "b"]]));
            assert_eq!((found.len(), found[0].kind()), (1, item));
        }
        for (kind, item) in [
            (Folder::Logins, Kind::Login),
            (Folder::ServerRoles, Kind::ServerRole),
        ] {
            let folder = folder(&root()[1], kind);
            assert!(sql(&folder).contains("FROM sys.server_principals AS"));
            assert_eq!(folder.parse(&set(&[&["NULL", "b"]]))[0].kind(), item);
        }
    }

    #[test]
    fn microsoft_objects_are_left_out_and_the_rest_sorted() {
        for kind in [
            Folder::Tables,
            Folder::Views,
            Folder::Synonyms,
            Folder::Procedures,
            Folder::Functions,
            Folder::Sequences,
        ] {
            let sql = sql(&folder(&database(), kind));
            assert!(sql.contains("o.is_ms_shipped = 0"), "{sql}");
            assert!(sql.ends_with("ORDER BY s.name, o.name"), "{sql}");
        }
    }

    #[test]
    fn system_databases_have_their_folder_and_closed_ones_say_why() {
        let databases = root()[0].parse(&set(&[
            &["NULL", "a", "ONLINE", "1"],
            &["NULL", "b", "RESTORING", "NULL"],
            &["NULL", "c", "ONLINE", "0"],
        ]));
        assert_eq!(labels(&databases), ["System Databases", "a", "b", "c"]);
        let details: Vec<_> = databases.iter().map(|node| node.detail.as_str()).collect();
        assert_eq!(details, ["", "", "RESTORING", "no access"]);
        assert!(matches!(databases[1].children(), Children::Nodes(_)));
        assert_eq!(databases[2].children(), Children::None);
        assert_eq!(databases[3].children(), Children::None);

        assert!(sql(&root()[0]).contains("d.name NOT IN (N'master'"));
        assert!(sql(&databases[0]).contains("d.name IN (N'master'"));
        let system = databases[0].parse(&set(&[&["NULL", "master", "ONLINE", "1"]]));
        assert_eq!(labels(&system), ["master"]);
        assert!(matches!(system[0].children(), Children::Nodes(_)));
    }

    #[test]
    fn details_say_what_matters_of_each_object() {
        let database = database();
        let table = object(Folder::Tables);
        let procedure = object(Folder::Procedures);
        let server = &root()[1];
        let cases: &[(&Node, Folder, &[&str], &str)] = &[
            (
                &table,
                Folder::Columns,
                &[
                    "dbo", "a", "sys", "nvarchar", "0", "100", "0", "0", "0", "1", "dbo", "other",
                ],
                "PK, FK → dbo.other, nvarchar(50), not null",
            ),
            (
                &table,
                Folder::Columns,
                &["dbo", "a", "sys", "int", "0", "4", "10", "0", "1", "0"],
                "int, null",
            ),
            (&table, Folder::Keys, &["dbo", "a", "PK"], "PK"),
            (&table, Folder::Keys, &["dbo", "a", "UQ"], "UQ"),
            (
                &table,
                Folder::Keys,
                &["dbo", "a", "FK", "dbo", "other", "1"],
                "FK → dbo.other, disabled",
            ),
            (
                &table,
                Folder::Constraints,
                &["dbo", "a", "CHECK", "1"],
                "CHECK, disabled",
            ),
            (&table, Folder::Triggers, &["dbo", "a", "1"], "disabled"),
            (
                &table,
                Folder::Indexes,
                &["dbo", "a", "1", "1", "CLUSTERED"],
                "PK, clustered",
            ),
            (
                &table,
                Folder::Indexes,
                &["dbo", "a", "0", "1", "NONCLUSTERED"],
                "unique, nonclustered",
            ),
            (
                &procedure,
                Folder::Parameters,
                &["dbo", "@a", "sys", "int", "0", "4", "10", "0", "1"],
                "int, output",
            ),
            (
                &database,
                Folder::Synonyms,
                &["dbo", "a", "[x].[y]"],
                "→ [x].[y]",
            ),
            (
                &database,
                Folder::Types,
                &["dbo", "a", "NULL", "varchar", "0", "20", "0", "0", "0"],
                "varchar(20)",
            ),
            (
                &database,
                Folder::Types,
                &["dbo", "a", "NULL", "NULL", "0", "-1", "0", "0", "1"],
                "table",
            ),
            (
                &database,
                Folder::DatabaseTriggers,
                &["NULL", "a", "1"],
                "disabled",
            ),
            (server, Folder::Logins, &["NULL", "a", "1"], "disabled"),
            (server, Folder::Logins, &["NULL", "a", "0"], ""),
        ];
        for (parent, kind, row, expected) in cases {
            let found = folder(parent, *kind).parse(&set(&[row]));
            assert_eq!(found[0].detail, *expected, "{row:?}");
        }
    }

    #[test]
    fn objects_show_their_schema_and_what_is_inside_them_does_not() {
        let table = object(Folder::Tables);
        assert_eq!(table.label(), "s'x.o]y");
        let trigger = &folder(&table, Folder::Triggers).parse(&set(&[&["s'x", "t"]]))[0];
        assert_eq!(trigger.label(), "t");
        assert_eq!(trigger.parent.as_deref(), Some(&table));
        assert_eq!(trigger.database.as_deref(), Some("d]b"));
    }

    #[test]
    fn a_copied_name_is_delimited_and_only_an_open_database_is_used() {
        let table = object(Folder::Tables);
        assert_eq!(table.sql_name(), "[s'x].[o]]y]");
        let column = &folder(&table, Folder::Columns).parse(&set(&[&["s'x", "c]"]]))[0];
        assert_eq!(column.sql_name(), "[c]]]");
        let procedure = object(Folder::Procedures);
        let id = &folder(&procedure, Folder::Parameters).parse(&set(&[&["s'x", "@id"]]))[0];
        assert_eq!(id.sql_name(), "@id");
        assert_eq!(database().sql_name(), "[d]]b]");
        assert_eq!(root()[0].sql_name(), "");

        assert_eq!(database().use_script().unwrap(), "USE [d]]b]\n");
        assert_eq!(table.use_script(), None);
        let closed = &root()[0].parse(&set(&[&["NULL", "a", "OFFLINE", "0"]]))[1];
        assert_eq!(closed.use_script(), None);
    }

    #[test]
    fn keys_are_unique_and_do_not_depend_on_the_detail() {
        let database = database();
        let tables = folder(&database, Folder::Tables);
        // Joined by a dot, the first two would read the same.
        let tricky = tables.parse(&set(&[&["a.b", "c"], &["a", "b.c"], &["a][b", "c"]]));
        let mut all = root();
        all.extend(nodes(&root()[1]));
        all.extend(nodes(&database));
        all.push(database);
        for table in tricky {
            all.extend(nodes(&table));
            all.extend(folder(&table, Folder::Columns).parse(&set(&[&["a", "x"]])));
            all.push(table);
        }
        let keys: std::collections::HashSet<_> = all.iter().map(Node::key).collect();
        assert_eq!(keys.len(), all.len());

        let logins = folder(&root()[1], Folder::Logins);
        let login = |disabled| logins.parse(&set(&[&["NULL", "a", disabled]]))[0].key();
        assert_eq!(login("0"), login("1"));
    }

    #[test]
    fn short_and_null_rows_do_not_panic() {
        let rows = set(&[
            &[],
            &["NULL"],
            &["a"],
            &["a", "NULL"],
            &["NULL", "b"],
            &["a", "b"],
        ]);
        let mut pending = root();
        pending.extend(root()[0].parse(&rows));
        pending.extend([
            database(),
            object(Folder::Tables),
            object(Folder::Procedures),
        ]);
        while let Some(node) = pending.pop() {
            if let Children::Nodes(nodes) = node.children() {
                pending.extend(nodes);
            }
            node.parse(&rows);
            for action in node.actions() {
                node.finish(*action, &rows);
            }
        }
        // A row without a name is no node.
        assert_eq!(folder(&database(), Folder::Tables).parse(&rows).len(), 2);
    }

    #[test]
    fn each_kind_offers_what_can_be_done_with_it() {
        use Action::*;
        let cases: &[(Folder, &[Action])] = &[
            (
                Folder::Tables,
                &[
                    SelectTop,
                    ScriptCreate,
                    ScriptDrop,
                    ScriptInsert,
                    ScriptUpdate,
                    ScriptDelete,
                ],
            ),
            (
                Folder::Views,
                &[SelectTop, ScriptCreate, ScriptAlter, ScriptDrop],
            ),
            (
                Folder::Procedures,
                &[Execute, ScriptCreate, ScriptAlter, ScriptDrop],
            ),
            (Folder::Functions, &[ScriptCreate, ScriptAlter, ScriptDrop]),
            (
                Folder::DatabaseTriggers,
                &[ScriptCreate, ScriptAlter, ScriptDrop],
            ),
            (Folder::Synonyms, &[ScriptDrop]),
            (Folder::Types, &[ScriptDrop]),
            (Folder::Sequences, &[ScriptDrop]),
            (Folder::Users, &[]),
        ];
        for (kind, actions) in cases {
            let node = object(*kind);
            assert_eq!(node.actions(), *actions);
            for action in *actions {
                assert_ne!(node.script(*action), Script::Ready(String::new()));
            }
        }
        assert_eq!(folder(&database(), Folder::Tables).actions(), []);
    }

    #[test]
    fn scripts_that_need_no_data() {
        assert_eq!(
            ready(&object(Folder::Tables), Action::SelectTop),
            "USE [d]]b]\nGO\nSELECT TOP (1000) *\nFROM [s'x].[o]]y]\n"
        );
        for (kind, statement) in [
            (Folder::Tables, "DROP TABLE [s'x].[o]]y]"),
            (Folder::Views, "DROP VIEW [s'x].[o]]y]"),
            (Folder::Synonyms, "DROP SYNONYM [s'x].[o]]y]"),
            (Folder::Procedures, "DROP PROCEDURE [s'x].[o]]y]"),
            (Folder::Functions, "DROP FUNCTION [s'x].[o]]y]"),
            (Folder::Types, "DROP TYPE [s'x].[o]]y]"),
            (Folder::Sequences, "DROP SEQUENCE [s'x].[o]]y]"),
            (Folder::DatabaseTriggers, "DROP TRIGGER [o]]y] ON DATABASE"),
        ] {
            assert_eq!(
                ready(&object(kind), Action::ScriptDrop),
                format!("USE [d]]b]\nGO\n{statement}\n")
            );
        }
        let triggers = folder(&object(Folder::Tables), Folder::Triggers);
        assert_eq!(
            ready(&triggers.parse(&set(&[&["s", "t"]]))[0], Action::ScriptDrop),
            "USE [d]]b]\nGO\nDROP TRIGGER [s].[t]\n"
        );
    }

    #[test]
    fn a_modules_definition_comes_with_the_settings_it_was_created_with() {
        let view = object(Folder::Views);
        let Script::Definition(sql) = view.script(Action::ScriptCreate) else {
            panic!()
        };
        assert!(sql.contains("FROM [d]]b].sys.sql_modules AS m"), "{sql}");
        assert!(
            sql.contains("s.name = N's''x' AND o.name = N'o]y'"),
            "{sql}"
        );
        let rows = set(&[&["-- CREATE\nCREATE VIEW v AS SELECT 1 a\r\n", "1", "0"]]);
        assert_eq!(
            view.finish(Action::ScriptCreate, &rows).unwrap(),
            "USE [d]]b]\nGO\nSET ANSI_NULLS ON\nGO\nSET QUOTED_IDENTIFIER OFF\nGO\n\
             -- CREATE\nCREATE VIEW v AS SELECT 1 a\n"
        );

        let trigger = object(Folder::DatabaseTriggers);
        let Script::Definition(sql) = trigger.script(Action::ScriptAlter) else {
            panic!()
        };
        assert!(
            sql.contains("t.parent_class = 0 AND t.name = N'o]y'"),
            "{sql}"
        );
        let own = sql.matches("[d]]b].sys.").count();
        assert_eq!(sql.matches("sys.").count(), own);
    }

    #[test]
    fn altering_changes_only_the_modules_own_create() {
        let procedure = object(Folder::Procedures);
        for (definition, expected) in [
            (
                "/* CREATE me */ -- CREATE\ncreate PROC p AS CREATE TABLE #t(a int)",
                "/* CREATE me */ -- CREATE\nALTER PROC p AS CREATE TABLE #t(a int)",
            ),
            (
                "CREATE  OR\nALTER PROC p AS SELECT 1",
                "ALTER PROC p AS SELECT 1",
            ),
        ] {
            let rows = set(&[&[definition, "1", "1"]]);
            let header = "USE [d]]b]\nGO\nSET ANSI_NULLS ON\nGO\nSET QUOTED_IDENTIFIER ON\nGO\n";
            assert_eq!(
                procedure.finish(Action::ScriptAlter, &rows).unwrap(),
                format!("{header}{expected}\n")
            );
        }
    }

    #[test]
    fn nothing_from_the_server_is_no_script() {
        for rows in [set(&[]), set(&[&["NULL", "1", "1"]])] {
            for action in [Action::ScriptCreate, Action::ScriptAlter] {
                assert_eq!(object(Folder::Views).finish(action, &rows), None);
            }
        }
        for action in [
            Action::ScriptCreate,
            Action::ScriptInsert,
            Action::ScriptUpdate,
            Action::ScriptDelete,
        ] {
            assert_eq!(object(Folder::Tables).finish(action, &set(&[])), None);
        }
    }

    const ID: &[&str] = &[
        "s", "id", "sys", "int", "0", "4", "10", "0", "0", "1", "NULL", "NULL", "1", "0",
    ];
    const LINE: &[&str] = &[
        "s", "line", "sys", "smallint", "0", "2", "5", "0", "0", "1", "NULL", "NULL", "0", "0",
    ];
    const NAME: &[&str] = &[
        "s", "na]me", "sys", "nvarchar", "0", "100", "0", "0", "1", "0", "NULL", "NULL", "0", "0",
    ];
    const TOTAL: &[&str] = &[
        "s", "total", "sys", "money", "0", "8", "19", "4", "1", "0", "NULL", "NULL", "0", "1",
    ];
    const VERSION: &[&str] = &[
        "s",
        "v",
        "sys",
        "timestamp",
        "0",
        "8",
        "0",
        "0",
        "0",
        "0",
        "NULL",
        "NULL",
        "0",
        "0",
    ];
    const NOTE: &[&str] = &[
        "s", "note", "dbo", "Note", "1", "-1", "0", "0", "1", "0", "NULL", "NULL", "0", "0",
    ];

    fn template(action: Action, rows: &[&[&str]]) -> String {
        let table = object(Folder::Tables);
        assert!(matches!(table.script(action), Script::Columns(_)));
        let text = table.finish(action, &set(rows)).unwrap();
        text.strip_prefix("USE [d]]b]\nGO\n").unwrap().to_string()
    }

    #[test]
    fn insert_names_only_the_columns_that_take_a_value() {
        assert_eq!(
            template(
                Action::ScriptInsert,
                &[ID, LINE, NAME, TOTAL, VERSION, NOTE]
            ),
            "\
INSERT INTO [s'x].[o]]y] (
    [line],
    [na]]me],
    [note]
)
VALUES (
    <[line] smallint>,
    <[na]]me] nvarchar(50)>,
    <[note] [dbo].[Note]>
)
"
        );
        assert_eq!(
            template(Action::ScriptInsert, &[ID, VERSION]),
            "INSERT INTO [s'x].[o]]y] DEFAULT VALUES\n"
        );
    }

    #[test]
    fn update_and_delete_always_have_a_where() {
        assert_eq!(
            template(
                Action::ScriptUpdate,
                &[ID, LINE, NAME, TOTAL, VERSION, NOTE]
            ),
            "\
UPDATE [s'x].[o]]y]
SET [na]]me] = <nvarchar(50)>,
    [note] = <[dbo].[Note]>
WHERE [id] = <int>
    AND [line] = <smallint>
"
        );
        assert_eq!(
            template(Action::ScriptUpdate, &[ID]),
            "UPDATE [s'x].[o]]y]\nSET <column> = <value>\nWHERE [id] = <int>\n"
        );
        assert_eq!(
            template(Action::ScriptUpdate, &[TOTAL]),
            "UPDATE [s'x].[o]]y]\nSET <column> = <value>\nWHERE <condition>\n"
        );
        assert_eq!(
            template(Action::ScriptDelete, &[ID, NAME]),
            "DELETE FROM [s'x].[o]]y]\nWHERE [id] = <int>\n"
        );
        assert_eq!(
            template(Action::ScriptDelete, &[NAME]),
            "DELETE FROM [s'x].[o]]y]\nWHERE <condition>\n"
        );
    }

    #[test]
    fn execute_lists_the_parameters_with_their_types() {
        let procedure = object(Folder::Procedures);
        let Script::Columns(sql) = procedure.script(Action::Execute) else {
            panic!()
        };
        assert!(sql.contains("FROM [d]]b].sys.parameters AS p"), "{sql}");
        let rows = set(&[
            &["s", "@id", "sys", "int", "0", "4", "10", "0", "0"],
            &["s", "@list", "dbo", "Li\nst", "1", "-1", "0", "0", "0"],
            &["s", "@total", "sys", "decimal", "0", "9", "18", "2", "1"],
        ]);
        assert_eq!(
            procedure.finish(Action::Execute, &rows).unwrap(),
            "\
USE [d]]b]
GO
EXEC [s'x].[o]]y]
    @id = <value>, -- int
    @list = <value>, -- [dbo].[Li st]
    @total = <variable> OUTPUT -- decimal(18,2)
"
        );
        // One without parameters returns no rows.
        assert_eq!(
            procedure.finish(Action::Execute, &set(&[])).unwrap(),
            "USE [d]]b]\nGO\nEXEC [s'x].[o]]y]\n"
        );
    }

    fn inside(parent: &Node, kind: Folder, row: &[&str]) -> Node {
        folder(parent, kind).parse(&set(&[row]))[0].clone()
    }

    fn principal(kind: Folder, name: &str) -> Node {
        let parent = match kind {
            Folder::Logins | Folder::ServerRoles => root()[1].clone(),
            _ => database(),
        };
        inside(&parent, kind, &["NULL", name])
    }

    /// Its script, from the rows of the query it asks for.
    fn made(node: &Node, what: ScriptAs, rows: &[&[&str]]) -> String {
        assert!(!matches!(node.script_for(what), Script::Ready(_)));
        node.finish_as(what, &set(rows)).unwrap()
    }

    fn dropped(node: &Node) -> String {
        match node.script_for(ScriptAs::Drop) {
            Script::Ready(text) => text,
            other => panic!("{other:?}"),
        }
    }

    fn asked(node: &Node, what: ScriptAs) -> String {
        match node.script_for(what) {
            Script::Definition(sql) | Script::Columns(sql) => sql,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn each_kind_can_be_scripted_as_in_management_studio() {
        use ScriptAs::*;
        let table = object(Folder::Tables);
        let index = |kind| inside(&table, Folder::Indexes, &["s", "i", "0", "1", kind]);
        let kind = |row| inside(&database(), Folder::Types, row);
        let module: &[ScriptAs] = &[Create, Alter, Drop, DropAndCreate];
        let selected: &[ScriptAs] = &[Create, Alter, Drop, DropAndCreate, Select];
        let simple: &[ScriptAs] = &[Create, Drop, DropAndCreate];
        let both: &[ScriptAs] = &[Create, Drop];
        let system = &root()[0].parse(&set(&[]))[0];
        let cases: &[(Node, &[ScriptAs])] = &[
            (
                table.clone(),
                &[
                    Create,
                    Alter,
                    Drop,
                    DropAndCreate,
                    Select,
                    Insert,
                    Update,
                    Delete,
                ],
            ),
            (object(Folder::Views), selected),
            (object(Folder::Functions), selected),
            (
                object(Folder::Procedures),
                &[Create, Alter, Drop, DropAndCreate, Execute],
            ),
            (object(Folder::DatabaseTriggers), module),
            (inside(&table, Folder::Triggers, &["s", "t", "0"]), module),
            (object(Folder::Synonyms), simple),
            (object(Folder::Sequences), simple),
            (
                kind(&["s", "t", "NULL", "varchar", "0", "20", "0", "0", "0"]),
                simple,
            ),
            // A table type, and a CLR one.
            (
                kind(&["s", "t", "NULL", "NULL", "0", "-1", "0", "0", "1"]),
                &[Drop],
            ),
            (kind(&["s", "t", "NULL", "NULL", "0"]), &[Drop]),
            (index("NONCLUSTERED"), both),
            (index("NONCLUSTERED COLUMNSTORE"), &[Drop]),
            (inside(&table, Folder::Keys, &["s", "k", "PK"]), both),
            (
                inside(&table, Folder::Constraints, &["s", "k", "CHECK"]),
                both,
            ),
            (database(), both),
            (
                root()[0].parse(&set(&[&["NULL", "a", "OFFLINE", "0"]]))[1].clone(),
                &[],
            ),
            (
                system.parse(&set(&[&["NULL", "msdb", "ONLINE", "1"]]))[0].clone(),
                &[],
            ),
            (principal(Folder::Logins, "ana"), both),
            (principal(Folder::ServerRoles, "mine"), both),
            (principal(Folder::ServerRoles, "sysadmin"), &[]),
            (principal(Folder::ServerRoles, "##MS_LoginManager##"), &[]),
            (principal(Folder::Users, "ana"), both),
            (principal(Folder::Users, "dbo"), &[]),
            (principal(Folder::Roles, "mine"), both),
            (principal(Folder::Roles, "db_owner"), &[]),
            (principal(Folder::Schemas, "s"), &[]),
            (inside(&table, Folder::Columns, &["s", "c"]), &[]),
            (folder(&database(), Folder::Tables), &[]),
        ];
        let every = [
            Create,
            Alter,
            Drop,
            DropAndCreate,
            Select,
            Insert,
            Update,
            Delete,
            Execute,
        ];
        for (node, expected) in cases {
            assert_eq!(node.script_as(), *expected, "{node:?}");
            for what in every {
                let offered = expected.contains(&what);
                let nothing = node.script_for(what) == Script::Ready(String::new());
                assert_eq!(nothing, !offered, "{node:?} {what:?}");
                // Without the rows it needs there is no script, nor a panic.
                for rows in [
                    set(&[]),
                    set(&[&[], &["NULL"], &["column"], &["column", "a"]]),
                ] {
                    let made = node.finish_as(what, &rows);
                    assert!(offered || made.is_none());
                }
            }
        }
    }

    #[test]
    fn every_query_for_a_script_reads_the_objects_own_database() {
        let table = object(Folder::Tables);
        for node in [
            table.clone(),
            object(Folder::Views),
            object(Folder::Procedures),
            object(Folder::Functions),
            object(Folder::Synonyms),
            object(Folder::Sequences),
            inside(&table, Folder::Triggers, &["s'x", "o]y"]),
            inside(
                &table,
                Folder::Indexes,
                &["s'x", "i", "0", "0", "CLUSTERED"],
            ),
            inside(&table, Folder::Keys, &["s'x", "k", "PK"]),
            inside(&table, Folder::Constraints, &["s'x", "k", "CHECK"]),
        ] {
            let offered = node.script_as();
            let is_query = |what: &&ScriptAs| !matches!(node.script_for(**what), Script::Ready(_));
            assert!(offered.iter().any(|what| is_query(&what)));
            for what in offered {
                let (Script::Definition(sql) | Script::Columns(sql)) = node.script_for(*what)
                else {
                    continue;
                };
                let own = sql.matches("[d]]b].sys.").count();
                assert_eq!(sql.matches("sys.").count(), own, "{sql}");
                assert!(
                    sql.contains("s.name = N's''x' AND o.name = N'o]y'"),
                    "{sql}"
                );
            }
        }
    }

    #[test]
    fn the_first_rows_of_a_table_or_a_view() {
        for kind in [Folder::Tables, Folder::Views] {
            assert_eq!(
                object(kind).select_top(200).unwrap(),
                "USE [d]]b]\nGO\nSELECT TOP (200) *\nFROM [s'x].[o]]y]\n"
            );
        }
        assert_eq!(object(Folder::Functions).select_top(200), None);
        assert_eq!(database().select_top(200), None);
    }

    #[test]
    fn a_select_names_every_column() {
        for kind in [Folder::Tables, Folder::Views] {
            assert_eq!(
                made(&object(kind), ScriptAs::Select, &[ID, NAME, TOTAL, VERSION]),
                "\
USE [d]]b]
GO
SELECT
    [id],
    [na]]me],
    [total],
    [v]
FROM [s'x].[o]]y]
"
            );
        }
        assert_eq!(
            object(Folder::Tables).finish_as(ScriptAs::Select, &set(&[])),
            None
        );
    }

    /// Rows of `table_script::query`.
    const KEY: &[&str] = &[
        "column", "id", "sys", "int", "0", "4", "10", "0", "0", "1", "1", "0", "NULL", "NULL", "0",
        "NULL", "NULL", "NULL", "0",
    ];
    const TEXT: &[&str] = &[
        "column",
        "a\nb]",
        "sys",
        "nvarchar",
        "0",
        "100",
        "0",
        "0",
        "1",
        "NULL",
        "NULL",
        "0",
        "NULL",
        "NULL",
        "1",
        "DF'1",
        "(N'x')",
        "Latin1_General_BIN2",
        "0",
    ];
    const COMPUTED: &[&str] = &[
        "column",
        "c",
        "sys",
        "int",
        "0",
        "4",
        "10",
        "0",
        "1",
        "NULL",
        "NULL",
        "1",
        "([id]*(2))",
        "0",
        "0",
        "NULL",
        "NULL",
        "NULL",
        "0",
    ];
    const ROWVERSION: &[&str] = &[
        "column",
        "v",
        "sys",
        "timestamp",
        "0",
        "8",
        "0",
        "0",
        "0",
        "NULL",
        "NULL",
        "0",
        "NULL",
        "NULL",
        "0",
        "NULL",
        "NULL",
        "NULL",
        "0",
    ];

    #[test]
    fn altering_a_table_is_a_template_that_does_nothing_until_uncommented() {
        let table = object(Folder::Tables);
        let rows = &[KEY, TEXT, COMPUTED, ROWVERSION];
        let script = made(&table, ScriptAs::Alter, rows);
        assert_eq!(
            script,
            "\
USE [d]]b]
GO
-- Nothing here runs as it is: uncomment what you need.

-- ALTER TABLE [s'x].[o]]y] ADD <column> <type> NULL;

-- ALTER TABLE [s'x].[o]]y] ALTER COLUMN [id] int NOT NULL;
-- ALTER TABLE [s'x].[o]]y] ALTER COLUMN [a
-- b]]] nvarchar(50) COLLATE Latin1_General_BIN2 NULL;

-- ALTER TABLE [s'x].[o]]y] DROP COLUMN [id];
-- ALTER TABLE [s'x].[o]]y] DROP COLUMN [a
-- b]]];
-- ALTER TABLE [s'x].[o]]y] DROP COLUMN [c];
-- ALTER TABLE [s'x].[o]]y] DROP COLUMN [v];

-- ALTER TABLE [s'x].[o]]y] ADD CONSTRAINT <name> CHECK (<condition>);
-- ALTER TABLE [s'x].[o]]y] ADD CONSTRAINT <name> DEFAULT <value> FOR <column>;
-- ALTER TABLE [s'x].[o]]y] ADD CONSTRAINT <name> FOREIGN KEY (<column>) \
REFERENCES <schema>.<table> (<column>);
"
        );
        // A line break in a name doesn't end its comment.
        let words = tokens(&script);
        assert_eq!(words.len(), 3, "{words:?}");
        for text in ["a\rDROP TABLE x", "a\r\nDROP TABLE x"] {
            let commented = commented(text);
            assert!(commented.ends_with("-- DROP TABLE x"), "{commented:?}");
            assert_eq!(commented.replace("-- ", ""), text);
        }
        assert_eq!(table.finish_as(ScriptAs::Alter, &set(&[])), None);
    }

    #[test]
    fn drop_and_create_says_what_does_not_come_back() {
        assert_eq!(
            made(&object(Folder::Tables), ScriptAs::DropAndCreate, &[KEY]),
            "\
USE [d]]b]
GO
-- Its rows, triggers and permissions are lost: CREATE doesn't bring them back.
DROP TABLE [s'x].[o]]y]
GO
CREATE TABLE [s'x].[o]]y] (
    [id] int IDENTITY(1,1) NOT NULL
)
GO
"
        );
        let module: &[&[&str]] = &[&["CREATE x", "1", "0"]];
        let settings = "GO\nSET ANSI_NULLS ON\nGO\nSET QUOTED_IDENTIFIER OFF\nGO\nCREATE x\n";
        for (node, comment, statement) in [
            (
                object(Folder::Views),
                "Its indexes, triggers and permissions are lost: CREATE doesn't bring them back.",
                "DROP VIEW [s'x].[o]]y]",
            ),
            (
                object(Folder::Procedures),
                "The permissions given on it are lost: CREATE doesn't bring them back.",
                "DROP PROCEDURE [s'x].[o]]y]",
            ),
            (
                object(Folder::DatabaseTriggers),
                "If it was disabled, it comes back enabled.",
                "DROP TRIGGER [o]]y] ON DATABASE",
            ),
        ] {
            assert_eq!(
                made(&node, ScriptAs::DropAndCreate, module),
                format!("USE [d]]b]\nGO\n-- {comment}\n{statement}\n{settings}")
            );
            // Encrypted: dropping it would lose it.
            let encrypted = set(&[&["NULL", "1", "1"]]);
            for what in [ScriptAs::Create, ScriptAs::Alter, ScriptAs::DropAndCreate] {
                assert_eq!(node.finish_as(what, &encrypted), None);
            }
        }
    }

    #[test]
    fn executing_a_procedure_shows_what_it_gives_back() {
        let procedure = object(Folder::Procedures);
        let definition = "\
-- @id int = 9
CREATE PROC p(@id AS int, @name nvarchar(50) = N'a,
b' , @low decimal(5,2) = -1.5, @list Li READONLY, @total decimal(18,2) = NULL OUTPUT)
WITH RECOMPILE AS SELECT @x = 1";
        let rows: &[&[&str]] = &[
            &[
                "s", "@id", "sys", "int", "0", "4", "10", "0", "0", "P ", definition,
            ],
            &[
                "s", "@name", "sys", "nvarchar", "0", "100", "0", "0", "0", "P ", definition,
            ],
            &[
                "s", "@low", "sys", "decimal", "0", "5", "5", "2", "0", "P ", definition,
            ],
            &[
                "s", "@list", "dbo", "Li\nst", "1", "-1", "0", "0", "0", "P ", definition,
            ],
            &[
                "s", "@total", "sys", "decimal", "0", "9", "18", "2", "1", "P ", definition,
            ],
        ];
        assert_eq!(
            made(&procedure, ScriptAs::Execute, rows),
            "\
USE [d]]b]
GO
DECLARE @return_value int,
    @total decimal(18,2)

EXEC @return_value = [s'x].[o]]y]
    @id = <int>,
    @name = <nvarchar(50)>, -- default: N'a, b'
    @low = <decimal(5,2)>, -- default: -1.5
    @list = <[dbo].[Li
st]>,
    @total = @total OUTPUT -- default: NULL

SELECT @return_value AS [return value],
    @total AS [@total]
"
        );
        // Without parameters, and with its definition hidden.
        assert_eq!(
            made(
                &procedure,
                ScriptAs::Execute,
                &[&[
                    "s", "NULL", "NULL", "NULL", "NULL", "NULL", "NULL", "NULL", "NULL", "P "
                ]]
            ),
            "\
USE [d]]b]
GO
DECLARE @return_value int

EXEC @return_value = [s'x].[o]]y]

SELECT @return_value AS [return value]
"
        );
        // Its own parameter with the name of our variable.
        let own: &[&[&str]] = &[&[
            "s",
            "@Return_Value",
            "sys",
            "int",
            "0",
            "4",
            "10",
            "0",
            "1",
            "P ",
        ]];
        let script = made(&procedure, ScriptAs::Execute, own);
        assert!(
            script.contains("DECLARE @return_value_ int,\n    @Return_Value int\n"),
            "{script}"
        );
        assert!(script.contains("EXEC @return_value_ = "), "{script}");
        assert_eq!(procedure.finish_as(ScriptAs::Execute, &set(&[])), None);
    }

    #[test]
    fn a_function_is_selected_as_a_value_or_as_a_table() {
        let function = object(Folder::Functions);
        let sql = asked(&function, ScriptAs::Select);
        assert!(
            sql.contains("LEFT JOIN [d]]b].sys.parameters AS p"),
            "{sql}"
        );
        let definition = "CREATE FUNCTION f(@a int, @b nvarchar(5) = 'x') RETURNS int AS";
        let rows = |kind: &'static str| {
            [
                vec![
                    "s", "@a", "sys", "int", "0", "4", "10", "0", "0", kind, definition,
                ],
                vec![
                    "s", "@b", "sys", "nvarchar", "0", "10", "0", "0", "0", kind, definition,
                ],
            ]
        };
        for (kinds, expected) in [
            (
                ["FN", "FS"].as_slice(),
                "SELECT [s'x].[o]]y](<@a int>, <@b nvarchar(5), or DEFAULT: 'x'>)\n",
            ),
            (
                &["IF", "TF", "FT"],
                "SELECT *\nFROM [s'x].[o]]y](<@a int>, <@b nvarchar(5), or DEFAULT: 'x'>)\n",
            ),
        ] {
            for kind in kinds {
                let rows = rows(kind);
                let rows: Vec<_> = rows.iter().map(Vec::as_slice).collect();
                assert_eq!(
                    made(&function, ScriptAs::Select, &rows),
                    format!("USE [d]]b]\nGO\n{expected}")
                );
            }
        }
        let bare: &[&str] = &[
            "s", "NULL", "NULL", "NULL", "NULL", "NULL", "NULL", "NULL", "NULL", "IF",
        ];
        assert_eq!(
            made(&function, ScriptAs::Select, &[bare]),
            "USE [d]]b]\nGO\nSELECT *\nFROM [s'x].[o]]y]()\n"
        );
        assert_eq!(function.finish_as(ScriptAs::Select, &set(&[])), None);
    }

    #[test]
    fn synonyms_sequences_and_types_come_from_their_views() {
        let synonym = object(Folder::Synonyms);
        let base: &[&[&str]] = &[&["[srv].[x]]y].[dbo].[t]"]];
        assert_eq!(
            made(&synonym, ScriptAs::Create, base),
            "USE [d]]b]\nGO\nCREATE SYNONYM [s'x].[o]]y] FOR [srv].[x]]y].[dbo].[t]\n"
        );
        assert_eq!(
            made(&synonym, ScriptAs::DropAndCreate, base),
            "\
USE [d]]b]
GO
-- The permissions given on it are lost: CREATE doesn't bring them back.
DROP SYNONYM [s'x].[o]]y]
GO
CREATE SYNONYM [s'x].[o]]y] FOR [srv].[x]]y].[dbo].[t]
"
        );
        let sequence = object(Folder::Sequences);
        let row = |cycle, cached, size| {
            [
                "sys", "decimal", "0", "9", "18", "0", "1", "-5", "-99", "100", cycle, cached,
                size, "57",
            ]
        };
        let script = made(&sequence, ScriptAs::Create, &[&row("0", "1", "50")]);
        assert_eq!(
            script,
            "\
USE [d]]b]
GO
-- The one it comes from is at 57: this one starts again.
CREATE SEQUENCE [s'x].[o]]y]
    AS decimal(18,0)
    START WITH 1
    INCREMENT BY -5
    MINVALUE -99
    MAXVALUE 100
    NO CYCLE
    CACHE 50
"
        );
        for (row, end) in [
            (row("1", "1", "NULL"), "    CYCLE\n    CACHE\n"),
            (row("0", "0", "NULL"), "    NO CYCLE\n    NO CACHE\n"),
        ] {
            let script = made(&sequence, ScriptAs::Create, &[&row]);
            assert!(script.ends_with(end), "{script}");
        }
        let kind = inside(
            &database(),
            Folder::Types,
            &["s", "Ph]", "NULL", "varchar", "0", "20", "0", "0", "0"],
        );
        let sql = asked(&kind, ScriptAs::Create);
        assert!(sql.contains("s.name = N's' AND t.name = N'Ph]'"), "{sql}");
        for (null, words) in [("0", "NOT NULL"), ("1", "NULL")] {
            assert_eq!(
                made(
                    &kind,
                    ScriptAs::Create,
                    &[&["NULL", "varchar", "0", "20", "0", "0", null]]
                ),
                format!("USE [d]]b]\nGO\nCREATE TYPE [s].[Ph]]] FROM varchar(20) {words}\n")
            );
        }
    }

    #[test]
    fn indexes_and_constraints_are_scripted_on_their_table() {
        let table = object(Folder::Tables);
        let rows: &[&[&str]] = &[
            KEY,
            TEXT,
            &["primary", "PK]", "id", "1", "0", "CLUSTERED", "1", "NULL"],
            &[
                "unique",
                "UQ",
                "a\nb]",
                "0",
                "0",
                "NONCLUSTERED",
                "1",
                "NULL",
            ],
            &[
                "index",
                "IX",
                "id",
                "0",
                "0",
                "NONCLUSTERED",
                "1",
                "([id]>(1))",
            ],
            &[
                "index",
                "IX",
                "a\nb]",
                "0",
                "1",
                "NONCLUSTERED",
                "1",
                "([id]>(1))",
            ],
            &[
                "index",
                "other",
                "id",
                "0",
                "0",
                "NONCLUSTERED",
                "0",
                "NULL",
            ],
            &[
                "foreign",
                "FK",
                "id",
                "s",
                "r",
                "x",
                "CASCADE",
                "NO_ACTION",
                "1",
            ],
            &[
                "foreign",
                "FKhidden",
                "id",
                "NULL",
                "NULL",
                "NULL",
                "NO_ACTION",
                "NO_ACTION",
                "0",
            ],
            &["check", "CK", "([id]>(0))", "0"],
            &["check", "CKhidden", "NULL", "0"],
            &["skipped", "CS", "NONCLUSTERED COLUMNSTORE"],
        ];
        let node = |kind, name| match kind {
            Folder::Indexes => inside(&table, kind, &["s", name, "0", "1", "NONCLUSTERED"]),
            _ => inside(&table, kind, &["s", name, "x"]),
        };
        let options = "-- Without its filegroup, compression or other options.\n";
        let key = "ALTER TABLE [s'x].[o]]y] ADD CONSTRAINT [PK]]] PRIMARY KEY CLUSTERED \
                   ([id] DESC)\nGO\n";
        for (kind, name, expected) in [
            (Folder::Keys, "PK]", format!("{options}{key}")),
            (Folder::Indexes, "PK]", format!("{options}{key}")),
            (
                Folder::Keys,
                "UQ",
                format!(
                    "{options}ALTER TABLE [s'x].[o]]y] ADD CONSTRAINT [UQ] UNIQUE NONCLUSTERED \
                     ([a\nb]]])\nGO\n"
                ),
            ),
            (
                Folder::Indexes,
                "IX",
                format!(
                    "{options}CREATE UNIQUE NONCLUSTERED INDEX [IX] ON [s'x].[o]]y] ([id]) \
                     INCLUDE ([a\nb]]]) WHERE ([id]>(1))\nGO\n"
                ),
            ),
            (
                Folder::Keys,
                "FK",
                "-- Its existing rows aren't checked, as on the original.\n\
                 ALTER TABLE [s'x].[o]]y] WITH NOCHECK ADD CONSTRAINT [FK] FOREIGN KEY ([id]) \
                 REFERENCES [s].[r] ([x]) ON DELETE CASCADE\nGO\n\
                 ALTER TABLE [s'x].[o]]y] NOCHECK CONSTRAINT [FK]\nGO\n"
                    .into(),
            ),
            (
                Folder::Constraints,
                "CK",
                "ALTER TABLE [s'x].[o]]y] ADD CONSTRAINT [CK] CHECK ([id]>(0))\nGO\n".into(),
            ),
            (
                Folder::Constraints,
                "DF'1",
                "ALTER TABLE [s'x].[o]]y] ADD CONSTRAINT [DF'1] DEFAULT (N'x') FOR [a\nb]]]\nGO\n"
                    .into(),
            ),
        ] {
            assert_eq!(
                made(&node(kind, name), ScriptAs::Create, rows),
                format!("USE [d]]b]\nGO\n{expected}"),
            );
        }
        for (kind, name) in [
            (Folder::Keys, "FKhidden"),
            (Folder::Constraints, "CKhidden"),
            (Folder::Keys, "gone"),
            (Folder::Indexes, "CK"),
        ] {
            let node = node(kind, name);
            assert_eq!(node.finish_as(ScriptAs::Create, &set(rows)), None, "{name}");
        }

        for (kind, name) in [(Folder::Keys, "FK]"), (Folder::Constraints, "FK]")] {
            assert_eq!(
                dropped(&node(kind, name)),
                "USE [d]]b]\nGO\nALTER TABLE [s'x].[o]]y] DROP CONSTRAINT [FK]]]\n"
            );
        }
        // The index of a key only goes with its key.
        for (name, statement) in [
            ("PK]", "ALTER TABLE [s'x].[o]]y] DROP CONSTRAINT [PK]]]"),
            ("UQ", "ALTER TABLE [s'x].[o]]y] DROP CONSTRAINT [UQ]"),
            ("IX", "DROP INDEX [IX] ON [s'x].[o]]y]"),
            ("CS", "DROP INDEX [CS] ON [s'x].[o]]y]"),
        ] {
            assert_eq!(
                made(&node(Folder::Indexes, name), ScriptAs::Drop, rows),
                format!("USE [d]]b]\nGO\n{statement}\n")
            );
        }
        let gone = node(Folder::Indexes, "gone");
        assert_eq!(gone.finish_as(ScriptAs::Drop, &set(rows)), None);
    }

    #[test]
    fn a_database_is_scripted_from_master_with_its_files() {
        let database = database();
        assert_eq!(
            dropped(&database),
            "USE [master]\nGO\n-- Its files are deleted too.\nDROP DATABASE [d]]b]\n"
        );
        let sql = asked(&database, ScriptAs::Create);
        assert!(sql.contains("WHERE d.name = N'd]b'"), "{sql}");
        assert!(sql.contains("[d]]b].sys.database_files"), "{sql}");
        let collation = "Latin1_General_CI_AS";
        let rows: &[&[&str]] = &[
            &[
                collation,
                "BULK_LOGGED",
                "d",
                "C:\\it's.mdf",
                "0",
                "ROWS",
                "1024",
                "-1",
                "8192",
                "0",
                "PRIMARY",
            ],
            &[
                collation,
                "BULK_LOGGED",
                "d2",
                "C:\\2.ndf",
                "0",
                "ROWS",
                "300000000",
                "0",
                "0",
                "0",
                "PRIMARY",
            ],
            &[
                collation,
                "BULK_LOGGED",
                "d3",
                "C:\\3.ndf",
                "0",
                "ROWS",
                "1024",
                "2048",
                "10",
                "1",
                "f]g",
            ],
            &[
                collation,
                "BULK_LOGGED",
                "l",
                "C:\\l.ldf",
                "1",
                "LOG",
                "128",
                "268435456",
                "8192",
                "0",
                "NULL",
            ],
            &[
                collation,
                "BULK_LOGGED",
                "f\ns",
                "C:\\fs",
                "2",
                "FILESTREAM",
                "0",
                "-1",
                "0",
                "0",
                "fs",
            ],
        ];
        assert_eq!(
            made(&database, ScriptAs::Create, rows),
            "\
USE [master]
GO
-- With the paths of the one it comes from: for another on the same server, change them.
-- Not scripted: [f s] (FILESTREAM)
CREATE DATABASE [d]]b]
ON PRIMARY
    (NAME = N'd', FILENAME = N'C:\\it''s.mdf', SIZE = 8192KB, MAXSIZE = UNLIMITED, \
FILEGROWTH = 65536KB),
    (NAME = N'd2', FILENAME = N'C:\\2.ndf', SIZE = 2343750MB, FILEGROWTH = 0KB),
FILEGROUP [f]]g]
    (NAME = N'd3', FILENAME = N'C:\\3.ndf', SIZE = 8192KB, MAXSIZE = 16384KB, FILEGROWTH = 10%)
LOG ON
    (NAME = N'l', FILENAME = N'C:\\l.ldf', SIZE = 1024KB, MAXSIZE = 2097152MB, \
FILEGROWTH = 65536KB)
COLLATE Latin1_General_CI_AS;
-- Not on a database that already had this name.
IF @@ERROR = 0
    ALTER DATABASE [d]]b] SET RECOVERY BULK_LOGGED;
"
        );
        assert_eq!(
            made(&database, ScriptAs::Create, &[&[collation, "SIMPLE"]]),
            "\
USE [master]
GO
-- Its files aren't visible to this login: these go where the server puts new ones.
CREATE DATABASE [d]]b]
COLLATE Latin1_General_CI_AS;
-- Not on a database that already had this name.
IF @@ERROR = 0
    ALTER DATABASE [d]]b] SET RECOVERY SIMPLE;
"
        );
    }

    #[test]
    fn a_login_is_scripted_without_its_password() {
        let login = principal(Folder::Logins, "a]");
        assert_eq!(
            dropped(&login),
            "USE [master]\nGO\n-- Its users stay in each database, without a login.\n\
             DROP LOGIN [a]]]\n"
        );
        let sql = asked(&login, ScriptAs::Create);
        assert!(sql.contains("p.name = N'a]'"), "{sql}");
        assert!(!sql.contains("password") && !sql.contains('*'), "{sql}");
        let password = "\
-- Its password can't be read: type one in its place, between quotes.
CREATE LOGIN [a]]]
WITH PASSWORD = <password>,
    DEFAULT_DATABASE = [d]]b],
";
        let cases: &[(&[&str], String)] = &[
            (
                &["S", "d]b", "0", "0", "0", "NULL"],
                format!("{password}    CHECK_POLICY = OFF;\n"),
            ),
            (
                &["S", "d]b", "1", "1", "1", "NULL"],
                format!(
                    "{password}    CHECK_POLICY = ON;
-- Not to a login that already had this name.
IF @@ERROR = 0
BEGIN
    ALTER LOGIN [a]]] WITH CHECK_EXPIRATION = ON;
    ALTER LOGIN [a]]] DISABLE;
END;
"
                ),
            ),
            // The server's default when the login can't see it.
            (
                &["S", "d]b", "0", "NULL", "NULL", "NULL"],
                format!("{password}    CHECK_POLICY = ON;\n"),
            ),
            (
                &["U", "d]b", "0", "NULL", "NULL", "NULL"],
                "CREATE LOGIN [a]]]\nFROM WINDOWS\nWITH DEFAULT_DATABASE = [d]]b];\n".into(),
            ),
            (
                &["G", "NULL", "0", "NULL", "NULL", "NULL"],
                "CREATE LOGIN [a]]]\nFROM WINDOWS;\n".into(),
            ),
            (
                &["E", "d]b", "0", "NULL", "NULL", "NULL"],
                "CREATE LOGIN [a]]]\nFROM EXTERNAL PROVIDER;\n".into(),
            ),
            (
                &["C", "d]b", "0", "NULL", "NULL", "ce]rt"],
                "CREATE LOGIN [a]]]\nFROM CERTIFICATE [ce]]rt];\n".into(),
            ),
            (
                &["K", "d]b", "0", "NULL", "NULL", "key"],
                "CREATE LOGIN [a]]]\nFROM ASYMMETRIC KEY [key];\n".into(),
            ),
        ];
        for (row, expected) in cases {
            assert_eq!(
                made(&login, ScriptAs::Create, &[row]),
                format!("USE [master]\nGO\n{expected}")
            );
        }
        // Whose certificate isn't visible.
        let hidden = set(&[&["C", "d", "0", "NULL", "NULL", "NULL"]]);
        assert_eq!(login.finish_as(ScriptAs::Create, &hidden), None);
    }

    #[test]
    fn a_user_is_scripted_by_how_it_signs_in() {
        let user = principal(Folder::Users, "a]");
        assert_eq!(dropped(&user), "USE [d]]b]\nGO\nDROP USER [a]]]\n");
        let sql = asked(&user, ScriptAs::Create);
        assert!(
            sql.contains("FROM [d]]b].sys.database_principals AS p"),
            "{sql}"
        );
        for (row, expected) in [
            (
                ["S", "d'o", "1", "lo]g", "NULL"],
                "CREATE USER [a]]] FOR LOGIN [lo]]g] WITH DEFAULT_SCHEMA = [d'o];",
            ),
            (
                ["S", "dbo", "1", "NULL", "NULL"],
                "-- Its login isn't there, or isn't visible to this one.\n\
                 CREATE USER [a]]] FOR LOGIN <login> WITH DEFAULT_SCHEMA = [dbo];",
            ),
            (
                ["S", "dbo", "0", "NULL", "NULL"],
                "CREATE USER [a]]] WITHOUT LOGIN WITH DEFAULT_SCHEMA = [dbo];",
            ),
            (
                ["S", "dbo", "2", "NULL", "NULL"],
                "-- Its password can't be read: type one in its place, between quotes.\n\
                 CREATE USER [a]]] WITH PASSWORD = <password>, DEFAULT_SCHEMA = [dbo];",
            ),
            (["G", "NULL", "3", "NULL", "NULL"], "CREATE USER [a]]];"),
            (
                ["X", "dbo", "4", "NULL", "NULL"],
                "CREATE USER [a]]] FROM EXTERNAL PROVIDER WITH DEFAULT_SCHEMA = [dbo];",
            ),
            (
                ["C", "NULL", "0", "x", "ce]rt"],
                "CREATE USER [a]]] FOR CERTIFICATE [ce]]rt];",
            ),
            (
                ["K", "NULL", "0", "NULL", "key"],
                "CREATE USER [a]]] FOR ASYMMETRIC KEY [key];",
            ),
        ] {
            assert_eq!(
                made(&user, ScriptAs::Create, &[&row]),
                format!("USE [d]]b]\nGO\n{expected}\n")
            );
        }
    }

    #[test]
    fn a_role_keeps_its_owner() {
        for (kind, home, words, view) in [
            (
                Folder::Roles,
                "[d]]b]",
                "ROLE",
                "[d]]b].sys.database_principals",
            ),
            (
                Folder::ServerRoles,
                "[master]",
                "SERVER ROLE",
                "sys.server_principals",
            ),
        ] {
            let role = principal(kind, "r]");
            assert_eq!(
                dropped(&role),
                format!("USE {home}\nGO\n-- Fails while it has members.\nDROP {words} [r]]]\n")
            );
            assert!(asked(&role, ScriptAs::Create).contains(&format!("FROM {view} AS p")));
            assert_eq!(
                made(&role, ScriptAs::Create, &[&["o]"]]),
                format!("USE {home}\nGO\nCREATE {words} [r]]] AUTHORIZATION [o]]]\n")
            );
            assert_eq!(
                made(&role, ScriptAs::Create, &[&["NULL"]]),
                format!("USE {home}\nGO\nCREATE {words} [r]]]\n")
            );
        }
    }
}
