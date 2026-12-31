//! A table's design, to see and to change: what [`query`] reads, the
//! [`Changes`] a person makes, what they can cause ([`warnings`] from the
//! design alone, [`checks`] asking the data) and the [`script`] that makes them.
//!
//! The table is changed in place. What would need it built again and its rows
//! copied is [`Warning`] of a kind that blocks, never done quietly. Nothing
//! here sends anything.

mod changes;
mod checks;
mod script;
#[cfg(test)]
mod tests;
mod warnings;

pub use changes::{Added, BadType, Changes, Counts, Declared, Edit, types, valid_type};
pub use checks::{Check, Finding, Meaning, SCANNED, checks, filled, unanswered};
pub use script::{BadDefault, BadName, Problem, Target, script};
pub use warnings::{Fixed, Severity, Warning, Work, warnings};

use super::results::ResultSet;
use super::table_script::{self, Row, by_name, cell, data_type, flag, owner, part, union};
use super::tokens::{Kind as TokenKind, tokens};
use super::{ident, qualified};

/// A table as it was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Design {
    pub database: String,
    pub schema: String,
    pub table: String,
    /// In order.
    pub columns: Vec<Column>,
    /// Approximate; `None` when the server doesn't say.
    pub rows: Option<u64>,
    /// With its indexes. Approximate too.
    pub kilobytes: Option<u64>,
    pub traits: Vec<Trait>,
    /// The database's alias types.
    pub aliases: Vec<Alias>,
    parts: Vec<Part>,
    /// The constraints and indexes with extended properties, as a description.
    described: Vec<(String, Described)>,
    /// When something in it last changed, as the server writes it.
    modified: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    pub declared: Declared,
    pub nullable: bool,
    pub default: Option<DefaultValue>,
    pub identity: Option<Identity>,
    pub computed: Option<Computed>,
    /// Only when it isn't the database's.
    pub collation: Option<String>,
    /// In the primary key.
    pub in_primary_key: bool,
    /// What stops its type or its `NULL` from being changed here.
    pub fixed: Vec<Fixed>,
    /// Its row in `sys.columns`: type's schema, name, length, precision and
    /// scale.
    stored: [String; 5],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultValue {
    /// `None`, as its text, for one the server doesn't show or an old
    /// `sp_bindefault`.
    pub constraint: Option<String>,
    pub definition: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub seed: String,
    pub increment: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Computed {
    /// `None` when the server doesn't show it.
    pub definition: Option<String>,
    pub persisted: bool,
}

/// What a table is besides a plain one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trait {
    /// System-versioned: its past rows are in another table.
    Temporal,
    /// The past rows of another table.
    History,
    MemoryOptimized,
    External,
    Ledger,
    /// A node or an edge.
    Graph,
    FileTable,
    /// Published: other servers get its changes.
    Replicated,
    /// Change data capture is on.
    Captured,
    /// Change tracking is on.
    Tracked,
}

impl Trait {
    /// Whether this module doesn't change such a table at all.
    fn blocks(self) -> bool {
        !matches!(self, Self::Replicated | Self::Captured | Self::Tracked)
    }
}

/// A type someone made in the database over a server's one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alias {
    pub schema: String,
    pub name: String,
    /// `nvarchar(20)`.
    pub base: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    ForeignKey,
    Check,
    /// Made by hand: the server's own come and go alone.
    Statistics,
    Index,
    Unique,
    PrimaryKey,
    Default,
    /// Another table's foreign key to this one.
    ReferencedBy,
    /// A computed column.
    Computed,
    /// A view, function, procedure or security policy with `SCHEMABINDING`.
    SchemaBound,
    /// Columnstore, XML, spatial or hash.
    OtherIndex,
    FullText,
    /// The scheme the table's rows are divided by.
    Partition,
    /// Replication, change capture or change tracking.
    Tracking,
}

/// What an extended property is of. A key has them as either.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Described {
    Constraint,
    Index,
}

