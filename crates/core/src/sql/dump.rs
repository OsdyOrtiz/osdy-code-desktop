//! A script of a database's objects, of its tables' rows, or of both, as
//! Management Studio's "Generate Scripts".
//!
//! [`Dump`] says what to run and what to write, a piece at a time, and never
//! has a table's rows whole. The rows are read by [`TableData`]'s own query,
//! where the server gives every value in a form that loses nothing: texts and
//! `float` as their bytes, dates in the ISO order.
//!
//! No value has a line break, a control character or a `$(` in the script:
//! sqlcmd changes line breaks and replaces `$(names)` even inside quotes, a
//! `GO` alone on a line ends a batch, and the server drops a `\` before a line
//! break. What isn't a value (a name, a module's code) goes as it is.
//!
//! The file has to be UTF-8 with its mark (BOM), which Management Studio and
//! sqlcmd need to read it right.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::fmt;

use super::catalog::{Folder, Kind, Node, Script, ScriptAs, created, folder_of};
use super::results::ResultSet;
use super::table_script::{self, cell, flag, one_line, part, union};
use super::{ident, literal, qualified};

mod data;
pub mod structure;

pub use data::{NoData, TableData, Unreadable, columns_query};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub database: String,
    /// As the explorer has them; the ones chosen twice go once.
    pub objects: Vec<Node>,
    pub structure: bool,
    /// Of the tables.
    pub data: bool,
    pub options: Options,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Drops what has the same names where the script runs, with its rows.
    /// Only with the structure.
    pub drop_existing: bool,
    /// `USE [database]`; without it, the script runs wherever it is opened.
    pub use_database: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            drop_existing: false,
            use_database: true,
        }
    }
}

/// What the script says of where it comes from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Origin {
    pub server: String,
    /// With its time.
    pub date: String,
}

/// A table's rows and size, to warn before a big one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Size {
    pub schema: String,
    pub name: String,
    /// Near the real number: the server doesn't count them for this.
    pub rows: u64,
    /// Reserved, with its indexes.
    pub bytes: u64,
}

/// What to do next to write the script.
#[derive(Debug)]
pub enum Step {
    Write(String),
    /// Run it and give its rows to [`Dump::answer`].
    Query(String),
    /// Run its [`select`](TableData::select), and write its header, its rows
    /// as they come and its footer.
    Rows(Box<TableData>),
    End,
}

/// The last line of a whole script.
const END: &str = "-- End of the script.";

/// What the session that creates all this needs.
pub(super) const SETTINGS: &str = "SET ANSI_NULLS, ANSI_PADDING, ANSI_WARNINGS, ARITHABORT, \
    CONCAT_NULL_YIELDS_NULL, QUOTED_IDENTIFIER ON;\nSET NUMERIC_ROUNDABORT OFF;\n\
    SET NOCOUNT ON;\nSET XACT_ABORT ON;";

/// In the rows of [`Plan::query`], schema and name of what depends on another
/// and of that other.
const FROM: [usize; 2] = [1, 2];
const TO: [usize; 2] = [3, 4];

impl Plan {
    /// What [`Dump::new`] has to know of the database.
    pub fn query(&self) -> String {
        let db = &ident(&self.database);
        // A check or a default is part of its table.
        let owner = "COALESCE(NULLIF(CASE WHEN r.type IN ('C', 'D') \
                     THEN r.parent_object_id END, 0), r.object_id)";
        union(&[
            part(
                "N'snapshot'",
                "0",
                "0",
                &["CASE WHEN d.snapshot_isolation_state = 1 THEN 1 ELSE 0 END"],
                format!(
                    "FROM sys.databases AS d\nWHERE d.name = {}",
                    literal(&self.database)
                ),
            ),
            part(
                "N'uses'",
                "d.referencing_id",
                "d.referenced_id",
                &[
                    "s.name",
                    "o.name",
                    "ts.name",
                    "t.name",
                    "CONVERT(int, d.is_schema_bound_reference)",
                ],
                format!(
                    "FROM {db}.sys.sql_expression_dependencies AS d\n\
                     JOIN {db}.sys.objects AS r ON r.object_id = d.referencing_id\n\
                     JOIN {db}.sys.objects AS o ON o.object_id = {owner}\n\
                     JOIN {db}.sys.schemas AS s ON s.schema_id = o.schema_id\n\
                     JOIN {db}.sys.objects AS t ON t.object_id = d.referenced_id\n\
                     JOIN {db}.sys.schemas AS ts ON ts.schema_id = t.schema_id\n\
                     WHERE d.referencing_class = 1 AND d.referenced_class = 1"
                ),
            ),
            part(
                "N'foreign'",
                "f.object_id",
                "0",
                &[
                    "s.name",
                    "o.name",
                    "ts.name",
                    "t.name",
                    "f.name",
                    "f.is_disabled",
                    "f.is_not_trusted",
                ],
                format!(
                    "FROM {db}.sys.foreign_keys AS f\n\
                     JOIN {db}.sys.objects AS o ON o.object_id = f.parent_object_id\n\
                     JOIN {db}.sys.schemas AS s ON s.schema_id = o.schema_id\n\
                     JOIN {db}.sys.objects AS t ON t.object_id = f.referenced_object_id\n\
                     JOIN {db}.sys.schemas AS ts ON ts.schema_id = t.schema_id"
                ),
            ),
            // What goes with a table or a view and `CREATE` doesn't bring back.
            part(
                "N'with'",
                "g.object_id",
                "0",
                &["s.name", "p.name", "g.name", "N'TRIGGER'"],
                format!(
                    "FROM {db}.sys.triggers AS g\n\
                     JOIN {db}.sys.objects AS p ON p.object_id = g.parent_id\n\
                     JOIN {db}.sys.schemas AS s ON s.schema_id = p.schema_id\n\
                     WHERE g.parent_class = 1 AND g.is_ms_shipped = 0"
                ),
            ),
            part(
                "N'with'",
                "i.object_id",
                "i.index_id",
                &["s.name", "v.name", "i.name", "N'INDEX'"],
                format!(
                    "FROM {db}.sys.indexes AS i\n\
                     JOIN {db}.sys.views AS v ON v.object_id = i.object_id\n\
                     JOIN {db}.sys.schemas AS s ON s.schema_id = v.schema_id\n\
                     WHERE i.type > 0 AND i.is_hypothetical = 0"
                ),
            ),
            special_tables(db),
            special_columns(db),
        ])
    }

