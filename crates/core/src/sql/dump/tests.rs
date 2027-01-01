use super::super::batches::split;
use super::super::catalog::{Children, Folder, root};
use super::super::tokens::{Kind as TokenKind, Token, tokens};
use super::data::{Form, MOST_BYTES, text, units};
use super::structure::{Effect, Piece, Reader, Structure};
use super::*;

/// Rows as the queries return them, `NULL` for `None`.
fn set(rows: &[&[&str]]) -> ResultSet {
    let mut set = ResultSet::default();
    for row in rows {
        let cells = row.iter();
        set.push(
            cells
                .map(|value| (*value != "NULL").then(|| value.to_string()))
                .collect(),
        );
    }
    set
}

fn folder(node: &Node, wanted: Folder) -> Option<Node> {
    let Children::Nodes(children) = node.children() else {
        return None;
    };
    children.into_iter().find_map(|child| {
        if child.kind() == Kind::Folder(wanted) {
            Some(child)
        } else {
            folder(&child, wanted)
        }
    })
}

fn item(under: &Node, kind: Folder, row: &[&str]) -> Node {
    folder(under, kind).unwrap().parse(&set(&[row])).remove(0)
}

fn database() -> Node {
    root()[0]
        .parse(&set(&[&["NULL", "d]b", "ONLINE", "1"]]))
        .remove(1)
}

fn object(kind: Folder, schema: &str, name: &str) -> Node {
    item(&database(), kind, &[schema, name])
}

fn plan(objects: &[&Node], structure: bool, data: bool) -> Plan {
    Plan {
        database: "d]b".into(),
        objects: objects.iter().map(|node| (*node).clone()).collect(),
        structure,
        data,
        options: Options::default(),
    }
}

fn origin() -> Origin {
    Origin {
        server: "srv\nDROP".into(),
        date: "2025-01-31 10:20".into(),
    }
}

/// An `int` column of `table_script::query`.
const ID: &[&str] = &["column", "id", "sys", "int", "0", "4", "10", "0", "0"];
/// The same of [`columns_query`].
const ID_DATA: &[&str] = &["id", "int", "0", "0", "0", "0", "0", "NULL", "1"];

/// The whole script: `answers` finds the rows for a query, and `rows` gives
/// each table its own.
fn written(
    plan: Plan,
    links: &[&[&str]],
    answers: impl Fn(&str) -> ResultSet,
    rows: impl Fn(&str) -> Vec<Vec<Option<String>>>,
) -> (String, Dump) {
    let mut dump = Dump::new(plan, &set(links), &origin());
    let mut text = String::new();
    loop {
        match dump.step() {
            Step::Write(more) => text.push_str(&more),
            Step::Query(sql) => dump.answer(&answers(&sql)),
            Step::Rows(mut data) => {
                text.push_str(data.header());
                text.push_str(&data.rows(&rows(data.table())).unwrap());
                text.push_str(&data.footer());
            }
            Step::End => return (text, dump),
        }
    }
}

/// No security policy, for sure.
const UNFILTERED: &[&str] = &["1", "NULL", "NULL"];

fn tables_answer(sql: &str) -> ResultSet {
    if sql.contains("security_predicates") {
        set(&[UNFILTERED])
    } else if sql.contains("generated_always_type") {
        set(&[ID_DATA])
    } else {
        set(&[ID])
    }
}

fn one(_: &str) -> Vec<Vec<Option<String>>> {
    vec![vec![Some("1".into())]]
}

/// Where each of these is in the text, all of them and in this order.
fn in_this_order(text: &str, wanted: &[&str]) {
    let mut from = 0;
    for piece in wanted {
        let at = text[from..].find(piece);
        from += at.unwrap_or_else(|| panic!("{piece:?} isn't after the others in\n{text}"));
        from += piece.len();
    }
}

fn said(dump: &Dump) -> Vec<String> {
    dump.left_out().iter().map(LeftOut::to_string).collect()
}

const SETTINGS: &str = "\
SET ANSI_NULLS, ANSI_PADDING, ANSI_WARNINGS, ARITHABORT, CONCAT_NULL_YIELDS_NULL, QUOTED_IDENTIFIER ON;
SET NUMERIC_ROUNDABORT OFF;
SET NOCOUNT ON;
SET XACT_ABORT ON;
GO
";