/// Something that depends on a column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependent {
    pub kind: Kind,
    /// Its name, after its schema or table if it is elsewhere; empty for the
    /// kinds that have none.
    pub name: String,
}

/// A [`Dependent`], and how to take it away and bring it back.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Part {
    is: Dependent,
    columns: Vec<String>,
    /// A filter, a check or a computed column's: names columns too.
    expression: Option<String>,
    /// The server doesn't show its text, so it may depend on any column.
    hidden: bool,
    drop: String,
    /// `None` when it can't be made again as it is.
    create: Option<Vec<String>>,
    clustered: bool,
    /// What needs it, so that it can't go even for a while.
    needed: Vec<Dependent>,
}

impl Part {
    fn names(&self, column: &str) -> bool {
        self.hidden
            || self
                .expression
                .as_deref()
                .is_some_and(|e| mentions(e, column))
    }

    fn touches(&self, column: &str) -> bool {
        self.columns.iter().any(|name| name == column) || self.names(column)
    }
}

/// Whether an expression names `column`: the server keeps them between
/// brackets, spelled as whoever wrote it did.
fn mentions(expression: &str, column: &str) -> bool {
    let (word, quoted) = (column.to_lowercase(), ident(column).to_lowercase());
    tokens(expression).iter().any(|token| match token.kind {
        TokenKind::Word => token.text.to_lowercase() == word,
        TokenKind::Quoted => token.text.to_lowercase() == quoted,
        _ => false,
    })
}

