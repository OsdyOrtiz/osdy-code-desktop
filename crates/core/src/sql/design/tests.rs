use super::*;
use crate::sql::batches::split;
use crate::sql::results::ResultSet;
use crate::sql::rows::{BEGIN, WRITTEN};

type Line = Vec<Option<String>>;

fn line(kind: &str, values: &[&str]) -> Line {
    let values = [kind].into_iter().chain(values.iter().copied());
    let mut line: Line = values
        .map(|value| (value != "NULL").then(|| value.to_owned()))
        .collect();
    line.resize(19, None);
    line
}

/// A column's two rows: `kind` is its name in `sys.types`, length, precision
/// and scale.
fn column(name: &str, kind: [&str; 4], nullable: bool, more: &[(usize, &str)]) -> Vec<Line> {
    let [of, length, precision, scale] = kind;
    let null = if nullable { "1" } else { "0" };
    let mut row = line(
        "column",
        &[
            name, "sys", of, "0", length, precision, scale, null, "NULL", "NULL", "0", "NULL", "0",
            "0",
        ],
    );
    row[18] = Some("0".into());
    for (at, value) in more {
        row[*at] = Some(value.to_string());
    }
    vec![
        row,
        line("flags", &[name, "0", "0", "0", "0", "0", "0", "0"]),
    ]
}

const INT: [&str; 4] = ["int", "4", "10", "0"];
const NVARCHAR50: [&str; 4] = ["nvarchar", "100", "0", "0"];

fn about(change: &[(usize, &str)]) -> Line {
    let mut row = line(
        "table",
        &[
            "12",
            "72",
            "2024-05-06T07:08:09.123",
            "0",
            "0",
            "0",
            "0",
            "0",
            "0",
            "0",
            "0",
            "0",
            "0",
        ],
    );
    for (at, value) in change {
        row[*at] = Some(value.to_string());
    }
    row
}

fn parse(rows: Vec<Line>) -> Option<Design> {
    let mut set = ResultSet::default();
    rows.into_iter().for_each(|row| set.push(row));
    Design::parse("d]b", "dbo", "t's", &set)
}

/// `Id int` as the key, `Name nvarchar(50) NULL` and `Age int NULL`.
fn plain() -> Vec<Line> {
    let mut rows = vec![about(&[])];
    rows.extend(column("Id", INT, false, &[]));
    rows.extend(column("Name", NVARCHAR50, true, &[]));
    rows.extend(column("Age", INT, true, &[]));
    rows.extend(index("primary", "PK_t", "1", "Id", "CLUSTERED", "NULL"));
    rows
}

fn index(kind: &str, name: &str, id: &str, column: &str, how: &str, filter: &str) -> Vec<Line> {
    vec![
        line(kind, &[name, column, "0", "0", how, "0", filter]),
        line(
            "options",
            &[
                name, id, "0", "0", "0", "0", "1", "1", "0", "NONE", "PRIMARY", "FG", "0",
            ],
        ),
    ]
}

fn with(more: Vec<Line>) -> Design {
    let mut rows = plain();
    rows.extend(more);
    parse(rows).unwrap()
}

fn kind(text: &str) -> Declared {
    valid_type(text, &[]).unwrap()
}

const NAME: usize = 1;
const AGE: usize = 2;

fn changes(design: &Design, change: impl FnOnce(&Design, &mut Changes)) -> Changes {
    let mut changes = Changes::default();
    change(design, &mut changes);
    changes
}

/// The script's statements after the ones that take the table and check it.
fn body(design: &Design, changes: &Changes) -> String {
    let script = script(design, changes).unwrap();
    assert_eq!(split(&script).len(), 2, "{script}");
    let end = format!("\nCOMMIT TRANSACTION;\nPRINT N'{WRITTEN}';");
    let start =
        "THROW 50000, N'Someone changed this table after it was read. Nothing was written.', 1;\n";
    let (_, body) = script.split_once(start).unwrap();
    body.strip_suffix(&end).unwrap().to_owned()
}

fn retype(design: &Design, column: usize, to: &str) -> Changes {
    changes(design, |design, changes| {
        changes.set_type(design, column, kind(to))
    })
}

fn dependent(kind: Kind, name: &str) -> Dependent {
    Dependent {
        kind,
        name: name.into(),
    }
}