    /// The chosen tables' rows and sizes, for [`parse_sizes`]; `None` without
    /// tables.
    pub fn sizes_query(&self) -> Option<String> {
        let db = &ident(&self.database);
        let tables = self.objects.iter().filter(|node| is_table(node));
        let tables: Vec<_> = tables
            .map(|node| format!("({}, {})", literal(&node.schema), literal(&node.name)))
            .collect();
        (!tables.is_empty()).then(|| {
            format!(
                "SELECT s.name AS schema_name, o.name AS name,\n\
                 (SELECT SUM(p.rows) FROM {db}.sys.partitions AS p\n\
                 WHERE p.object_id = o.object_id AND p.index_id IN (0, 1)) AS row_count,\n\
                 (SELECT SUM(a.total_pages) * 8192 FROM {db}.sys.partitions AS p\n\
                 JOIN {db}.sys.allocation_units AS a ON a.container_id = \
                 CASE a.type WHEN 2 THEN p.partition_id ELSE p.hobt_id END\n\
                 WHERE p.object_id = o.object_id) AS bytes\n\
                 FROM {db}.sys.objects AS o\n\
                 JOIN {db}.sys.schemas AS s ON s.schema_id = o.schema_id\n\
                 JOIN (VALUES {}) AS w (schema_name, name)\n\
                 ON w.schema_name = s.name COLLATE Latin1_General_BIN2 \
                 AND w.name = o.name COLLATE Latin1_General_BIN2\n\
                 WHERE o.type = 'U'\nORDER BY s.name, o.name;",
                tables.join(", ")
            )
        })
    }
}

/// The tables that aren't plain ones: this script would make them so. The
/// server refuses to drop some of them. Each name came with a version of the
/// server, and an older one takes the 0 outside.
fn special_tables(db: &str) -> String {
    let kinds = [
        ("temporal_type", "SYSTEM_VERSIONING"),
        ("is_memory_optimized", "MEMORY_OPTIMIZED"),
        ("is_external", "EXTERNAL"),
        ("ledger_type", "LEDGER"),
        ("is_node", "NODE"),
        ("is_edge", "EDGE"),
        ("is_filetable", "FILETABLE"),
    ];
    let cases = kinds.map(|(name, kind)| {
        format!(
            "WHEN (SELECT CONVERT(int, {name}) FROM {db}.sys.tables AS x \
             WHERE x.object_id = t.object_id) > 0 THEN N'{kind}'"
        )
    });
    let older = kinds.map(|(name, _)| format!("0 AS {name}"));
    part(
        "N'with'",
        "k.object_id",
        "0",
        &["k.schema_name", "k.name", "NULL", "k.kind"],
        format!(
            "FROM (SELECT t.object_id, s.name AS schema_name, t.name, CASE {} END AS kind\n\
             FROM (SELECT {}) AS older\nCROSS JOIN {db}.sys.tables AS t\n\
             JOIN {db}.sys.schemas AS s ON s.schema_id = t.schema_id) AS k\n\
             WHERE k.kind IS NOT NULL",
            cases.join("\n"),
            older.join(", ")
        ),
    )
}

/// The columns with something that this script doesn't write.
fn special_columns(db: &str) -> String {
    let newer = |name: &str| {
        format!(
            "(SELECT CONVERT(int, {name}) FROM {db}.sys.columns AS x \
             WHERE x.object_id = c.object_id AND x.column_id = c.column_id)"
        )
    };
    part(
        "N'with'",
        "k.object_id",
        "k.column_id",
        &["k.schema_name", "k.table_name", "k.name", "k.kind"],
        format!(
            "FROM (SELECT c.object_id, c.column_id, s.name AS schema_name, t.name AS table_name, \
             c.name,\nCASE WHEN {} > 0 THEN N'MASKED' WHEN {} > 0 THEN N'ENCRYPTED'\n\
             WHEN c.xml_collection_id <> 0 THEN N'XML SCHEMA COLLECTION'\n\
             WHEN c.rule_object_id <> 0 THEN N'RULE' END AS kind\n\
             FROM (SELECT 0 AS is_masked, 0 AS encryption_type) AS older\n\
             CROSS JOIN {db}.sys.columns AS c\n\
             JOIN {db}.sys.tables AS t ON t.object_id = c.object_id\n\
             JOIN {db}.sys.schemas AS s ON s.schema_id = t.schema_id) AS k\n\
             WHERE k.kind IS NOT NULL",
            newer("is_masked"),
            newer("encryption_type")
        ),
    )
}

/// The tables with rows that a security policy may hide from whoever reads
/// them, even their owner. Security policies came with SQL Server 2016: as a
/// text, an older one doesn't look at what it lacks. It has to run in
/// `database`.
fn filters_query(database: &str) -> String {
    let db = &ident(database);
    let found = format!(
        "SELECT v.sure, f.schema_name, f.name
FROM (SELECT CASE WHEN 1 IN (HAS_PERMS_BY_NAME(NULL, N'DATABASE', N'VIEW DEFINITION'),
    HAS_PERMS_BY_NAME(NULL, N'DATABASE', N'ALTER ANY SECURITY POLICY')) THEN 1 ELSE 0 END AS sure) AS v
LEFT JOIN (SELECT s.name AS schema_name, o.name
    FROM {db}.sys.security_predicates AS p
    JOIN {db}.sys.security_policies AS y ON y.object_id = p.object_id AND y.is_enabled = 1
    JOIN {db}.sys.objects AS o ON o.object_id = p.target_object_id
    JOIN {db}.sys.schemas AS s ON s.schema_id = o.schema_id
    WHERE p.predicate_type = 0) AS f ON 1 = 1;"
    );
    format!(
        "IF EXISTS (SELECT 1 FROM {db}.sys.all_objects WHERE name = N'security_predicates')
    EXEC ({});
ELSE
    SELECT 1 AS sure, NULL AS schema_name, NULL AS name;",
        literal(&found)
    )
}