/// Everything [`Design::parse`] needs, on SQL Server 2012 and later.
pub fn query(database: &str, schema: &str, table: &str) -> String {
    let db = &ident(database);
    let of = |id: &str| owner(db, id, schema, table);
    // A column a server older than it doesn't have is an error, unless an
    // outer query has one with its name: then that is what is read.
    let missing = |names: &[&str]| {
        let names: Vec<_> = names.iter().map(|name| format!("0 AS {name}")).collect();
        format!("CROSS JOIN (SELECT {}) AS missing\n", names.join(", "))
    };
    let mut selects = table_script::selects(database, schema, table);

    let newer = |name: &str| {
        format!(
            "(SELECT {name} FROM {db}.sys.columns AS x \
             WHERE x.object_id = c.object_id AND x.column_id = c.column_id)"
        )
    };
    selects.push(part(
        "N'flags'",
        "0",
        "c.column_id",
        &[
            "c.name",
            "c.is_sparse",
            "c.is_filestream",
            "CASE WHEN c.xml_collection_id = 0 THEN 0 ELSE 1 END",
            "CASE WHEN c.rule_object_id = 0 THEN 0 ELSE 1 END",
            &newer("is_masked"),
            &format!(
                "CASE WHEN {} > 0 THEN 1 ELSE 0 END",
                newer("encryption_type")
            ),
            &format!(
                "CASE WHEN {} > 0 THEN 1 ELSE 0 END",
                newer("generated_always_type")
            ),
        ],
        format!(
            "FROM {db}.sys.columns AS c\n{}{}",
            missing(&["is_masked", "encryption_type", "generated_always_type"]),
            of("c.object_id")
        ),
    ));

    selects.push(part(
        "N'options'",
        "i.index_id",
        "0",
        &[
            "i.name",
            "i.index_id",
            "i.is_padded",
            "i.fill_factor",
            "i.ignore_dup_key",
            "st.no_recompute",
            "i.allow_row_locks",
            "i.allow_page_locks",
            &format!(
                "(SELECT optimize_for_sequential_key FROM {db}.sys.indexes AS x \
                 WHERE x.object_id = i.object_id AND x.index_id = i.index_id)"
            ),
            &format!(
                "(SELECT TOP (1) p.data_compression_desc FROM {db}.sys.partitions AS p \
                 WHERE p.object_id = i.object_id AND p.index_id = i.index_id \
                 ORDER BY p.partition_number)"
            ),
            "d.name",
            "d.type",
            "i.is_disabled",
            &format!(
                "(SELECT suppress_dup_key_messages FROM {db}.sys.indexes AS x \
                 WHERE x.object_id = i.object_id AND x.index_id = i.index_id)"
            ),
            &format!(
                "(SELECT TOP (1) xml_compression FROM {db}.sys.partitions AS p \
                 WHERE p.object_id = i.object_id AND p.index_id = i.index_id \
                 ORDER BY p.partition_number)"
            ),
            &format!(
                "(SELECT has_persisted_sample FROM {db}.sys.stats AS y \
                 WHERE y.object_id = i.object_id AND y.stats_id = i.index_id)"
            ),
        ],
        format!(
            "FROM {db}.sys.indexes AS i\n{}\
             LEFT JOIN {db}.sys.data_spaces AS d ON d.data_space_id = i.data_space_id\n\
             LEFT JOIN {db}.sys.stats AS st \
             ON st.object_id = i.object_id AND st.stats_id = i.index_id\n{}\n\
             AND i.type IN (1, 2) AND i.is_hypothetical = 0",
            missing(&[
                "optimize_for_sequential_key",
                "suppress_dup_key_messages",
                "xml_compression",
                "has_persisted_sample",
            ]),
            of("i.object_id")
        ),
    ));

    let newer_of_stats = |name: &str| {
        format!(
            "(SELECT {name} FROM {db}.sys.stats AS y \
             WHERE y.object_id = st.object_id AND y.stats_id = st.stats_id)"
        )
    };
    selects.push(part(
        "N'statistics'",
        "st.stats_id",
        "x.stats_column_id",
        &[
            "st.name",
            "c.name",
            "st.filter_definition",
            "st.no_recompute",
            &newer_of_stats("is_incremental"),
            &newer_of_stats("has_persisted_sample"),
            &newer_of_stats("auto_drop"),
        ],
        format!(
            "FROM {db}.sys.stats AS st\n{}\
             JOIN {db}.sys.stats_columns AS x \
             ON x.object_id = st.object_id AND x.stats_id = st.stats_id\n\
             JOIN {db}.sys.columns AS c \
             ON c.object_id = x.object_id AND c.column_id = x.column_id\n{}\n\
             AND st.user_created = 1",
            missing(&["is_incremental", "has_persisted_sample", "auto_drop"]),
            of("st.object_id")
        ),
    ));

    selects.push(part(
        "N'described'",
        "p.major_id",
        "p.minor_id",
        &[
            "COALESCE(i.name, k.name)",
            "CASE p.class WHEN 7 THEN N'INDEX' ELSE N'CONSTRAINT' END",
        ],
        format!(
            "FROM {db}.sys.extended_properties AS p\n\
             LEFT JOIN {db}.sys.objects AS k ON p.class = 1 AND k.object_id = p.major_id\n\
             LEFT JOIN {db}.sys.indexes AS i \
             ON p.class = 7 AND i.object_id = p.major_id AND i.index_id = p.minor_id\n{}",
            of("COALESCE(i.object_id, k.parent_object_id)")
        ),
    ));

    selects.push(part(
        "N'incoming'",
        "f.object_id",
        "fc.constraint_column_id",
        &["f.name", "c.name", "ps.name", "p.name", "f.key_index_id"],
        format!(
            "FROM {db}.sys.foreign_keys AS f\n\
             JOIN {db}.sys.foreign_key_columns AS fc ON fc.constraint_object_id = f.object_id\n\
             JOIN {db}.sys.columns AS c \
             ON c.object_id = fc.referenced_object_id AND c.column_id = fc.referenced_column_id\n\
             JOIN {db}.sys.objects AS p ON p.object_id = f.parent_object_id\n\
             JOIN {db}.sys.schemas AS ps ON ps.schema_id = p.schema_id\n{}",
            of("f.referenced_object_id")
        ),
    ));

    // Constraints whose script would lose an option.
    for catalog in ["foreign_keys", "check_constraints"] {
        selects.push(part(
            "N'partial'",
            "k.object_id",
            "0",
            &["k.name"],
            format!(
                "FROM {db}.sys.{catalog} AS k\n{}\nAND k.is_not_for_replication = 1",
                of("k.parent_object_id")
            ),
        ));
    }

    // What this module never drops: the column, what it is, and its name.
    let holds = |what: &str, id: &str, name: [&str; 2], from: String| {
        part(
            "N'holds'",
            id,
            "0",
            &["c.name", what, name[0], name[1]],
            from,
        )
    };
    selects.push(holds(
        "CASE WHEN x.partition_ordinal > 0 THEN N'partition' ELSE i.type_desc END",
        "i.index_id",
        [
            "NULL",
            "CASE WHEN x.partition_ordinal > 0 THEN d.name ELSE i.name END",
        ],
        format!(
            "FROM {db}.sys.indexes AS i\n\
             JOIN {db}.sys.index_columns AS x \
             ON x.object_id = i.object_id AND x.index_id = i.index_id\n\
             JOIN {db}.sys.columns AS c \
             ON c.object_id = x.object_id AND c.column_id = x.column_id\n\
             LEFT JOIN {db}.sys.data_spaces AS d ON d.data_space_id = i.data_space_id\n{}\n\
             AND (i.type NOT IN (0, 1, 2) OR x.partition_ordinal > 0) AND i.is_hypothetical = 0",
            of("i.object_id")
        ),
    ));
    selects.push(holds(
        "N'fulltext'",
        "0",
        ["NULL", "NULL"],
        format!(
            "FROM {db}.sys.fulltext_index_columns AS x\n\
             JOIN {db}.sys.columns AS c \
             ON c.object_id = x.object_id AND c.column_id = x.column_id\n{}",
            of("x.object_id")
        ),
    ));
    // Its own checks, defaults and computed columns are in their catalogs. The
    // newer `sys.sql_expression_dependencies` asks for permissions this doesn't.
    // One that is missed costs a refusal: the server guards what is bound.
    selects.push(holds(
        "N'bound'",
        "m.object_id",
        ["ms.name", "m.name"],
        format!(
            "FROM {db}.sys.sql_dependencies AS e\n\
             JOIN {db}.sys.objects AS m ON m.object_id = e.object_id\n\
             JOIN {db}.sys.schemas AS ms ON ms.schema_id = m.schema_id\n\
             LEFT JOIN {db}.sys.columns AS c \
             ON c.object_id = e.referenced_major_id AND c.column_id = e.referenced_minor_id\n{}\n\
             AND e.class = 1 AND m.type NOT IN ('C', 'D', 'U')",
            of("e.referenced_major_id")
        ),
    ));

    let newer = |name: &str| {
        format!("(SELECT {name} FROM {db}.sys.tables AS x WHERE x.object_id = t.object_id)")
    };
    let sizes = format!(
        "{db}.sys.partitions AS p WHERE p.object_id = t.object_id AND p.index_id IN (0, 1)"
    );
    selects.push(part(
        "N'table'",
        "0",
        "0",
        &[
            &format!("(SELECT SUM(p.rows) FROM {sizes})"),
            &format!(
                "(SELECT SUM(a.total_pages) * 8 FROM {db}.sys.partitions AS p \
                 JOIN {db}.sys.allocation_units AS a \
                 ON a.container_id = CASE a.type WHEN 2 THEN p.partition_id ELSE p.hobt_id END \
                 WHERE p.object_id = t.object_id)"
            ),
            "CONVERT(nvarchar(30), t.modify_date, 126)",
            &newer("temporal_type"),
            &newer("is_memory_optimized"),
            &newer("is_external"),
            &newer("ledger_type"),
            &newer("is_node"),
            &newer("is_edge"),
            "t.is_filetable",
            "CASE WHEN t.is_replicated = 1 OR t.is_published = 1 OR t.is_schema_published = 1 \
             OR t.is_merge_published = 1 THEN 1 ELSE 0 END",
            "t.is_tracked_by_cdc",
            &format!(
                "(SELECT COUNT(*) FROM {db}.sys.change_tracking_tables AS x \
                 WHERE x.object_id = t.object_id)"
            ),
            &format!(
                "(SELECT x.unique_index_id FROM {db}.sys.fulltext_indexes AS x \
                 WHERE x.object_id = t.object_id)"
            ),
        ],
        format!(
            "FROM {db}.sys.tables AS t\n{}{}",
            missing(&[
                "temporal_type",
                "is_memory_optimized",
                "is_external",
                "ledger_type",
                "is_node",
                "is_edge",
            ]),
            of("t.object_id")
        ),
    ));

    selects.push(part(
        "N'alias'",
        "ty.user_type_id",
        "0",
        &[
            "ts.name",
            "ty.name",
            "NULL",
            "b.name",
            "0",
            "ty.max_length",
            "ty.precision",
            "ty.scale",
        ],
        format!(
            "FROM {db}.sys.types AS ty\n\
             JOIN {db}.sys.schemas AS ts ON ts.schema_id = ty.schema_id\n\
             JOIN {db}.sys.types AS b ON b.user_type_id = ty.system_type_id\n\
             WHERE ty.is_user_defined = 1 AND ty.is_table_type = 0 AND ty.is_assembly_type = 0"
        ),
    ));
    union(&selects)
}

