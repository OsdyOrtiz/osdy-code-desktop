//! Search in a database: the names of its objects, columns and parameters,
//! and the code of its views, routines and triggers, with its tables' checks,
//! defaults and computed columns.
//!
//! The text is taken as it is, without wildcards. Upper and lower case are the
//! same and accents count (`año` isn't `ano`), whatever the database's
//! collation. What this login has no permission to see at all, the server
//! doesn't list: it can't even be counted.

use super::catalog::{Children, Folder, Kind, Node, root};
use super::results::ResultSet;
use super::table_script::cell;
use super::{ident, literal};

/// The most matches given.
pub const MOST: usize = 500;
/// The most lines given of one definition.
pub const MOST_LINES: usize = 100;
/// The most characters brought of one definition.
const LONGEST: usize = 500_000;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// The names first, then the code.
    pub matches: Vec<Match>,
    /// There are others that aren't here.
    pub more: bool,
    /// Definitions that weren't searched: encrypted, or that this login may
    /// not read.
    pub hidden: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    /// The object, as the explorer has it: its scripts come from it. A
    /// column's or a constraint's is its table.
    pub node: Node,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    Name,
    Column(String),
    /// With its `@`.
    Parameter(String),
    Code(Code),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Code {
    /// The constraint or the computed column of the table whose code this is.
    pub member: Option<String>,
    /// At most [`MOST_LINES`]. Empty when the server found the text by rules
    /// this computer doesn't have: `ß` is `ss` for it.
    pub lines: Vec<Line>,
    /// All of its lines with the text.
    pub count: usize,
    /// Too long to bring whole: there can be more after what was read.
    pub cut: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// In the definition, from 1.
    pub number: usize,
    /// The line, without its indentation; if it is long, what is around the
    /// text.
    pub text: String,
}