pub fn parse_sizes(rows: &ResultSet) -> Vec<Size> {
    let rows = rows.rows.iter().filter_map(|row| {
        let number = |at| cell(row, at)?.parse().ok();
        Some(Size {
            schema: cell(row, 0)?.into(),
            name: cell(row, 1)?.into(),
            rows: number(2).unwrap_or_default(),
            bytes: number(3).unwrap_or_default(),
        })
    });
    rows.collect()
}

/// What a script can have of a database, for [`parse_objects`]: all of it in one
/// query, as asking for each table's triggers would take one for each.
pub fn objects_query(database: &str) -> String {
    let db = &ident(database);
    // The folder, and then the columns of its own query.
    let listed = |folder: Folder, values: &[&str], from: String| {
        let schema = if folder == Folder::DatabaseTriggers {
            "NULL"
        } else {
            "s.name"
        };
        let values: Vec<_> = [schema, "o.name"].iter().chain(values).copied().collect();
        let position = match schema {
            "NULL" => "ROW_NUMBER() OVER (ORDER BY o.name)",
            _ => "ROW_NUMBER() OVER (ORDER BY s.name, o.name)",
        };
        part(&format!("N'{folder:?}'"), "0", position, &values, from)
    };
    let objects = |folder, view: &str, values: &[&str], filter: &str| {
        let from = format!(
            "FROM {db}.sys.{view} AS o\n\
             JOIN {db}.sys.schemas AS s ON s.schema_id = o.schema_id\n\
             WHERE o.is_ms_shipped = 0{filter}"
        );
        listed(folder, values, from)
    };
    union(&[
        objects(Folder::Tables, "tables", &[], ""),
        objects(Folder::Views, "views", &[], ""),
        objects(Folder::Procedures, "procedures", &[], ""),
        objects(
            Folder::Functions,
            "objects",
            &[],
            " AND o.type IN ('FN', 'IF', 'TF', 'FS', 'FT')",
        ),
        objects(Folder::Sequences, "sequences", &[], ""),
        objects(Folder::Synonyms, "synonyms", &["o.base_object_name"], ""),
        listed(
            Folder::Triggers,
            &[
                "CONVERT(int, o.is_disabled)",
                "CASE p.type WHEN 'V' THEN N'Views' ELSE N'Tables' END",
                "p.name",
            ],
            format!(
                "FROM {db}.sys.triggers AS o\n\
                 JOIN {db}.sys.objects AS p ON p.object_id = o.parent_id\n\
                 JOIN {db}.sys.schemas AS s ON s.schema_id = p.schema_id\n\
                 WHERE o.parent_class = 1 AND o.is_ms_shipped = 0"
            ),
        ),
        listed(
            Folder::DatabaseTriggers,
            &["CONVERT(int, o.is_disabled)"],
            format!(
                "FROM {db}.sys.triggers AS o\nWHERE o.parent_class = 0 AND o.is_ms_shipped = 0"
            ),
        ),
        listed(
            Folder::Types,
            &[
                "NULL",
                "b.name",
                "0",
                "o.max_length",
                "o.precision",
                "o.scale",
                "CONVERT(int, o.is_table_type)",
            ],
            format!(
                "FROM {db}.sys.types AS o\n\
                 JOIN {db}.sys.schemas AS s ON s.schema_id = o.schema_id\n\
                 LEFT JOIN {db}.sys.types AS b ON b.user_type_id = o.system_type_id\n\
                 WHERE o.is_user_defined = 1"
            ),
        ),
    ])
}

/// The same nodes the explorer has, from the rows of [`objects_query`].
pub fn parse_objects(database: &str, rows: &ResultSet) -> Vec<Node> {
    const FOLDERS: [Folder; 9] = [
        Folder::Tables,
        Folder::Views,
        Folder::Procedures,
        Folder::Functions,
        Folder::Sequences,
        Folder::Synonyms,
        Folder::Triggers,
        Folder::DatabaseTriggers,
        Folder::Types,
    ];
    let folder = |row: &[Option<String>], at| {
        let name = cell(row, at)?;
        FOLDERS.into_iter().find(|kind| format!("{kind:?}") == name)
    };
    let one = |folder: Folder, parent: Option<&Node>, row: &[Option<String>]| {
        let mut only = ResultSet::default();
        only.push(row.to_vec());
        folder_of(database, parent, folder).parse(&only).pop()
    };
    let nodes = rows.rows.iter().filter_map(|row| {
        let kind = folder(row, 0)?;
        let parent = if kind == Folder::Triggers {
            let named = [row.get(1)?.clone(), row.get(5)?.clone()];
            Some(one(folder(row, 4)?, None, &named)?)
        } else {
            None
        };
        one(kind, parent.as_ref(), row.get(1..)?)
    });
    nodes.collect()
}

fn is_table(node: &Node) -> bool {
    node.kind() == Kind::Table
}

/// Something the script doesn't have, or not as it is. Written as its comment
/// says it, in English.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftOut {
    /// The object, as a script names it, on one line.
    pub name: String,
    pub why: LeftOutWhy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeftOutWhy {
    /// It has no data, and only the data was asked for.
    OnlyData,
    /// No script is written for this kind, as a table type.
    Kind(Kind),
    /// Encrypted, or the login may not see its definition.
    Hidden,
    /// Its definition creates this name, not its own: the script would drop one
    /// and create the other.
    OtherName(String),
    /// The table is there without this part, in SQL's words:
    /// `[FK] (FOREIGN KEY)`.
    Part(String),
    /// The table is there without its rows.
    NoData(NoData),
    /// The rows are there. Without the `UNMASK` permission, what they have in
    /// these columns is the mask.
    Masked(Vec<String>),
}

impl fmt::Display for LeftOut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = &self.name;
        match &self.why {
            LeftOutWhy::OnlyData => write!(f, "{name} (only the data was asked for)"),
            LeftOutWhy::Kind(kind) => write!(f, "{name} ({kind:?})"),
            LeftOutWhy::Hidden => write!(
                f,
                "{name}: encrypted, or this login may not see its definition"
            ),
            LeftOutWhy::OtherName(other) => {
                write!(
                    f,
                    "{name}: its definition creates {other}, as after sp_rename"
                )
            }
            LeftOutWhy::Part(part) => write!(f, "{name}: {part}"),
            LeftOutWhy::NoData(why) => write!(f, "the data of {name}: {why}"),
            LeftOutWhy::Masked(columns) => {
                write!(f, "the unmasked values of {name}: {}", columns.join(", "))
            }
        }
    }
}