impl Design {
    /// From the rows of [`query`]. `None` when it isn't a table, or the server
    /// didn't show it whole.
    pub fn parse(database: &str, schema: &str, table: &str, rows: &ResultSet) -> Option<Self> {
        let of = |kind| {
            let rows = rows.rows.iter().map(Vec::as_slice);
            rows.filter(move |row| cell(row, 0) == Some(kind))
        };
        if rows.truncated() {
            return None;
        }
        let about = of("table").next()?;
        let aliases: Vec<_> = of("alias")
            .filter_map(|row| {
                Some(Alias {
                    schema: cell(row, 1)?.into(),
                    name: cell(row, 2)?.into(),
                    base: data_type(row, 3)?,
                })
            })
            .collect();
        let flags = by_name(of("flags"));
        let keys: Vec<_> = of("primary").filter_map(|row| cell(row, 2)).collect();
        let columns: Option<Vec<_>> = of("column")
            .map(|row| {
                let name = cell(row, 1)?;
                let (_, flags) = flags.iter().find(|(of, _)| *of == name)?;
                column(row, flags[0], &aliases, keys.contains(&name))
            })
            .collect();
        let columns = columns.filter(|columns| !columns.is_empty())?;
        let number = |at| cell(about, at).and_then(|text| text.parse().ok());
        Some(Self {
            database: database.into(),
            schema: schema.into(),
            table: table.into(),
            rows: number(1),
            kilobytes: number(2),
            traits: traits(about),
            aliases,
            described: of("described")
                .filter_map(|row| {
                    let kind = match cell(row, 2)? {
                        "INDEX" => Described::Index,
                        _ => Described::Constraint,
                    };
                    Some((cell(row, 1)?.into(), kind))
                })
                .collect(),
            parts: parts(&qualified(schema, table), &columns, about, of),
            columns,
            modified: cell(about, 3)?.into(),
        })
    }