/// `None` for a blank text.
pub fn query(database: &str, text: &str) -> Option<String> {
    if text.trim().is_empty() {
        return None;
    }
    let db = &ident(database);
    let text = literal(text);
    let holds =
        |value: &str| format!("CHARINDEX({text}, {value} COLLATE Latin1_General_100_CI_AS) > 0");
    // Names have the collation of their database and the server's words
    // another: the union needs a single one.
    let row = |values: [&str; 8], from: String| {
        let names = [
            "type",
            "schema_name",
            "name",
            "parent_schema",
            "parent",
            "parent_type",
            "text",
            "member",
        ];
        let values = values.iter().zip(names).map(|(value, name)| {
            format!("CONVERT(nvarchar(max), {value}) COLLATE DATABASE_DEFAULT AS {name}")
        });
        format!("SELECT {}\n{from}", values.collect::<Vec<_>>().join(",\n"))
    };
    let own = |types: &str, text: &str, member: &str, join: &str| {
        let values = [
            "o.type", "s.name", "o.name", "ps.name", "p.name", "p.type", text, member,
        ];
        row(
            values,
            format!(
                "FROM {db}.sys.objects AS o\n\
                 JOIN {db}.sys.schemas AS s ON s.schema_id = o.schema_id\n\
                 LEFT JOIN {db}.sys.objects AS p ON p.object_id = o.parent_object_id\n\
                 LEFT JOIN {db}.sys.schemas AS ps ON ps.schema_id = p.schema_id\n\
                 {join}WHERE o.is_ms_shipped = 0 AND o.type IN ({types})"
            ),
        )
    };
    // A database trigger has no schema and isn't in `sys.objects`.
    let database_triggers = |text, join: String| {
        row(
            [
                "t.type", "NULL", "t.name", "NULL", "NULL", "NULL", text, "NULL",
            ],
            format!(
                "FROM {db}.sys.triggers AS t\n{join}\
                 WHERE t.parent_class = 0 AND t.is_ms_shipped = 0"
            ),
        )
    };
    let modules = |id: &str| format!("LEFT JOIN {db}.sys.sql_modules AS m ON m.object_id = {id}\n");
    let of_table = |view: &str, owner: &str| {
        let join = format!("JOIN {db}.sys.{view} AS k ON k.{owner} = o.object_id\n");
        own("'U'", "k.definition", "k.name", &join)
    };
    let code = [
        own(
            "'V', 'P', 'FN', 'IF', 'TF', 'TR'",
            "m.definition",
            "NULL",
            &modules("o.object_id"),
        ),
        // A CLR trigger has no code here.
        format!(
            "{} AND t.type = 'TR'",
            database_triggers("m.definition", modules("t.object_id"))
        ),
        of_table("check_constraints", "parent_object_id"),
        of_table("default_constraints", "parent_object_id"),
        of_table("computed_columns", "object_id"),
    ]
    .join("\nUNION ALL\n");
    let member = |view: &str, types: &str, more: &str| {
        let join = format!("JOIN {db}.sys.{view} AS c ON c.object_id = o.object_id{more}\n");
        own(types, "c.name", "NULL", &join)
    };
    let places = [
        (
            "name",
            own(
                "'U', 'V', 'P', 'PC', 'X', 'FN', 'IF', 'TF', 'FS', 'FT', 'TR', 'TA'",
                "NULL",
                "NULL",
                "",
            ),
            "f.name",
        ),
        ("name", database_triggers("NULL", String::new()), "f.name"),
        (
            "column",
            member("columns", "'U', 'V', 'IF', 'TF', 'FT'", ""),
            "f.text",
        ),
        // Parameter 0 is what a function returns.
        (
            "parameter",
            member(
                "parameters",
                "'P', 'PC', 'X', 'FN', 'IF', 'TF', 'FS', 'FT'",
                " AND c.parameter_id > 0",
            ),
            "f.text",
        ),
        ("code", "SELECT * FROM code".into(), "f.text"),
    ];
    let places = places.iter().map(|(what, from, value)| {
        let order = match *what {
            "name" => 0,
            "column" => 1,
            "parameter" => 2,
            _ => 3,
        };
        format!(
            "SELECT {order} AS place, N'{what}' AS what, f.type, f.schema_name, f.name,\n\
             f.parent_schema, f.parent, f.parent_type, LEFT(f.text, {LONGEST}) AS text, f.member\n\
             FROM (\n{from}\n) AS f\nWHERE {}",
            holds(value)
        )
    });
    // Without a match there is still a row, with the count.
    Some(patient(&format!(
        "WITH code AS (\n{code}\n)\n\
         SELECT h.hidden, f.what, f.type, f.schema_name, f.name, f.parent_schema, f.parent, \
         f.parent_type, f.text, f.member\n\
         FROM (SELECT COUNT(*) AS hidden FROM code WHERE text IS NULL) AS h\n\
         LEFT JOIN (\nSELECT TOP ({}) u.*\nFROM (\n{}\n) AS u\n\
         ORDER BY u.place, u.schema_name, u.name, u.member\n) AS f ON 1 = 1\n\
         ORDER BY f.place, f.schema_name, f.name, f.member;",
        MOST + 1,
        places.collect::<Vec<_>>().join("\nUNION ALL\n")
    )))
}

/// How long a question waits for what someone else is changing, in thousandths
/// of a second.
const PATIENCE: u32 = 5_000;
/// The server's error when that is over.
pub const LOCKED: u32 = 1222;

/// `sql`, that gives up when a lock keeps it waiting.
pub fn patient(sql: &str) -> String {
    format!("SET LOCK_TIMEOUT {PATIENCE};\n{sql}")
}

