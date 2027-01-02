use super::Part::*;
use super::*;

fn script(sql: &str) -> Script {
    let mut script = Script::default();
    script.set(sql.to_owned());
    script
}

fn parts(sql: &str) -> Vec<(&str, Part)> {
    let found = script(sql).parts(0..sql.len());
    found
        .into_iter()
        .map(|(range, part)| (&sql[range], part))
        .collect()
}

/// Every one of `words`, in `sql`, is a `part`.
fn all(sql: &str, part: Part, words: &[&str]) {
    let found = parts(sql);
    for word in words {
        assert!(found.contains(&(word, part)), "{word} in {sql}: {found:?}");
    }
}

#[test]
fn a_query_has_its_parts() {
    assert_eq!(
        parts("SELECT c.Nombre, SUM(f.Saldo) AS Total\nFROM dbo.Clientes c ON c.Id = 5 -- x"),
        [
            ("SELECT", Keyword),
            ("c.Nombre", Name),
            (",", Operator),
            ("SUM", Function),
            ("(", Operator),
            ("f.Saldo", Name),
            (")", Operator),
            ("AS", Operator),
            ("Total", Name),
            ("FROM", Keyword),
            ("dbo.Clientes", Name),
            ("c", Name),
            ("ON", Keyword),
            ("c.Id", Name),
            ("=", Operator),
            ("5", Number),
            ("-- x", Comment),
        ]
    );
}

#[test]
fn a_type_with_its_length_is_a_keyword_though_a_function_has_its_name() {
    all(
        "DECLARE @a CHAR(10), @b varchar(5)",
        Keyword,
        &["CHAR", "varchar"],
    );
    all(
        "SELECT STR(1), LEFT(a, 1), SUM(b)",
        Function,
        &["STR", "LEFT", "SUM"],
    );
}

#[test]
fn comments_nest_and_end_with_their_line() {
    assert_eq!(
        parts("/* a /* b */ 'c' */ SELECT -- d 'e\nFROM"),
        [
            ("/* a /* b */ 'c' */", Comment),
            ("SELECT", Keyword),
            ("-- d 'e", Comment),
            ("FROM", Keyword),
        ]
    );
    assert_eq!(parts("/* open\nSELECT 1"), [("/* open\nSELECT 1", Comment)]);
}

#[test]
fn texts_keep_their_quotes_and_their_n() {
    assert_eq!(parts("N'it''s'"), [("N'it''s'", Text)]);
    assert_eq!(parts("'-- no'"), [("'-- no'", Text)]);
    assert_eq!(parts("N 'a'"), [("N", Name), ("'a'", Text)]);
    assert_eq!(parts("'open"), [("'open", Text)]);
}

#[test]
fn names_are_bare_dotted_or_between_quotes() {
    for name in [
        "Clientes",
        "[dbo].[Order Details]",
        "[a]]b]",
        "\"Order Details\"",
        "ventas..Clientes",
        "c.[Id]",
        "@total",
        "@@ROWCOUNT",
        "#temp",
        "##todos",
        // The two that are words of the language, as names.
        "f.Date",
        "[select]",
        "ñandú",
    ] {
        assert_eq!(parts(name), [(name, Name)], "{name}");
    }
    assert_eq!(parts("NULL"), [("NULL", Name)]);
}

#[test]
fn numbers_keep_their_decimals_and_exponents() {
    for number in [
        "1250", "12.50", ".5", "1.", "1.5e-3", "2E+10", "0xFF", "$5.00",
    ] {
        assert_eq!(parts(number), [(number, Number)], "{number}");
    }
    assert_eq!(
        parts("1-2"),
        [("1", Number), ("-", Operator), ("2", Number)]
    );
    assert_eq!(
        parts("c1.a1-1"),
        [("c1.a1", Name), ("-", Operator), ("1", Number)]
    );
}

#[test]
fn what_the_kits_grammar_missed_is_told() {
    let sql = "DECLARE @a int = 1; IF @a > 0 EXEC p; SELECT CAST(a AS varchar(20)), \
               ROW_NUMBER() OVER (PARTITION BY b ORDER BY c) FROM t JOIN u ON t.x = u.x";
    all(
        sql,
        Keyword,
        &[
            "DECLARE", "int", "IF", "EXEC", "CAST", "varchar", "OVER", "ON",
        ],
    );
    let calls = "SELECT GETDATE(), ISNULL(a, 0), DATEADD(day, 1, b), ROUND(a, 2), LEFT(c, 3), dbo.Saldo(1), TRY_CONVERT(int, d)";
    all(
        calls,
        Function,
        &[
            "GETDATE",
            "ISNULL",
            "DATEADD",
            "ROUND",
            "LEFT",
            "Saldo",
            "TRY_CONVERT",
        ],
    );
}