    /// What depends on a column: what the server asks about before changing it.
    pub fn dependents(&self, column: usize) -> Vec<Dependent> {
        let Some(column) = self.columns.get(column) else {
            return Vec::new();
        };
        let touching = self.parts.iter().filter(|part| part.touches(&column.name));
        let mut found: Vec<_> = touching.map(|part| part.is.clone()).collect();
        found.extend(column.default.iter().map(|default| Dependent {
            kind: Kind::Default,
            name: default.constraint.clone().unwrap_or_default(),
        }));
        found
    }

    /// `[schema].[table]`.
    fn name(&self) -> String {
        qualified(&self.schema, &self.table)
    }
}

fn column(row: &Row, flags: &Row, aliases: &[Alias], in_primary_key: bool) -> Option<Column> {
    let text = data_type(row, 2)?;
    let computed = flag(row, 11).then(|| Computed {
        definition: cell(row, 12).map(str::to_owned),
        persisted: flag(row, 13),
    });
    let default = flag(row, 14).then(|| DefaultValue {
        constraint: cell(row, 15).map(str::to_owned),
        definition: cell(row, 16).map(str::to_owned),
    });
    let declared = valid_type(&text, aliases).unwrap_or(Declared::unknown(text));
    let mut fixed = Vec::new();
    let own = [
        (computed.is_some(), Fixed::Computed),
        (declared.is_rowversion(), Fixed::RowVersion),
        (flag(row, 18), Fixed::RowGuid),
        (flag(flags, 2), Fixed::Sparse),
        (flag(flags, 3), Fixed::FileStream),
        (flag(flags, 4), Fixed::TypedXml),
        (flag(flags, 5), Fixed::Rule),
        (flag(flags, 6), Fixed::Masked),
        (flag(flags, 7), Fixed::Encrypted),
        (flag(flags, 8), Fixed::Generated),
        (declared.base.is_none(), Fixed::UnknownType),
    ];
    fixed.extend(own.into_iter().filter_map(|(is, why)| is.then_some(why)));
    let stored = [2, 3, 5, 6, 7].map(|at| cell(row, at).unwrap_or_default().to_owned());
    Some(Column {
        name: cell(row, 1)?.into(),
        declared,
        nullable: flag(row, 8),
        default,
        identity: cell(row, 9)
            .zip(cell(row, 10))
            .map(|(seed, increment)| Identity {
                seed: seed.into(),
                increment: increment.into(),
            }),
        computed,
        collation: cell(row, 17).map(str::to_owned),
        in_primary_key,
        fixed,
        stored,
    })
}