/// The script being written.
#[derive(Debug)]
pub struct Dump {
    plan: Plan,
    /// The objects, each once.
    objects: Vec<Node>,
    jobs: VecDeque<Job>,
    /// Foreign keys and checks, for after the rows.
    constraints: Vec<String>,
    left_out: Vec<LeftOut>,
    /// What can't be written as it was asked for: a table that isn't made, or,
    /// when the script drops what there is, anything it wouldn't give back.
    kept: BTreeSet<usize>,
    /// Read before the drops, which only take what is here.
    made: HashMap<usize, String>,
    read: HashMap<usize, Box<TableData>>,
    /// The constraints of each table.
    own: HashMap<usize, Vec<String>>,
    /// The foreign keys that can be written again, by table and name.
    keys: HashMap<(usize, String), Vec<String>>,
    links: Links,
    /// The tables whose rows may be hidden; `None` when nobody knows.
    filtered: Option<HashSet<(String, String)>>,
    without_data: Vec<String>,
    snapshot: bool,
}

#[derive(Debug)]
enum Job {
    Write(String),
    /// Asks for what [`Job::Create`] and [`Job::Data`] write, for later.
    AskFilters,
    AskCreate(usize),
    AskData(usize),
    /// What goes, last first, with the check that no table is left.
    Drops(Vec<usize>),
    Create(usize),
    /// Asks for the table's columns, and then its rows are read.
    Data(usize),
    Rows(Box<TableData>),
    Constraints,
    End,
}

/// What ties the objects, by their place, to each other and to what isn't in
/// the script.
#[derive(Debug, Default)]
struct Links {
    uses: Vec<Vec<usize>>,
    foreign: Vec<Foreign>,
    /// Who keeps the other from being dropped, with `SCHEMABINDING`.
    bound: Vec<(usize, usize)>,
    /// A trigger and what it goes with.
    triggers: Vec<(usize, usize)>,
    /// What each would lose if it was dropped, or doesn't let it be: in SQL's
    /// words.
    lost: Vec<(usize, String)>,
}

/// A foreign key between two of the objects.
#[derive(Debug)]
struct Foreign {
    from: usize,
    to: usize,
    name: String,
    disabled: bool,
    untrusted: bool,
}

impl Dump {
    /// `answer`: the rows of the plan's [`query`](Plan::query).
    pub fn new(plan: Plan, answer: &ResultSet, origin: &Origin) -> Self {
        let mut objects = plan.objects.clone();
        objects.sort_by_cached_key(|node| (rank(node.kind()), node.key()));
        objects.dedup_by_key(|node| node.key());
        let allowed = |row: &Vec<_>| cell(row, 0) == Some("snapshot") && flag(row, 1);
        let mut dump = Self {
            snapshot: plan.data && answer.rows.iter().any(allowed),
            plan,
            objects,
            jobs: VecDeque::new(),
            constraints: Vec::new(),
            left_out: Vec::new(),
            links: Links::default(),
            filtered: None,
            kept: BTreeSet::new(),
            made: HashMap::new(),
            read: HashMap::new(),
            own: HashMap::new(),
            keys: HashMap::new(),
            without_data: Vec::new(),
        };
        dump.arrange(answer, origin);
        dump
    }

    fn arrange(&mut self, answer: &ResultSet, origin: &Origin) {
        self.links = self.links(answer);
        let all = 0..self.objects.len();
        let mut points_to = vec![Vec::new(); all.len()];
        for key in &self.links.foreign {
            points_to[key.from].push(key.to);
        }
        let uses = std::mem::take(&mut self.links.uses);
        let tables = all.clone().filter(|at| is_table(&self.objects[*at]));
        let tables = in_order(tables.collect(), &points_to);

        self.write(self.header(origin));
        if self.plan.structure {
            // What the tables use goes with them.
            let first = |at: &usize| rank(self.objects[*at].kind()) <= rank(Kind::Table);
            let with_tables = in_order(all.clone().filter(first).collect(), &uses);
            let mut order = in_order(with_tables.iter().copied().chain(all).collect(), &uses);
            if self.plan.options.drop_existing {
                if self.plan.data {
                    self.jobs.push_back(Job::AskFilters);
                    let tables = tables.iter().copied();
                    self.jobs.extend(tables.map(Job::AskData));
                }
                self.jobs.extend(order.iter().copied().map(Job::AskCreate));
                self.jobs.push_back(Job::Drops(order.clone()));
            } else if self.plan.data {
                self.write(self.not_there(&tables));
            }
            self.write(self.schemas());
            let rest = order.split_off(with_tables.len());
            self.jobs.extend(order.into_iter().map(Job::Create));
            if self.plan.data {
                self.jobs.extend(tables.into_iter().map(Job::Data));
            }
            self.jobs.push_back(Job::Constraints);
            self.jobs.extend(rest.into_iter().map(Job::Create));
        } else {
            let others = self.objects.iter().filter(|node| !is_table(node));
            let others: Vec<_> = others.map(Node::sql_name).collect();
            for name in others {
                let comment = self.leave_out(&name, LeftOutWhy::OnlyData);
                self.write(comment);
            }
            if self.plan.data {
                let (off, on) = self.switches(&tables);
                self.write(off);
                self.jobs.extend(tables.into_iter().map(Job::Data));
                self.write(on);
            }
        }
        self.jobs.push_back(Job::End);
    }

    /// Whoever finds [`END`] there has all that was asked for.
    fn end(&self) -> String {
        let lacking = self.lacking();
        let names = lacking.join(", ");
        let end = if lacking.is_empty() {
            END.to_owned()
        } else if lacking.len() == self.without_data.len() {
            format!("-- NOT WHOLE: it doesn't have all the real data of {names}")
        } else {
            format!("-- NOT WHOLE: it lacks all or part of {names}")
        };
        format!("SET NOEXEC OFF;\nGO\n{end}\n")
    }