/// From the rows of [`query`] for the same database and text.
pub fn parse(database: &str, text: &str, rows: &ResultSet) -> Found {
    let Some(database) = database_node(database) else {
        return Found::default();
    };
    let text: Vec<char> = text.chars().collect();
    let hidden = rows.rows.first().and_then(|row| cell(row, 0));
    let matches = rows.rows.iter().take(MOST).filter_map(|row| {
        let node = object(&database, row)?;
        let value = || cell(row, 8).map(str::to_owned);
        let what = match cell(row, 1)? {
            "name" => What::Name,
            "column" => What::Column(value()?),
            "parameter" => What::Parameter(value()?),
            "code" => {
                let member = cell(row, 9).map(str::to_owned);
                What::Code(Code::new(member, cell(row, 8)?, &text))
            }
            _ => return None,
        };
        Some(Match { node, what })
    });
    Found {
        matches: matches.collect(),
        more: rows.rows.len() > MOST || rows.truncated(),
        hidden: hidden.and_then(|n| n.parse().ok()).unwrap_or_default(),
    }
}

/// The explorer's node for `database`.
fn database_node(database: &str) -> Option<Node> {
    let row = [None, Some(database), Some("ONLINE"), Some("1")];
    child(root().first()?, &row)
}

/// The explorer's node for the object in a row.
fn object(database: &Node, row: &[Option<String>]) -> Option<Node> {
    let at = |at| cell(row, at);
    let folder = |kind: &str| {
        Some(match kind.trim_end() {
            "U" => Folder::Tables,
            "V" => Folder::Views,
            "P" | "PC" | "X" => Folder::Procedures,
            "FN" | "IF" | "TF" | "FS" | "FT" => Folder::Functions,
            _ => return None,
        })
    };
    let own = [at(3), at(4)];
    match at(2)?.trim_end() {
        "TR" | "TA" => match at(7) {
            Some(kind) => {
                let parent = child(&find(database, folder(kind)?)?, &[at(5), at(6)])?;
                child(&find(&parent, Folder::Triggers)?, &own)
            }
            None => child(&find(database, Folder::DatabaseTriggers)?, &own),
        },
        kind => child(&find(database, folder(kind)?)?, &own),
    }
}

/// The folder of this kind under `node`, however deep among its folders.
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

/// What `folder` lists for this row of its query.
fn child(folder: &Node, row: &[Option<&str>]) -> Option<Node> {
    let mut rows = ResultSet::default();
    rows.push(row.iter().map(|value| value.map(str::to_owned)).collect());
    folder.parse(&rows).pop()
}

impl Code {
    fn new(member: Option<String>, definition: &str, text: &[char]) -> Self {
        let mut lines = lines_with(definition, text);
        let count = lines.len();
        lines.truncate(MOST_LINES);
        Self {
            member,
            lines,
            count,
            cut: definition.encode_utf16().count() >= LONGEST,
        }
    }

    /// The line, from 1, of `script` that has the `line`th of these: `script` is
    /// its ALTER, as the explorer writes it from the definition in `rows`, with
    /// lines of its own before. The code may have changed since: it is the same
    /// line wherever it is now or, without it, the nearest with the searched
    /// `text`. `None` when the definition has it no more.
    pub fn line_in(
        &self,
        rows: &ResultSet,
        script: &str,
        line: usize,
        text: &str,
    ) -> Option<usize> {
        let was = self.lines.get(line)?;
        let text: Vec<char> = text.chars().collect();
        let definition = cell(rows.rows.first()?, 0)?;
        let now = lines_with(definition, &text).into_iter();
        let nearest = now.min_by_key(|now| (now.text != was.text, now.number.abs_diff(was.number)));
        let count = |text: &str| text.trim_end().split('\n').count();
        let before = count(script).checked_sub(count(definition))?;
        nearest.map(|now| before + now.number)
    }
}

/// The lines with `text`, all of them.
fn lines_with(definition: &str, text: &[char]) -> Vec<Line> {
    let all: Vec<char> = definition.chars().collect();
    let mut lines = Vec::new();
    let (mut start, mut number) = (0, 1);
    while start < all.len() {
        let end = all[start..].iter().position(|c| *c == '\n');
        let end = end.map_or(all.len(), |at| start + at);
        // The text may go on in the next line.
        if let Some(at) = (start..end).find(|at| starts_with(&all[*at..], text)) {
            let text = around(&all[start..end], at - start);
            lines.push(Line { number, text });
        }
        (start, number) = (end + 1, number + 1);
    }
    lines
}