#[test]
fn what_it_told_right_stays_as_it_was() {
    all(
        "a AND b OR NOT c LIKE d IS e IN f BETWEEN g EXISTS h HAVING i AS j <> k",
        Operator,
        &[
            "AND", "OR", "NOT", "LIKE", "IS", "IN", "BETWEEN", "EXISTS", "HAVING", "AS", "<>",
        ],
    );
    all(
        "SELECT a UNION ALL SELECT TOP 3 b GROUP BY CASE WHEN 1 THEN 2 ELSE 3 END",
        Keyword,
        &[
            "SELECT", "UNION", "ALL", "TOP", "GROUP", "BY", "CASE", "WHEN", "THEN", "ELSE", "END",
        ],
    );
}

#[test]
fn a_function_is_one_only_before_its_parenthesis() {
    assert_eq!(parts("sum"), [("sum", Name)]);
    assert_eq!(parts("CURRENT_TIMESTAMP"), [("CURRENT_TIMESTAMP", Keyword)]);
    all("SELECT sum /* x */ (a)", Function, &["sum"]);
    all("FROM a LEFT JOIN b", Keyword, &["LEFT", "JOIN"]);
    all("VALUES (1), (2)", Keyword, &["VALUES"]);
    // Names that have a list after them.
    for sql in [
        "INSERT INTO dbo.Log (a) VALUES (1)",
        "INSERT Log (a) SELECT 1",
        "CREATE TABLE Log (a int)",
        "CREATE INDEX i ON dbo.Log (a)",
        "WITH Log (a) AS (SELECT 1) SELECT 1",
        "SELECT 1 FROM (VALUES (1)) AS Log (a)",
        "b int REFERENCES Log (a)",
    ] {
        let found = parts(sql);
        let log = found.iter().find(|(text, _)| text.ends_with("Log"));
        assert_eq!(log.map(|found| found.1), Some(Name), "{sql}");
    }
    all("SELECT 1 FROM a JOIN b ON Log(a.x) = 1", Function, &["Log"]);
    all(
        "CREATE TABLE t (a int, b AS UPPER(c))",
        Function,
        &["UPPER"],
    );
}

#[test]
fn go_is_a_keyword_and_not_a_name_with_its_letters() {
    assert_eq!(
        parts("GO\nGO 5\ngoal"),
        [
            ("GO", Keyword),
            ("GO", Keyword),
            ("5", Number),
            ("goal", Name)
        ]
    );
}

#[test]
fn a_range_has_only_what_it_holds_even_halved() {
    let sql = "SELECT /* a\nb\nc */ nombre";
    let second = sql.find('b').unwrap();
    let found = script(sql).parts(second..second + 2);
    assert_eq!(found, [(second..second + 2, Comment)]);
    // The name is told by what comes before the range.
    let sql = "INSERT INTO Log (a)";
    assert_eq!(script(sql).parts(12..19)[0], (12..15, Name));
}

/// What typing anywhere leaves is what opening the result would.
#[test]
fn a_change_reads_as_the_whole_script_does() {
    let start =
        "SELECT 'a''b', [c] /* d /* e */ */ FROM f.g -- h\nWHERE ñ = N'i' AND 1.5e-3 > j\nGO\n";
    let mut script = script(start);
    let mut text = start.to_owned();
    let pieces = [
        "'", "-", "/", "*", "[", "]", "\n", "a", "1", ".", "ñ", " ", "/*", "*/", "''", "e-",
    ];
    let mut seed = 7usize;
    let mut next = |most: usize| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345) & 0x7fff_ffff;
        (seed >> 8) % most
    };
    let whole = |mut at: usize, text: &str| {
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        at
    };
    for step in 0..3000 {
        let from = whole(next(text.len() + 1), &text);
        let to = whole((from + next(4)).min(text.len()), &text).max(from);
        let put = if step % 3 == 0 {
            ""
        } else {
            pieces[next(pieces.len())]
        };
        text.replace_range(from..to, put);
        if text.len() < 20 {
            text.push_str(start);
        }
        script.set(text.clone());
        let mut fresh = Script::default();
        fresh.set(text.clone());
        let all = 0..text.len();
        assert_eq!(script.parts(all.clone()), fresh.parts(all), "{text}");
    }
    assert!(!script.parts(0..text.len()).is_empty());
}