    fn links(&self, answer: &ResultSet) -> Links {
        // A type can have the name of a table.
        let own = self.objects.iter().enumerate();
        let own = own.filter(|(_, node)| node.kind() != Kind::Type);
        let known: HashMap<_, _> = own
            .map(|(at, node)| ((node.schema.as_str(), node.name.as_str()), at))
            .collect();
        let end = |row: &[Option<String>], [schema, name]: [usize; 2]| {
            let named = (cell(row, schema)?, cell(row, name)?);
            known.get(&named).copied()
        };
        let mut links = Links {
            uses: vec![Vec::new(); self.objects.len()],
            ..Links::default()
        };
        for row in &answer.rows {
            let from = end(row, FROM);
            let text = |at| cell(row, at).unwrap_or_default();
            let named = || qualified(text(FROM[0]), text(FROM[1]));
            if cell(row, 0) == Some("with") {
                let Some(at) = from else { continue };
                let what = cell(row, 3);
                let trigger = known.get(&(text(FROM[0]), what.unwrap_or_default()));
                match trigger.filter(|_| text(4) == "TRIGGER") {
                    Some(trigger) => links.triggers.push((*trigger, at)),
                    None => {
                        let what = what.map(|name| format!("{} ", ident(name)));
                        let what = format!("{}({})", what.unwrap_or_default(), text(4));
                        links.lost.push((at, what));
                    }
                }
                continue;
            }
            let Some(to) = end(row, TO) else { continue };
            match (cell(row, 0), from, cell(row, 5)) {
                (Some("uses"), Some(from), _) => {
                    links.uses[from].push(to);
                    if flag(row, 5) && from != to {
                        links.bound.push((from, to));
                    }
                }
                (Some("uses"), None, Some("1")) => {
                    links
                        .lost
                        .push((to, format!("{} (SCHEMABINDING)", named())));
                }
                (Some("foreign"), Some(from), Some(name)) => links.foreign.push(Foreign {
                    from,
                    to,
                    name: name.to_owned(),
                    disabled: flag(row, 6),
                    untrusted: flag(row, 7),
                }),
                (Some("foreign"), None, Some(name)) => {
                    let what = format!("{}.{} (FOREIGN KEY)", named(), ident(name));
                    links.lost.push((to, what));
                }
                _ => {}
            }
        }
        links
    }

    fn header(&self, origin: &Origin) -> String {
        let plan = &self.plan;
        let what = match (plan.structure, plan.data) {
            (true, true) => "Structure and data",
            (true, false) => "Structure",
            _ => "Data",
        };
        let mut text = format!(
            "-- {what} of {} on {}, {}.\n\
             -- It is whole only if its last line is \"{END}\"\n\
             -- What couldn't be written is under \"Not scripted\" or \"Not here\".\n",
            one_line(&ident(&plan.database)),
            one_line(&origin.server),
            one_line(&origin.date),
        );
        if plan.structure {
            text.push_str(
                "-- Never here: users, permissions, extended properties, triggers that weren't \
                 chosen, and of a table\n-- its masks, filegroups, compression, temporal history, NOT \
                 FOR REPLICATION and other storage options.\n",
            );
            // With the drops it isn't here, and is named with its reason.
            if !plan.options.drop_existing {
                text.push_str("-- A module renamed with sp_rename has its old name.\n");
            }
        }
        if plan.data {
            text.push_str(if self.snapshot {
                "-- All the rows are of the same moment (SNAPSHOT isolation).\n"
            } else {
                "-- The tables were read one after the other, without stopping who writes: rows \
                 changed meanwhile\n-- can be missing, repeated, or not match another table's.\n"
            });
            text.push_str(
                "-- Rows and values are the ones the login could see: row-level security and \
                 masks apply.\n",
            );
        }
        if plan.data && !plan.structure {
            text.push_str(
                "-- It adds to what the tables have, and their triggers run. The rows these point \
                 to in other tables must be there.\n",
            );
        }
        text.push_str("-- With sqlcmd: -x, so that $(names) stay as they are.\n");
        if plan.options.use_database {
            text.push_str(&format!("USE {}\nGO\n", ident(&plan.database)));
            text.push_str(&stop_if(
                &format!("DB_NAME() <> {}", literal(&plan.database)),
                "the database %s is not open here",
                &plan.database,
            ));
        }
        text.push_str(SETTINGS);
        text.push_str("\nGO\n");
        text
    }

    /// The last ones first, so that nothing is dropped while it is used; and
    /// nothing that the script doesn't make again.
    fn drops(&self, order: &[usize]) -> String {
        let mut text = "-- What has these names here is dropped, with its rows.\n".to_owned();
        if !self.kept.is_empty() {
            text.push_str(&format!(
                "-- Not dropped, as this script doesn't have them whole: {}\n",
                self.kept().join(", ")
            ));
        }
        let goes = |at: &usize| !self.kept.contains(at);
        let keys = self.links.foreign.iter();
        for key in keys.filter(|key| key.from != key.to && goes(&key.to)) {
            let table = &self.objects[key.from];
            text.push_str(&format!(
                "IF OBJECT_ID({}, N'F') IS NOT NULL\n    ALTER TABLE {} DROP CONSTRAINT {}\nGO\n",
                literal(&qualified(&table.schema, &key.name)),
                table.qualified(),
                ident(&key.name)
            ));
        }
        let order = order.iter().rev().filter(|at| goes(at));
        for node in order.map(|at| &self.objects[*at]) {
            let Script::Ready(drop) = node.script_for(ScriptAs::Drop) else {
                continue;
            };
            let Some(drop) = drop.strip_prefix(&node.in_database("")) else {
                continue;
            };
            let name = literal(&node.qualified());
            let there = match node.kind() {
                Kind::Type => format!("TYPE_ID({name}) IS NOT NULL"),
                Kind::DatabaseTrigger => format!(
                    "EXISTS (SELECT 1 FROM sys.triggers WHERE parent_class = 0 AND name = {})",
                    literal(&node.name)
                ),
                _ => format!("OBJECT_ID({name}) IS NOT NULL"),
            };
            text.push_str(&format!("IF {there}\n    {drop}GO\n"));
        }
        text
    }

    /// Without it, the rows would be added to a table that already existed.
    fn not_there(&self, tables: &[usize]) -> String {
        let guards = tables.iter().map(|at| {
            let name = self.objects[*at].qualified();
            stop_if(
                &format!("OBJECT_ID({}) IS NOT NULL", literal(&name)),
                "%s already exists here",
                &name,
            )
        });
        guards.collect()
    }

