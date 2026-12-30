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

/// Text for the editor, or the query whose rows [`Node::finish`] needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Script {
    Ready(String),
    Definition(String),
    Columns(String),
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
        let database = self.database.as_deref().unwrap_or_default();
        match action {
            Action::SelectTop => Script::Ready(
                self.in_database(&format!("SELECT TOP (1000) *\nFROM {}\n", self.qualified())),
            ),
            Action::ScriptDrop => Script::Ready(self.in_database(&self.drop_statement())),
            Action::ScriptCreate if self.kind == Kind::Table => {
                Script::Definition(table_script::query(database, &self.schema, &self.name))
            }
            Action::ScriptCreate | Action::ScriptAlter => Script::Definition(self.module_query()),
            Action::ScriptInsert
            | Action::ScriptUpdate
            | Action::ScriptDelete
            | Action::Execute => {
                let folder = match action {
                    Action::Execute => Folder::Parameters,
                    _ => Folder::Columns,
                };
                let folder = &folders(Some(database), Some(self), &[folder])[0];
                match folder.children() {
                    Children::Query(sql) => Script::Columns(sql),
                    _ => Script::Ready(String::new()),
                }
            }
        }
    }

    /// The text from the rows of the query [`script`](Self::script) gave.
    /// `None` when they lack what it needs: an encrypted module, or no
    /// permission to see its definition.
    pub fn finish(&self, action: Action, rows: &ResultSet) -> Option<String> {
        if !self.actions().contains(&action) {
            return None;
        }
        let text = match action {
            Action::SelectTop | Action::ScriptDrop => return None,
            Action::ScriptCreate if self.kind == Kind::Table => {
                let database = self.database.as_deref()?;
                return table_script::create(database, &self.schema, &self.name, rows);
            }
            Action::ScriptCreate | Action::ScriptAlter => module(action, rows)?,
            Action::ScriptInsert => insert(&self.qualified(), rows)?,
            Action::ScriptUpdate => update(&self.qualified(), rows)?,
            Action::ScriptDelete => {
                let condition = condition(rows)?;
                format!("DELETE FROM {}\n{condition}", self.qualified())
            }
            Action::Execute => execute(&self.qualified(), rows),
        };
        Some(self.in_database(&text))
    }

    fn qualified(&self) -> String {
        qualified(&self.schema, &self.name)
    }

    fn in_database(&self, text: &str) -> String {
        let database = self.database.as_deref().unwrap_or_default();
        format!("USE {}\nGO\n{text}", ident(database))
    }

    fn drop_statement(&self) -> String {
        let what = match self.kind {
            Kind::View => "VIEW",
            Kind::Synonym => "SYNONYM",
            Kind::Procedure => "PROCEDURE",
            Kind::Function => "FUNCTION",
            Kind::Type => "TYPE",
            Kind::Sequence => "SEQUENCE",
            Kind::Trigger => "TRIGGER",
            Kind::DatabaseTrigger => {
                return format!("DROP TRIGGER {} ON DATABASE\n", ident(&self.name));
            }
            _ => "TABLE",
        };
        format!("DROP {what} {}\n", self.qualified())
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

fn module(action: Action, rows: &ResultSet) -> Option<String> {
    let row = rows.rows.first()?;
    let mut definition = cell(row, 0)?.trim_end().to_string();
    if action == Action::ScriptAlter {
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
}