fn blocked(design: &Design, changes: &Changes) -> Vec<Warning> {
    match script(design, changes) {
        Err(Problem::Blocked(warnings)) => warnings,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_whole_script() {
    let design = with(Vec::new());
    let changes = changes(&design, |design, changes| {
        changes.set_type(design, NAME, kind("nvarchar(100)"));
        changes.drop_column(design, AGE);
        changes.rename(design, NAME, "Full name");
        changes.add(Added {
            name: "Born".into(),
            declared: kind("date"),
            nullable: true,
            default: None,
        });
        changes.rename_table(design, "people");
    });
    assert_eq!(
        script(&design, &changes).unwrap(),
        format!(
            "\
-- [d]]b].[dbo].[t's]: 1 changed, 1 dropped, 1 added. All of it or nothing.
USE [d]]b]
GO
{BEGIN}-- Everyone else would wait behind this script: it gives up after 10 seconds.
SET LOCK_TIMEOUT 10000;

-- Takes the table, and stops if it isn't as it was read.
IF DB_NAME() <> N'd]b' OR OBJECT_ID(N'[dbo].[t''s]', N'U') IS NULL
    THROW 50000, N'The table isn''t in this database. Nothing was written.', 1;
DECLARE @taken int = (SELECT TOP (1) 1 FROM [dbo].[t's] WITH (TABLOCKX, HOLDLOCK));
IF (SELECT CONVERT(nvarchar(30), modify_date, 126) FROM sys.tables WHERE object_id = OBJECT_ID(N'[dbo].[t''s]', N'U'))
        <> N'2024-05-06T07:08:09.123'
    OR (SELECT COUNT(*) FROM sys.columns WHERE object_id = OBJECT_ID(N'[dbo].[t''s]', N'U')) <> 3
    OR EXISTS (
        SELECT * FROM (VALUES
            (N'Id', N'sys', N'int', 4, 10, 0, 0),
            (N'Name', N'sys', N'nvarchar', 100, 0, 0, 1),
            (N'Age', N'sys', N'int', 4, 10, 0, 1)
        ) AS was (name, type_schema, type_name, length, digits, decimals, nullable)
        EXCEPT
        SELECT c.name, s.name, y.name, c.max_length, c.precision, c.scale, c.is_nullable
        FROM sys.columns AS c
        JOIN sys.types AS y ON y.user_type_id = c.user_type_id
        JOIN sys.schemas AS s ON s.schema_id = y.schema_id
        WHERE c.object_id = OBJECT_ID(N'[dbo].[t''s]', N'U')
    )
    THROW 50000, N'Someone changed this table after it was read. Nothing was written.', 1;

-- [Age] goes, with its data.
ALTER TABLE [dbo].[t's] DROP COLUMN [Age];

-- [Name]: from nvarchar(50) NULL to nvarchar(100) NULL.
ALTER TABLE [dbo].[t's] ALTER COLUMN [Name] nvarchar(100) NULL;

-- [Name] is now [Full name].
DECLARE @failed int;
EXEC @failed = sys.sp_rename N'[dbo].[t''s].[Name]', N'Full name', N'COLUMN';
IF @failed <> 0
    THROW 50000, N'A name could not be changed. Nothing was written.', 1;

-- [Born] is new.
ALTER TABLE [dbo].[t's] ADD [Born] date NULL;

-- The table is now [people].
EXEC @failed = sys.sp_rename N'[dbo].[t''s]', N'people', N'OBJECT';
IF @failed <> 0
    THROW 50000, N'A name could not be changed. Nothing was written.', 1;

COMMIT TRANSACTION;
PRINT N'All of it was written.';"
        )
    );
}

#[test]
fn several_changes_in_one_column_go_in_the_order_that_works() {
    let mut rows = vec![about(&[])];
    let collated = &[
        (14, "1"),
        (15, "DF_old"),
        (16, "(N'?')"),
        (17, "Latin1_General_BIN2"),
    ];
    rows.extend(column("Name", NVARCHAR50, true, collated));
    let design = parse(rows).unwrap();
    let all = changes(&design, |design, changes| {
        changes.rename(design, 0, "Title");
        changes.set_type(design, 0, kind("varchar(20)"));
        changes.set_nullable(design, 0, false);
        changes.fill_nulls(design, 0, true);
        changes.set_default(design, 0, Some(" 'none' ".into()));
    });
    assert_eq!(
        body(&design, &all),
        "
-- [Name]: from nvarchar(50) NULL to varchar(20) NOT NULL, its NULLs take the default, default 'none'.
ALTER TABLE [dbo].[t's] DROP CONSTRAINT [DF_old];
ALTER TABLE [dbo].[t's] ALTER COLUMN [Name] varchar(20) COLLATE Latin1_General_BIN2 NULL;
UPDATE [dbo].[t's] SET [Name] = ('none') WHERE [Name] IS NULL;
ALTER TABLE [dbo].[t's] ALTER COLUMN [Name] varchar(20) COLLATE Latin1_General_BIN2 NOT NULL;
ALTER TABLE [dbo].[t's] ADD CONSTRAINT [DF_old] DEFAULT ('none') FOR [Name];

-- [Name] is now [Title].
DECLARE @failed int;
EXEC @failed = sys.sp_rename N'[dbo].[t''s].[Name]', N'Title', N'COLUMN';
IF @failed <> 0
    THROW 50000, N'A name could not be changed. Nothing was written.', 1;
"
    );

    // Not asked for, the empty ones aren't filled; the default comes back as
    // it was, and the type is said even if it stays.
    let strict = changes(&design, |design, changes| {
        changes.set_nullable(design, 0, false)
    });
    assert_eq!(
        body(&design, &strict),
        "
-- [Name]: from nvarchar(50) NULL to nvarchar(50) NOT NULL.
ALTER TABLE [dbo].[t's] DROP CONSTRAINT [DF_old];
ALTER TABLE [dbo].[t's] ALTER COLUMN [Name] nvarchar(50) COLLATE Latin1_General_BIN2 NOT NULL;
ALTER TABLE [dbo].[t's] ADD CONSTRAINT [DF_old] DEFAULT (N'?') FOR [Name];
"
    );
    let removed = changes(&design, |design, changes| {
        changes.set_default(design, 0, None)
    });
    assert_eq!(
        body(&design, &removed),
        "\n-- [Name]: without its default.\nALTER TABLE [dbo].[t's] DROP CONSTRAINT [DF_old];\n"
    );
    // Its collation is a text's.
    let binary = script(&design, &retype(&design, 0, "int")).unwrap();
    assert!(binary.contains("ALTER COLUMN [Name] int NULL;"), "{binary}");
}

#[test]
fn new_defaults_have_the_name_of_the_table_and_the_column() {
    let design = with(vec![line("check", &["df_T'S_age", "([Id]>(0))", "0", "0"])]);
    let long = "x".repeat(128);
    let changes = changes(&design, |design, changes| {
        changes.set_default(design, AGE, Some("18".into()));
        for name in ["a", &long] {
            changes.add(Added {
                name: name.into(),
                declared: kind("int"),
                nullable: false,
                default: Some("0".into()),
            });
        }
    });
    assert_eq!(
        body(&design, &changes),
        format!(
            "
-- [Age]: default 18.
ALTER TABLE [dbo].[t's] ADD CONSTRAINT [DF_t's_Age_2] DEFAULT (18) FOR [Age];

-- [a] is new.
ALTER TABLE [dbo].[t's] ADD [a] int NOT NULL CONSTRAINT [DF_t's_a] DEFAULT (0);

-- [{long}] is new.
ALTER TABLE [dbo].[t's] ADD [{long}] int NOT NULL CONSTRAINT [DF_t's_{}] DEFAULT (0);
",
            "x".repeat(121)
        )
    );
}

/// The renames of a body: the old name and the new one.
fn renames(body: &str) -> Vec<&str> {
    let lines = body
        .lines()
        .filter_map(|line| line.strip_prefix("EXEC @failed = sys.sp_rename "));
    lines
        .map(|line| line.strip_suffix(", N'COLUMN';").unwrap())
        .collect()
}

#[test]
fn columns_can_swap_their_names_or_take_one_that_is_freed() {
    let design = with(Vec::new());
    let swap = changes(&design, |design, changes| {
        changes.rename(design, NAME, "Age");
        changes.rename(design, AGE, "name");
    });
    assert_eq!(
        renames(&body(&design, &swap)),
        [
            "N'[dbo].[t''s].[Name]', N'renaming 1'",
            "N'[dbo].[t''s].[Age]', N'name'",
            "N'[dbo].[t''s].[renaming 1]', N'Age'",
        ]
    );
    let chain = changes(&design, |design, changes| {
        changes.rename(design, 0, "Name");
        changes.rename(design, NAME, "Age");
        changes.drop_column(design, AGE);
    });
    let chain = body(&design, &Changes::clone(&chain));
    // The key goes along with its column.
    assert!(!chain.contains("PK_t"));
    assert!(chain.find("DROP COLUMN [Age]") < chain.find("sp_rename"));
    assert_eq!(
        renames(&chain),
        [
            "N'[dbo].[t''s].[Name]', N'Age'",
            "N'[dbo].[t''s].[Id]', N'Name'"
        ]
    );
    let case = changes(&design, |design, changes| {
        changes.rename(design, NAME, "NAME")
    });
    assert_eq!(
        renames(&body(&design, &case)),
        ["N'[dbo].[t''s].[Name]', N'NAME'"]
    );
}

#[test]
fn a_name_stays_a_name_whatever_it_has() {
    let odd = "a.b]c'd\nGO\nDROP TABLE x--%";
    let mut rows = vec![about(&[])];
    rows.extend(column(
        odd,
        INT,
        true,
        &[(14, "1"), (15, odd), (16, "((0))")],
    ));
    let design = parse(rows).unwrap();
    let changes = changes(&design, |design, changes| {
        changes.set_type(design, 0, kind("bigint"));
        changes.rename(design, 0, "[x].y'\nz");
    });
    let quoted = "[a.b]]c'd\nGO\nDROP TABLE x--%]";
    let shown = "[a.b]]c'd GO DROP TABLE x--%]";
    assert_eq!(
        body(&design, &changes),
        format!(
            "
-- {shown}: from int NULL to bigint NULL.
ALTER TABLE [dbo].[t's] DROP CONSTRAINT {quoted};
ALTER TABLE [dbo].[t's] ALTER COLUMN {quoted} bigint NULL;
ALTER TABLE [dbo].[t's] ADD CONSTRAINT {quoted} DEFAULT ((0)) FOR {quoted};

-- {shown} is now [[x]].y' z].
DECLARE @failed int;
EXEC @failed = sys.sp_rename N'[dbo].[t''s].[a.b]]c''d\nGO\nDROP TABLE x--%]', N'[x].y''\nz', N'COLUMN';
IF @failed <> 0
    THROW 50000, N'A name could not be changed. Nothing was written.', 1;
"
        )
    );
}

/// Every kind of thing the script takes away and makes again, over `Age`.
fn hung() -> Vec<Line> {
    let mut rows = vec![
        line(
            "foreign",
            &[
                "FK_a",
                "Age",
                "s",
                "o",
                "k",
                "NO_ACTION",
                "CASCADE",
                "0",
                "0",
            ],
        ),
        line("check", &["CK_a", "([AGE]>(0))", "0", "1"]),
        line("check", &["CK_other", "([Id]>(0))", "0", "0"]),
        line("statistics", &["ST_a", "Id", "([Age]>(1))", "1", "0"]),
        line("statistics", &["ST_a", "Age", "([Age]>(1))", "1", "0"]),
    ];
    rows.extend(index(
        "index",
        "IX_a",
        "3",
        "Name",
        "NONCLUSTERED",
        "([Age]>(5))",
    ));
    let mut unique = index("unique", "UQ_a", "4", "Age", "NONCLUSTERED", "NULL");
    let options = [
        "UQ_a", "4", "1", "80", "1", "1", "0", "0", "1", "PAGE", "f]g", "FG", "0",
    ];
    unique[1] = line("options", &options);
    rows.extend(unique);
    rows
}

#[test]
fn what_hangs_from_a_column_is_made_again_as_it_was() {
    let design = with(hung());
    let changes = changes(&design, |design, changes| {
        changes.set_nullable(design, AGE, false)
    });
    assert_eq!(
        body(&design, &changes),
        "
-- Taken away to change what they depend on; made again below.
ALTER TABLE [dbo].[t's] DROP CONSTRAINT [FK_a];
ALTER TABLE [dbo].[t's] DROP CONSTRAINT [CK_a];
DROP STATISTICS [dbo].[t's].[ST_a];
DROP INDEX [IX_a] ON [dbo].[t's];
ALTER TABLE [dbo].[t's] DROP CONSTRAINT [UQ_a];

-- [Age]: from int NULL to int NOT NULL.
ALTER TABLE [dbo].[t's] ALTER COLUMN [Age] int NOT NULL;

-- Made again as they were.
ALTER TABLE [dbo].[t's] ADD CONSTRAINT [UQ_a] UNIQUE NONCLUSTERED ([Age]) WITH (PAD_INDEX = ON, \
FILLFACTOR = 80, IGNORE_DUP_KEY = ON, STATISTICS_NORECOMPUTE = ON, ALLOW_ROW_LOCKS = OFF, \
ALLOW_PAGE_LOCKS = OFF, OPTIMIZE_FOR_SEQUENTIAL_KEY = ON, DATA_COMPRESSION = PAGE) ON [f]]g];
CREATE NONCLUSTERED INDEX [IX_a] ON [dbo].[t's] ([Name]) WHERE ([Age]>(5)) ON [PRIMARY];
CREATE STATISTICS [ST_a] ON [dbo].[t's] ([Id], [Age]) WHERE ([Age]>(1)) WITH NORECOMPUTE;
-- Its existing rows aren't checked, as on the original.
ALTER TABLE [dbo].[t's] WITH NOCHECK ADD CONSTRAINT [CK_a] CHECK ([AGE]>(0));
ALTER TABLE [dbo].[t's] ADD CONSTRAINT [FK_a] FOREIGN KEY ([Age]) REFERENCES [s].[o] ([k]) \
ON UPDATE CASCADE;
"
    );
    assert!(
        warnings(&design, &changes).contains(&Warning::Rebuilds(vec![
            dependent(Kind::ForeignKey, "FK_a"),
            dependent(Kind::Check, "CK_a"),
            dependent(Kind::Statistics, "ST_a"),
            dependent(Kind::Index, "IX_a"),
            dependent(Kind::Unique, "UQ_a"),
        ]))
    );
}

#[test]
fn what_describes_a_constraint_or_an_index_comes_back_with_it() {
    let mut rows = hung();
    rows.extend(column(
        "d",
        INT,
        true,
        &[(14, "1"), (15, "DF_d"), (16, "((0))")],
    ));
    for (name, kind) in [
        ("CK_a", "CONSTRAINT"),
        ("CK_a", "CONSTRAINT"),
        ("UQ_a", "CONSTRAINT"),
        ("UQ_a", "INDEX"),
        ("IX_a", "INDEX"),
        ("DF_d", "CONSTRAINT"),
        // Of something that stays.
        ("CK_other", "CONSTRAINT"),
    ] {
        rows.push(line("described", &[name, kind]));
    }
    let design = with(rows);
    let strict = changes(&design, |design, changes| {
        changes.set_nullable(design, AGE, false);
        changes.set_type(design, 3, kind("bigint"));
        changes.rename_table(design, "u");
    });
    let body = body(&design, &strict);
    let keeps = "
-- The descriptions and other extended properties of what is made again.
DECLARE @described TABLE (name sysname, value sql_variant, kind varchar(10), owner sysname);
INSERT INTO @described
SELECT p.name, p.value, 'CONSTRAINT', o.name
FROM sys.extended_properties AS p
JOIN sys.objects AS o ON o.object_id = p.major_id
WHERE p.class = 1 AND o.parent_object_id = OBJECT_ID(N'[dbo].[t''s]', N'U')
    AND o.name IN (N'CK_a', N'UQ_a', N'DF_d')
UNION ALL
SELECT p.name, p.value, 'INDEX', i.name
FROM sys.extended_properties AS p
JOIN sys.indexes AS i ON i.object_id = p.major_id AND i.index_id = p.minor_id
WHERE p.class = 7 AND p.major_id = OBJECT_ID(N'[dbo].[t''s]', N'U')
    AND i.name IN (N'IX_a', N'UQ_a');
";
    let gives = "
-- And given back.
DECLARE @name sysname, @value sql_variant, @kind varchar(10), @owner sysname, @refused int;
WHILE EXISTS (SELECT * FROM @described)
BEGIN
    SELECT TOP (1) @name = name, @value = value, @kind = kind, @owner = owner FROM @described;
    EXEC @refused = sys.sp_addextendedproperty @name, @value,
        N'SCHEMA', N'dbo', N'TABLE', N't''s', @kind, @owner;
    IF @refused <> 0
        THROW 50000, N'A description could not be given back. Nothing was written.', 1;
    DELETE FROM @described WHERE name = @name AND kind = @kind AND owner = @owner;
END;
";
    assert!(body.starts_with(keeps), "{body}");
    let at = |text: &str| body.find(text).unwrap_or_else(|| panic!("{text}\n{body}"));
    assert!(at("ADD CONSTRAINT [FK_a]") < at(gives) && at("ADD CONSTRAINT [DF_d]") < at(gives));
    assert!(at(gives) < at("sp_rename"));

    // Nothing of it when none is made again.
    let other = retype(&design, NAME, "nvarchar(60)");
    assert!(!super::script(&design, &other).unwrap().contains("extended"));
    // A default that goes for good takes its own.
    let without = changes(&design, |design, changes| {
        changes.set_default(design, 3, None)
    });
    assert!(
        !super::script(&design, &without)
            .unwrap()
            .contains("extended")
    );
}

#[test]
fn an_index_or_statistics_that_would_lose_an_option_are_not_touched() {
    for (at, kind, name) in [
        // Without its messages, with its XML compressed, with a sample of its own.
        (14, Kind::Index, "IX_a"),
        (15, Kind::Index, "IX_a"),
        (16, Kind::Index, "IX_a"),
        (6, Kind::Statistics, "ST_a"),
    ] {
        let mut rows = hung();
        let what = if kind == Kind::Index {
            "options"
        } else {
            "statistics"
        };
        let own = rows
            .iter_mut()
            .filter(|row| row[0].as_deref() == Some(what) && row[1].as_deref() == Some(name));
        own.for_each(|row| row[at] = Some("1".into()));
        let design = with(rows);
        let strict = changes(&design, |design, changes| {
            changes.set_nullable(design, AGE, false)
        });
        let by = vec![dependent(kind, name)];
        assert_eq!(
            blocked(&design, &strict),
            [Warning::HeldBy {
                column: "Age".into(),
                by
            }]
        );
    }
    let mut rows = hung();
    let own = rows
        .iter_mut()
        .filter(|row| row[0].as_deref() == Some("statistics"));
    own.for_each(|row| row[7] = Some("1".into()));
    let design = with(rows);
    let strict = changes(&design, |design, changes| {
        changes.set_nullable(design, AGE, false)
    });
    assert!(body(&design, &strict).contains("WITH NORECOMPUTE, AUTO_DROP = ON;"));
}

#[test]
fn a_clustered_index_goes_last_and_comes_back_first() {
    let mut rows = index("index", "IX_n", "2", "Id", "NONCLUSTERED", "NULL");
    rows.extend(column("Zero", INT, false, &[]));
    let design = with(rows);
    let changes = retype(&design, 0, "bigint");
    let body = body(&design, &changes);
    let at = |text: &str| body.find(text).unwrap_or_else(|| panic!("{text}\n{body}"));
    assert!(at("DROP INDEX [IX_n]") < at("DROP CONSTRAINT [PK_t]"));
    assert!(at("PRIMARY KEY CLUSTERED ([Id]) ON [PRIMARY]") < at("CREATE NONCLUSTERED"));
    let locks = Warning::Locks {
        rows: Some(12),
        kilobytes: Some(72),
        work: Work::RewritesRows,
    };
    assert_eq!(warnings(&design, &changes).last(), Some(&locks));
}

#[test]
fn a_clustered_index_is_the_last_to_go_whatever_its_kind() {
    let more = [
        index("index", "IX_c", "1", "Age", "CLUSTERED", "NULL"),
        index("unique", "UQ", "2", "Age", "NONCLUSTERED", "NULL"),
    ];
    let mut rows = vec![about(&[])];
    rows.extend(column("Age", INT, true, &[]));
    rows.extend(more.concat());
    let design = parse(rows).unwrap();
    let body = body(&design, &retype(&design, 0, "bigint"));
    assert!(body.find("CONSTRAINT [UQ];") < body.find("DROP INDEX [IX_c]"));
    assert!(body.find("INDEX [IX_c] ON [dbo].[t's] (") < body.find("ADD CONSTRAINT [UQ]"));
}

#[test]
fn a_foreign_key_that_would_lose_an_option_is_not_touched() {
    let design = with(vec![hung().remove(0), line("partial", &["FK_a"])]);
    let strict = changes(&design, |design, changes| {
        changes.set_nullable(design, AGE, false)
    });
    let by = vec![dependent(Kind::ForeignKey, "FK_a")];
    assert_eq!(
        blocked(&design, &strict),
        [Warning::HeldBy {
            column: "Age".into(),
            by
        }]
    );
}

#[test]
fn a_column_that_only_grows_leaves_the_rest_alone() {
    let more = [
        index("index", "IX", "2", "Name", "NONCLUSTERED", "NULL"),
        vec![line("check", &["CK", "([Name]<>'')", "0", "0"])],
        vec![line("statistics", &["ST", "Name", "NULL", "0", "0"])],
    ];
    let design = with(more.concat());
    let grows = "\n-- [Name]: from nvarchar(50) NULL to nvarchar(60) NULL.\n\
                 ALTER TABLE [dbo].[t's] ALTER COLUMN [Name] nvarchar(60) NULL;\n";
    assert_eq!(body(&design, &retype(&design, NAME, "nvarchar(60)")), grows);
    for to in ["nvarchar(40)", "varchar(60)", "nvarchar(max)"] {
        let body = body(&design, &retype(&design, NAME, to));
        for name in ["IX", "CK", "ST"] {
            assert_eq!(
                body.matches(&format!("[{name}]")).count(),
                2,
                "{to}: {body}"
            );
        }
    }
    // Starting to take `NULL` neither.
    let mut rows = vec![about(&[])];
    rows.extend(column("a", INT, false, &[]));
    rows.extend(index("index", "IX", "2", "a", "NONCLUSTERED", "NULL"));
    let design = parse(rows).unwrap();
    let relaxed = changes(&design, |design, changes| {
        changes.set_nullable(design, 0, true)
    });
    assert!(!body(&design, &relaxed).contains("IX"));
}

#[test]
fn what_cannot_be_made_again_blocks_the_change() {
    let index_with = |at: usize, value: &str| {
        let mut rows = index("index", "IX", "2", "Age", "NONCLUSTERED", "NULL");
        rows[1][at] = Some(value.into());
        rows
    };
    let xml = line("holds", &["Name", "XML", "NULL", "X"]);
    let cases: Vec<(Vec<Line>, usize, Dependent)> = vec![
        (index_with(12, "PS"), AGE, dependent(Kind::Index, "IX")),
        (index_with(13, "1"), AGE, dependent(Kind::Index, "IX")),
        (
            vec![line("check", &["CK", "NULL", "0", "0"])],
            AGE,
            dependent(Kind::Check, "CK"),
        ),
        (
            vec![
                line("check", &["CK", "([Age]>(1))", "0", "0"]),
                line("partial", &["CK"]),
            ],
            AGE,
            dependent(Kind::Check, "CK"),
        ),
        (
            vec![line("statistics", &["ST", "Age", "NULL", "0", "1"])],
            AGE,
            dependent(Kind::Statistics, "ST"),
        ),
        (
            vec![line(
                "foreign",
                &[
                    "FK",
                    "Age",
                    "s",
                    "o",
                    "k",
                    "NO_ACTION",
                    "NO_ACTION",
                    "0",
                    "0",
                ],
            )],
            AGE,
            dependent(Kind::ForeignKey, "FK"),
        ),
        (
            vec![line("incoming", &["FK", "Id", "s", "o", "1"])],
            0,
            dependent(Kind::ReferencedBy, "s.o.FK"),
        ),
        (
            vec![line("holds", &["Age", "bound", "dbo", "v"])],
            AGE,
            dependent(Kind::SchemaBound, "dbo.v"),
        ),
        (
            vec![line(
                "holds",
                &["Age", "CLUSTERED COLUMNSTORE", "NULL", "CS"],
            )],
            AGE,
            dependent(Kind::OtherIndex, "CS"),
        ),
        (
            vec![line("holds", &["Age", "fulltext"])],
            AGE,
            dependent(Kind::FullText, ""),
        ),
        (
            vec![line("holds", &["Age", "partition", "NULL", "by_year"])],
            AGE,
            dependent(Kind::Partition, "by_year"),
        ),
        (
            column("Twice", INT, true, &[(11, "1"), (12, "([age]*(2))")]),
            AGE,
            dependent(Kind::Computed, "Twice"),
        ),
        // An XML index is built on the primary key.
        (vec![xml], 0, dependent(Kind::OtherIndex, "X")),
        (vec![about(&[(13, "1")])], 0, dependent(Kind::Tracking, "")),
        (vec![about(&[(14, "1")])], 0, dependent(Kind::FullText, "")),
    ];
    for (more, at, by) in cases {
        let mut rows = plain();
        // A table has one row about itself.
        if more[0][0].as_deref() == Some("table") {
            rows.remove(0);
        }
        rows.extend(more);
        let design = parse(rows).unwrap();
        let column = design.columns[at].name.clone();
        let expected = Warning::HeldBy {
            column,
            by: vec![by.clone()],
        };
        assert_eq!(blocked(&design, &retype(&design, at, "bigint")), [expected]);
        if !matches!(by.kind, Kind::OtherIndex | Kind::Tracking | Kind::FullText) || at != 0 {
            assert!(design.dependents(at).contains(&by), "{by:?}");
        }
    }
}

#[test]
fn dropping_a_column_never_takes_anything_else_with_it() {
    let design = with(hung());
    let drop = changes(&design, |design, changes| changes.drop_column(design, AGE));
    let expected = Warning::HeldBy {
        column: "Age".into(),
        by: vec![
            dependent(Kind::ForeignKey, "FK_a"),
            dependent(Kind::Check, "CK_a"),
            dependent(Kind::Statistics, "ST_a"),
            dependent(Kind::Index, "IX_a"),
            dependent(Kind::Unique, "UQ_a"),
        ],
    };
    assert_eq!(blocked(&design, &drop), [expected]);

    // Its default is its own, and so is a calculated column that goes too.
    let mut rows = plain();
    rows.extend(column(
        "Rate",
        INT,
        true,
        &[(14, "1"), (15, "DF_r"), (16, "((1))")],
    ));
    rows.extend(column(
        "Twice",
        INT,
        true,
        &[(11, "1"), (12, "([Rate]*(2))")],
    ));
    let design = parse(rows).unwrap();
    let both = changes(&design, |design, changes| {
        changes.drop_column(design, 3);
        changes.drop_column(design, 4);
    });
    assert_eq!(
        body(&design, &both),
        "
-- [Twice] goes.
ALTER TABLE [dbo].[t's] DROP COLUMN [Twice];

-- [Rate] goes, with its data.
ALTER TABLE [dbo].[t's] DROP CONSTRAINT [DF_r];
ALTER TABLE [dbo].[t's] DROP COLUMN [Rate];
"
    );
    let said = warnings(&design, &both);
    assert!(said.contains(&Warning::Drops {
        column: "Rate".into(),
        computed: false
    }));
    assert!(said.contains(&Warning::Drops {
        column: "Twice".into(),
        computed: true
    }));

    let all = changes(&design, |design, changes| {
        (0..5).for_each(|at| changes.drop_column(design, at));
    });
    assert_eq!(script(&design, &all), Err(Problem::NoColumnsLeft));
}

#[test]
fn a_rename_is_stopped_by_the_texts_that_name_the_column() {
    let design = with(hung());
    let rename = |design: &Design, at| {
        changes(design, |design, changes| {
            changes.rename(design, at, "Years")
        })
    };
    let expected = Warning::HeldBy {
        column: "Age".into(),
        by: vec![
            dependent(Kind::Check, "CK_a"),
            dependent(Kind::Statistics, "ST_a"),
            dependent(Kind::Index, "IX_a"),
        ],
    };
    assert_eq!(blocked(&design, &rename(&design, AGE)), [expected]);
    // An index and a foreign key follow it.
    let more = [
        index("index", "IX", "2", "Age", "NONCLUSTERED", "NULL"),
        vec![
            hung().remove(0),
            line("incoming", &["FK", "Age", "s", "o", "2"]),
        ],
    ];
    let design = with(more.concat());
    let rename = rename(&design, AGE);
    assert_eq!(
        warnings(&design, &rename),
        [
            Warning::Renames {
                column: "Age".into(),
                to: "Years".into()
            },
            Warning::Locks {
                rows: Some(12),
                kilobytes: Some(72),
                work: Work::Metadata
            },
        ]
    );
    script(&design, &rename).unwrap();

    // The table's own name, by a view that uses none of its columns.
    let design = with(vec![line("holds", &["NULL", "bound", "dbo", "v"])]);
    let rename = changes(&design, |design, changes| changes.rename_table(design, "u"));
    let by = vec![dependent(Kind::SchemaBound, "dbo.v")];
    assert_eq!(blocked(&design, &rename), [Warning::TableHeldBy(by)]);
}

#[test]
fn some_tables_are_not_changed_at_all() {
    for (at, value, what) in [
        (4, "2", Trait::Temporal),
        (4, "1", Trait::History),
        (5, "1", Trait::MemoryOptimized),
        (6, "1", Trait::External),
        (7, "2", Trait::Ledger),
        (8, "1", Trait::Graph),
        (9, "1", Trait::Graph),
        (10, "1", Trait::FileTable),
    ] {
        let mut rows = plain();
        rows[0] = about(&[(at, value)]);
        let design = parse(rows).unwrap();
        assert_eq!(design.traits, [what]);
        let add = changes(&design, |design, changes| {
            changes.set_nullable(design, AGE, false)
        });
        assert_eq!(blocked(&design, &add), [Warning::Table(what)]);
    }
    for (at, what) in [(11, Trait::Replicated), (12, Trait::Captured)] {
        let mut rows = plain();
        rows[0] = about(&[(at, "1")]);
        let design = parse(rows).unwrap();
        let retype = retype(&design, NAME, "nvarchar(60)");
        assert!(warnings(&design, &retype).contains(&Warning::Follows(what)));
        script(&design, &retype).unwrap();
        let rename = changes(&design, |design, changes| {
            changes.rename(design, NAME, "n");
            changes.rename_table(design, "u");
        });
        let column = "Name".to_owned();
        let fixed = Warning::Fixed {
            column,
            why: Fixed::Published,
        };
        assert_eq!(blocked(&design, &rename), [fixed, Warning::Table(what)]);
    }
}

#[test]
fn some_columns_are_fixed_by_what_they_are() {
    let type_flag = |at: usize| {
        let mut rows = column("c", ["xml", "-1", "0", "0"], false, &[]);
        rows[1][at] = Some("1".into());
        rows
    };
    let nullable = |design: &Design| {
        let last = design.columns.len() - 1;
        changes(design, |design, changes| {
            changes.set_nullable(design, last, true)
        })
    };
    for (rows, why) in [
        (type_flag(2), Fixed::Sparse),
        (type_flag(3), Fixed::FileStream),
        (type_flag(4), Fixed::TypedXml),
        (type_flag(5), Fixed::Rule),
        (type_flag(6), Fixed::Masked),
        (type_flag(7), Fixed::Encrypted),
        (type_flag(8), Fixed::Generated),
        (
            column("c", INT, false, &[(11, "1"), (12, "([Id])")]),
            Fixed::Computed,
        ),
        (
            column("c", ["timestamp", "8", "0", "0"], false, &[]),
            Fixed::RowVersion,
        ),
        (column("c", INT, false, &[(18, "1")]), Fixed::RowGuid),
        (
            column("c", ["ntext", "16", "0", "0"], false, &[]),
            Fixed::OldType,
        ),
        (
            column("c", ["vector", "8", "0", "0"], false, &[]),
            Fixed::UnknownType,
        ),
        (
            column("c", INT, false, &[(9, "1"), (10, "5")]),
            Fixed::Identity,
        ),
    ] {
        let design = with(rows);
        let fixed = Warning::Fixed {
            column: "c".into(),
            why,
        };
        assert_eq!(blocked(&design, &nullable(&design)), [fixed], "{why:?}");
    }
    let design = with(Vec::new());
    let key = changes(&design, |design, changes| {
        changes.set_nullable(design, 0, true)
    });
    let fixed = Warning::Fixed {
        column: "Id".into(),
        why: Fixed::PrimaryKey,
    };
    assert_eq!(blocked(&design, &key), [fixed]);

    // An identity can be another whole number, and nothing else.
    let design = with(column("c", INT, false, &[(9, "1"), (10, "5")]));
    for to in ["bigint", "decimal(12,0)"] {
        script(&design, &retype(&design, 3, to)).unwrap();
    }
    let fixed = [Warning::Fixed {
        column: "c".into(),
        why: Fixed::Identity,
    }];
    assert_eq!(blocked(&design, &retype(&design, 3, "float")), fixed);
    let default = |design: &Design| {
        changes(design, |design, changes| {
            changes.set_default(design, 3, Some("1".into()))
        })
    };
    assert_eq!(blocked(&design, &default(&design)), fixed);

    // One bound with `sp_bindefault` has no constraint to drop.
    let design = with(column("c", INT, false, &[(14, "1")]));
    let fixed = [Warning::Fixed {
        column: "c".into(),
        why: Fixed::HiddenDefault,
    }];
    assert_eq!(blocked(&design, &default(&design)), fixed);
    let drop = changes(&design, |design, changes| changes.drop_column(design, 3));
    assert_eq!(blocked(&design, &drop), fixed);
}

#[test]
fn a_new_column_without_a_default_needs_an_empty_table() {
    let add = |nullable, default: Option<&str>, declared: &str| {
        let mut changes = Changes::default();
        changes.add(Added {
            name: "n".into(),
            declared: kind(declared),
            nullable,
            default: default.map(str::to_owned),
        });
        changes
    };
    let design = with(Vec::new());
    let needs = Warning::NeedsDefault {
        column: "n".into(),
        rows: Some(12),
    };
    assert_eq!(blocked(&design, &add(false, None, "int")), [needs]);
    let does = |work| Warning::Does {
        column: "n".into(),
        work,
    };
    let locks = |work| Warning::Locks {
        rows: Some(12),
        kilobytes: Some(72),
        work,
    };
    assert_eq!(
        warnings(&design, &add(true, Some("1"), "int")),
        [
            Warning::DefaultForNewRows { column: "n".into() },
            does(Work::Metadata),
            locks(Work::Metadata)
        ]
    );
    assert_eq!(
        warnings(&design, &add(false, Some("1"), "int")),
        [does(Work::MayRewriteRows), locks(Work::MayRewriteRows)]
    );
    assert_eq!(
        body(&design, &add(true, None, "timestamp")),
        "\n-- [n] is new.\nALTER TABLE [dbo].[t's] ADD [n] rowversion NOT NULL;\n"
    );
    let mut rows = plain();
    rows[0] = about(&[(1, "0")]);
    script(&parse(rows).unwrap(), &add(false, None, "int")).unwrap();
}

#[test]
fn what_a_change_may_do_is_said_with_its_weight() {
    let mut rows = plain();
    rows.extend(column(
        "When",
        ["varchar", "30", "0", "0"],
        true,
        &[(14, "1"), (15, "D"), (16, "('')")],
    ));
    let design = parse(rows).unwrap();
    let changes = changes(&design, |design, changes| {
        changes.set_type(design, 3, kind("date"));
        changes.set_nullable(design, 3, false);
        changes.set_default(design, 3, None);
        changes.set_nullable(design, AGE, false);
        changes.set_default(design, AGE, Some("7".into()));
        changes.fill_nulls(design, AGE, true);
    });
    let (column, from, to) = (
        "When".to_owned(),
        "varchar(30)".to_owned(),
        "date".to_owned(),
    );
    let expected = [
        (
            Severity::Careful,
            Warning::FillsNulls {
                column: "Age".into(),
                value: "7".into(),
            },
        ),
        (
            Severity::Careful,
            Warning::Does {
                column: "Age".into(),
                work: Work::ReadsRows,
            },
        ),
        (
            Severity::Info,
            Warning::DefaultForNewRows {
                column: "Age".into(),
            },
        ),
        (
            Severity::LosesData,
            Warning::ChangesValues {
                column: column.clone(),
                from: from.clone(),
                to: to.clone(),
            },
        ),
        (
            Severity::Careful,
            Warning::MayNotFit {
                column: column.clone(),
                from,
                to,
            },
        ),
        (
            Severity::Careful,
            Warning::ReadsDates {
                column: column.clone(),
            },
        ),
        (
            Severity::Careful,
            Warning::ForbidsNull {
                column: column.clone(),
            },
        ),
        (
            Severity::Careful,
            Warning::Does {
                column: column.clone(),
                work: Work::RewritesRows,
            },
        ),
        (
            Severity::Careful,
            Warning::RemovesDefault {
                column,
                nullable: false,
            },
        ),
        (
            Severity::Careful,
            Warning::Locks {
                rows: Some(12),
                kilobytes: Some(72),
                work: Work::RewritesRows,
            },
        ),
    ];
    let found = warnings(&design, &changes);
    let found: Vec<_> = found
        .into_iter()
        .map(|warning| (warning.severity(), warning))
        .collect();
    assert_eq!(found, expected);
    assert!(warnings(&design, &Changes::default()).is_empty());
}

/// A design with one column of a type, read as the server describes it.
fn typed(name: &str, length: &str, precision: &str, scale: &str) -> Design {
    let mut rows = vec![about(&[])];
    rows.extend(column("c", [name, length, precision, scale], true, &[]));
    parse(rows).unwrap()
}

#[test]
fn each_conversion_says_only_what_can_happen() {
    let varchar50 = typed("varchar", "50", "0", "0");
    let nvarchar50 = typed("nvarchar", "100", "0", "0");
    let int = typed("int", "4", "10", "0");
    let decimal = typed("decimal", "9", "10", "2");
    let float = typed("float", "8", "53", "0");
    let datetime = typed("datetime", "8", "23", "3");
    let datetime2 = typed("datetime2", "8", "27", "7");
    let offset = typed("datetimeoffset", "10", "34", "7");
    let time = typed("time", "5", "16", "7");
    let guid = typed("uniqueidentifier", "16", "0", "0");
    let ntext = typed("ntext", "16", "0", "0");
    let binary = typed("varbinary", "50", "0", "0");
    let fixed = typed("binary", "50", "0", "0");
    // `c`: may change values; `f`: may not fit; `d`: reads dates.
    for (design, to, says, work) in [
        (&varchar50, "varchar(60)", "", Work::Metadata),
        (&varchar50, "varchar(40)", "f", Work::ReadsRows),
        (&varchar50, "varchar(max)", "", Work::MayRewriteRows),
        (&varchar50, "nvarchar(50)", "", Work::RewritesRows),
        (&varchar50, "int", "cf", Work::RewritesRows),
        (&varchar50, "decimal(5,2)", "cf", Work::RewritesRows),
        (&varchar50, "datetime2", "cfd", Work::RewritesRows),
        (&varchar50, "float", "cf", Work::RewritesRows),
        (&varchar50, "uniqueidentifier", "cf", Work::RewritesRows),
        (&varchar50, "xml", "cf", Work::RewritesRows),
        (&nvarchar50, "varchar(50)", "cf", Work::RewritesRows),
        (&nvarchar50, "varchar(150)", "c", Work::RewritesRows),
        (&int, "bigint", "", Work::MayRewriteRows),
        (&int, "smallint", "f", Work::MayRewriteRows),
        (&int, "bit", "c", Work::MayRewriteRows),
        (&int, "decimal(10,2)", "f", Work::RewritesRows),
        (&int, "decimal(12,2)", "", Work::RewritesRows),
        (&int, "float", "", Work::RewritesRows),
        (&int, "real", "c", Work::RewritesRows),
        (&int, "nvarchar(50)", "", Work::RewritesRows),
        (&int, "varchar(5)", "cf", Work::RewritesRows),
        (&int, "datetime", "cf", Work::RewritesRows),
        (&decimal, "decimal(12,2)", "", Work::MayRewriteRows),
        (&decimal, "decimal(12,4)", "", Work::MayRewriteRows),
        (&decimal, "decimal(10,1)", "c", Work::MayRewriteRows),
        (&decimal, "money", "", Work::RewritesRows),
        (&decimal, "int", "c", Work::RewritesRows),
        (&float, "decimal(38,10)", "cf", Work::RewritesRows),
        (&float, "nvarchar(50)", "c", Work::RewritesRows),
        (&datetime, "datetime2(3)", "", Work::RewritesRows),
        (&datetime, "date", "c", Work::RewritesRows),
        (&datetime, "nvarchar(50)", "c", Work::RewritesRows),
        (&datetime2, "nvarchar(50)", "", Work::RewritesRows),
        (&datetime2, "datetime", "cf", Work::RewritesRows),
        (&datetime2, "datetimeoffset", "", Work::RewritesRows),
        (&offset, "datetime2", "c", Work::RewritesRows),
        (&time, "datetime2", "", Work::RewritesRows),
        (&guid, "nvarchar(36)", "f", Work::RewritesRows),
        (&ntext, "nvarchar(max)", "", Work::MayRewriteRows),
        (&ntext, "varchar(max)", "c", Work::MayRewriteRows),
        (&binary, "varbinary(10)", "f", Work::ReadsRows),
        // Filled with zeros up to its length.
        (&binary, "binary(50)", "c", Work::RewritesRows),
        (&fixed, "binary(60)", "c", Work::MayRewriteRows),
    ] {
        let from = &design.columns[0].declared.text;
        let found = warnings(design, &retype(design, 0, to));
        let mut said = String::new();
        for warning in &found {
            match warning {
                Warning::ChangesValues { .. } => said.push('c'),
                Warning::MayNotFit { .. } => said.push('f'),
                Warning::ReadsDates { .. } => said.push('d'),
                Warning::Does { work: does, .. } => assert_eq!(*does, work, "{from} to {to}"),
                Warning::Locks { .. } => {}
                other => panic!("{from} to {to}: {other:?}"),
            }
        }
        assert_eq!(said, says, "{from} to {to}");
    }
    for (design, to) in [
        (&varchar50, "varbinary(50)"),
        (&varchar50, "text"),
        (&varchar50, "rowversion"),
        (&int, "date"),
        (&int, "uniqueidentifier"),
        (&datetime, "int"),
        (&time, "date"),
        (&datetime2, "uniqueidentifier"),
        (&ntext, "nvarchar(50)"),
        (&guid, "int"),
        (&binary, "nvarchar(50)"),
    ] {
        let from = design.columns[0].declared.text.clone();
        let expected = Warning::NoConversion {
            column: "c".into(),
            from,
            to: to.into(),
        };
        assert_eq!(blocked(design, &retype(design, 0, to)), [expected]);
    }
}

fn asked(design: &Design, to: &str) -> Vec<(Meaning, String)> {
    let checks = checks(design, &retype(design, 0, to));
    checks
        .into_iter()
        .map(|check| (check.meaning, check.sql))
        .collect()
}

#[test]
fn the_data_is_asked_about_what_could_go_wrong() {
    let nvarchar = typed("nvarchar", "100", "0", "0");
    let table = "[d]]b].[dbo].[t's]";
    assert_eq!(asked(&nvarchar, "nvarchar(60)"), []);
    assert_eq!(
        asked(&nvarchar, "nvarchar(20)"),
        [(
            Meaning::TooLong(20),
            format!(
                "SELECT SUM(CASE WHEN DATALENGTH(CONVERT(nvarchar(max), [c])) / 2 > 20 \
                 THEN CONVERT(bigint, 1) ELSE 0 END) AS found,
    MAX(ISNULL(DATALENGTH(CONVERT(nvarchar(max), [c])) / 2, 0)) AS longest
FROM {table};"
            )
        )]
    );
    assert_eq!(
        asked(&nvarchar, "varchar(200)"),
        [(
            Meaning::Changes,
            format!(
                "SELECT COUNT_BIG(*) AS found
FROM {table}
WHERE CONVERT(varbinary(max), CONVERT(nvarchar(max), CONVERT(varchar(max), [c]))) \
                 <> CONVERT(varbinary(max), CONVERT(nvarchar(max), [c]));"
            )
        )]
    );
    let count =
        |condition: &str| format!("SELECT COUNT_BIG(*) AS found\nFROM {table}\nWHERE {condition};");
    assert_eq!(
        asked(&nvarchar, "int"),
        [
            (
                Meaning::DoesNotConvert,
                count("[c] IS NOT NULL AND TRY_CONVERT(int, [c]) IS NULL")
            ),
            // `007` is 7, and a `-` alone is 0.
            (
                Meaning::Changes,
                count("[c] <> '' AND LTRIM([c]) <> CONVERT(nvarchar(20), TRY_CONVERT(int, [c]))")
            ),
            (Meaning::Blank, count("[c] = ''")),
        ]
    );
    assert_eq!(
        asked(&nvarchar, "bit")[1].1,
        count(
            "[c] <> '' AND LTRIM([c]) <> CONVERT(nvarchar(20), TRY_CONVERT(bit, [c]))
    AND LOWER([c]) NOT IN ('true', 'false')"
        )
    );
    // What follows the 36 characters of one is cut without a word.
    assert_eq!(
        asked(&nvarchar, "uniqueidentifier"),
        [
            (
                Meaning::DoesNotConvert,
                count("[c] IS NOT NULL AND TRY_CONVERT(uniqueidentifier, [c]) IS NULL")
            ),
            (
                Meaning::Changes,
                count(
                    "TRY_CONVERT(uniqueidentifier, [c]) IS NOT NULL
    AND DATALENGTH(CONVERT(nvarchar(max), [c])) > CASE LEFT([c], 1) WHEN '{' THEN 76 ELSE 72 END"
                )
            ),
        ]
    );
    // The spaces that fill a `char` aren't its text.
    let full = asked(&typed("char", "50", "0", "0"), "uniqueidentifier");
    assert!(
        full[1]
            .1
            .contains("DATALENGTH(CONVERT(nvarchar(max), RTRIM([c])))")
    );
    let binary = typed("varbinary", "50", "0", "0");
    assert_eq!(
        asked(&binary, "binary(50)"),
        [(
            Meaning::Changes,
            count("DATALENGTH([c]) < DATALENGTH(TRY_CONVERT(binary(50), [c]))")
        )]
    );
    assert_eq!(
        asked(&nvarchar, "decimal(5,2)")[1],
        (
            Meaning::Changes,
            count("TRY_CONVERT(decimal(38,19), [c]) <> TRY_CONVERT(decimal(5,2), [c])")
        )
    );
    assert_eq!(
        asked(&nvarchar, "date")[1..],
        [
            (
                Meaning::Changes,
                count("TRY_CONVERT(datetime2, [c]) <> TRY_CONVERT(date, [c])")
            ),
            (Meaning::Blank, count("[c] = ''")),
        ]
    );
    let decimal = typed("decimal", "9", "10", "2");
    assert_eq!(
        asked(&decimal, "decimal(10,1)"),
        [(
            Meaning::Changes,
            count(
                "TRY_CONVERT(decimal(10,1), [c]) IS NOT NULL
    AND (TRY_CONVERT(decimal(10,2), TRY_CONVERT(decimal(10,1), [c])) IS NULL \
                 OR TRY_CONVERT(decimal(10,2), TRY_CONVERT(decimal(10,1), [c])) <> [c])"
            )
        )]
    );
    // The spaces that fill a `char` aren't its text.
    let char = typed("char", "50", "0", "0");
    assert!(
        asked(&char, "varchar(20)")[0]
            .1
            .contains("DATALENGTH(CONVERT(varchar(max), RTRIM([c])))")
    );

    let null = |fill| {
        let changes = changes(&nvarchar, |design, changes| {
            changes.set_nullable(design, 0, false);
            changes.fill_nulls(design, 0, fill);
        });
        checks(&nvarchar, &changes)
    };
    assert_eq!(null(false)[0].sql, count("[c] IS NULL"));
    assert_eq!(null(true), []);
}

#[test]
fn a_text_that_is_filled_with_spaces_is_told() {
    let varchar = typed("varchar", "50", "0", "0");
    let char = typed("char", "10", "0", "0");
    let int = typed("int", "4", "10", "0");
    for (design, to, fills) in [
        (&varchar, "char(50)", true),
        (&varchar, "nchar(60)", true),
        (&char, "char(20)", true),
        (&int, "char(20)", true),
        (&char, "char(5)", false),
        (&char, "nchar(10)", false),
        (&varchar, "varchar(60)", false),
        // It can't be done.
        (&varchar, "text", false),
    ] {
        let found = filled(design, &retype(design, 0, to));
        let expected = fills.then(|| ("c".to_owned(), to.to_owned()));
        assert_eq!(found, Vec::from_iter(expected), "{to}");
    }
}

#[test]
fn a_check_of_a_large_table_reads_only_a_part_and_says_so() {
    let sized = |rows: &str| {
        let mut lines = vec![about(&[(1, rows)])];
        lines.extend(column("a]b", INT, true, &[]));
        let design = parse(lines).unwrap();
        let strict = changes(&design, |design, changes| {
            changes.set_nullable(design, 0, false)
        });
        checks(&design, &strict)
    };
    assert_eq!(sized("0"), []);
    assert!(sized("10000000")[0].whole);
    let part = &sized("10000001")[0];
    assert!(!part.whole);
    assert_eq!(
        part.sql,
        "SELECT COUNT_BIG(*) AS found
FROM (SELECT TOP (10000000) [a]]b] FROM [d]]b].[dbo].[t's]) AS t
WHERE [a]]b] IS NULL;"
    );
}

#[test]
fn an_answer_is_read_as_a_number_of_values() {
    let check = |meaning| Check {
        sql: String::new(),
        for_column: "c".into(),
        meaning,
        whole: true,
    };
    let answer = |meaning, values: &[&str]| {
        let mut set = ResultSet::default();
        set.push(line(values[0], &values[1..]));
        check(meaning).parse(&set)
    };
    let found = answer(Meaning::TooLong(20), &["142", "35"]).unwrap();
    assert_eq!(
        (found.count, found.longest, found.severity()),
        (142, Some(35), Severity::Careful)
    );
    let found = answer(Meaning::Changes, &["3"]).unwrap();
    assert_eq!(
        (found.count, found.longest, found.severity()),
        (3, None, Severity::LosesData)
    );
    assert_eq!(
        answer(Meaning::Null, &["0"]).unwrap().severity(),
        Severity::Info
    );
    // A sum of no rows.
    assert_eq!(
        answer(Meaning::TooLong(20), &["NULL", "NULL"])
            .unwrap()
            .count,
        0
    );
    assert_eq!(answer(Meaning::Null, &["many"]), None);
    assert_eq!(check(Meaning::Null).parse(&ResultSet::default()), None);
}

#[test]
fn a_type_is_read_as_it_is_typed() {
    let aliases = [
        Alias {
            schema: "dbo".into(),
            name: "Phone".into(),
            base: "nvarchar(20)".into(),
        },
        Alias {
            schema: "a".into(),
            name: "x]y".into(),
            base: "int".into(),
        },
        Alias {
            schema: "b".into(),
            name: "x]y".into(),
            base: "int".into(),
        },
    ];
    for (typed, expected) in [
        ("int", "int"),
        (" NVarChar ( 50 ) ", "nvarchar(50)"),
        ("[varchar](MAX)", "varchar(max)"),
        ("decimal(10, 2)", "decimal(10,2)"),
        ("numeric(5)", "numeric(5,0)"),
        ("decimal", "decimal(18,0)"),
        ("datetime2", "datetime2(7)"),
        ("time(0)", "time(0)"),
        ("float(24)", "real"),
        ("float(53)", "float"),
        ("timestamp", "rowversion"),
        ("integer", "int"),
        ("sysname", "sysname"),
        ("phone", "[dbo].[Phone]"),
        ("DBO.[Phone]", "[dbo].[Phone]"),
        ("[b].[x]]y]", "[b].[x]]y]"),
    ] {
        assert_eq!(
            valid_type(typed, &aliases).unwrap().text,
            expected,
            "{typed}"
        );
    }
    let length = |most, max| BadType::Length { most, max };
    for (typed, why) in [
        ("", BadType::Unknown),
        ("strin", BadType::Unknown),
        ("int identity", BadType::Unknown),
        ("[x]]y]", BadType::Unknown),
        ("int; DROP TABLE x", BadType::Unknown),
        ("nvarchar", BadType::NeedsLength),
        ("nvarchar(4001)", length(4000, true)),
        ("varchar(0)", length(8000, true)),
        ("char(max)", length(8000, false)),
        ("varchar(50) NULL", length(8000, true)),
        ("varchar(1,2)", length(8000, true)),
        ("varchar(5", length(8000, true)),
        ("decimal(39,2)", BadType::Precision),
        ("decimal(5,6)", BadType::Precision),
        ("decimal(5,)", BadType::Precision),
        ("time(8)", BadType::Seconds),
        ("int(4)", BadType::TakesNone),
        ("Phone(4)", BadType::TakesNone),
    ] {
        assert_eq!(valid_type(typed, &aliases), Err(why), "{typed}");
    }
    for name in types() {
        assert_eq!(kind(name).text, *name);
    }
}

#[test]
fn an_alias_type_is_known_by_what_it_is_under() {
    let alias = line(
        "alias",
        &["dbo", "Phone", "NULL", "nvarchar", "0", "40", "0", "0"],
    );
    let design = with(vec![alias]);
    assert_eq!(design.aliases[0].base, "nvarchar(20)");
    let phone = valid_type("Phone", &design.aliases).unwrap();
    let to_phone = changes(&design, |design, changes| {
        changes.set_type(design, NAME, phone)
    });
    assert!(body(&design, &to_phone).contains("ALTER COLUMN [Name] [dbo].[Phone] NULL;"));
    // `CONVERT` doesn't take an alias.
    assert_eq!(checks(&design, &to_phone)[0].meaning, Meaning::TooLong(20));
}

#[test]
fn going_back_to_what_was_is_no_change() {
    let design = with(column(
        "d",
        INT,
        true,
        &[(14, "1"), (15, "D"), (16, "((0))")],
    ));
    let mut changes = Changes::default();
    let expected = |changes: &Changes, changed, dropped, added, renames_table| {
        assert_eq!(
            changes.counts(),
            Counts {
                changed,
                dropped,
                added,
                renames_table
            }
        );
    };
    changes.rename(&design, 3, "e");
    changes.set_type(&design, 3, kind("bigint"));
    changes.set_nullable(&design, 3, false);
    changes.fill_nulls(&design, 3, true);
    changes.set_default(&design, 3, None);
    changes.rename_table(&design, "u");
    changes.drop_column(&design, AGE);
    let new = Added {
        name: "n".into(),
        declared: kind("int"),
        nullable: true,
        default: None,
    };
    let added = changes.add(new.clone());
    expected(&changes, 1, 1, 1, true);
    assert!(changes.edit(3).unwrap().fill_nulls);

    changes.rename(&design, 3, "d");
    changes.set_type(&design, 3, kind("int"));
    // Nothing to fill now.
    changes.set_nullable(&design, 3, true);
    changes.fill_nulls(&design, 3, true);
    changes.set_default(&design, 3, Some("((0))".into()));
    assert_eq!(changes.edit(3), None);
    changes.rename_table(&design, "t's");
    // A dropped column has no other changes until it is back.
    changes.rename(&design, AGE, "Years");
    assert_eq!(changes.edit(AGE).unwrap().name, None);
    changes.undo_column(AGE);
    changes.undo_added(added);
    assert!(changes.is_empty());
    assert_eq!(script(&design, &changes), Err(Problem::NoChanges));
    assert_ne!(changes.add(new), added);
    // One that isn't there.
    changes.rename(&design, 99, "x");
    assert_eq!(changes.edit(99), None);
}

#[test]
fn names_and_defaults_are_looked_at_before_writing_them() {
    let design = with(Vec::new());
    let name = |at, name: &str| {
        let change = changes(&design, |design, changes| changes.rename(design, at, name));
        script(&design, &change)
    };
    let long = "ñ".repeat(129);
    for (text, why) in [
        (" ", BadName::Empty),
        (long.as_str(), BadName::TooLong),
        ("a\0", BadName::Character),
        ("NAME", BadName::Repeated),
    ] {
        let of = Target::Column(AGE);
        assert_eq!(name(AGE, text), Err(Problem::Name { of, why }), "{text}");
    }
    let table = changes(&design, |design, changes| changes.rename_table(design, ""));
    let (of, why) = (Target::Table, BadName::Empty);
    assert_eq!(script(&design, &table), Err(Problem::Name { of, why }));
    let mut twice = Changes::default();
    twice.add(Added {
        name: "age".into(),
        declared: kind("int"),
        nullable: true,
        default: None,
    });
    let (of, why) = (Target::Added(0), BadName::Repeated);
    assert_eq!(script(&design, &twice), Err(Problem::Name { of, why }));

    let default = |text: &str| {
        let text = Some(text.to_owned());
        let change = changes(&design, |design, changes| {
            changes.set_default(design, AGE, text)
        });
        script(&design, &change)
    };
    let of = Target::Column(AGE);
    assert_eq!(
        default(" "),
        Err(Problem::Default {
            of,
            why: BadDefault::Empty
        })
    );
    for text in [
        "1); DROP TABLE x; --",
        "1)+(2",
        "(1",
        "'a",
        "1 -- one",
        "1 /* one */",
        "1;",
        "1\nGO\n+1",
        "'\0'",
    ] {
        let why = BadDefault::NotOneValue;
        assert_eq!(default(text), Err(Problem::Default { of, why }), "{text}");
    }
    for text in ["getdate()", "'--;('", "NEXT VALUE FOR dbo.s", "((1) + 2)"] {
        default(text).unwrap();
    }

    let fill = changes(&design, |design, changes| {
        changes.set_nullable(design, AGE, false);
        changes.fill_nulls(design, AGE, true);
    });
    assert_eq!(script(&design, &fill), Err(Problem::NothingToFillWith(AGE)));
    let mut rows = vec![about(&[])];
    rows.extend(column("a", INT, true, &[]));
    assert_eq!(
        script(&parse(rows).unwrap(), &fill),
        Err(Problem::OtherDesign)
    );
}

#[test]
fn a_design_is_read_whole_or_not_at_all() {
    let mut rows = plain();
    rows.extend(column("i", INT, false, &[(9, "1"), (10, "5")]));
    rows.extend(column(
        "k",
        INT,
        true,
        &[(11, "1"), (12, "([Id])"), (13, "1")],
    ));
    rows.extend(column(
        "d",
        NVARCHAR50,
        true,
        &[(14, "1"), (15, "D"), (16, "('')"), (17, "X_BIN2")],
    ));
    let design = parse(rows).unwrap();
    assert_eq!((design.rows, design.kilobytes), (Some(12), Some(72)));
    assert!(design.columns[0].in_primary_key && !design.columns[NAME].in_primary_key);
    assert_eq!(design.columns[NAME].declared, kind("nvarchar(50)"));
    let identity = design.columns[3].identity.as_ref().unwrap();
    assert_eq!(
        (identity.seed.as_str(), identity.increment.as_str()),
        ("1", "5")
    );
    let computed = design.columns[4].computed.as_ref().unwrap();
    assert_eq!(
        (computed.definition.as_deref(), computed.persisted),
        (Some("([Id])"), true)
    );
    let default = design.columns[5].default.as_ref().unwrap();
    assert_eq!(default.constraint.as_deref(), Some("D"));
    assert_eq!(default.definition.as_deref(), Some("('')"));
    assert_eq!(design.columns[5].collation.as_deref(), Some("X_BIN2"));
    assert_eq!(
        design.dependents(0),
        [
            dependent(Kind::PrimaryKey, "PK_t"),
            dependent(Kind::Computed, "k")
        ]
    );
    assert_eq!(design.dependents(5), [dependent(Kind::Default, "D")]);

    // A list cut short could hide what a change breaks.
    let mut cut = ResultSet::default();
    plain().into_iter().for_each(|row| cut.push(row));
    assert!(Design::parse("d", "dbo", "t", &cut).is_some());
    cut.skip();
    assert_eq!(Design::parse("d", "dbo", "t", &cut), None);

    // A view has no row about a table; a hidden column has no type.
    assert_eq!(parse(plain().split_off(1)), None);
    assert_eq!(parse(vec![about(&[])]), None);
    let mut rows = plain();
    rows[1][3] = None;
    assert_eq!(parse(rows), None);
}

#[test]
fn the_query_asks_for_one_table_and_works_on_old_servers() {
    let sql = query("d]b", "s'x", "t'y");
    assert_eq!(
        sql.matches("sys.").count(),
        sql.matches("[d]]b].sys.").count()
    );
    let parts: Vec<_> = sql.split("UNION ALL").collect();
    let (aliases, parts) = parts.split_last().unwrap();
    assert!(aliases.contains("ty.is_user_defined = 1"));
    for part in parts {
        assert!(
            part.contains("s.name = N's''x' AND o.name = N't''y'"),
            "{part}"
        );
    }
    // Columns from after 2012 are read alone, from inside a query that has one
    // with the same name: alone, they would be an error there.
    for name in [
        "is_masked",
        "encryption_type",
        "generated_always_type",
        "optimize_for_sequential_key",
        "is_incremental",
        "temporal_type",
        "is_memory_optimized",
        "is_external",
        "ledger_type",
        "is_node",
        "is_edge",
    ] {
        assert_eq!(
            sql.matches(&format!("(SELECT {name} FROM")).count(),
            1,
            "{name}"
        );
        assert!(sql.contains(&format!("0 AS {name}")), "{name}");
        assert_eq!(sql.matches(name).count(), 2, "{name}");
    }
    for (name, times) in [
        ("suppress_dup_key_messages", 1),
        ("xml_compression", 1),
        ("auto_drop", 1),
        ("has_persisted_sample", 2),
    ] {
        assert_eq!(
            sql.matches(&format!("0 AS {name}")).count(),
            times,
            "{name}"
        );
        assert_eq!(sql.matches(name).count(), 2 * times, "{name}");
    }
}

fn finding(column: usize, meaning: Meaning, count: u64, whole: bool) -> Finding {
    Finding {
        column: ["Id", "Name", "Age"][column].into(),
        meaning,
        count,
        longest: matches!(meaning, Meaning::TooLong(_)).then_some(count),
        whole,
    }
}

/// Whether the change of values is still warned about, that one may not fit,
/// and that `NULL` is refused.
fn left(design: &Design, changes: &Changes, findings: &[Finding]) -> [bool; 3] {
    let left = unanswered(design, changes, findings);
    let has = |is: fn(&Warning) -> bool| left.iter().any(is);
    [
        has(|one| matches!(one, Warning::ChangesValues { .. })),
        has(|one| matches!(one, Warning::MayNotFit { .. })),
        has(|one| matches!(one, Warning::ForbidsNull { .. })),
    ]
}

#[test]
fn only_a_whole_answer_without_losses_takes_the_place_of_a_warning() {
    let design = with(vec![]);
    let changes = changes(&design, |design, changes| {
        changes.set_type(design, NAME, kind("varchar(20)"));
        changes.set_nullable(design, NAME, false);
    });
    let answer = |meaning, count, whole| [finding(NAME, meaning, count, whole)];
    let long = Meaning::TooLong(20);
    for (findings, still) in [
        (vec![], [true; 3]),
        (
            answer(Meaning::Changes, 0, true).into(),
            [false, true, true],
        ),
        (answer(Meaning::Changes, 0, false).into(), [true; 3]),
        (answer(Meaning::Changes, 2, true).into(), [true; 3]),
        // Of values that don't fit, one is enough to know.
        (answer(long, 0, true).into(), [true, false, true]),
        (answer(long, 0, false).into(), [true; 3]),
        (answer(long, 142, false).into(), [true, false, true]),
        (answer(Meaning::Null, 0, true).into(), [true, true, false]),
        (answer(Meaning::Null, 0, false).into(), [true; 3]),
        (answer(Meaning::Null, 7, false).into(), [true, true, false]),
        // Another column's answer.
        (vec![finding(AGE, Meaning::Changes, 0, true)], [true; 3]),
    ] {
        assert_eq!(left(&design, &changes, &findings), still, "{findings:?}");
    }
    // The rest stays.
    let all = warnings(&design, &changes).len();
    let answers = [Meaning::Changes, long, Meaning::Null].map(|of| finding(NAME, of, 0, true));
    assert_eq!(unanswered(&design, &changes, &answers).len(), all - 3);
}

#[test]
fn every_way_to_lose_a_value_has_to_be_answered() {
    let design = with(vec![]);
    // Letters into a number: an empty text becomes 0.
    let int = retype(&design, NAME, "int");
    let changes = finding(NAME, Meaning::Changes, 0, true);
    let blank = finding(NAME, Meaning::Blank, 0, true);
    assert!(left(&design, &int, std::slice::from_ref(&changes))[0]);
    assert!(!left(&design, &int, &[changes.clone(), blank.clone()])[0]);
    // Its question leaves out the thousandths, and texts it can't compare.
    for to in ["datetime", "decimal(10,2)", "date", "float", "money", "xml"] {
        let changed = retype(&design, NAME, to);
        assert!(
            left(&design, &changed, &[changes.clone(), blank.clone()])[0],
            "{to}"
        );
    }
    // A number that becomes a day goes there and back: it is one no more.
    let day = retype(&design, AGE, "datetime");
    assert!(left(&design, &day, &[finding(AGE, Meaning::Changes, 0, true)])[0]);
    // This one sees all of them.
    let guid = retype(&design, NAME, "uniqueidentifier");
    assert!(
        left(
            &design,
            &guid,
            &[finding(NAME, Meaning::DoesNotConvert, 0, true)]
        )[0]
    );
    assert!(!left(&design, &guid, std::slice::from_ref(&changes))[0]);
}

#[test]
fn a_refusal_is_what_was_counted_and_stops_the_change() {
    for (meaning, refuses) in [
        (Meaning::Null, true),
        (Meaning::TooLong(5), true),
        (Meaning::DoesNotConvert, true),
        (Meaning::Changes, false),
        (Meaning::Blank, false),
    ] {
        assert_eq!(finding(NAME, meaning, 1, false).refuses(), refuses);
        assert!(!finding(NAME, meaning, 0, true).refuses());
    }
}