    fn schemas(&self) -> String {
        batches(self.schema_statements())
    }

    fn schema_statements(&self) -> Vec<String> {
        let names: BTreeSet<_> = self.objects.iter().map(|node| &*node.schema).collect();
        let names = names
            .into_iter()
            .filter(|name| !matches!(*name, "" | "dbo"));
        names
            .map(|name| {
                format!(
                    "IF SCHEMA_ID({}) IS NULL\n    EXEC({});",
                    literal(name),
                    literal(&format!("CREATE SCHEMA {}", ident(name)))
                )
            })
            .collect()
    }

    /// For tables that exist: what turns off and on again the foreign keys
    /// that no order of the tables satisfies, as a table's to itself.
    fn switches(&self, order: &[usize]) -> (String, String) {
        let place = |table| order.iter().position(|at| *at == table);
        let (mut off, mut on) = (String::new(), String::new());
        for key in self.links.foreign.iter().filter(|key| !key.disabled) {
            if place(key.to) < place(key.from) {
                continue;
            }
            let (table, name) = (self.objects[key.from].qualified(), ident(&key.name));
            off.push_str(&format!(
                "ALTER TABLE {table} NOCHECK CONSTRAINT {name};\nGO\n"
            ));
            let check = if key.untrusted { "NOCHECK" } else { "CHECK" };
            on.push_str(&format!(
                "ALTER TABLE {table} WITH {check} CHECK CONSTRAINT {name};\nGO\n"
            ));
        }
        if !off.is_empty() {
            off.insert_str(
                0,
                "-- Off while the rows load, as some point to later ones, and on again at the \
                 end.\n",
            );
        }
        (off, on)
    }

    fn write(&mut self, text: String) {
        if !text.is_empty() {
            self.jobs.push_back(Job::Write(text));
        }
    }

    /// Its comment.
    fn leave_out(&mut self, name: &str, why: LeftOutWhy) -> String {
        let left = LeftOut {
            name: one_line(name),
            why,
        };
        let comment = format!("-- Not scripted: {}\n", one_line(&left.to_string()));
        self.left_out.push(left);
        comment
    }