fn traits(about: &Row) -> Vec<Trait> {
    let is = [
        (cell(about, 4) == Some("2"), Trait::Temporal),
        (cell(about, 4) == Some("1"), Trait::History),
        (flag(about, 5), Trait::MemoryOptimized),
        (flag(about, 6), Trait::External),
        (
            cell(about, 7).is_some_and(|kind| kind != "0"),
            Trait::Ledger,
        ),
        (flag(about, 8) || flag(about, 9), Trait::Graph),
        (flag(about, 10), Trait::FileTable),
        (flag(about, 11), Trait::Replicated),
        (flag(about, 12), Trait::Captured),
        (
            cell(about, 13).is_some_and(|count| count != "0"),
            Trait::Tracked,
        ),
    ];
    is.into_iter()
        .filter_map(|(is, what)| is.then_some(what))
        .collect()
}

fn parts<'a, I: Iterator<Item = &'a Row>>(
    table: &str,
    columns: &[Column],
    about: &Row,
    of: impl Fn(&'static str) -> I,
) -> Vec<Part> {
    let names = |rows: &[&Row]| -> Vec<String> {
        rows.iter()
            .filter_map(|row| cell(row, 2))
            .map(str::to_owned)
            .collect()
    };
    let constraint = |name: &str| format!("ALTER TABLE {table} DROP CONSTRAINT {}", ident(name));
    let plain = |kind, name: String, columns| Part {
        is: Dependent { kind, name },
        columns,
        expression: None,
        hidden: false,
        drop: String::new(),
        create: None,
        clustered: false,
        needed: Vec::new(),
    };
    let partial = by_name(of("partial"));
    let whole = |name: &str| !partial.iter().any(|(other, _)| *other == name);
    let mut parts = Vec::new();

    for (name, rows) in by_name(of("foreign")) {
        parts.push(Part {
            drop: constraint(name),
            create: table_script::foreign_key(table, name, &rows).filter(|_| whole(name)),
            ..plain(Kind::ForeignKey, name.into(), names(&rows))
        });
    }
    for (name, rows) in by_name(of("check")) {
        parts.push(Part {
            expression: cell(rows[0], 2).map(str::to_owned),
            hidden: cell(rows[0], 2).is_none(),
            drop: constraint(name),
            create: table_script::check(table, name, rows[0]).filter(|_| whole(name)),
            ..plain(Kind::Check, name.into(), Vec::new())
        });
    }
    for (name, rows) in by_name(of("statistics")) {
        let first = rows[0];
        let quoted: Vec<_> = names(&rows).iter().map(|name| ident(name)).collect();
        let mut create = format!(
            "CREATE STATISTICS {} ON {table} ({})",
            ident(name),
            quoted.join(", ")
        );
        if let Some(filter) = cell(first, 3) {
            create.push_str(&format!(" WHERE {filter}"));
        }
        let options = [(4, "NORECOMPUTE"), (7, "AUTO_DROP = ON")];
        let options = options.into_iter().filter(|(at, _)| flag(first, *at));
        let options: Vec<_> = options.map(|(_, option)| option).collect();
        if !options.is_empty() {
            create.push_str(&format!(" WITH {}", options.join(", ")));
        }
        parts.push(Part {
            expression: cell(first, 3).map(str::to_owned),
            drop: format!("DROP STATISTICS {table}.{}", ident(name)),
            // By partition, or with a sample of its own, whose size isn't here.
            create: (!flag(first, 5) && !flag(first, 6)).then(|| vec![create]),
            ..plain(Kind::Statistics, name.into(), names(&rows))
        });
    }

    let incoming: Vec<_> = by_owner(of("incoming"));
    let tracked = traits(about).iter().any(|what| !what.blocks());
    let options = by_name(of("options"));
    for (kind, word) in [
        (Kind::Index, "index"),
        (Kind::Unique, "unique"),
        (Kind::PrimaryKey, "primary"),
    ] {
        for (name, rows) in by_name(of(word)) {
            let options = options.iter().find(|(of, _)| *of == name);
            let options = options.map(|(_, rows)| rows[0]);
            let mut needed: Vec<_> = incoming
                .iter()
                .filter(|(_, _, index)| options.is_some_and(|row| cell(row, 2) == *index))
                .map(|(is, ..)| is.clone())
                .collect();
            let full_text = cell(about, 14);
            if full_text.is_some() && options.is_some_and(|row| cell(row, 2) == full_text) {
                needed.push(Dependent {
                    kind: Kind::FullText,
                    name: String::new(),
                });
            }
            if kind == Kind::PrimaryKey {
                let others =
                    of("holds").filter(|row| matches!(cell(row, 2), Some("XML" | "SPATIAL")));
                for row in others {
                    let is = Dependent {
                        kind: Kind::OtherIndex,
                        name: cell(row, 4).unwrap_or_default().into(),
                    };
                    if !needed.contains(&is) {
                        needed.push(is);
                    }
                }
                if tracked {
                    needed.push(Dependent {
                        kind: Kind::Tracking,
                        name: String::new(),
                    });
                }
            }
            let (drop, create) = match kind {
                Kind::Index => (
                    format!("DROP INDEX {} ON {table}", ident(name)),
                    table_script::index(table, name, &rows),
                ),
                _ => {
                    let words = if kind == Kind::Unique {
                        "UNIQUE"
                    } else {
                        "PRIMARY KEY"
                    };
                    let key = table_script::key_constraint(words, name, &rows);
                    (constraint(name), format!("ALTER TABLE {table} ADD {key}"))
                }
            };
            let ending = options.and_then(index_options);
            parts.push(Part {
                expression: cell(rows[0], 7).map(str::to_owned),
                drop,
                create: ending.map(|ending| vec![format!("{create}{ending}")]),
                clustered: cell(rows[0], 5) == Some("CLUSTERED"),
                needed,
                ..plain(kind, name.into(), names(&rows))
            });
        }
    }

    for (is, columns, _) in incoming {
        parts.push(plain(is.kind, is.name, columns));
    }
    for column in columns {
        if let Some(computed) = &column.computed {
            parts.push(Part {
                expression: computed.definition.clone(),
                hidden: computed.definition.is_none(),
                ..plain(Kind::Computed, column.name.clone(), Vec::new())
            });
        }
    }
    for row in of("holds") {
        let (Some(what), name) = (cell(row, 2), cell(row, 4).unwrap_or_default()) else {
            continue;
        };
        let (kind, name) = match what {
            "bound" => (
                Kind::SchemaBound,
                format!("{}.{name}", cell(row, 3).unwrap_or_default()),
            ),
            "fulltext" => (Kind::FullText, String::new()),
            "partition" => (Kind::Partition, name.into()),
            _ => (Kind::OtherIndex, name.into()),
        };
        let is = Dependent { kind, name };
        let columns = cell(row, 1).map(str::to_owned);
        match parts.iter_mut().find(|part: &&mut Part| part.is == is) {
            Some(part) => part.columns.extend(columns),
            None => parts.push(plain(is.kind, is.name, columns.into_iter().collect())),
        }
    }
    parts
}

/// Other tables' foreign keys to this one: their columns here and the index
/// that keeps them unique. Two tables in different schemas can use one name.
fn by_owner<'a>(
    rows: impl Iterator<Item = &'a Row>,
) -> Vec<(Dependent, Vec<String>, Option<&'a str>)> {
    let mut found: Vec<(Dependent, Vec<String>, Option<&str>)> = Vec::new();
    for row in rows {
        let text = |at| cell(row, at).unwrap_or_default();
        let is = Dependent {
            kind: Kind::ReferencedBy,
            name: format!("{}.{}.{}", text(3), text(4), text(1)),
        };
        match found.iter_mut().find(|(other, ..)| *other == is) {
            Some((_, columns, _)) => columns.push(text(2).into()),
            None => found.push((is, vec![text(2).into()], cell(row, 5))),
        }
    }
    found
}