#[test]
fn a_table_with_its_rows() {
    let table = object(Folder::Tables, "s'x", "t");
    let (text, dump) = written(
        plan(&[&table, &table], true, true),
        &[&["snapshot", "0"]],
        |sql| {
            if sql.contains("generated_always_type") {
                set(&[&["id", "int", "1", "0", "0", "0", "0", "NULL", "1"]])
            } else {
                set(&[ID, &["check", "CK", "([id]>(0))", "0", "0"]])
            }
        },
        |_| vec![vec![Some("1".into())], vec![Some("-2".into())]],
    );
    assert_eq!(
            text,
            format!(
                "\
-- Structure and data of [d]]b] on srv DROP, 2025-01-31 10:20.
-- It is whole only if its last line is \"-- End of the script.\"
-- What couldn't be written is under \"Not scripted\" or \"Not here\".
-- Never here: users, permissions, extended properties, triggers that weren't chosen, and of a table
-- its masks, filegroups, compression, temporal history, NOT FOR REPLICATION and other storage options.
-- A module renamed with sp_rename has its old name.
-- The tables were read one after the other, without stopping who writes: rows changed meanwhile
-- can be missing, repeated, or not match another table's.
-- Rows and values are the ones the login could see: row-level security and masks apply.
-- With sqlcmd: -x, so that $(names) stay as they are.
USE [d]]b]
GO
IF DB_NAME() <> N'd]b'
BEGIN
    RAISERROR(N'Stopped: the database %s is not open here. The rest of this script does not run.', 16, 1, N'd]b');
    SET NOEXEC ON;
END;
GO
{SETTINGS}IF OBJECT_ID(N'[s''x].[t]') IS NOT NULL
BEGIN
    RAISERROR(N'Stopped: %s already exists here. The rest of this script does not run.', 16, 1, N'[s''x].[t]');
    SET NOEXEC ON;
END;
GO
IF SCHEMA_ID(N's''x') IS NULL
    EXEC(N'CREATE SCHEMA [s''x]');
GO
CREATE TABLE [s'x].[t] (
    [id] int NOT NULL
)
GO
-- Data of [s'x].[t]
SET IDENTITY_INSERT [s'x].[t] ON;
GO
INSERT INTO [s'x].[t] ([id]) VALUES
(1),
(-2);
GO
SET IDENTITY_INSERT [s'x].[t] OFF;
GO
-- Rows of [s'x].[t]: 2
ALTER TABLE [s'x].[t] ADD CONSTRAINT [CK] CHECK ([id]>(0))
GO
SET NOEXEC OFF;
GO
-- End of the script.
"
            )
        );
    assert!(dump.left_out().is_empty());
    assert_eq!((dump.before(), dump.after()), ("", ""));
}

#[test]
fn what_is_written_follows_what_was_asked_for() {
    let table = object(Folder::Tables, "dbo", "t");
    let view = object(Folder::Views, "dbo", "v");
    let mut only = plan(&[&table], true, false);
    only.options.use_database = false;
    let (text, _) = written(only, &[], tables_answer, one);
    assert!(!text.contains("USE ") && !text.contains("INSERT") && !text.contains("STOP"));
    assert!(!text.contains("already exists") && !text.contains("CREATE SCHEMA"));
    let start = "-- With sqlcmd: -x, so that $(names) stay as they are.\n";
    assert!(text.contains(&format!("{start}{SETTINGS}CREATE TABLE [dbo].[t] (")));

    let (text, dump) = written(plan(&[&table, &view], false, true), &[], tables_answer, one);
    assert!(!text.contains("CREATE") && text.contains("INSERT INTO [dbo].[t]"));
    assert!(text.contains("-- It adds to what the tables have, and their triggers run."));
    let left = LeftOut {
        name: "[dbo].[v]".into(),
        why: LeftOutWhy::OnlyData,
    };
    assert_eq!(dump.left_out(), [left]);
    assert_eq!(said(&dump), ["[dbo].[v] (only the data was asked for)"]);
    assert!(text.starts_with("-- Data of [d]]b]"));
    in_this_order(
        &text,
        &["XACT_ABORT", "-- Not scripted: [dbo].[v]", "INSERT"],
    );
}

#[test]
fn a_whole_database_goes_in_an_order_that_runs() {
    let database = database();
    let a = object(Folder::Tables, "dbo", "a");
    let b = object(Folder::Tables, "dbo", "b");
    let trigger = item(&a, Folder::Triggers, &["dbo", "tr", "1"]);
    let watch = item(&database, Folder::DatabaseTriggers, &["NULL", "watch", "0"]);
    let early = object(Folder::Functions, "dbo", "z_used_by_a");
    let late = object(Folder::Functions, "dbo", "f");
    let first = object(Folder::Views, "dbo", "v1");
    let second = object(Folder::Views, "dbo", "v2");
    let kind = item(
        &database,
        Folder::Types,
        &["dbo", "a", "NULL", "int", "0", "4", "10", "0", "0"],
    );
    let made = item(
        &database,
        Folder::Types,
        &["dbo", "tt", "NULL", "NULL", "0", "0", "0", "0", "1"],
    );
    let objects = [
        &watch, &trigger, &first, &second, &late, &early, &b, &a, &kind, &made,
    ];
    let (text, dump) = written(
        plan(&objects, true, true),
        &[
            &["snapshot", "1"],
            &["uses", "dbo", "a", "dbo", "z_used_by_a"],
            &["uses", "dbo", "v1", "dbo", "v2"],
            &["uses", "dbo", "v2", "dbo", "f"],
            // A cycle ends.
            &["uses", "dbo", "f", "dbo", "v1"],
            &["uses", "dbo", "tr", "dbo", "a"],
            &["foreign", "dbo", "a", "dbo", "b", "FK", "0", "0"],
        ],
        |sql| {
            let name = ["tr", "watch", "z_used_by_a", "f", "v1", "v2"]
                .into_iter()
                .find(|name| sql.contains(&format!("name = N'{name}'")));
            match name {
                Some(name) => set(&[&[&format!("CREATE {name}"), "1", "0"]]),
                None if sql.contains("is_nullable\nFROM [d]]b].sys.types") => {
                    set(&[&["NULL", "int", "0", "4", "10", "0", "1"]])
                }
                None if sql.contains("sys.default_constraints") => set(&[
                    ID,
                    &[
                        "foreign",
                        "FK",
                        "id",
                        "dbo",
                        "b",
                        "id",
                        "NO_ACTION",
                        "NO_ACTION",
                        "0",
                        "0",
                    ],
                ]),
                None => tables_answer(sql),
            }
        },
        one,
    );
    in_this_order(
        &text,
        &[
            "of the same moment (SNAPSHOT",
            "CREATE TYPE [dbo].[a] FROM int NULL\nGO\n",
            "-- Not scripted: [dbo].[tt] (Type)\n",
            "SET ANSI_NULLS ON\nGO\nSET QUOTED_IDENTIFIER OFF\nGO\nCREATE z_used_by_a\nGO\n",
            "CREATE TABLE [dbo].[a]",
            "CREATE TABLE [dbo].[b]",
            // The one that others point to.
            "INSERT INTO [dbo].[b]",
            "INSERT INTO [dbo].[a]",
            "ADD CONSTRAINT [FK]",
            "CREATE v2",
            "CREATE v1",
            "CREATE tr\nGO\nDISABLE TRIGGER [dbo].[tr] ON [dbo].[a];\nGO\n",
            "CREATE watch\nGO\n",
            "-- NOT WHOLE: it lacks all or part of [dbo].[tt]\n",
        ],
    );
    assert!(!text.contains("DISABLE TRIGGER [watch]"));
    assert_eq!(text.matches("CREATE f\n").count(), 1);
    assert_eq!(said(&dump), ["[dbo].[tt] (Type)"]);
    assert_eq!(dump.left_out()[0].why, LeftOutWhy::Kind(Kind::Type));
    assert!(dump.before().contains("SNAPSHOT") && dump.after().contains("COMMIT"));
    // Reading only the structure needs no transaction.
    let dump = Dump::new(
        plan(&[&a], true, false),
        &set(&[&["snapshot", "1"]]),
        &origin(),
    );
    assert_eq!(dump.before(), "");
}

#[test]
fn what_exists_is_dropped_only_if_asked_and_backwards() {
    let table = object(Folder::Tables, "dbo", "t'");
    let other = object(Folder::Tables, "dbo", "o");
    let view = object(Folder::Views, "dbo", "v");
    let trigger = item(&table, Folder::Triggers, &["dbo", "tr", "0"]);
    let watch = item(&database(), Folder::DatabaseTriggers, &["NULL", "w", "0"]);
    let mut plan = plan(&[&table, &other, &view, &trigger, &watch], true, true);
    let links: &[&[&str]] = &[
        &["foreign", "dbo", "t'", "dbo", "o", "FK", "0", "0"],
        &["foreign", "dbo", "o", "dbo", "o", "Own", "0", "0"],
    ];
    let answers = |sql: &str| match tables_answer(sql) {
        _ if sql.contains("sql_modules") => {
            let own = ["v", "tr", "w"].into_iter();
            let mut own = own.filter(|name| sql.contains(&format!("N'{name}'")));
            let text = format!("CREATE {}", definition(own.next().unwrap()));
            set(&[&[&text, "1", "1"]])
        }
        answer => answer,
    };
    assert!(
        !written(plan.clone(), links, answers, one)
            .0
            .contains("DROP ")
    );
    plan.options.drop_existing = true;
    let (text, _) = written(plan, links, answers, one);
    assert!(text.contains(
        "\
-- What has these names here is dropped, with its rows.
IF OBJECT_ID(N'[dbo].[FK]', N'F') IS NOT NULL
    ALTER TABLE [dbo].[t'] DROP CONSTRAINT [FK]
GO
IF EXISTS (SELECT 1 FROM sys.triggers WHERE parent_class = 0 AND name = N'w')
    DROP TRIGGER [w] ON DATABASE
GO
IF OBJECT_ID(N'[dbo].[tr]') IS NOT NULL
    DROP TRIGGER [dbo].[tr]
GO
IF OBJECT_ID(N'[dbo].[v]') IS NOT NULL
    DROP VIEW [dbo].[v]
GO
IF OBJECT_ID(N'[dbo].[t'']') IS NOT NULL
    DROP TABLE [dbo].[t']
GO
IF OBJECT_ID(N'[dbo].[o]') IS NOT NULL
    DROP TABLE [dbo].[o]
GO
IF OBJECT_ID(N'[dbo].[o]') IS NOT NULL
BEGIN
"
    ));
}

#[test]
fn what_cannot_be_written_whole_is_not_dropped() {
    let [t, a, o] = ["t", "a", "o"].map(|name| object(Folder::Tables, "dbo", name));
    let (seen, secret) = ("v", "encrypted");
    let [v, e] = [seen, secret].map(|name| object(Folder::Views, "dbo", name));
    let made = item(
        &database(),
        Folder::Types,
        &["dbo", "tt", "NULL", "NULL", "0", "0", "0", "0", "1"],
    );
    let mut plan = plan(&[&t, &a, &o, &v, &e, &made], true, true);
    plan.options.drop_existing = true;
    let links: &[&[&str]] = &[
        // Of the one that stays, to one that is made again; and the opposite.
        &["foreign", "dbo", "t", "dbo", "a", "FK_ta", "0", "1"],
        &["foreign", "dbo", "o", "dbo", "t", "FK_ot", "0", "0"],
    ];
    let key = |name: &'static str, to: &'static str, untrusted: &'static str| {
        vec![
            "foreign",
            name,
            "id",
            "dbo",
            to,
            "id",
            "NO_ACTION",
            "NO_ACTION",
            "0",
            untrusted,
        ]
    };
    let answers = |sql: &str| {
        let is = |name: &str| sql.contains(&format!("o.name = N'{name}'"));
        if sql.contains("security_predicates") {
            return set(&[UNFILTERED]);
        }
        if sql.contains("generated_always_type") {
            return match is("t") {
                true => set(&[ID_DATA, &["v", "sql_variant"]]),
                false => set(&[ID_DATA]),
            };
        }
        if sql.contains("sql_modules") {
            return match sql.contains("N'encrypted'") {
                true => ResultSet::default(),
                false => set(&[&["CREATE VIEW v", "1", "1"]]),
            };
        }
        match (is("t"), is("o")) {
            (true, _) => set(&[
                ID,
                &key("FK_ta", "a", "1"),
                &key("FK_x", "elsewhere", "0"),
                &["check", "CK", "([id]>(0))", "0", "0"],
            ]),
            (_, true) => set(&[ID, &key("FK_ot", "t", "0")]),
            _ => set(&[ID]),
        }
    };
    let (text, dump) = written(plan, links, answers, one);
    for kept in [
        "TABLE [dbo].[t]",
        "VIEW [dbo].[encrypted]",
        "TYPE [dbo].[tt]",
    ] {
        assert!(!text.contains(&format!("DROP {kept}")), "{kept}\n{text}");
        assert!(!text.contains(&format!("CREATE {kept}")), "{kept}\n{text}");
    }
    assert!(!text.contains("[CK]") && !text.contains("[FK_x]"));
    in_this_order(
        &text,
        &[
            "-- What has these names here is dropped, with its rows.\n",
            "-- Not dropped, as this script doesn't have them whole: \
             [dbo].[tt], [dbo].[t], [dbo].[encrypted]\n",
            "ALTER TABLE [dbo].[t] DROP CONSTRAINT [FK_ta]\nGO\n",
            "DROP VIEW [dbo].[v]\n",
            "DROP TABLE [dbo].[o]\n",
            "DROP TABLE [dbo].[a]\n",
            "-- Not scripted: the data of [dbo].[t]: [v] is sql_variant, which can't be written \
             whole\n",
            "INSERT INTO [dbo].[a]",
            "INSERT INTO [dbo].[o]",
            "CONSTRAINT [FK_ot]",
            "IF OBJECT_ID(N'[dbo].[t]', N'U') IS NOT NULL\n    \
             -- Its existing rows aren't checked, as on the original.\nALTER TABLE [dbo].[t] WITH NOCHECK ADD CONSTRAINT [FK_ta]",
            "CREATE VIEW v",
        ],
    );
    assert_eq!(
        dump.kept(),
        ["[dbo].[tt]", "[dbo].[t]", "[dbo].[encrypted]"]
    );
    // The guard is for the ones it makes.
    assert_eq!(text.matches("already exists here").count(), 2);
}

/// Ways in which something of a plan of everything can't be given back.
const FAULTS: usize = 11;

/// The script of two tables with foreign keys both ways, a third, and code over
/// them, with some of the [`FAULTS`].
fn mixed(faults: usize, data: bool) -> (String, Dump) {
    let has = |fault: usize| faults & (1 << fault) != 0;
    let [t, u, w] = ["t", "u", "w"].map(|name| object(Folder::Tables, "dbo", name));
    let view = object(Folder::Views, "dbo", "v");
    let function = object(Folder::Functions, "dbo", "f");
    let trigger = item(&t, Folder::Triggers, &["dbo", "tr", "0"]);
    let mut plan = plan(&[&t, &u, &w, &view, &function, &trigger], true, data);
    plan.options.drop_existing = true;
    let mut links: Vec<&[&str]> = vec![
        &["foreign", "dbo", "t", "dbo", "u", "FK_tu", "0", "0"],
        &["foreign", "dbo", "u", "dbo", "t", "FK_ut", "0", "0"],
        &["foreign", "dbo", "w", "dbo", "w", "FK_ww", "0", "0"],
        &["uses", "dbo", "v", "dbo", "u", "1"],
        &["uses", "dbo", "w", "dbo", "f", "1"],
        &["with", "dbo", "t", "tr", "TRIGGER"],
    ];
    let more: [&[&str]; 4] = [
        &["with", "dbo", "w", "other", "TRIGGER"],
        &["foreign", "dbo", "x", "dbo", "t", "FK_xt", "0", "0"],
        &["with", "dbo", "v", "IX", "INDEX"],
        &["with", "dbo", "u", "NULL", "SYSTEM_VERSIONING"],
    ];
    links.extend(
        more.into_iter()
            .enumerate()
            .filter(|(at, _)| has(*at))
            .map(|(_, row)| row),
    );
    let key = |name: &'static str, to: &'static str, hidden: bool| {
        let to = if hidden { "NULL" } else { to };
        vec![
            "foreign",
            name,
            "id",
            "dbo",
            to,
            "id",
            "NO_ACTION",
            "NO_ACTION",
            "0",
            "0",
        ]
    };
    let answers = |sql: &str| {
        let is = |name: &str| sql.contains(&format!("o.name = N'{name}'"));
        if sql.contains("security_predicates") {
            return match (has(4), has(5)) {
                (true, _) => set(&[&["0", "NULL", "NULL"]]),
                (_, true) => set(&[&["1", "dbo", "w"]]),
                _ => set(&[&["1", "NULL", "NULL"]]),
            };
        }
        if sql.contains("generated_always_type") {
            let masked = &["m", "int", "0", "0", "0", "0", "1", "NULL", "NULL"];
            return match (is("t") && has(6), is("u") && has(7)) {
                (true, _) => set(&[ID_DATA, masked]),
                (_, true) => set(&[ID_DATA, &["v", "sql_variant"]]),
                _ => set(&[ID_DATA]),
            };
        }
        if sql.contains("sql_modules") {
            let name = ["v", "f", "tr"]
                .into_iter()
                .find(|name| sql.contains(&format!("N'{name}'")));
            let name = name.unwrap();
            let hidden = name == "tr" && has(8) || name == "v" && has(9);
            return match hidden {
                true => ResultSet::default(),
                false => set(&[&[&format!("CREATE {}", definition(name)), "1", "1"]]),
            };
        }
        if is("t") {
            set(&[
                ID,
                &key("FK_tu", "u", has(10)),
                &["check", "CK", "([id]>(0))", "0", "0"],
            ])
        } else if is("u") {
            set(&[ID, &key("FK_ut", "t", false)])
        } else {
            set(&[ID, &key("FK_ww", "w", false)])
        }
    };
    written(plan, &links, answers, one)
}

/// Everything that is dropped is made after it, whole.
fn gives_back(text: &str, case: &str) {
    let lines: Vec<_> = text.lines().map(str::trim).collect();
    for (at, line) in lines.iter().enumerate() {
        let after = &lines[at..];
        let made = |start: &str| after.iter().any(|line| line.starts_with(start));
        if let Some((table, key)) = line
            .strip_prefix("ALTER TABLE ")
            .and_then(|line| line.split_once(" DROP CONSTRAINT "))
        {
            let made = made(&format!("ALTER TABLE {table} ADD CONSTRAINT {key} "));
            assert!(made, "{case}: {line}\n{text}");
        } else if let Some(what) = line.strip_prefix("DROP ") {
            let (kind, name) = what.split_once(' ').unwrap();
            let bare = name.rsplit('.').next().unwrap().trim_matches(['[', ']']);
            let made = match kind {
                "TABLE" => made(&format!("CREATE TABLE {name} (")),
                _ => after.contains(&format!("CREATE {kind} {bare}").as_str()),
            };
            assert!(made, "{case}: {line}\n{text}");
            if kind == "TABLE" && text.contains("INSERT") {
                assert!(
                    made && text.contains(&format!("INSERT INTO {name} ")),
                    "{case}\n{text}"
                );
            }
        }
    }
}

#[test]
fn nothing_is_dropped_that_the_script_does_not_give_back() {
    for faults in 0..1 << FAULTS {
        for data in [true, false] {
            let (text, dump) = mixed(faults, data);
            gives_back(&text, &format!("{faults:b} {data}"));
            // One that stays never has its rows here, nor is it made.
            for name in dump.kept() {
                assert!(!text.contains(&format!("DROP TABLE {name}")), "{text}");
                assert!(!text.contains(&format!("CREATE TABLE {name}")), "{text}");
                assert!(!text.contains(&format!("INSERT INTO {name}")), "{text}");
            }
            let whole = text.ends_with(&format!("{END}\n"));
            assert_eq!(whole, dump.left_out().is_empty(), "{text}");
        }
    }
    let kept = |faults: usize| mixed(faults, true).1.kept();
    assert_eq!(kept(0), [""; 0]);
    for (fault, stays) in [
        // What holds a function goes with its table.
        (0, vec!["[dbo].[w]", "[dbo].[f]"]),
        (1, vec!["[dbo].[t]"]),
        (2, vec!["[dbo].[u]", "[dbo].[v]"]),
        (3, vec!["[dbo].[u]"]),
        (4, vec!["[dbo].[t]", "[dbo].[u]", "[dbo].[w]", "[dbo].[f]"]),
        (5, vec!["[dbo].[w]", "[dbo].[f]"]),
        (6, vec!["[dbo].[t]"]),
        (7, vec!["[dbo].[u]"]),
        (8, vec!["[dbo].[t]", "[tr]"]),
        (9, vec!["[dbo].[u]", "[dbo].[v]"]),
        // Its key can't be written: neither end goes.
        (10, vec!["[dbo].[t]", "[dbo].[u]"]),
    ] {
        assert_eq!(kept(1 << fault), stays, "{fault}");
    }
}

#[test]
fn the_server_is_asked_whether_the_values_and_the_rows_are_the_real_ones() {
    let sql = columns_query("d]b", "s'x", "t]y");
    assert!(sql.contains(
        "AND COALESCE(HAS_PERMS_BY_NAME(N'[s''x].[t]]y]', N'OBJECT', N'UNMASK', c.name, N'COLUMN'), \
         HAS_PERMS_BY_NAME(NULL, N'DATABASE', N'UNMASK'), 0) = 0 THEN 1"
    ), "{sql}");
    // A name that the server would cut isn't asked about.
    let sql = columns_query("d", "s", &"x".repeat(128));
    assert!(
        sql.contains("AND COALESCE(0, HAS_PERMS_BY_NAME(NULL"),
        "{sql}"
    );
    let sql = filters_query("d]b");
    assert!(sql.starts_with("IF EXISTS (SELECT 1 FROM [d]]b].sys.all_objects WHERE name = N'security_predicates')\n    EXEC (N'"));
    assert!(sql.contains("WHERE p.predicate_type = 0") && sql.contains("y.is_enabled = 1"));
}

#[test]
fn a_script_without_data_that_was_asked_for_does_not_end_as_a_whole_one() {
    let [t, u] = ["t", "u"].map(|name| object(Folder::Tables, "dbo", name));
    let answers = |sql: &str| {
        let of_t = sql.contains("o.name = N't'");
        match sql.contains("generated_always_type") {
            true if of_t => set(&[ID_DATA, &["v", "sql_variant"]]),
            true => set(&[ID_DATA]),
            false if of_t => set(&[ID]),
            false => ResultSet::default(),
        }
    };
    for (structure, data, without) in [
        (true, true, &["[dbo].[t]", "[dbo].[u]"][..]),
        (false, true, &["[dbo].[t]"]),
    ] {
        let (text, dump) = written(plan(&[&t, &u], structure, data), &[], answers, one);
        assert_eq!(dump.without_data(), without);
        let end = format!(
            "-- NOT WHOLE: it doesn't have all the real data of {}\n",
            without.join(", ")
        );
        assert!(text.ends_with(&format!("GO\n{end}")), "{text}");
    }
    // Nobody asked for the data, but the second table isn't there either.
    let (text, dump) = written(plan(&[&t, &u], true, false), &[], answers, one);
    assert!(dump.without_data().is_empty());
    let end = "GO\n-- NOT WHOLE: it lacks all or part of [dbo].[u]\n";
    assert!(text.ends_with(end), "{text}");
    // A view has no data to lack.
    let view = object(Folder::Views, "dbo", "v");
    let other = |_: &str| set(&[ID_DATA]);
    let (text, _) = written(plan(&[&u, &view], false, true), &[], other, one);
    assert!(text.ends_with(&format!("GO\n{END}\n")), "{text}");
}

/// What makes each module of these tests, after `CREATE`.
fn definition(name: &str) -> String {
    let kind = match name {
        "f" => "FUNCTION",
        "tr" | "w" => "TRIGGER",
        _ => "VIEW",
    };
    format!("{kind} {name}")
}

#[test]
fn a_module_that_makes_another_name_is_not_dropped() {
    let table = object(Folder::Tables, "dbo", "t");
    let trigger = item(&table, Folder::Triggers, &["ventas", "tr", "0"]);
    let watch = item(&database(), Folder::DatabaseTriggers, &["NULL", "w", "0"]);
    let views = [("dbo", "v"), ("ventas", "v"), ("ventas", "a]b\"c")];
    let [v, sales, odd] = views.map(|(schema, name)| object(Folder::Views, schema, name));
    let procedure = object(Folder::Procedures, "dbo", "p");
    let run = |node: &Node, definition: &str, drop: bool| {
        let mut plan = plan(&[node], true, false);
        plan.options.drop_existing = drop;
        written(plan, &[], |_| set(&[&[definition, "1", "1"]]), one)
    };
    for (node, definition) in [
        (&v, "CREATE VIEW v AS SELECT 1"),
        (
            &v,
            "/* CREATE VIEW x */ create or alter view [DBO] . \"V\" AS SELECT 1",
        ),
        (&sales, "CREATE VIEW Ventas.v AS SELECT 1"),
        (&odd, "CREATE VIEW ventas.[a]]b\"c] AS SELECT 1"),
        (&odd, "CREATE VIEW ventas.\"a]b\"\"c\" AS SELECT 1"),
        (&procedure, "CREATE PROC p;1 AS SELECT 1"),
        // A trigger goes with its table.
        (
            &trigger,
            "CREATE TRIGGER tr ON ventas.t FOR INSERT AS RETURN",
        ),
        (
            &watch,
            "CREATE TRIGGER w ON DATABASE FOR DROP_TABLE AS RETURN",
        ),
    ] {
        let (text, dump) = run(node, definition, true);
        assert!(
            text.contains("    DROP ") && dump.kept().is_empty(),
            "{text}"
        );
        assert!(
            text.contains(definition) && text.ends_with(&format!("{END}\n")),
            "{text}"
        );
    }
    for (node, definition, makes) in [
        (&v, "CREATE VIEW dbo.old AS SELECT 1", "[dbo].[old]"),
        (
            &v,
            "CREATE OR ALTER VIEW [ventas].[v] AS SELECT 1",
            "[ventas].[v]",
        ),
        // Whose schema it takes depends on who runs it.
        (&sales, "CREATE VIEW v AS SELECT 1", "[v]"),
        (&procedure, "CREATE PROCEDURE old AS SELECT 1", "[old]"),
        (
            &trigger,
            "CREATE TRIGGER old ON ventas.t FOR INSERT AS RETURN",
            "[old]",
        ),
        (
            &watch,
            "CREATE TRIGGER old ON DATABASE FOR DROP_TABLE AS RETURN",
            "[old]",
        ),
    ] {
        let name = node.sql_name();
        let (text, dump) = run(node, definition, true);
        assert!(
            !text.contains("    DROP ") && !text.contains(definition),
            "{text}"
        );
        assert_eq!(dump.kept(), [&*name]);
        let why = format!("{name}: its definition creates {makes}, as after sp_rename");
        assert_eq!(said(&dump), [&*why]);
        assert!(
            text.contains(&format!("-- Not scripted: {why}\n")),
            "{text}"
        );
        let end = format!("-- NOT WHOLE: it lacks all or part of {name}\n");
        assert!(text.ends_with(&end), "{text}");
        // Nothing is lost without the drops: it has its old name, as before.
        let (text, dump) = run(node, definition, false);
        assert!(
            text.contains(definition) && dump.left_out().is_empty(),
            "{text}"
        );
        assert!(text.contains("-- A module renamed with sp_rename has its old name.\n"));
        assert!(text.ends_with(&format!("{END}\n")), "{text}");
    }
}

#[test]
fn rows_alone_go_where_the_foreign_keys_let_them() {
    let [a, b, c] = ["a", "b", "c"].map(|name| object(Folder::Tables, "dbo", name));
    let (text, _) = written(
        plan(&[&a, &b, &c], false, true),
        &[
            &["foreign", "dbo", "a", "dbo", "b", "FK_ab", "0", "0"],
            &["foreign", "dbo", "b", "dbo", "a", "FK_ba", "0", "0"],
            &["foreign", "dbo", "c", "dbo", "c", "FK_cc", "0", "1"],
            &["foreign", "dbo", "c", "dbo", "c", "FK_off", "1", "1"],
            &["foreign", "dbo", "c", "dbo", "elsewhere", "FK_x", "0", "0"],
        ],
        tables_answer,
        one,
    );
    in_this_order(
        &text,
        &[
            "ALTER TABLE [dbo].[b] NOCHECK CONSTRAINT [FK_ba];\nGO\n",
            "ALTER TABLE [dbo].[c] NOCHECK CONSTRAINT [FK_cc];\nGO\n",
            "INSERT INTO [dbo].[b]",
            "INSERT INTO [dbo].[a]",
            "INSERT INTO [dbo].[c]",
            "ALTER TABLE [dbo].[b] WITH CHECK CHECK CONSTRAINT [FK_ba];\nGO\n",
            "ALTER TABLE [dbo].[c] WITH NOCHECK CHECK CONSTRAINT [FK_cc];\nGO\n",
        ],
    );
    for name in ["FK_ab", "FK_off", "FK_x"] {
        assert!(!text.contains(name), "{name}");
    }
}

#[test]
fn what_the_server_hides_is_said_and_its_rows_go_nowhere() {
    let table = object(Folder::Tables, "dbo", "t\nDROP TABLE x");
    let view = object(Folder::Views, "dbo", "v");
    let (text, dump) = written(
        plan(&[&table, &view], true, true),
        &[],
        |_| ResultSet::default(),
        |_| panic!("no rows are read"),
    );
    let hidden = "encrypted, or this login may not see its definition";
    let why: Vec<_> = dump.left_out().iter().map(|left| &left.why).collect();
    assert_eq!(why, [&LeftOutWhy::Hidden, &LeftOutWhy::Hidden]);
    assert_eq!(
        said(&dump),
        [
            format!("[dbo].[t DROP TABLE x]: {hidden}"),
            format!("[dbo].[v]: {hidden}")
        ]
    );
    for what in dump.left_out() {
        assert!(text.contains(&format!("\n-- Not scripted: {what}\n")));
    }
    let (text, dump) = written(
        plan(&[&view, &object(Folder::Tables, "dbo", "t")], true, true),
        &[],
        |sql| {
            if sql.contains("generated_always_type") {
                set(&[ID_DATA, &["v", "sql_variant"]])
            } else if sql.contains("sql_modules") {
                set(&[&["CREATE v", "1", "1"]])
            } else {
                set(&[ID, &["skipped", "XI", "XML"]])
            }
        },
        |_| panic!("no rows are read"),
    );
    let sql_variant = NoData::Type {
        column: "[v]".into(),
        kind: Some("sql_variant".into()),
    };
    let why: Vec<_> = dump.left_out().iter().map(|left| &left.why).collect();
    let part = LeftOutWhy::Part("[XI] (XML index)".into());
    assert_eq!(why, [&part, &LeftOutWhy::NoData(sql_variant)]);
    assert_eq!(
        said(&dump),
        [
            "[dbo].[t]: [XI] (XML index)",
            "the data of [dbo].[t]: [v] is sql_variant, which can't be written whole"
        ]
    );
    assert!(text.contains("CREATE TABLE") && !text.contains("INSERT"));
}

#[test]
fn an_unanswered_question_is_asked_again_and_a_stopped_script_fails() {
    let table = object(Folder::Tables, "dbo", "t");
    let mut dump = Dump::new(plan(&[&table], true, false), &set(&[]), &origin());
    assert!(matches!(dump.step(), Step::Write(_)));
    let (Step::Query(first), Step::Query(again)) = (dump.step(), dump.step()) else {
        panic!("it asks for the table");
    };
    assert_eq!(first, again);
    let end = Dump::incomplete();
    assert!(end.starts_with("SET NOEXEC OFF;\nGO\n") && !end.contains(END));
    assert_eq!(split(end).len(), 2);
    assert!(
        split(end)[1]
            .sql
            .contains("RAISERROR(N'This script is incomplete")
    );
}

fn hex(units: &[u16]) -> String {
    let bytes = units.iter().flat_map(|unit| unit.to_le_bytes());
    let hex: String = bytes.map(|byte| format!("{byte:02X}")).collect();
    format!("0x{hex}")
}

fn sent(text: &str) -> String {
    hex(&text.encode_utf16().collect::<Vec<_>>())
}

#[test]
fn each_type_is_read_and_written_without_losing_anything() {
    let text = "CONVERT(varbinary(max), CONVERT(nvarchar(max), [c]))";
    for (kind, read, value, written) in [
        ("int", "CONVERT(nvarchar(50), [c])", "-5", "-5"),
        ("bit", "CONVERT(nvarchar(50), [c])", "1", "1"),
        (
            "bigint",
            "CONVERT(nvarchar(50), [c])",
            "-9223372036854775808",
            "-9223372036854775808",
        ),
        (
            "decimal",
            "CONVERT(nvarchar(50), [c])",
            "-0.00000000000000000000000000000000000001",
            "-0.00000000000000000000000000000000000001",
        ),
        (
            "money",
            "CONVERT(nvarchar(50), [c], 2)",
            "922337203685477.5807",
            "922337203685477.5807",
        ),
        (
            "float",
            "CONVERT(varbinary(8), [c])",
            "0x3FB999999999999A",
            "1.0000000000000001E-1",
        ),
        (
            "float",
            "CONVERT(varbinary(8), [c])",
            "0x8000000000000000",
            "-0.0000000000000000E0",
        ),
        (
            "real",
            "CONVERT(varbinary(4), [c])",
            "0x3DCCCCCD",
            "1.00000001E-1",
        ),
        (
            "date",
            "CONVERT(nvarchar(50), [c], 112)",
            "00010101",
            "N'00010101'",
        ),
        (
            "time",
            "CONVERT(nvarchar(50), [c], 121)",
            "23:59:59.9999999",
            "N'23:59:59.9999999'",
        ),
        (
            "datetime",
            "CONVERT(nvarchar(50), [c], 126)",
            "2025-01-31T10:20:30.997",
            "N'2025-01-31T10:20:30.997'",
        ),
        (
            "datetimeoffset",
            "CONVERT(nvarchar(50), [c], 126)",
            "2025-01-31T10:20:30.1234567-05:30",
            "N'2025-01-31T10:20:30.1234567-05:30'",
        ),
        (
            "uniqueidentifier",
            "CONVERT(nvarchar(50), [c])",
            "6F9619FF-8B86-D011-B42D-00C04FC964FF",
            "N'6F9619FF-8B86-D011-B42D-00C04FC964FF'",
        ),
        ("varchar", text, &sent("it's ñ😀"), "N'it''s ñ😀'"),
        ("ntext", text, "0x", "N''"),
        (
            "xml",
            text,
            &sent("<a> </a>"),
            "CONVERT(xml, N'<a> </a>', 1)",
        ),
        ("image", "CONVERT(varbinary(max), [c])", "0x00FF", "0x00FF"),
        ("varbinary", "CONVERT(varbinary(max), [c])", "0x", "0x"),
        (
            "hierarchyid",
            "CONVERT(varbinary(max), [c])",
            "0x58",
            "CONVERT([sys].[hierarchyid], 0x58)",
        ),
    ] {
        let (form, style) = Form::of(kind).unwrap();
        assert_eq!(form.read(style, "[c]"), read, "{kind}");
        assert_eq!(form.write(value).as_deref(), Some(written), "{kind}");
    }
    for kind in [
        "sql_variant",
        "json",
        "vector",
        "timestamp",
        "a type of its own",
    ] {
        assert_eq!(Form::of(kind), None, "{kind}");
    }
    // The digits read back the same number.
    for number in [0.1, 1.0 / 3.0, f64::MAX, f64::MIN_POSITIVE, 5e-324] {
        let value = format!("0x{:016X}", f64::to_bits(number));
        let written = Form::Float.write(&value).unwrap();
        assert_eq!(written.parse::<f64>().unwrap().to_bits(), number.to_bits());
    }
    // Even if they are read as a `float` first.
    for number in [0.1, 1.0 / 3.0, f32::MAX, f32::MIN_POSITIVE, 16_777_217.0] {
        let value = format!("0x{:08X}", f32::to_bits(number));
        let written = Form::Real.write(&value).unwrap();
        let read = written.parse::<f64>().unwrap() as f32;
        assert_eq!(read.to_bits(), number.to_bits());
    }
}

fn data(columns: &[&[&str]], created: bool) -> TableData {
    TableData::new("d]b", "s'x", "t]y", &set(columns), created).unwrap()
}

#[test]
fn a_table_is_read_in_the_order_of_its_key_without_what_it_cannot_take() {
    let columns: &[&[&str]] = &[
        &["b", "int", "0", "0", "0", "0", "0", "NULL", "2"],
        &["a", "varchar", "0", "0", "0", "0", "1", "1252", "1"],
        &["sum", "int", "0", "1", "0", "0", "0", "NULL", "NULL"],
        &["v\n", "timestamp", "0", "0", "0", "0", "0", "NULL", "NULL"],
        &["from", "datetime2", "0", "0", "0", "1", "0", "NULL", "NULL"],
        &["set", "xml", "0", "0", "1", "0", "0", "NULL", "NULL"],
    ];
    let existing = data(columns, false);
    assert_eq!(
        existing.select(),
        "SELECT CONVERT(nvarchar(50), [b]) AS [b],
    CONVERT(varbinary(max), CONVERT(nvarchar(max), [a])) AS [a]
FROM [d]]b].[s'x].[t]]y] AS t
ORDER BY t.[a], t.[b];"
    );
    assert_eq!(
        existing.header(),
        "-- Data of [s'x].[t]]y]
-- Not here, as the server fills them: [sum], [v ], [from], [set]
-- Masked: without the UNMASK permission, what is here is the mask, not the value: [a]
"
    );
    // The script's own table has the period as any other column.
    assert!(data(columns, true).select().contains(" AS [from]\n"));
    assert!(!data(&[&["a", "int"]], true).select().contains("ORDER BY"));
    for rows in [set(&[]), set(&[&["NULL"]]), set(&[&["v", "timestamp"]])] {
        assert!(TableData::new("d", "s", "t", &rows, true).is_err());
    }
    for (kind, name) in [
        ("NULL", "a type of its own"),
        ("sql_variant", "sql_variant"),
    ] {
        assert_eq!(
            TableData::new("d", "s", "t", &set(&[&["c", kind]]), true)
                .unwrap_err()
                .to_string(),
            format!("[c] is {name}, which can't be written whole")
        );
    }
}

#[test]
fn an_insert_ends_at_a_thousand_rows_or_when_it_is_long() {
    let mut table = data(&[&["a", "int"]], true);
    let row = || vec![Some("1".to_owned())];
    assert_eq!(table.rows(&vec![row(); 999]), Ok(String::new()));
    let text = table.rows(&vec![row(); 1_002]).unwrap();
    let inserts = split(&text);
    assert_eq!(inserts.len(), 2);
    for insert in &inserts {
        assert_eq!(insert.sql.matches("(1)").count(), 1_000);
    }
    assert_eq!(
        table.footer(),
        "INSERT INTO [s'x].[t]]y] ([a]) VALUES\n(1);\nGO\n-- Rows of [s'x].[t]]y]: 2001\n"
    );
    assert_eq!(table.total(), 2_001);

    let mut table = data(&[&["a", "varbinary"]], true);
    let long = vec![Some(format!("0x{}", "AB".repeat(MOST_BYTES / 4)))];
    assert_eq!(table.rows(std::slice::from_ref(&long)), Ok(String::new()));
    assert_eq!(split(&table.rows(&[long]).unwrap()).len(), 1);
    assert_eq!(table.footer(), "-- Rows of [s'x].[t]]y]: 2\n");
}

#[test]
fn a_code_page_that_lacks_the_text_stops_the_script_before_its_insert() {
    let mut table = data(
        &[
            &["a", "varchar", "0", "0", "0", "0", "0", "1252", "NULL"],
            &["n", "nvarchar", "0", "0", "0", "0", "0", "1252", "NULL"],
        ],
        true,
    );
    let row = |a: &str, n: &str| vec![Some(sent(a)), Some(sent(n))];
    assert_eq!(table.rows(&[row("plain", "ñ")]), Ok(String::new()));
    assert_eq!(
        table.rows(&[row("ñ", "")]).unwrap(),
        "\
IF NOT EXISTS (SELECT 1 FROM sys.columns
    WHERE object_id = OBJECT_ID(N'[s''x].[t]]y]') AND QUOTENAME(name) = N'[a]'
    AND (system_type_id IN (99, 231, 239)
    OR COLLATIONPROPERTY(collation_name, 'CodePage') IN (1252, 65001)))
BEGIN
    RAISERROR(N'Stopped: %s has another code page here, and would lose characters. \
The rest of this script does not run.', 16, 1, N'[s''x].[t]]y].[a]');
    SET NOEXEC ON;
END;
GO
"
    );
    // Once.
    assert_eq!(table.rows(&[row("ñ", "")]), Ok(String::new()));
    assert!(table.footer().contains("(N'plain', N'ñ'),\n(N'ñ', N''),\n"));
}

#[test]
fn a_value_that_did_not_come_as_asked_is_not_written() {
    let columns: &[&[&str]] = &[&["a", "int"], &["b", "nvarchar"]];
    let at = |row, column| Err(Unreadable { row, column });
    let row = |a: &str, b: &str| vec![Some(a.to_owned()), Some(b.to_owned())];
    let good = row("1", "0x4100");
    for bad in ["", "1); DROP TABLE x--", "1e5", "--1"] {
        let rows = [good.clone(), row(bad, "0x")];
        assert_eq!(data(columns, true).rows(&rows), at(1, Some(0)), "{bad}");
    }
    for bad in ["", "A", "0x4", "0x41", "0xZZZZ", "0x+1+1"] {
        assert_eq!(
            data(columns, true).rows(&[row("1", bad)]),
            at(0, Some(1)),
            "{bad}"
        );
    }
    assert_eq!(data(columns, true).rows(&[vec![None]]), at(0, None));
    assert_eq!(Form::Float.write("0x3FF0"), None);
    assert_eq!(Form::Quoted.write("2025' OR 1=1"), None);
    assert_eq!(Form::Binary.write("0x1"), None);
    assert_eq!(Form::Clr("geometry").write("x"), None);
}

/// What the server would make of a text's expression.
fn evaluated(tokens: &[Token]) -> Vec<u16> {
    let mut found = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        match token.kind {
            TokenKind::Text => {
                assert!(tokens[at - 1].is("N"));
                let inside = &token.text[1..token.text.len() - 1];
                found.extend(inside.replace("''", "'").encode_utf16());
            }
            TokenKind::Word if token.is("NCHAR") => {
                found.push(tokens[at + 2].text.parse().unwrap());
            }
            TokenKind::Word if token.text.starts_with("0x") => {
                found.extend(units(token.text).unwrap());
            }
            _ => {}
        }
    }
    found
}

#[test]
fn no_value_breaks_its_literal_its_line_or_its_batch() {
    let mut texts: Vec<Vec<u16>> = [
        "",
        "'",
        "''; DROP TABLE x --",
        "\nGO\n",
        "a\r\nGO 5\r\nb",
        "GO",
        "\\\n",
        "\\\r\nb\\",
        "$(var)",
        "a$$(b)$(",
        "$",
        "/* -- [ \" ]",
        "N'\u{2028}\u{2029}\u{85}\u{feff}\u{fffd}",
        "a\0b",
        "\t\u{1b}",
        "😀\n😀",
        ":r file\n!!dir\n",
        "0x41",
    ]
    .iter()
    .map(|text| text.encode_utf16().collect())
    .collect();
    // Half a pair, and more breaks than an expression can take.
    texts.push(vec![0x41, 0xD800, 0x0A]);
    texts.push(vec![0xDC00, 0xD83D]);
    texts.push("x'\n".repeat(5_000).encode_utf16().collect());
    texts.push("$(a)".repeat(5_000).encode_utf16().collect());
    texts.push("ñ'".repeat(9_000).encode_utf16().collect());

    let columns: &[&[&str]] = &[&["a", "nvarchar"], &["b", "xml"]];
    let mut table = data(columns, true);
    let rows: Vec<_> = texts.iter().map(|text| vec![Some(hex(text)); 2]).collect();
    let mut script = String::from("SELECT 1\nGO\n");
    script.push_str(&table.rows(&rows).unwrap());
    script.push_str(&table.footer());
    script.push_str("SELECT 2\n");

    assert!(!script.contains(['\r', '\0', '\u{2028}', '\u{85}']));
    assert!(!script.contains("$("));
    let batches = split(&script);
    let of_rows = &batches[1..batches.len() - 1];
    let mut found = Vec::new();
    for batch in of_rows {
        let (into, values) = batch.sql.split_once(" VALUES\n").unwrap();
        assert_eq!(into, "INSERT INTO [s'x].[t]]y] ([a], [b])");
        for line in values.trim_end().lines() {
            // A row in its line, whole: nothing a client could cut.
            let row = tokens(line);
            assert!(
                row[0].symbol("(") && row.iter().all(Token::closed),
                "{line}"
            );
            let xml = row
                .windows(3)
                .position(|next| next[0].is("CONVERT") && next[1].symbol("(") && next[2].is("xml"));
            let (a, b) = row.split_at(xml.unwrap());
            found.push([evaluated(a), evaluated(b)]);
        }
    }
    assert_eq!(found.len(), texts.len());
    for (found, text) in found.iter().zip(&texts) {
        assert!(found[0] == *text && found[1] == *text, "{text:?}");
    }
}

#[test]
fn a_text_in_pieces_is_not_cut_and_not_too_deep() {
    let text = |value: &str| text(&value.encode_utf16().collect::<Vec<_>>());
    assert_eq!(
        text("a\\\nb"),
        "CONVERT(nvarchar(max), N'a\\') + NCHAR(10) + N'b'"
    );
    assert_eq!(text("\n"), "NCHAR(10)");
    assert_eq!(text("x$(y)"), "CONVERT(nvarchar(max), N'x$') + N'(y)'");
    assert_eq!(text("a\0"), "CONVERT(nvarchar(max), 0x61000000)");
    assert_eq!(text(&"\n".repeat(100)).matches('+').count(), 99);
    assert!(text(&"\n".repeat(101)).starts_with("CONVERT(nvarchar(max), 0x0A000A00"));
}

#[test]
fn a_script_with_hostile_names_keeps_its_batches() {
    let name = "a]\nGO\nDROP TABLE x;--'/*";
    let table = object(Folder::Tables, name, name);
    let (text, _) = written(plan(&[&table], true, true), &[], tables_answer, one);
    let batches = split(&text);
    // USE, its guard, the settings, the table's guard, the schema, the
    // table, its row and the end.
    assert_eq!(batches.len(), 9, "{text}");
    for batch in &batches {
        let tokens = tokens(&batch.sql);
        assert!(tokens.iter().all(Token::closed));
        assert!(
            !tokens.iter().any(|token| token.is("DROP")),
            "{}",
            batch.sql
        );
    }
}

#[test]
fn the_queries_read_their_own_database() {
    let table = object(Folder::Tables, "s'x", "t]y");
    let plan = plan(&[&table, &object(Folder::Views, "dbo", "v")], true, true);
    let sql = plan.query();
    assert_eq!(
        sql.matches("sys.").count(),
        sql.matches("[d]]b].sys.").count() + 1
    );
    assert!(sql.contains("FROM sys.databases AS d\nWHERE d.name = N'd]b'"));
    let columns = columns_query("d]b", "s'x", "t]y");
    assert!(columns.contains("WHERE s.name = N's''x' AND o.name = N't]y'"));
    let sizes = plan.sizes_query().unwrap();
    assert!(sizes.contains("(VALUES (N's''x', N't]y')) AS w"));
    for sql in [columns, sizes] {
        assert_eq!(
            sql.matches("sys.").count(),
            sql.matches("[d]]b].sys.").count()
        );
    }
    let none = Plan {
        objects: Vec::new(),
        ..plan
    };
    assert_eq!(none.sizes_query(), None);
    let sizes = parse_sizes(&set(&[
        &["dbo", "t", "12", "8192"],
        &["dbo", "hidden", "NULL", "NULL"],
    ]));
    assert_eq!((sizes[0].rows, sizes[0].bytes), (12, 8_192));
    assert_eq!((sizes[1].rows, sizes[1].bytes), (0, 0));
}

/// The server takes a column's type from all of an `INSERT`'s values, and
/// Microsoft doesn't say which it is when they are all NULL.
#[test]
fn a_null_of_the_first_row_says_the_type_the_others_may_not() {
    let rows = set(&[&["d", "date"], &["x", "xml"], &["n", "int"]]);
    let mut data = TableData::new("d", "s", "t", &rows, true).unwrap();
    let none = vec![None, None, None];
    let mut text = data.rows(&[none.clone(), none]).unwrap();
    text.push_str(&data.footer());
    let values = "VALUES\n(CAST(NULL AS date), CAST(NULL AS xml), NULL),\n(NULL, NULL, NULL);";
    assert!(text.contains(values), "{text}");
}

#[test]
fn everything_a_script_can_have_comes_in_one_query() {
    let sql = objects_query("d]b");
    assert_eq!(
        sql.matches("sys.").count(),
        sql.matches("[d]]b].sys.").count()
    );
    for view in ["tables", "views", "procedures", "sequences", "synonyms"] {
        assert!(
            sql.contains(&format!("FROM [d]]b].sys.{view} AS o")),
            "{view}"
        );
    }
    // Every view of objects says what came with the server.
    let views = sql.matches("\nFROM [d]]b].sys.").count();
    let own = sql.matches("is_ms_shipped = 0").count() + sql.matches("is_user_defined = 1").count();
    assert_eq!((views, own), (9, 9));

    let found = parse_objects(
        "d]b",
        &set(&[
            &["Triggers", "dbo", "tr", "1", "Tables", "t"],
            &["Triggers", "dbo", "tv", "0", "Views", "v"],
            &["DatabaseTriggers", "NULL", "ddl", "1"],
            &["Functions", "dbo", "f"],
            &["Procedures", "dbo", "p"],
            &["Sequences", "dbo", "q"],
            &["Synonyms", "dbo", "y", "[other].[x]"],
            &["Tables", "s'x", "t"],
            &[
                "Types", "dbo", "ids", "NULL", "NULL", "0", "-1", "0", "0", "1",
            ],
            &[
                "Types", "dbo", "Code", "NULL", "varchar", "0", "20", "0", "0", "0",
            ],
            &["Views", "dbo", "v"],
            &["Something", "dbo", "else"],
            &["Tables", "dbo", "NULL"],
        ]),
    );
    // The same nodes the explorer has.
    let base = database();
    let table = object(Folder::Tables, "dbo", "t");
    let view = object(Folder::Views, "dbo", "v");
    let expected = [
        item(&table, Folder::Triggers, &["dbo", "tr", "1"]),
        item(&view, Folder::Triggers, &["dbo", "tv", "0"]),
        item(&base, Folder::DatabaseTriggers, &["NULL", "ddl", "1"]),
        object(Folder::Functions, "dbo", "f"),
        object(Folder::Procedures, "dbo", "p"),
        object(Folder::Sequences, "dbo", "q"),
        item(&base, Folder::Synonyms, &["dbo", "y", "[other].[x]"]),
        object(Folder::Tables, "s'x", "t"),
        item(
            &base,
            Folder::Types,
            &["dbo", "ids", "NULL", "NULL", "0", "-1", "0", "0", "1"],
        ),
        item(
            &base,
            Folder::Types,
            &["dbo", "Code", "NULL", "varchar", "0", "20", "0", "0", "0"],
        ),
        view,
    ];
    assert_eq!(found, expected);
}

/// Its rows are there, but maybe not what they held: a loss like the others.
#[test]
fn masked_columns_are_told_with_what_is_left_out() {
    let table = object(Folder::Tables, "dbo", "t");
    let masked: &[&str] = &["na\nme", "varchar", "0", "0", "0", "0", "1", "1252", "NULL"];
    let answers = |sql: &str| {
        if sql.contains("generated_always_type") {
            set(&[ID_DATA, masked])
        } else {
            set(&[ID])
        }
    };
    let row = |_: &str| vec![vec![Some("1".into()), Some("0x7800".into())]];
    let (text, dump) = written(plan(&[&table], false, true), &[], answers, row);
    let left = LeftOut {
        name: "[dbo].[t]".into(),
        why: LeftOutWhy::Masked(vec!["[na me]".into()]),
    };
    assert_eq!(dump.left_out(), [left]);
    // The table's own comment says it there, once.
    assert_eq!(text.matches("[na me]").count(), 1, "{text}");
    assert!(text.contains("INSERT") && !text.contains("-- Not scripted: "));
    let (_, dump) = written(plan(&[&table], false, true), &[], tables_answer, one);
    assert_eq!(dump.left_out(), []);
}

/// Everything of `objects`, with the rows that `answers` finds for each query.
fn structure(
    objects: &[&Node],
    links: &[&[&str]],
    facts: &[&[&str]],
    included: &[&str],
    answers: impl Fn(&str) -> ResultSet,
) -> Structure {
    let objects = objects.iter().map(|node| (*node).clone()).collect();
    let mut reader = Reader::new("d]b", objects, &set(links), &set(facts));
    while let Some(query) = reader.query() {
        reader.answer(&answers(&query));
    }
    let included: Vec<_> = included.iter().map(|name| name.to_string()).collect();
    reader.finish(&included)
}

fn asks_for(sql: &str, name: &str) -> bool {
    sql.contains(&format!("name = N'{name}'"))
}

const TO_B: &[&str] = &[
    "foreign",
    "FK",
    "id",
    "dbo",
    "b",
    "id",
    "NO_ACTION",
    "NO_ACTION",
    "0",
    "0",
];

fn left(structure: &Structure) -> Vec<(Effect, &str, &str)> {
    let left = structure.not_copied.iter();
    left.map(|left| (left.effect, &*left.name, &*left.what))
        .collect()
}

#[test]
fn a_copy_has_its_structure_in_the_order_it_is_filled() {
    let database = database();
    let a = object(Folder::Tables, "s'x", "a");
    let b = object(Folder::Tables, "dbo", "b");
    let early = object(Folder::Functions, "dbo", "early");
    let view = object(Folder::Views, "dbo", "v");
    let trigger = item(&b, Folder::Triggers, &["dbo", "tr", "1"]);
    let watch = item(&database, Folder::DatabaseTriggers, &["NULL", "watch", "0"]);
    let sequence = object(Folder::Sequences, "dbo", "q");
    let found = structure(
        &[&watch, &trigger, &view, &early, &a, &b, &sequence],
        &[
            &["uses", "dbo", "b", "dbo", "early"],
            // In a circle.
            &["foreign", "s'x", "a", "dbo", "b", "FK", "0", "0"],
            &["foreign", "dbo", "b", "s'x", "a", "FK2", "0", "0"],
        ],
        &[],
        &[],
        |sql| {
            if asks_for(sql, "a") || asks_for(sql, "b") {
                return set(&[
                    ID,
                    &["primary", "PK", "id", "0", "0", "CLUSTERED", "1", "NULL"],
                    &["unique", "UQ", "id", "0", "0", "NONCLUSTERED", "1", "NULL"],
                    &["check", "CK", "([id]>(0))", "0", "0"],
                    TO_B,
                ]);
            }
            if asks_for(sql, "q") {
                return set(&[&[
                    "sys", "int", "0", "4", "10", "0", "1", "1", "1", "99", "0", "0", "NULL", "7",
                ]]);
            }
            let name = ["early", "v", "tr", "watch"]
                .into_iter()
                .find(|name| asks_for(sql, name));
            let code = format!("CREATE {}\nGO\n-- a comment", name.unwrap());
            set(&[&[&code, "1", if name == Some("v") { "0" } else { "1" }]])
        },
    );
    assert_eq!(
        found.schemas,
        ["IF SCHEMA_ID(N's''x') IS NULL\n    EXEC(N'CREATE SCHEMA [s''x]');"]
    );
    let first: Vec<_> = found
        .first
        .iter()
        .map(|piece| match piece {
            Piece::Object(object) => object.name.clone(),
            Piece::Table(at) => found.tables[*at].qualified(),
        })
        .collect();
    assert_eq!(
        first,
        ["[dbo].[q]", "[dbo].[early]", "[dbo].[b]", "[s'x].[a]"]
    );
    let Piece::Object(sequence) = &found.first[0] else {
        panic!()
    };
    assert!(sequence.batches[0].contains("START WITH 7\n"));
    assert!(!sequence.batches[0].contains("starts again"));
    assert_eq!(
        sequence.batches[1],
        "DECLARE @used decimal(38, 0);\nSET @used = NEXT VALUE FOR [dbo].[q];"
    );
    let b = &found.tables[0];
    assert_eq!(b.create.len(), 1);
    assert!(b.create[0].contains("[PK]") && !b.create[0].contains("UQ"));
    assert_eq!(
        b.keys,
        ["ALTER TABLE [dbo].[b] ADD CONSTRAINT [UQ] UNIQUE NONCLUSTERED ([id])"]
    );
    assert_eq!(b.unique.len(), 2);
    assert!(b.checks[0].unchecked[0].contains("WITH NOCHECK ADD CONSTRAINT [CK]"));
    assert!(!b.checks[0].create[0].contains("NOCHECK"));
    assert_eq!(b.foreign[0].columns, [("id".to_owned(), "id".to_owned())]);
    // Whole, with its own `GO` in a comment.
    let last: Vec<_> = found
        .last
        .iter()
        .map(|object| object.batches.clone())
        .collect();
    assert_eq!(
        last,
        [
            vec![
                "SET ANSI_NULLS ON".to_owned(),
                "SET QUOTED_IDENTIFIER OFF".into(),
                "CREATE v\nGO\n-- a comment".into(),
                SETTINGS.trim_end_matches("\nGO\n").into(),
            ],
            vec![
                "CREATE tr\nGO\n-- a comment".into(),
                "IF EXISTS (SELECT 1 FROM sys.triggers WHERE parent_id = OBJECT_ID(N'[dbo].[b]'))\n    \
                 EXEC(N'DISABLE TRIGGER ALL ON [dbo].[b];');"
                    .into(),
            ],
            vec![
                "CREATE watch\nGO\n-- a comment".into(),
                "DISABLE TRIGGER ALL ON DATABASE;".into(),
            ],
        ]
    );
    // The only one that can fail without stopping the run.
    let create: Vec<_> = found.last.iter().map(|object| object.create).collect();
    assert_eq!(create, [2, 0, 0]);
    // They come over off, whatever they were, and it is said.
    let mut said = left(&found);
    said.retain(|(_, _, what)| !what.starts_with("CREATED AS"));
    assert_eq!(
        said,
        [
            (Effect::AsIs, "[tr]", "TRIGGER, DISABLED"),
            (Effect::AsIs, "[watch]", "TRIGGER, DISABLED"),
        ]
    );
    // Its code may have real values.
    assert!(!format!("{found:?}").contains("a comment"));
}

#[test]
fn what_a_copy_does_not_have_is_listed() {
    use Effect::*;
    let database = database();
    let a = object(Folder::Tables, "dbo", "a");
    let b = object(Folder::Tables, "dbo", "b");
    let on_b = item(&b, Folder::Triggers, &["dbo", "tr", "0"]);
    let secret = object(Folder::Procedures, "dbo", "secret");
    let needs = object(Folder::Functions, "dbo", "needs");
    let c = object(Folder::Tables, "dbo", "c");
    let view = object(Folder::Views, "dbo", "v");
    let other = item(&database, Folder::Synonyms, &["dbo", "y", "[x].[y].[z]"]);
    let ids = item(
        &database,
        Folder::Types,
        &["dbo", "ids", "NULL", "NULL", "0", "-1", "0", "0", "1"],
    );
    let found = structure(
        &[&a, &b, &on_b, &secret, &needs, &c, &view, &other, &ids],
        &[
            &["uses", "dbo", "needs", "dbo", "b"],
            &["uses", "dbo", "c", "dbo", "needs"],
            &["uses", "dbo", "v", "dbo", "b"],
        ],
        &[
            &["fact", "dbo", "b", "NULL", "MEMORY_OPTIMIZED"],
            &["fact", "dbo", "b", "NULL", "COMPRESSION"],
            &["fact", "dbo", "a", "NULL", "SYSTEM_VERSIONING"],
            &["fact", "dbo", "a", "id", "SPARSE"],
            &["fact", "dbo", "a", "IX", "DISABLED INDEX"],
            &["fact", "dbo", "v", "NULL", "OTHER DATABASE"],
            &["fact", "NULL", "NULL", "NULL", "USERS"],
        ],
        &["[dbo].[v]", "[dbo].[y]"],
        |sql| {
            assert!(!asks_for(sql, "b"), "there is nothing to ask of it");
            if asks_for(sql, "a") || asks_for(sql, "c") {
                set(&[
                    ID,
                    TO_B,
                    &["index", "IX", "id", "0", "0", "NONCLUSTERED", "1", "NULL"],
                    &["skipped", "CS", "CLUSTERED COLUMNSTORE"],
                ])
            } else if asks_for(sql, "y") {
                set(&[&["[x].[y].[z]"]])
            } else if asks_for(sql, "secret") {
                set(&[])
            } else if asks_for(sql, "v") {
                set(&[&["CREATE VIEW dbo.old AS SELECT 1", "1", "1"]])
            } else {
                set(&[&["CREATE FUNCTION dbo.needs", "1", "1"]])
            }
        },
    );
    assert_eq!(
        left(&found),
        [
            (Absent, "[dbo].[b]", "MEMORY_OPTIMIZED"),
            (Absent, "[dbo].[c]", "USES [dbo].[needs]"),
            (Absent, "[dbo].[ids]", "TABLE TYPE"),
            (Absent, "[dbo].[needs]", "USES [dbo].[b]"),
            (Absent, "[dbo].[secret]", "ENCRYPTED OR HIDDEN"),
            (Absent, "[tr]", "USES [dbo].[b]"),
            (Without, "", "USERS"),
            (Without, "[dbo].[a]", "SYSTEM_VERSIONING"),
            (Without, "[dbo].[a]", "[CS] (CLUSTERED COLUMNSTORE index)"),
            (Without, "[dbo].[a]", "[FK] (FOREIGN KEY)"),
            (Without, "[dbo].[a].[IX]", "DISABLED INDEX"),
            (Without, "[dbo].[a].[id]", "SPARSE"),
            (AsIs, "[dbo].[v]", "CREATED AS [dbo].[old]"),
            (AsIs, "[dbo].[v]", "OTHER DATABASE"),
            (AsIs, "[dbo].[v]", "USES [dbo].[b]"),
            (AsIs, "[dbo].[y]", "SYNONYM"),
        ]
    );
    assert_eq!(found.tables.len(), 1);
    assert!(found.tables[0].keys.is_empty() && found.tables[0].unique.is_empty());
    assert!(found.tables[0].foreign.is_empty());
}

#[test]
fn what_reaches_out_of_the_database_waits_to_be_included() {
    let named = |folder, name| object(folder, "dbo", name);
    let static_one = named(Folder::Procedures, "named_by_the_server");
    let dynamic = named(Folder::Procedures, "dynamic");
    let plain = named(Folder::Procedures, "plain");
    let calls = named(Folder::Functions, "calls");
    let table = named(Folder::Tables, "t");
    let synonym = item(&database(), Folder::Synonyms, &["dbo", "y", "[x].[y].[z]"]);
    let objects = [&static_one, &dynamic, &plain, &calls, &table, &synonym];
    let run = |included: &[&str]| {
        structure(
            &objects,
            &[&["uses", "dbo", "t", "dbo", "calls"]],
            &[&[
                "fact",
                "dbo",
                "named_by_the_server",
                "NULL",
                "OTHER DATABASE",
            ]],
            included,
            |sql| {
                let code = if asks_for(sql, "dynamic") {
                    "CREATE PROC dbo.dynamic AS EXEC (N'DROP TABLE x')"
                } else if asks_for(sql, "calls") {
                    "CREATE FUNCTION dbo.calls AS SELECT * FROM prod..t"
                } else if asks_for(sql, "y") {
                    "[x].[y].[z]"
                } else if asks_for(sql, "t") {
                    return set(&[ID]);
                } else {
                    "CREATE PROC dbo.plain AS SELECT dbo.t.id FROM dbo.t"
                };
                set(&[&[code, "1", "1"]])
            },
        )
    };
    let found = run(&[]);
    assert_eq!(
        left(&found),
        [
            (Effect::Absent, "[dbo].[t]", "USES [dbo].[calls]"),
            (Effect::Asks, "[dbo].[calls]", "OTHER DATABASE"),
            (Effect::Asks, "[dbo].[dynamic]", "DYNAMIC SQL"),
            (
                Effect::Asks,
                "[dbo].[named_by_the_server]",
                "OTHER DATABASE"
            ),
            (Effect::Asks, "[dbo].[y]", "SYNONYM"),
        ]
    );
    assert!(found.first.is_empty());
    assert_eq!(found.last.len(), 1);
    // Each by itself, and it is still said.
    let found = run(&["[dbo].[calls]", "[dbo].[y]"]);
    assert!(left(&found).contains(&(Effect::AsIs, "[dbo].[calls]", "OTHER DATABASE")));
    assert!(left(&found).contains(&(Effect::AsIs, "[dbo].[y]", "SYNONYM")));
    assert!(left(&found).contains(&(Effect::Asks, "[dbo].[dynamic]", "DYNAMIC SQL")));
    assert_eq!((found.tables.len(), found.first.len()), (1, 3));
}

#[test]
fn code_that_reaches_out_is_told_from_the_rest() {
    for (code, word) in [
        (
            "SELECT * FROM OPENROWSET(BULK 'x', SINGLE_BLOB) AS b",
            "OPENROWSET",
        ),
        ("SELECT * FROM openquery(PROD, 'SELECT 1')", "OPENQUERY"),
        (
            "SELECT * FROM OPENDATASOURCE('x', 'y').a.b.c",
            "OPENDATASOURCE",
        ),
        ("BULK INSERT dbo.t FROM 'x'", "BULK INSERT"),
        ("EXEC sp_executesql @sql", "DYNAMIC SQL"),
        ("execute (@sql) AT PROD", "DYNAMIC SQL"),
        ("EXEC @name", "DYNAMIC SQL"),
        ("EXEC @r = @name", "DYNAMIC SQL"),
        ("EXEC sp_OACreate 'x', @o OUT", "DYNAMIC SQL"),
        ("SELECT 1 FROM [a].[b].[c]", "OTHER DATABASE"),
        ("SELECT 1 FROM a..c", "OTHER DATABASE"),
        ("UPDATE PROD.a.dbo.c SET x = 1", "OTHER DATABASE"),
        ("EXEC master.dbo.xp_cmdshell 'x'", "OTHER DATABASE"),
        ("EXEC xp_cmdshell 'x'", "DYNAMIC SQL"),
        ("INSERT b.dbo.t SELECT 1", "OTHER DATABASE"),
    ] {
        assert_eq!(structure::reaches_out(code), Some(word), "{code}");
    }
    for code in [
        "SELECT dbo.t.id, x.v.value('.', 'int') FROM dbo.t AS x",
        "CREATE PROC p WITH EXECUTE AS OWNER AS EXEC dbo.q; EXEC @r = dbo.q",
        "-- EXEC (@sql) FROM a.b.c\nSELECT 'OPENQUERY'",
        "INSERT INTO dbo.t EXEC dbo.q @a = 1",
    ] {
        assert_eq!(structure::reaches_out(code), None, "{code}");
    }
}

#[test]
fn our_own_lists_are_not_the_sources() {
    let ours = object(Folder::Tables, "osdy_anon", "number");
    let found = structure(
        &[&ours],
        &[],
        &[&["fact", "osdy_anon", "number", "NULL", "COMPRESSION"]],
        &[],
        |_| panic!("nothing to ask"),
    );
    assert_eq!(found, Structure::default());
}

#[test]
fn what_is_not_copied_is_asked_to_its_own_database() {
    let sql = structure::facts_query("d]b");
    assert_eq!(
        sql.matches("sys.").count(),
        sql.matches("[d]]b].sys.").count()
    );
    let words: Vec<_> = tokens(&sql)
        .iter()
        .map(|token| token.text.to_owned())
        .collect();
    for kind in [
        "HISTORY",
        "LEDGER",
        "FILETABLE",
        "SPARSE",
        "FILESTREAM",
        "MASKED",
        "ENCRYPTED",
        "COMPRESSION",
        "INDEX OPTIONS",
        "NOT FOR REPLICATION",
        "PARTITIONS",
        "VIEW INDEX",
        "EXTENDED PROPERTIES",
        "PERMISSIONS",
        "SECURITY POLICY",
        "CDC",
        "CHANGE_TRACKING",
        "SERVICE BROKER",
        "ASSEMBLIES",
    ] {
        assert!(words.contains(&format!("'{kind}'")), "{kind}");
    }
    let count = |of: &str| words.iter().filter(|word| *word == of).count();
    assert_eq!(count("("), count(")"));
    assert_eq!(count("CASE"), count("END"));
}