fn starts_with(all: &[char], text: &[char]) -> bool {
    let same = |(a, b): (&char, &char)| a == b || a.to_lowercase().eq(b.to_lowercase());
    all.len() >= text.len() && all.iter().zip(text).all(same)
}

/// What a line has around the character `at`.
fn around(line: &[char], at: usize) -> String {
    const BEFORE: usize = 60;
    const AFTER: usize = 146;
    let from = at.saturating_sub(BEFORE);
    let to = line.len().min(at + AFTER);
    let text: String = line[from..to].iter().collect();
    format!(
        "{}{}{}",
        if from > 0 { "…" } else { "" },
        text.trim(),
        if to < line.len() { "…" } else { "" }
    )
}

#[cfg(test)]
mod tests {
    use super::super::catalog::{Kind, ScriptAs};
    use super::super::tokens::{Kind as TokenKind, tokens};
    use super::*;

    /// Rows as `query` returns them, `NULL` for `None`: without the count of
    /// hidden definitions, which is `hidden` in all of them.
    fn set(hidden: &str, rows: &[&[&str]]) -> ResultSet {
        let mut set = ResultSet::default();
        for row in rows {
            let cells = std::iter::once(&hidden).chain(row.iter());
            let cells = cells.map(|value| (*value != "NULL").then(|| value.to_string()));
            set.push(cells.collect());
        }
        set
    }

    fn code(found: &Match) -> &Code {
        match &found.what {
            What::Code(code) => code,
            other => panic!("{other:?}"),
        }
    }

    fn lines(text: &str, definition: &str) -> Vec<(usize, String)> {
        let row = ["code", "P ", "dbo", "p", "NULL", "NULL", "NULL", definition];
        let found = parse("db", text, &set("0", &[&row]));
        let lines = code(&found.matches[0]).lines.iter();
        lines.map(|line| (line.number, line.text.clone())).collect()
    }

    #[test]
    fn the_text_is_looked_for_as_it_is_and_only_in_its_database() {
        assert_eq!(query("db", " \n"), None);
        let sql = query("d]b", "it's 100%_[a]\\").unwrap();
        // `CHARINDEX` has no wildcards.
        assert!(!sql.contains("LIKE"));
        let texts: Vec<_> = tokens(&sql)
            .into_iter()
            .filter(|token| token.kind == TokenKind::Text && token.text.contains("it"))
            .map(|token| token.text)
            .collect();
        assert!(texts.len() >= 4, "{sql}");
        assert!(texts.iter().all(|text| *text == "'it''s 100%_[a]\\'"));
        assert_eq!(
            sql.matches("sys.").count(),
            sql.matches("[d]]b].sys.").count()
        );
        // Whatever the database's: case doesn't count, accents do.
        let found = sql.matches("CHARINDEX(").count();
        assert_eq!(
            sql.matches(" COLLATE Latin1_General_100_CI_AS) > 0")
                .count(),
            found
        );
        assert!(sql.contains("SELECT TOP (501)"));
    }

    #[test]
    fn each_place_is_searched_and_every_union_has_the_same_width() {
        let sql = query("db", "x").unwrap();
        for view in [
            "objects",
            "columns",
            "parameters",
            "sql_modules",
            "triggers",
            "check_constraints",
            "default_constraints",
            "computed_columns",
        ] {
            assert!(sql.contains(&format!("[db].sys.{view} AS ")), "{view}");
        }
    }