/// What goes after an index's columns for it to be as it was. `None` for one
/// that wouldn't be: partitioned, disabled, that hides its repeated keys, with
/// its XML compressed, or whose statistics keep a sample of their own.
fn index_options(row: &Row) -> Option<String> {
    let space = cell(row, 11)?;
    if cell(row, 12).map(str::trim) != Some("FG") || (13..=16).any(|at| flag(row, at)) {
        return None;
    }
    let mut with = Vec::new();
    let mut option = |given: bool, text: String| {
        if given {
            with.push(text);
        }
    };
    option(flag(row, 3), "PAD_INDEX = ON".into());
    let fill = cell(row, 4).unwrap_or("0");
    option(fill != "0", format!("FILLFACTOR = {fill}"));
    option(flag(row, 5), "IGNORE_DUP_KEY = ON".into());
    option(flag(row, 6), "STATISTICS_NORECOMPUTE = ON".into());
    option(!flag(row, 7), "ALLOW_ROW_LOCKS = OFF".into());
    option(!flag(row, 8), "ALLOW_PAGE_LOCKS = OFF".into());
    option(flag(row, 9), "OPTIMIZE_FOR_SEQUENTIAL_KEY = ON".into());
    let compression = cell(row, 10).unwrap_or("NONE");
    option(
        compression != "NONE",
        format!("DATA_COMPRESSION = {compression}"),
    );
    let with = match with.as_slice() {
        [] => String::new(),
        with => format!(" WITH ({})", with.join(", ")),
    };
    Some(format!("{with} ON {}", ident(space)))
}
