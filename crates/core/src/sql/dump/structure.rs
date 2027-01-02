//! A database's structure for a copy that fills its tables in another way
//! (ADR-0013): the same scripts as a [`Dump`]'s, but as batches apart, each
//! table with its clustered index alone and the rest for after the rows.
//!
//! What the copy doesn't have, or has another way, is in
//! [`Structure::not_copied`]: nothing is left out without a word.

use std::collections::{HashMap, HashSet};
use std::fmt;

use super::super::catalog::{Kind, Node, Script, ScriptAs};
use super::super::results::ResultSet;
use super::super::table_script::{self, Row, by_name, cell, flag, one_line, part, union};
use super::super::tokens::{self, tokens};
use super::super::{ident, literal, qualified};
use super::{Dump, Job, Options, Origin, Plan, SETTINGS, other_name};

/// Every text in it is a batch of its own, without its `GO`, to run in order
/// and in the same session: some change its settings for the next one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Structure {
    pub schemas: Vec<String>,
    /// What goes before the rows, each after what it needs.
    pub first: Vec<Piece>,
    pub tables: Vec<Table>,
    /// Views, procedures, functions and triggers, after the rows and the
    /// constraints. One that fails may have been broken already.
    pub last: Vec<Object>,
    pub not_copied: Vec<NotCopied>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Object(Object),
    /// By its place in [`Structure::tables`].
    Table(usize),
}

#[derive(Clone, PartialEq, Eq)]
pub struct Object {
    /// Quoted, as the others here that say so.
    pub name: String,
    pub batches: Vec<String>,
    /// Which of them creates it. The others don't depend on it.
    pub create: usize,
}

/// Without its code, which may have real values: this can reach a log.
impl fmt::Debug for Object {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Object({})", self.name)
    }
}