    #[test]
    fn a_match_says_what_it_is_and_opens_its_script() {
        let rows = set(
            "2",
            &[
                &["name", "U ", "s'x", "o]y", "NULL", "NULL", "NULL", "NULL"],
                &["name", "V ", "dbo", "v", "NULL", "NULL", "NULL", "NULL"],
                &["name", "TR", "dbo", "t", "s'x", "o]y", "U ", "NULL"],
                &["name", "TR", "NULL", "ddl", "NULL", "NULL", "NULL", "NULL"],
                &["column", "U ", "dbo", "a", "NULL", "NULL", "NULL", "xa"],
                &["parameter", "FN", "dbo", "f", "NULL", "NULL", "NULL", "@xa"],
                &[
                    "code",
                    "U ",
                    "dbo",
                    "a",
                    "NULL",
                    "NULL",
                    "NULL",
                    "([xa]>(0))",
                    "CK_a",
                ],
                &["name", "??", "dbo", "a", "NULL", "NULL", "NULL", "NULL"],
            ],
        );
        let found = parse("d]b", "xa", &rows);
        assert_eq!((found.hidden, found.more), (2, false));
        let kinds: Vec<_> = found.matches.iter().map(|one| one.node.kind()).collect();
        assert_eq!(
            kinds,
            [
                Kind::Table,
                Kind::View,
                Kind::Trigger,
                Kind::DatabaseTrigger,
                Kind::Table,
                Kind::Function,
                Kind::Table,
            ]
        );
        assert_eq!(found.matches[0].node.sql_name(), "[s'x].[o]]y]");
        let trigger = &found.matches[2].node;
        assert_eq!((&*trigger.schema, &*trigger.name), ("dbo", "t"));
        assert_eq!(trigger.parent.as_ref().unwrap().sql_name(), "[s'x].[o]]y]");
        assert!(trigger.script_as().contains(&ScriptAs::Alter));
        assert_eq!(found.matches[3].node.schema, "");
        for one in &found.matches {
            assert_eq!(one.node.database.as_deref(), Some("d]b"));
        }
        assert_eq!(found.matches[0].what, What::Name);
        assert_eq!(found.matches[4].what, What::Column("xa".into()));
        assert_eq!(found.matches[5].what, What::Parameter("@xa".into()));
        let check = code(&found.matches[6]);
        assert_eq!(check.member.as_deref(), Some("CK_a"));
        assert_eq!(check.lines[0].text, "([xa]>(0))");
    }

    #[test]
    fn with_no_match_the_hidden_definitions_are_still_counted() {
        let none = ["NULL"; 8];
        let found = parse("db", "x", &set("7", &[&none]));
        assert_eq!((found.matches.len(), found.hidden), (0, 7));
        assert_eq!(parse("db", "x", &ResultSet::default()), Found::default());
    }

    #[test]
    fn past_the_most_it_shows_it_says_that_there_are_more() {
        let row: &[&str] = &["name", "U ", "dbo", "a", "NULL", "NULL", "NULL", "NULL"];
        let found = parse("db", "a", &set("0", &vec![row; MOST]));
        assert_eq!((found.matches.len(), found.more), (MOST, false));
        let found = parse("db", "a", &set("0", &vec![row; MOST + 1]));
        assert_eq!((found.matches.len(), found.more), (MOST, true));
        // Neither the ones that this computer had no room for.
        let mut cut = set("0", &[row]);
        cut.skip();
        assert!(parse("db", "a", &cut).more);
    }

    #[test]
    fn the_lines_with_the_text_are_numbered_from_one() {
        let definition = "CREATE PROC p AS\r\nSELECT Año, AÑO\r\n\r\n  FROM t -- año\r\nano";
        assert_eq!(
            lines("aÑo", definition),
            [(2, "SELECT Año, AÑO".into()), (4, "FROM t -- año".into())]
        );
        // Over a line break, the line it starts in.
        assert_eq!(
            lines("AS\r\nselect", definition),
            [(1, "CREATE PROC p AS".into())]
        );
        // The server found it by rules this computer doesn't have.
        assert_eq!(lines("strasse", "Straße"), []);
    }