    /// To run before the first [`Step::Rows`], in the session that reads them:
    /// all the tables are then read as they are at the first one. It keeps
    /// nobody from writing, though the server has to keep the old versions of
    /// what changes meanwhile. Empty when the database doesn't allow it: the
    /// other ways to the same moment make everyone wait, so none is used.
    pub fn before(&self) -> &'static str {
        if self.snapshot {
            "SET TRANSACTION ISOLATION LEVEL SNAPSHOT;\nBEGIN TRANSACTION;"
        } else {
            ""
        }
    }

    /// To run when it ends or stops.
    pub fn after(&self) -> &'static str {
        if self.snapshot {
            "IF @@TRANCOUNT > 0 COMMIT TRANSACTION;\n\
             SET TRANSACTION ISOLATION LEVEL READ COMMITTED;"
        } else {
            ""
        }
    }

    /// What isn't in the script so far, as its comments say, and the masked
    /// columns of what is.
    pub fn left_out(&self) -> &[LeftOut] {
        &self.left_out
    }

    /// The tables whose data was asked for and isn't in the script.
    pub fn without_data(&self) -> &[String] {
        &self.without_data
    }

    /// [`without_data`](Self::without_data), and then what else was asked for
    /// and isn't in the script, or not whole. Without them it is a whole one.
    pub fn lacking(&self) -> Vec<String> {
        let mut lacking = self.without_data.clone();
        let mut named: HashSet<_> = lacking.iter().cloned().collect();
        // The others have no data.
        let left = self.left_out.iter();
        for left in left.filter(|left| left.why != LeftOutWhy::OnlyData) {
            if named.insert(left.name.clone()) {
                lacking.push(left.name.clone());
            }
        }
        lacking
    }

    /// What the script would have dropped first and doesn't, as it couldn't
    /// give it back.
    pub fn kept(&self) -> Vec<String> {
        let kept = self.kept.iter().filter(|_| self.plan.options.drop_existing);
        kept.map(|at| one_line(&self.objects[*at].sql_name()))
            .collect()
    }

    /// The end of a script that is left halfway, after any of the texts it was
    /// given: when it runs, it fails.
    pub fn incomplete() -> &'static str {
        "SET NOEXEC OFF;\nGO\n-- INCOMPLETE: writing this script stopped here.\n\
         RAISERROR(N'This script is incomplete: it does not have everything that was asked for.', \
         16, 1);\nGO\n"
    }

    /// What to do now. After a [`Step::Query`], the same until it is answered.
    pub fn step(&mut self) -> Step {
        while let Some(job) = self.jobs.pop_front() {
            match job {
                Job::Write(text) => return Step::Write(text),
                Job::Rows(data) => return Step::Rows(data),
                Job::Constraints => {
                    let constraints = std::mem::take(&mut self.constraints);
                    if !constraints.is_empty() {
                        return Step::Write(batches(constraints));
                    }
                }
                Job::End => return Step::Write(self.end()),
                Job::AskFilters => {
                    self.jobs.push_front(job);
                    return Step::Query(filters_query(&self.plan.database));
                }
                Job::Drops(order) => {
                    self.settle(&order);
                    let mut text = self.drops(&order);
                    if self.plan.data {
                        let tables = order.into_iter().filter(|at| is_table(&self.objects[*at]));
                        let made: Vec<_> = tables.filter(|at| !self.kept.contains(at)).collect();
                        text.push_str(&self.not_there(&made));
                    }
                    return Step::Write(text);
                }
                Job::AskCreate(at) => {
                    let node = &self.objects[at];
                    match node.script_for(ScriptAs::Create) {
                        Script::Definition(query) => {
                            self.jobs.push_front(job);
                            return Step::Query(query);
                        }
                        _ => {
                            let (name, kind) = (node.sql_name(), node.kind());
                            let comment = self.leave_out(&name, LeftOutWhy::Kind(kind));
                            self.keep(at, comment);
                        }
                    }
                }
                Job::Create(at) if self.made.contains_key(&at) => {
                    return Step::Write(self.made.remove(&at).unwrap_or_default());
                }
                Job::Create(at) => {
                    let node = &self.objects[at];
                    if let Script::Definition(query) = node.script_for(ScriptAs::Create) {
                        self.jobs.push_front(job);
                        return Step::Query(query);
                    }
                    let (name, kind) = (node.sql_name(), node.kind());
                    return Step::Write(self.leave_out(&name, LeftOutWhy::Kind(kind)));
                }
                Job::Data(at) if self.kept.contains(&at) => {
                    let table = one_line(&self.objects[at].sql_name());
                    self.without_data.push(table);
                }
                Job::Data(at) if self.read.contains_key(&at) => {
                    if let Some(data) = self.read.remove(&at) {
                        return Step::Rows(data);
                    }
                }
                Job::Data(at) | Job::AskData(at) => {
                    let node = &self.objects[at];
                    let query = columns_query(&self.plan.database, &node.schema, &node.name);
                    self.jobs.push_front(job);
                    return Step::Query(query);
                }
            }
        }
        Step::End
    }

    /// The rows of the last [`Step::Query`].
    pub fn answer(&mut self, rows: &ResultSet) {
        let ahead = matches!(self.jobs.front(), Some(Job::AskCreate(_) | Job::AskData(_)));
        let next = match self.jobs.front() {
            Some(Job::AskFilters) => {
                let sure = rows.rows.first().is_some_and(|row| flag(row, 0));
                let tables = rows.rows.iter();
                let tables =
                    tables.filter_map(|row| Some((row.get(1)?.clone()?, row.get(2)?.clone()?)));
                self.filtered = sure.then(|| tables.collect());
                self.jobs.pop_front();
                return;
            }
            Some(Job::AskCreate(at)) => {
                let at = *at;
                self.jobs.pop_front();
                self.read_keys(at, rows);
                if !self.kept.contains(&at) {
                    let text = self.create(at, rows);
                    match self.kept.contains(&at) {
                        true => self.keep(at, text),
                        false => _ = self.made.insert(at, text),
                    }
                }
                return;
            }
            Some(Job::Create(at)) => {
                let at = *at;
                Job::Write(self.create(at, rows))
            }
            Some(Job::Data(at) | Job::AskData(at)) => {
                let at = *at;
                let node = &self.objects[at];
                let (schema, name) = (&node.schema, &node.name);
                let created = self.plan.structure;
                let data = TableData::new(&self.plan.database, schema, name, rows, created);
                let data = match data {
                    Ok(data) if ahead => match self.whole(node, &data) {
                        Some(why) => Err(why),
                        None => Ok(data),
                    },
                    data => data,
                };
                match data {
                    Ok(data) => {
                        // Its header has the comment.
                        if !data.masked().is_empty() {
                            self.left_out.push(LeftOut {
                                name: one_line(&node.sql_name()),
                                why: LeftOutWhy::Masked(data.masked().to_vec()),
                            });
                            self.without_data.push(one_line(&node.sql_name()));
                        }
                        if ahead {
                            self.read.insert(at, Box::new(data));
                            self.jobs.pop_front();
                            return;
                        }
                        Job::Rows(Box::new(data))
                    }
                    Err(why) => {
                        let name = node.sql_name();
                        let comment = self.leave_out(&name, LeftOutWhy::NoData(why));
                        if ahead {
                            self.keep(at, comment);
                            self.jobs.pop_front();
                            return;
                        }
                        self.without_data.push(one_line(&name));
                        Job::Write(comment)
                    }
                }
            }
            _ => return,
        };
        self.jobs.pop_front();
        self.jobs.push_front(next);
    }

    /// Why a table's rows, as they can be read, wouldn't give back all of it.
    fn whole(&self, table: &Node, data: &TableData) -> Option<NoData> {
        if !data.masked().is_empty() {
            return Some(NoData::Masked(data.masked().to_vec()));
        }
        match &self.filtered {
            None => Some(NoData::MaybeFiltered),
            Some(tables) => tables
                .contains(&(table.schema.clone(), table.name.clone()))
                .then_some(NoData::Filtered),
        }
    }

    /// Neither dropped nor made: `comments` say why.
    fn keep(&mut self, at: usize, comments: String) {
        const KEPT: &str = "-- So it isn't here, nor is what has its name dropped.\n";
        self.kept.insert(at);
        self.read.remove(&at);
        self.own.remove(&at);
        let before = self.made.remove(&at).unwrap_or_default();
        // What made it, if it could be, goes.
        let before = before.strip_suffix(KEPT).unwrap_or_default();
        self.made.insert(at, format!("{before}{comments}{KEPT}"));
    }

    fn keep_for(&mut self, at: usize, what: &str) {
        let name = self.objects[at].sql_name();
        let comment = self.leave_out(&name, LeftOutWhy::Part(one_line(what)));
        self.keep(at, comment);
    }

    /// The foreign keys of a table that are dropped with the others, as they
    /// are made again.
    fn read_keys(&mut self, at: usize, rows: &ResultSet) {
        let node = &self.objects[at];
        if !is_table(node) {
            return;
        }
        let table = qualified(&node.schema, &node.name);
        let rows = rows.rows.iter().map(Vec::as_slice);
        let foreign = rows.filter(|row| cell(row, 0) == Some("foreign"));
        for (name, rows) in table_script::by_name(foreign) {
            if let Some(statements) = table_script::foreign_key(&table, name, &rows) {
                self.keys.insert((at, name.to_owned()), statements);
            }
        }
    }

    /// Decide what isn't dropped, now that everything was read: what the
    /// script can't give back whole, and what the server wouldn't let go
    /// because of it. Then, the constraints of the rest.
    fn settle(&mut self, order: &[usize]) {
        let Links {
            foreign,
            bound,
            triggers,
            lost,
            ..
        } = std::mem::take(&mut self.links);
        for (at, what) in &lost {
            self.keep_for(*at, what);
        }
        loop {
            let named = |at: usize| self.objects[at].sql_name();
            let held =
                |from: usize, to: usize| self.kept.contains(&from) && !self.kept.contains(&to);
            let trigger = triggers.iter().find(|(trigger, on)| held(*trigger, *on));
            let trigger =
                trigger.map(|(trigger, on)| (*on, format!("{} (TRIGGER)", named(*trigger))));
            let bound = || {
                let found = bound.iter().find(|(from, to)| held(*from, *to));
                found.map(|(from, to)| (*to, format!("{} (SCHEMABINDING)", named(*from))))
            };
            let key = || {
                let found = foreign.iter().find(|key| {
                    let known = self.keys.contains_key(&(key.from, key.name.clone()));
                    held(key.from, key.to) && !known
                });
                found.map(|key| {
                    let name = format!("{}.{} (FOREIGN KEY)", named(key.from), ident(&key.name));
                    (key.to, name)
                })
            };
            let Some((at, what)) = trigger.or_else(bound).or_else(key) else {
                break;
            };
            self.keep_for(at, &what);
        }
        for at in order {
            if let Some(own) = self.own.remove(at) {
                self.constraints.extend(own);
            }
            // One that stays loses its keys to the ones that are dropped.
            let table = &self.objects[*at];
            for key in foreign.iter().filter(|key| key.from == *at) {
                if !self.kept.contains(at) || self.kept.contains(&key.to) {
                    continue;
                }
                let statements = self
                    .keys
                    .get(&(*at, key.name.clone()))
                    .into_iter()
                    .flatten();
                let there = literal(&table.qualified());
                self.constraints
                    .extend(statements.map(|text| {
                        format!("IF OBJECT_ID({there}, N'U') IS NOT NULL\n    {text}")
                    }));
            }
        }
        self.links.foreign = foreign;
    }

    fn create(&mut self, at: usize, rows: &ResultSet) -> String {
        let node = &self.objects[at];
        let title = node.sql_name();
        if is_table(node) {
            let Some(mut parts) = table_script::parts(&node.schema, &node.name, rows) else {
                self.kept.insert(at);
                return self.leave_out(&title, LeftOutWhy::Hidden);
            };
            let mut text = String::new();
            for what in std::mem::take(&mut parts.skipped) {
                text.push_str(&self.leave_out(&title, LeftOutWhy::Part(one_line(&what))));
            }
            if self.plan.options.drop_existing {
                if !text.is_empty() {
                    self.kept.insert(at);
                    return text;
                }
                self.own.insert(at, std::mem::take(&mut parts.constraints));
            } else {
                self.constraints.append(&mut parts.constraints);
            }
            text.push_str(&batches(parts.whole()));
            return text;
        }
        if self.plan.options.drop_existing
            && let Some(other) = other_name(node, rows)
        {
            self.kept.insert(at);
            return self.leave_out(&title, LeftOutWhy::OtherName(other));
        }
        let text = node.finish_as(ScriptAs::Create, rows);
        let own = text.as_deref();
        let Some(own) = own.and_then(|text| text.strip_prefix(&node.in_database(""))) else {
            self.kept.insert(at);
            return self.leave_out(&title, LeftOutWhy::Hidden);
        };
        let mut text = format!("{own}GO\n");
        if node.detail == "disabled" {
            text.push_str(&format!("DISABLE TRIGGER {};\nGO\n", trigger_on(node)));
        }
        text
    }
}