/// As [`Object`]'s.
impl fmt::Debug for Table {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Table({})", self.qualified())
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Table {
    /// Without quotes, and so are all the names in it.
    pub schema: String,
    pub name: String,
    pub columns: Vec<Column>,
    /// The table and its clustered index.
    pub create: Vec<String>,
    /// The other keys and indexes.
    pub keys: Vec<String>,
    /// Primary keys, constraints and indexes, the clustered one too.
    pub unique: Vec<Unique>,
    /// The filter of each index that has one, by its name.
    pub filters: Vec<(String, String)>,
    pub checks: Vec<Check>,
    pub foreign: Vec<Foreign>,
}

impl Table {
    pub fn qualified(&self) -> String {
        qualified(&self.schema, &self.name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    /// The type's name, which can be an alias of its own.
    pub kind: String,
    /// In bytes, −1 for `max`.
    pub max_length: i32,
    pub identity: bool,
    /// Its definition.
    pub computed: Option<String>,
    /// When it isn't the database's.
    pub collation: Option<String>,
}

impl Column {
    /// Nobody else can write it.
    pub fn is_servers(&self) -> bool {
        self.computed.is_some() || self.kind == "timestamp"
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unique {
    pub name: String,
    pub columns: Vec<String>,
    pub filter: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub definition: String,
    /// Some row of the original may break it already.
    pub untrusted: bool,
    pub create: Vec<String>,
    /// The same without looking at the rows.
    pub unchecked: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Foreign {
    pub name: String,
    /// Each column and the one it points to.
    pub columns: Vec<(String, String)>,
    pub schema: String,
    pub table: String,
    pub untrusted: bool,
    pub create: Vec<String>,
}

/// Something the copy doesn't have as the original does.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct NotCopied {
    pub effect: Effect,
    /// The object, or its part, quoted and on one line; empty for what is of
    /// the whole database.
    pub name: String,
    /// In SQL's words, as `MEMORY_OPTIMIZED` or `[FK] (FOREIGN KEY)`.
    pub what: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Effect {
    /// It isn't there, and a table's rows aren't either.
    Absent,
    /// It isn't there unless a person includes it, by its name: it reaches out
    /// of the database, maybe to the original.
    Asks,
    /// It is there, without this.
    Without,
    /// It is copied as it is, and may point to something else, not match, or
    /// not be created.
    AsIs,
}

/// What a table with it isn't copied for.
const ABSENT: [&str; 9] = [
    "HISTORY",
    "MEMORY_OPTIMIZED",
    "EXTERNAL",
    "LEDGER",
    "NODE",
    "EDGE",
    "FILETABLE",
    "COLUMN_SET",
    "CLR TYPE",
];
const AS_IS: [&str; 3] = [OTHER, "TABLE TYPE", "BINARY(8)"];
const OTHER: &str = "OTHER DATABASE";
const DYNAMIC: &str = "DYNAMIC SQL";
/// The schema of the lists, which isn't of the source.
const LISTS: &str = "osdy_anon";
const DISABLED: &str = "DISABLED INDEX";

/// What [`Reader::new`] has to know besides the [`Plan`]'s own query: what this
/// app doesn't copy, each with its name.
pub fn facts_query(database: &str) -> String {
    let db = &ident(database);
    let fact = |values: [&str; 4], from: String| part("N'fact'", "0", "0", &values, from);
    // Each name came with a version of the server, and an older one takes the 0
    // of `older`, outside.
    let newer = |view: &str, same: &str, name: &str| {
        format!("(SELECT CONVERT(int, {name}) FROM {db}.sys.{view} AS x WHERE {same})")
    };
    let of_table = |name| newer("tables", "x.object_id = t.object_id", name);
    let of_column = |name| {
        newer(
            "columns",
            "x.object_id = c.object_id AND x.column_id = c.column_id",
            name,
        )
    };
    let older = |names: &[&str]| {
        let names: Vec<_> = names.iter().map(|name| format!("0 AS {name}")).collect();
        format!("(SELECT {}) AS older", names.join(", "))
    };
    let values = |tests: &[(String, &str)]| {
        let tests = tests
            .iter()
            .map(|(test, kind)| format!("(CASE WHEN {test} THEN 1 ELSE 0 END, N'{kind}')"));
        tests.collect::<Vec<_>>().join(",\n")
    };
    let constraints = |view: &str| {
        fact(
            ["s.name", "t.name", "k.name", "N'NOT FOR REPLICATION'"],
            format!(
                "FROM {db}.sys.{view} AS k\n\
                 JOIN {db}.sys.tables AS t ON t.object_id = k.parent_object_id\n\
                 JOIN {db}.sys.schemas AS s ON s.schema_id = t.schema_id\n\
                 WHERE k.is_not_for_replication = 1"
            ),
        )
    };
    let indexes = |test: &str| {
        format!(
            "EXISTS (SELECT 1 FROM {db}.sys.indexes AS i \
             JOIN {db}.sys.data_spaces AS d ON d.data_space_id = i.data_space_id \
             WHERE i.object_id = t.object_id AND {test})"
        )
    };
    let tables = [
        (format!("{} = 1", of_table("temporal_type")), "HISTORY"),
        (
            format!("{} = 2", of_table("temporal_type")),
            "SYSTEM_VERSIONING",
        ),
        (
            format!("{} > 0", of_table("is_memory_optimized")),
            "MEMORY_OPTIMIZED",
        ),
        (format!("{} > 0", of_table("is_external")), "EXTERNAL"),
        (format!("{} > 0", of_table("ledger_type")), "LEDGER"),
        (format!("{} > 0", of_table("is_node")), "NODE"),
        (format!("{} > 0", of_table("is_edge")), "EDGE"),
        (format!("{} > 0", of_table("is_filetable")), "FILETABLE"),
        ("t.is_tracked_by_cdc = 1".into(), "CDC"),
        (
            format!(
                "EXISTS (SELECT 1 FROM {db}.sys.change_tracking_tables AS g \
                 WHERE g.object_id = t.object_id)"
            ),
            "CHANGE_TRACKING",
        ),
        (indexes("d.type = 'PS'"), "PARTITIONS"),
        (indexes("d.type = 'FG' AND d.is_default = 0"), "FILEGROUP"),
        (
            indexes(
                "(i.ignore_dup_key = 1 OR i.is_padded = 1 OR i.fill_factor NOT IN (0, 100) \
                 OR i.allow_row_locks = 0 OR i.allow_page_locks = 0)",
            ),
            "INDEX OPTIONS",
        ),
        (
            format!(
                "EXISTS (SELECT 1 FROM {db}.sys.partitions AS p \
                 WHERE p.object_id = t.object_id AND p.data_compression > 0)"
            ),
            "COMPRESSION",
        ),
    ];
    let columns = [
        ("c.is_column_set = 1".to_owned(), "COLUMN_SET"),
        (
            "y.is_assembly_type = 1 AND y.is_user_defined = 1".into(),
            "CLR TYPE",
        ),
        ("c.is_sparse = 1".into(), "SPARSE"),
        ("c.is_filestream = 1".into(), "FILESTREAM"),
        ("c.xml_collection_id <> 0".into(), "XML SCHEMA COLLECTION"),
        ("c.rule_object_id <> 0".into(), "RULE"),
        (format!("{} > 0", of_column("is_masked")), "MASKED"),
        (format!("{} > 0", of_column("encryption_type")), "ENCRYPTED"),
        (
            format!(
                "EXISTS (SELECT 1 FROM {db}.sys.identity_columns AS n WHERE n.object_id = \
                 c.object_id AND n.column_id = c.column_id AND n.is_not_for_replication = 1)"
            ),
            "NOT FOR REPLICATION",
        ),
        // It may keep another table's `rowversion`, and those are made again.
        (
            format!(
                "c.system_type_id IN (165, 173) AND c.max_length = 8 AND EXISTS \
                 (SELECT 1 FROM {db}.sys.columns AS v WHERE v.system_type_id = 189)"
            ),
            "BINARY(8)",
        ),
    ];
    let any = |view: &str, test: &str| {
        format!("EXISTS (SELECT 1 FROM {db}.sys.{view} AS a WHERE {test})")
    };
    let database = [
        ("1 = 1".to_owned(), "DATABASE OPTIONS"),
        ("1 = 1".into(), "QUERY STORE"),
        ("1 = 1".into(), "STATISTICS"),
        (
            any("extended_properties", "a.name <> N'osdy.anonymize'"),
            "EXTENDED PROPERTIES",
        ),
        (
            any(
                "database_principals",
                "a.type <> 'R' AND a.principal_id BETWEEN 5 AND 16383",
            ),
            "USERS",
        ),
        (
            any(
                "database_principals",
                "a.type IN ('R', 'A') AND a.is_fixed_role = 0 AND a.principal_id > 0",
            ),
            "ROLES",
        ),
        (
            any(
                "database_permissions",
                "a.major_id >= 0 AND NOT (a.class = 0 AND a.type = 'CO')",
            ),
            "PERMISSIONS",
        ),
        (any("objects", "a.type = 'SP'"), "SECURITY POLICY"),
        (
            any("service_queues", "a.is_ms_shipped = 0"),
            "SERVICE BROKER",
        ),
        (any("assemblies", "a.is_user_defined = 1"), "ASSEMBLIES"),
        (any("symmetric_keys", "1 = 1"), "SYMMETRIC KEYS"),
        (any("asymmetric_keys", "1 = 1"), "ASYMMETRIC KEYS"),
        (any("certificates", "1 = 1"), "CERTIFICATES"),
        (any("fulltext_catalogs", "1 = 1"), "FULLTEXT CATALOGS"),
        (
            any("xml_schema_collections", "a.schema_id <> 4"),
            "XML SCHEMA COLLECTIONS",
        ),
        (
            any(
                "objects",
                "a.type = 'R' OR a.type = 'D' AND a.parent_object_id = 0",
            ),
            "RULES AND DEFAULTS",
        ),
    ];
    // A check, a default or a trigger is named by itself.
    let depends = |test: &str, kind: &str| {
        fact(
            ["s.name", "o.name", "NULL", kind],
            format!(
                "FROM {db}.sys.objects AS o JOIN {db}.sys.schemas AS s ON s.schema_id = o.schema_id\n\
                 WHERE EXISTS (SELECT 1 FROM {db}.sys.sql_expression_dependencies AS d \
                 WHERE d.referencing_class = 1 AND d.referencing_id = o.object_id AND ({test}))"
            ),
        )
    };
    union(&[
        fact(
            ["s.name", "t.name", "NULL", "k.kind"],
            format!(
                "FROM {}\nCROSS JOIN {db}.sys.tables AS t\n\
                 JOIN {db}.sys.schemas AS s ON s.schema_id = t.schema_id\n\
                 CROSS APPLY (VALUES {}) AS k (is_it, kind)\nWHERE k.is_it = 1",
                older(&[
                    "temporal_type",
                    "is_memory_optimized",
                    "is_external",
                    "ledger_type",
                    "is_node",
                    "is_edge",
                    "is_filetable"
                ]),
                values(&tables)
            ),
        ),
        fact(
            ["s.name", "t.name", "c.name", "k.kind"],
            format!(
                "FROM {}\nCROSS JOIN {db}.sys.columns AS c\n\
                 JOIN {db}.sys.tables AS t ON t.object_id = c.object_id\n\
                 JOIN {db}.sys.schemas AS s ON s.schema_id = t.schema_id\n\
                 LEFT JOIN {db}.sys.types AS y ON y.user_type_id = c.user_type_id\n\
                 CROSS APPLY (VALUES {}) AS k (is_it, kind)\nWHERE k.is_it = 1",
                older(&["is_masked", "encryption_type"]),
                values(&columns)
            ),
        ),
        fact(
            [
                "s.name",
                "o.name",
                "i.name",
                "CASE o.type WHEN 'V' THEN N'VIEW INDEX' ELSE N'DISABLED INDEX' END",
            ],
            format!(
                "FROM {db}.sys.indexes AS i\n\
                 JOIN {db}.sys.objects AS o ON o.object_id = i.object_id\n\
                 JOIN {db}.sys.schemas AS s ON s.schema_id = o.schema_id\n\
                 WHERE i.is_hypothetical = 0 AND (o.type = 'V' AND i.type > 0 OR o.type = 'U' \
                 AND i.type = 2 AND i.is_disabled = 1 AND i.is_primary_key = 0 \
                 AND i.is_unique_constraint = 0)"
            ),
        ),
        constraints("foreign_keys"),
        constraints("check_constraints"),
        depends(
            "d.referenced_database_name IS NOT NULL OR d.referenced_server_name IS NOT NULL",
            &format!("N'{OTHER}'"),
        ),
        depends(
            &format!(
                "d.referenced_class = 6 AND EXISTS (SELECT 1 FROM {db}.sys.types AS y \
                 WHERE y.user_type_id = d.referenced_id AND y.is_table_type = 1)"
            ),
            "N'TABLE TYPE'",
        ),
        fact(
            ["NULL", "NULL", "NULL", "k.kind"],
            format!(
                "FROM (VALUES {}) AS k (is_it, kind)\nWHERE k.is_it = 1",
                values(&database)
            ),
        ),
    ])
}

/// Reads a structure: run each [`query`](Self::query) and give its rows to
/// [`answer`](Self::answer), until there is none.
pub struct Reader {
    dump: Dump,
    order: Vec<usize>,
    /// How many of `order` go before the rows.
    before: usize,
    next: usize,
    /// What each one uses, by its place.
    uses: Vec<Vec<usize>>,
    answers: HashMap<usize, ResultSet>,
    /// Why it isn't copied.
    absent: HashMap<usize, String>,
    facts: Vec<Fact>,
}

#[derive(Debug)]
struct Fact {
    schema: String,
    object: String,
    part: Option<String>,
    what: String,
}

impl Reader {
    /// `objects`: all of the database, as [`parse_objects`](super::parse_objects)
    /// gives them. `links` and `facts`: the rows of their [`plan`]'s query and
    /// of [`facts_query`].
    pub fn new(
        database: &str,
        mut objects: Vec<Node>,
        links: &ResultSet,
        facts: &ResultSet,
    ) -> Self {
        objects.retain(|node| node.schema != LISTS);
        let mut dump = Dump::new(plan(database, objects), links, &Origin::default());
        let uses = dump.links(links).uses;
        let (mut order, mut before) = (Vec::new(), 0);
        for job in std::mem::take(&mut dump.jobs) {
            match job {
                Job::Create(at) => order.push(at),
                Job::Constraints => before = order.len(),
                _ => {}
            }
        }
        let facts = facts.rows.iter();
        let facts = facts.filter(|row| cell(row, 1) != Some(LISTS));
        let facts = facts.filter_map(|row| {
            Some(Fact {
                schema: cell(row, 1).unwrap_or_default().into(),
                object: cell(row, 2).unwrap_or_default().into(),
                part: cell(row, 3).map(str::to_owned),
                what: cell(row, 4)?.into(),
            })
        });
        let mut reader = Self {
            dump,
            order,
            before,
            next: 0,
            uses,
            answers: HashMap::new(),
            absent: HashMap::new(),
            facts: facts.collect(),
        };
        for (at, node) in reader.dump.objects.iter().enumerate() {
            let is = |fact: &&Fact| {
                node.kind() == Kind::Table
                    && fact.schema == node.schema
                    && fact.object == node.name
                    && ABSENT.contains(&&*fact.what)
            };
            let why = match node.kind() {
                Kind::Type if node.detail == "table" => Some("TABLE TYPE".to_owned()),
                Kind::Type if node.detail.is_empty() => Some("CLR TYPE".into()),
                _ => reader.facts.iter().find(is).map(|fact| fact.what.clone()),
            };
            reader.absent.extend(why.map(|why| (at, why)));
        }
        reader.skip();
        reader
    }

    /// What to ask now; the same until it is answered.
    pub fn query(&self) -> Option<String> {
        let node = &self.dump.objects[*self.order.get(self.next)?];
        match node.script_for(ScriptAs::Create) {
            Script::Definition(query) => Some(query),
            _ => None,
        }
    }

    pub fn answer(&mut self, rows: &ResultSet) {
        if let Some(at) = self.order.get(self.next) {
            self.answers.insert(*at, rows.clone());
            self.next += 1;
            self.skip();
        }
    }

    /// Goes past what isn't asked for.
    fn skip(&mut self) {
        while let Some(at) = self.order.get(self.next) {
            let node = &self.dump.objects[*at];
            let asks = matches!(node.script_for(ScriptAs::Create), Script::Definition(_));
            if asks && !self.absent.contains_key(at) {
                break;
            }
            if !asks {
                self.absent
                    .entry(*at)
                    .or_insert_with(|| format!("{:?}", node.kind()).to_uppercase());
            }
            self.next += 1;
        }
    }

    /// All of it, once there is nothing to ask. `included`: the names that a
    /// person wants of the ones that [ask](Effect::Asks).
    pub fn finish(&self, included: &[String]) -> Structure {
        let mut absent = self.absent.clone();
        let mut structure = Structure {
            schemas: self.dump.schema_statements(),
            ..Structure::default()
        };
        let objects = &self.dump.objects;
        let named = |at: usize| one_line(&objects[at].sql_name());
        let off = self.facts.iter().filter(|fact| fact.what == DISABLED);
        let off: HashSet<_> = off
            .map(|fact| (&*fact.schema, &*fact.object, fact.part.as_deref()))
            .collect();
        let mut left = Vec::new();
        for (place, at) in self.order.iter().enumerate() {
            let node = &objects[*at];
            let mut say = |effect, what: String| {
                let (name, what) = (named(*at), one_line(&what));
                left.push(NotCopied { effect, name, what });
            };
            let on = node.parent.as_deref().and_then(|parent| {
                let is = |other: &&usize| {
                    let other = &objects[**other];
                    other.kind() == parent.kind()
                        && (&other.schema, &other.name) == (&parent.schema, &parent.name)
                };
                absent.keys().copied().find(|at| is(&at))
            });
            let mut used = self.uses[*at].iter().copied();
            let gone = used.find(|used| absent.contains_key(used));
            if let Some(gone) = gone.or(on).filter(|gone| gone != at) {
                let what = format!("USES {}", named(gone));
                // A view without its table fails alone; a table, all the run.
                if place < self.before || on.is_some() {
                    absent.entry(*at).or_insert(what);
                } else {
                    say(Effect::AsIs, what);
                }
            }
            if let Some(why) = absent.get(at) {
                say(Effect::Absent, why.clone());
                continue;
            }
            let rows = self.answers.get(at);
            let hidden = || "ENCRYPTED OR HIDDEN".to_owned();
            if node.kind() == Kind::Table {
                let is_off = |row: &&Vec<Option<String>>| {
                    cell(row, 0) == Some("index")
                        && off.contains(&(&*node.schema, &*node.name, cell(row, 1)))
                };
                let mut kept = ResultSet::default();
                for row in rows.iter().flat_map(|rows| &rows.rows) {
                    if !is_off(&row) {
                        kept.push(row.clone());
                    }
                }
                let Some((table, skipped)) = table(node, &kept) else {
                    say(Effect::Absent, hidden());
                    absent.insert(*at, hidden());
                    continue;
                };
                skipped
                    .into_iter()
                    .for_each(|what| say(Effect::Without, what));
                structure.first.push(Piece::Table(structure.tables.len()));
                structure.tables.push(table);
                continue;
            }
            let Some((batches, create)) = rows.and_then(|rows| object(node, rows)) else {
                say(Effect::Absent, hidden());
                absent.insert(*at, hidden());
                continue;
            };
            let told = self.facts.iter().any(|fact| {
                fact.what == OTHER && (&fact.schema, &fact.object) == (&node.schema, &node.name)
            });
            // The server knows the names, and not what is only known later.
            let reaches = match node.kind() {
                Kind::Synonym => Some("SYNONYM"),
                _ => reaches_out(&batches[create]).or(told.then_some(OTHER)),
            };
            if let Some(what) = reaches {
                if !included.contains(&named(*at)) {
                    say(Effect::Asks, what.into());
                    absent.insert(*at, what.into());
                    continue;
                }
                say(Effect::AsIs, what.into());
            }
            if let Some(other) = rows.and_then(|rows| other_name(node, rows)) {
                say(Effect::AsIs, format!("CREATED AS {other}"));
            }
            if matches!(node.kind(), Kind::Trigger | Kind::DatabaseTrigger) {
                say(Effect::AsIs, "TRIGGER, DISABLED".into());
            }
            let object = Object {
                name: named(*at),
                batches,
                create,
            };
            if place < self.before {
                structure.first.push(Piece::Object(object));
            } else {
                structure.last.push(object);
            }
        }
        // A foreign key to a table that isn't there.
        let there: HashSet<_> = structure.tables.iter().map(Table::qualified).collect();
        for table in &mut structure.tables {
            let name = table.qualified();
            table.foreign.retain(|key| {
                let stays = there.contains(&qualified(&key.schema, &key.table));
                if !stays {
                    left.push(NotCopied {
                        effect: Effect::Without,
                        name: one_line(&name),
                        what: one_line(&format!("{} (FOREIGN KEY)", ident(&key.name))),
                    });
                }
                stays
            });
        }
        // Of a table that isn't there, only that.
        let gone = absent.keys().map(|at| &objects[*at]);
        let gone: HashSet<_> = gone.map(|node| (&*node.schema, &*node.name)).collect();
        for fact in &self.facts {
            let whole = match &*fact.object {
                "" => String::new(),
                object => one_line(&qualified(&fact.schema, object)),
            };
            if gone.contains(&(&*fact.schema, &*fact.object)) {
                continue;
            }
            let part = fact.part.as_ref();
            let part = part.map(|part| one_line(&format!(".{}", ident(part))));
            left.push(NotCopied {
                effect: match AS_IS.contains(&&*fact.what) {
                    true => Effect::AsIs,
                    false => Effect::Without,
                },
                name: whole + &part.unwrap_or_default(),
                what: fact.what.clone(),
            });
        }
        left.sort();
        left.dedup();
        structure.not_copied = left;
        structure
    }
}

/// What the objects are asked with, for [`Plan::query`].
pub fn plan(database: &str, objects: Vec<Node>) -> Plan {
    Plan {
        database: database.into(),
        objects,
        structure: true,
        data: false,
        options: Options {
            drop_existing: false,
            use_database: false,
        },
    }
}

/// How a module's code gets out of its database, or may: by a name of another
/// one, another server or a file, or with SQL that is only known when it runs.
pub(in crate::sql) fn reaches_out(code: &str) -> Option<&'static str> {
    const CALLS: [&str; 2] = ["EXEC", "EXECUTE"];
    // After these goes an object, and not a column with its table.
    const BEFORE: [&str; 9] = [
        "FROM", "JOIN", "INTO", "INSERT", "UPDATE", "DELETE", "MERGE", "USING", "APPLY",
    ];
    let tokens = tokens(code);
    let at = |at: usize| tokens.get(at);
    let symbol = |place, symbol| at(place).is_some_and(|token| token.symbol(symbol));
    let variable = |place| at(place).is_some_and(|token| token.text.starts_with('@'));
    for (place, token) in tokens.iter().enumerate() {
        for word in ["OPENROWSET", "OPENQUERY", "OPENDATASOURCE"] {
            if token.is(word) {
                return Some(word);
            }
        }
        if token.is("BULK") && at(place + 1).is_some_and(|next| next.is("INSERT")) {
            return Some("BULK INSERT");
        }
        let calls = token.is_any(&CALLS);
        let mut next = place + 1;
        if calls && variable(next) && symbol(next + 1, "=") {
            next += 2;
        }
        if calls && (symbol(next, "(") || variable(next)) {
            return Some(DYNAMIC);
        }
        // Of the server, by themselves, in any case.
        let name = token.text.trim_matches(['[', ']', '"']).to_lowercase();
        if token.kind != tokens::Kind::Text
            && (name == "sp_executesql" || name.starts_with("sp_oa") || name.starts_with("xp_"))
            && !symbol(place.wrapping_sub(1), ".")
        {
            return Some(DYNAMIC);
        }
        // How many points are in the name: `a..b` and `a.b.c` have two.
        if calls || token.is_any(&BEFORE) {
            let (mut points, mut named) = (0, false);
            while let Some(token) = at(next) {
                if token.symbol(".") {
                    points += 1;
                    named = false;
                } else if named || token.kind == tokens::Kind::Symbol {
                    break;
                } else {
                    named = true;
                }
                next += 1;
            }
            if points > 1 {
                return Some(OTHER);
            }
        }
    }
    None
}

/// The batches of what isn't a table, and which one creates it.
fn object(node: &Node, rows: &ResultSet) -> Option<(Vec<String>, usize)> {
    let text = |rows: &ResultSet| {
        let text = node.finish_as(ScriptAs::Create, rows)?;
        Some(
            text.strip_prefix(&node.in_database(""))?
                .trim_end()
                .to_owned(),
        )
    };
    match node.kind() {
        Kind::Type | Kind::Synonym => Some((vec![text(rows)?], 0)),
        Kind::Sequence => {
            // From the last value it gave, which goes at once.
            let mut row = rows.rows.first()?.clone();
            let Some(current) = row.get_mut(13).and_then(Option::take) else {
                return Some((vec![text(rows)?], 0));
            };
            row[6] = Some(current);
            let mut from_there = ResultSet::default();
            from_there.push(row);
            let used = format!(
                "DECLARE @used decimal(38, 0);\nSET @used = NEXT VALUE FOR {};",
                node.qualified()
            );
            Some((vec![text(&from_there)?, used], 0))
        }
        _ => {
            let text = text(rows)?;
            // Its settings are two batches before it. Nothing after them is
            // cut: a comment of its own may have a line with `GO`.
            let mut batches: Vec<_> = text.splitn(3, "\nGO\n").map(str::to_owned).collect();
            let usual = batches[..batches.len() - 1]
                .iter()
                .all(|set| set.ends_with(" ON"));
            if usual {
                batches.drain(..batches.len() - 1);
            }
            let create = batches.len() - 1;
            if !usual {
                batches.push(SETTINGS.into());
            }
            // By who has it: after `sp_rename` the code creates another name.
            match (node.kind(), node.parent.as_deref()) {
                (Kind::DatabaseTrigger, _) => {
                    batches.push("DISABLE TRIGGER ALL ON DATABASE;".into());
                }
                (Kind::Trigger, Some(parent)) => {
                    let parent = parent.qualified();
                    batches.push(format!(
                        "IF EXISTS (SELECT 1 FROM sys.triggers WHERE parent_id = OBJECT_ID({}))\n    \
                         EXEC({});",
                        literal(&parent),
                        literal(&format!("DISABLE TRIGGER ALL ON {parent};"))
                    ));
                }
                _ => {}
            }
            Some((batches, create))
        }
    }
}

/// From the rows of [`table_script::query`], with what its script leaves out.
fn table(node: &Node, rows: &ResultSet) -> Option<(Table, Vec<String>)> {
    let parts = table_script::parts(&node.schema, &node.name, rows)?;
    let of = |kind| {
        let rows = rows.rows.iter().map(Vec::as_slice);
        rows.filter(move |row| cell(row, 0) == Some(kind))
    };
    let text = |row: &Row, at| cell(row, at).map(str::to_owned);
    let columns = of("column").filter_map(|row| {
        Some(Column {
            name: text(row, 1)?,
            kind: text(row, 3).unwrap_or_default(),
            max_length: cell(row, 5).and_then(|n| n.parse().ok()).unwrap_or(-1),
            identity: cell(row, 9).is_some(),
            computed: text(row, 12).filter(|_| flag(row, 11)),
            collation: text(row, 17),
        })
    });
    let unique = ["primary", "unique", "index"].into_iter().flat_map(|kind| {
        let found = by_name(of(kind)).into_iter();
        found.filter(move |(_, rows)| kind != "index" || flag(rows[0], 6))
    });
    let unique = unique.map(|(name, rows)| Unique {
        name: name.into(),
        columns: rows
            .iter()
            .filter(|row| !flag(row, 4))
            .filter_map(|row| text(row, 2))
            .collect(),
        filter: text(rows[0], 7),
    });
    let filters = by_name(of("index")).into_iter();
    let filters = filters.filter_map(|(name, rows)| Some((name.to_owned(), text(rows[0], 7)?)));
    let own = &node.qualified();
    let checks = by_name(of("check")).into_iter().filter_map(|(name, rows)| {
        let untrusted = flag(rows[0], 3) || flag(rows[0], 4);
        let mut unchecked = rows[0].to_vec();
        unchecked.resize(5, None);
        unchecked[4] = Some("1".into());
        let unchecked = table_script::check(own, name, &unchecked)?;
        Some(Check {
            name: name.into(),
            definition: text(rows[0], 2)?,
            untrusted,
            create: table_script::check(own, name, rows[0])?,
            unchecked,
        })
    });
    let foreign = by_name(of("foreign")).into_iter();
    let foreign = foreign.filter_map(|(name, rows)| {
        let pairs = rows.iter().map(|row| Some((text(row, 2)?, text(row, 5)?)));
        Some(Foreign {
            name: name.into(),
            columns: pairs.collect::<Option<_>>()?,
            schema: text(rows[0], 3)?,
            table: text(rows[0], 4)?,
            untrusted: flag(rows[0], 8) || flag(rows[0], 9),
            create: table_script::foreign_key(own, name, &rows)?,
        })
    });
    let (create, keys) = parts.apart();
    let table = Table {
        schema: node.schema.clone(),
        name: node.name.clone(),
        columns: columns.collect(),
        create,
        keys,
        unique: unique.collect(),
        filters: filters.collect(),
        checks: checks.collect(),
        foreign: foreign.collect(),
    };
    Some((table, parts.skipped))
}