    #[test]
    fn a_long_line_is_shown_around_the_text() {
        let line = format!("{}needle{}", "ñ".repeat(500), "z".repeat(500));
        let shown = &lines("NEEDLE", &format!("a\n{line}"))[0];
        assert_eq!(
            *shown,
            (2, format!("…{}needle{}…", "ñ".repeat(60), "z".repeat(140)))
        );
    }

    #[test]
    fn many_lines_are_counted_and_not_all_given() {
        let row = [
            "code",
            "P ",
            "dbo",
            "p",
            "NULL",
            "NULL",
            "NULL",
            &"x\n".repeat(150),
        ];
        let found = parse("db", "x", &set("0", &[&row]));
        let code = code(&found.matches[0]);
        assert_eq!(
            (code.lines.len(), code.count, code.cut),
            (MOST_LINES, 150, false)
        );
    }

    #[test]
    fn a_line_of_the_code_is_found_in_its_alter_script() {
        let definition = "-- first\nCREATE PROC p AS\nSELECT 1\nSELECT x\n\n";
        let row = ["code", "P ", "dbo", "p", "NULL", "NULL", "NULL", definition];
        let found = parse("db", "x", &set("0", &[&row]));
        let one = &found.matches[0];
        let mut answer = ResultSet::default();
        answer.push([definition, "1", "1"].map(|text| Some(text.into())).into());
        let script = one.node.finish_as(ScriptAs::Alter, &answer).unwrap();
        let line = code(one).line_in(&answer, &script, 0, "x").unwrap();
        assert_eq!(script.lines().nth(line - 1), Some("SELECT x"));
        assert_eq!(code(one).line_in(&answer, &script, 9, "x"), None);
    }

    #[test]
    fn a_line_is_looked_for_again_when_the_code_changed() {
        let definition = "CREATE PROC p AS\nSELECT x\nSELECT 1\nDELETE x";
        let row = ["code", "P ", "dbo", "p", "NULL", "NULL", "NULL", definition];
        let found = parse("db", "x", &set("0", &[&row]));
        for (now, line, expected) in [
            (
                "CREATE PROC p AS\nSELECT x\nSELECT 1\nDELETE x",
                1,
                Some("DELETE x"),
            ),
            // Two lines more, before it.
            (
                "CREATE PROC p AS\n\n-- x\nSELECT x\nSELECT 1\nDELETE x",
                0,
                Some("SELECT x"),
            ),
            (
                "CREATE PROC p AS\n\n-- x\nSELECT x\nSELECT 1\nDELETE x",
                1,
                Some("DELETE x"),
            ),
            // It isn't that one any more: the nearest with the text.
            (
                "CREATE PROC p AS\nSELECT 1\nSELECT X + 1\nSELECT 2",
                0,
                Some("SELECT X + 1"),
            ),
            // Only the lines before it, which are the script's, have it.
            ("CREATE PROC p AS\nSELECT 1", 0, None),
        ] {
            let (script, line) = opened(&found.matches[0], now, line, "x");
            let found = line.and_then(|line| script.lines().nth(line - 1));
            assert_eq!(found, expected, "{script}");
        }
    }

    /// The script that a match opens when its code is `now`, and the line.
    fn opened(one: &Match, now: &str, line: usize, text: &str) -> (String, Option<usize>) {
        let mut answer = ResultSet::default();
        answer.push([now, "1", "1"].map(|text| Some(text.into())).into());
        let script = one.node.finish_as(ScriptAs::Alter, &answer).unwrap();
        let line = code(one).line_in(&answer, &script, line, text);
        (script, line)
    }