/// A trigger and where it is, as what turns it off names them.
fn trigger_on(node: &Node) -> String {
    match node.parent.as_deref() {
        Some(table) => format!("{} ON {}", node.qualified(), table.qualified()),
        None => format!("{} ON DATABASE", node.sql_name()),
    }
}

/// The name that a module's definition creates, when it isn't the module's.
fn other_name(node: &Node, rows: &ResultSet) -> Option<String> {
    let trigger = match node.kind() {
        Kind::Trigger | Kind::DatabaseTrigger => true,
        Kind::View | Kind::Procedure | Kind::Function => false,
        _ => return None,
    };
    let definition = cell(rows.rows.first()?, 0)?;
    let Some((schema, name)) = created(definition) else {
        return Some("another name".into());
    };
    // Whatever their case: an `ALTER` can write another one than the name has.
    let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    let own_schema = match &schema {
        Some(schema) => same(schema, &node.schema),
        // A trigger is in its table's; the others, in that of who runs it.
        None => trigger || node.schema == "dbo",
    };
    let named = match schema {
        Some(schema) => qualified(&schema, &name),
        None => ident(&name),
    };
    (!own_schema || !same(&name, &node.name)).then_some(named)
}

/// The order they are created in. Triggers go after the rows, or they would
/// run with them; the database's own after everything they watch.
fn rank(kind: Kind) -> u8 {
    match kind {
        Kind::Type => 0,
        Kind::Sequence => 1,
        Kind::Synonym => 2,
        Kind::Table => 3,
        Kind::Trigger => 5,
        Kind::DatabaseTrigger => 6,
        _ => 4,
    }
}

/// `wanted` and what they need, each once and after what it needs. In a cycle
/// one goes before.
fn in_order(wanted: Vec<usize>, needs: &[Vec<usize>]) -> Vec<usize> {
    let mut seen = vec![false; needs.len()];
    let mut order = Vec::new();
    for first in wanted {
        // Not by recursion: a chain can be as long as the database.
        let mut open = Vec::new();
        if !std::mem::replace(&mut seen[first], true) {
            open.push((first, needs[first].iter()));
        }
        while let Some((at, rest)) = open.last_mut() {
            match rest.next() {
                Some(need) if std::mem::replace(&mut seen[*need], true) => {}
                Some(need) => open.push((*need, needs[*need].iter())),
                None => {
                    order.push(*at);
                    open.pop();
                }
            }
        }
    }
    order
}

fn batches(statements: impl IntoIterator<Item = String>) -> String {
    let statements = statements.into_iter();
    statements.map(|text| format!("{text}\nGO\n")).collect()
}

/// Keeps the rest of the script from running, in whatever batch: from there on
/// the server only compiles. `%s` in `why` is `name`.
fn stop_if(condition: &str, why: &str, name: &str) -> String {
    format!(
        "IF {condition}\nBEGIN\n    \
         RAISERROR(N'Stopped: {why}. The rest of this script does not run.', 16, 1, {});\n    \
         SET NOEXEC ON;\nEND;\nGO\n",
        literal(name)
    )
}

#[cfg(test)]
mod tests;