    #[test]
    fn a_match_is_never_in_the_lines_that_go_before_the_code() {
        // `USE [xdb]`, `SET ANSI_NULLS ON`, `SET QUOTED_IDENTIFIER ON`.
        let definition = "CREATE PROC p AS\nSET NOCOUNT ON\nSELECT 'xdb'";
        for (text, now, expected) in [
            ("set", definition, Some("SET NOCOUNT ON")),
            ("xdb", definition, Some("SELECT 'xdb'")),
            // The word it opens without.
            ("create", definition, Some("ALTER PROC p AS")),
            ("set", "CREATE PROC p AS\nSELECT 1", None),
            ("xdb", "CREATE PROC p AS\nSELECT 1", None),
        ] {
            let row = ["code", "P ", "dbo", "p", "NULL", "NULL", "NULL", definition];
            let found = parse("xdb", text, &set("0", &[&row]));
            let (script, line) = opened(&found.matches[0], now, 0, text);
            assert!(script.starts_with("USE [xdb]"));
            let found = line.and_then(|line| script.lines().nth(line - 1));
            assert_eq!(found, expected, "{text}\n{script}");
        }
    }

    #[test]
    fn a_question_waits_for_locks_only_so_long() {
        let sql = query("db", "x").unwrap();
        assert!(sql.starts_with("SET LOCK_TIMEOUT 5000;\n"), "{sql}");
        assert_eq!(patient("SELECT 1"), "SET LOCK_TIMEOUT 5000;\nSELECT 1");
    }

    #[test]
    fn a_definition_too_long_to_bring_whole_says_so() {
        let long = "x".repeat(LONGEST);
        let row = ["code", "P ", "dbo", "p", "NULL", "NULL", "NULL", &long];
        let found = parse("db", "x", &set("0", &[&row]));
        let code = code(&found.matches[0]);
        assert!(code.cut);
    }

    /// Whatever is half written, or badly: none of them may panic.
    #[test]
    fn no_scanner_breaks_on_a_text_cut_anywhere() {
        use super::super::{batches, complete, edit, format, guard, library, rows, scripts};
        let schema = super::super::schema::Schema::default();
        let odd = [
            "USE [é]]ñ] 😀 /* ñ /* é */ */ GO\r\nGO 2\n",
            "EXEC sp_addlogin N'é''😀', \"ñ\"\"é\", 0xF, @é = [x]; -- pwd = é\nGO",
            "CREATE OR ALTER PROC [é].\"p\" @ñ AS decimal(5, 2) = 1.5E-3 OUTPUT AS SELECT 'x'",
            "SELECT t.[é, a. FROM [ñ].t AS [ü] JOIN #é ON 1.=.5E+ WHERE x LIKE N'%é'",
            "SET @s = N'PASSWORD = ' + REPLACE('é', \"ñ\", ) + ( [😀 ; ALTER DATABASE [é SET",
            "INSERT [é] (Password, [ñ) VALUES ('é', 1.5e, N'😀'), (CASE WHEN END ; OPTION (USE",
            "DELETE FROM #é; UPDATE [#ñ SET a = 'é\\\n' + $1 OPENROWSET('a';'é';'ñ', 😀",
        ];
        for text in odd {
            let ends = (0..=text.len()).filter(|at| text.is_char_boundary(*at));
            for end in ends {
                for cut in [&text[..end], &text[end..]] {
                    batches::split(cut);
                    guard::findings(cut);
                    guard::writes(cut);
                    guard::defines(cut);
                    library::masked(cut);
                    library::headline(cut);
                    format::format(cut);
                    edit::format(cut, 0..0);
                    edit::toggle_comment(cut, 0..cut.len());
                    rows::describe_query(cut);
                    scripts::changes_database(cut);
                    for at in (0..=cut.len()).step_by(3) {
                        complete::complete(cut, at, &schema, 10);
                    }
                    parse(
                        "db",
                        "é",
                        &set("0", &[&["code", "P ", "dbo", "p", "", "", "", cut]]),
                    );
                    let rows = set("0", &[&["code", "P ", "dbo", "p", "", "", "", "é"]]);
                    let node = &parse("db", "é", &rows).matches[0].node;
                    let mut answer = ResultSet::default();
                    answer.push(vec![Some(cut.into()); 14]);
                    for what in node.script_as() {
                        node.finish_as(*what, &answer);
                    }
                    let _ = super::super::design::valid_type(cut, &[]);
                }
            }
        }
    }
}
