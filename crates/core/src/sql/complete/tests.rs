use super::*;
use crate::sql::schema::{Column, Kind, Link, Object, Schema};

fn object(kind: Kind, schema: &str, name: &str, columns: &str) -> Object {
    Object {
        kind,
        schema: schema.into(),
        name: name.into(),
        columns: columns
            .split(',')
            .filter(|c| !c.is_empty())
            .map(|name| Column {
                name: name.into(),
                kind: "int".into(),
                nullable: false,
                key: name == "id",
            })
            .collect(),
    }
}

fn link(from: &str, to: &str, columns: &[(&str, &str)]) -> Link {
    let table = |name: &str| ("dbo".to_owned(), name.to_owned());
    Link {
        name: format!("FK_{from}_{to}"),
        from: table(from),
        to: table(to),
        columns: columns
            .iter()
            .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
            .collect(),
    }
}

fn shop() -> Schema {
    Schema {
        objects: vec![
            object(Kind::Table, "dbo", "clientes", "id,nombre,Order"),
            object(Kind::Table, "dbo", "lineas", "orden,serie,cantidad"),
            object(Kind::ScalarFunction, "dbo", "iva", "@importe"),
            object(Kind::Procedure, "dbo", "cobrar", "@cliente,@total"),
            object(Kind::Table, "dbo", "ordenes", "id,serie,cliente_id,fecha"),
            object(Kind::Table, "dbo", "Order Details", "id,Unit Price"),
            object(Kind::TableFunction, "dbo", "recientes", "@dias,id,dia"),
            object(Kind::Table, "ventas", "facturas", "id,total"),
            object(Kind::Procedure, "ventas", "facturar", "@factura"),
            object(Kind::View, "ventas", "resumen", "mes,total"),
        ],
        links: vec![
            link("ordenes", "clientes", &[("cliente_id", "id")]),
            link("lineas", "ordenes", &[("orden", "id"), ("serie", "serie")]),
        ],
    }
}

fn at(marked: &str) -> (String, Completions) {
    let cursor = marked.find('|').unwrap();
    let script = marked.replacen('|', "", 1);
    let found = complete(&script, cursor, &shop(), 1000);
    (script, found)
}

fn inserts(marked: &str) -> Vec<String> {
    at(marked).1.items.into_iter().map(|i| i.insert).collect()
}

/// Without the language's own words.
fn names(marked: &str) -> Vec<String> {
    let own = |i: &Item| !matches!(i.kind, ItemKind::Keyword | ItemKind::Function);
    let items = at(marked).1.items.into_iter();
    items.filter(own).map(|i| i.insert).collect()
}

/// The script with the first item accepted.
fn accepted(marked: &str) -> String {
    let (mut script, found) = at(marked);
    script.replace_range(found.range, &found.items[0].insert);
    script
}

const TABLES: [&str; 6] = [
    "clientes",
    "lineas",
    "ordenes",
    "[Order Details]",
    "recientes",
    "ventas.facturas",
];

#[test]
fn of_two_names_that_differ_in_case_the_one_written_is_meant() {
    let schema = Schema {
        objects: vec![
            object(Kind::Table, "dbo", "Clientes", "Upper"),
            object(Kind::Table, "dbo", "clientes", "lower"),
            object(Kind::Table, "Ventas", "x", "Upper"),
            object(Kind::Table, "ventas", "x", "lower"),
            object(Kind::Table, "Sales", "orders", "Upper"),
            object(Kind::Table, "sales", "Orders", "lower"),
        ],
        links: Vec::new(),
    };
    let first = |marked: &str| {
        let cursor = marked.find('|').unwrap();
        let found = complete(&marked.replacen('|', "", 1), cursor, &schema, 1000);
        let columns = found
            .items
            .into_iter()
            .filter(|i| i.kind == ItemKind::Column);
        columns.map(|i| i.insert).collect::<Vec<_>>()
    };
    for (marked, column) in [
        ("SELECT c.| FROM Clientes c", "Upper"),
        ("SELECT c.| FROM clientes c", "lower"),
        ("SELECT c.| FROM dbo.[clientes] c", "lower"),
        ("SELECT c.| FROM ventas.x c", "lower"),
        ("SELECT c.| FROM Ventas.X c", "Upper"),
        // The schema first, and then the table.
        ("SELECT c.| FROM Sales.Orders c", "Upper"),
        ("SELECT c.| FROM sales.orders c", "lower"),
        ("SELECT a.| FROM Clientes A, clientes a", "lower"),
        ("SELECT A.| FROM Clientes A, clientes a", "Upper"),
        // Without an exact one, any case.
        ("SELECT c.| FROM CLIENTES c", "Upper"),
    ] {
        assert_eq!(first(marked), [column], "{marked}");
    }
    let tables = |marked: &str| {
        let cursor = marked.find('|').unwrap();
        let found = complete(&marked.replacen('|', "", 1), cursor, &schema, 1000);
        let tables = found
            .items
            .into_iter()
            .filter(|i| i.kind == ItemKind::Table);
        tables.count()
    };
    assert_eq!(tables("SELECT * FROM ventas.|"), 1);
    assert_eq!(tables("SELECT * FROM VENTAS.|"), 2);
}

#[test]
fn nothing_inside_text_comments_or_numbers() {
    for marked in [
        "SELECT 'cl|",
        "SELECT 'cl|' FROM clientes",
        "SELECT N'a''|",
        "-- cl|",
        "SELECT 1 -- cl|\nFROM clientes",
        "/* cl| */ SELECT 1",
        "/* a /* b */ cl|",
        "SELECT 12|",
        "SELECT 1.|",
        "SELECT 1.5|",
        "SELECT 0x1F|",
    ] {
        let (script, found) = at(marked);
        assert_eq!(found.items, [], "{marked}");
        let cursor = marked.find('|').unwrap().min(script.len());
        assert_eq!(found.range, cursor..cursor, "{marked}");
    }
    assert!(!inserts("SELECT 'a'|").is_empty());
    assert!(!inserts("/* a */ |").is_empty());
}

#[test]
fn the_word_being_typed_is_replaced_with_its_brackets() {
    for (marked, after) in [
        ("SELECT * FROM cli|", "SELECT * FROM clientes"),
        ("SELECT * FROM cli|xx y", "SELECT * FROM clientes y"),
        ("SELECT * FROM [Order De|", "SELECT * FROM [Order Details]"),
        (
            "SELECT * FROM [Order De|] o",
            "SELECT * FROM [Order Details] o",
        ),
        (
            "SELECT * FROM [Order De| o JOIN [x] ON 1 = 1",
            "SELECT * FROM [Order Details] o JOIN [x] ON 1 = 1",
        ),
        ("SELECT * FROM \"Order De|", "SELECT * FROM [Order Details]"),
        ("SELECT * FROM dbo.[cli|", "SELECT * FROM dbo.clientes"),
        ("SELECT 'ñ' FROM cli|", "SELECT 'ñ' FROM clientes"),
    ] {
        assert_eq!(accepted(marked), after, "{marked}");
    }
}

#[test]
fn an_open_bracket_only_takes_names() {
    assert_eq!(inserts("SELECT [no| FROM clientes"), ["nombre"]);
    assert_eq!(inserts("SELECT [sel|"), [""; 0]);
}

#[test]
fn a_table_is_expected() {
    for marked in [
        "SELECT * FROM |",
        "SELECT * FROM clientes c JOIN |",
        "SELECT * FROM clientes c, |",
        "SELECT * FROM clientes c CROSS APPLY |",
        "INSERT INTO |",
        "UPDATE |",
        "DELETE FROM |",
        "DELETE |",
        "TRUNCATE TABLE |",
        "DROP TABLE IF EXISTS |",
        "MERGE |",
        "MERGE clientes USING |",
        "CREATE TABLE x (a int REFERENCES |",
        "SELECT 1 WHERE EXISTS (SELECT 1 FROM |)",
    ] {
        let names = names(marked);
        assert_eq!(names[..6], TABLES, "{marked}");
        assert_eq!(names[6..], ["ventas.resumen", "dbo", "ventas"], "{marked}");
    }
    let (_, found) = at("SELECT * FROM |");
    let kinds: Vec<_> = found.items.iter().map(|i| i.kind).collect();
    use ItemKind::{Schema as S, Table as T, TableFunction as F, View as V};
    assert_eq!(kinds, [T, T, T, T, F, T, V, S, S]);
    assert_eq!(found.items[3].label, "Order Details");
    assert_eq!(found.items[3].detail, "dbo");
    assert!(inserts("DELETE |").contains(&"FROM".to_owned()));
    assert!(!names("SELECT 1 WHERE 1 IS DISTINCT FROM |").is_empty());
    assert!(!names("SELECT 1 WHERE 1 IS DISTINCT FROM |").contains(&"clientes".into()));
    assert!(names("CREATE TABLE |").is_empty());
}

#[test]
fn a_schema_gives_only_what_it_holds() {
    assert_eq!(names("SELECT * FROM ventas.|"), ["facturas", "resumen"]);
    assert_eq!(names("SELECT * FROM [Ventas].res|"), ["resumen"]);
    assert_eq!(names("EXEC ventas.|"), ["facturar"]);
    assert_eq!(names("SELECT dbo.|"), ["iva"]);
    assert!(inserts("SELECT * FROM nada.|").is_empty());
    assert!(inserts("SELECT * FROM otra.dbo.|").is_empty());
}

#[test]
fn ctes_are_tables_of_their_statement() {
    let marked = "WITH a AS (SELECT id FROM clientes), [b c] (x, y) AS (SELECT 1, 2) \
                      SELECT * FROM |";
    assert_eq!(names(marked)[..3], ["a", "[b c]", "clientes"]);
    assert!(!names(&marked.replace('|', "a; SELECT * FROM |")).contains(&"a".into()));
    let with = |rest: &str| {
        names(&format!(
            "WITH a AS (SELECT c.id, nombre AS quien, total = 1, COUNT(*), * \
                 FROM clientes c), b (x, y) AS (SELECT 1, 2) {rest}"
        ))
    };
    assert_eq!(with("SELECT a.| FROM a"), ["id", "quien", "total"]);
    assert_eq!(with("SELECT z.| FROM b AS z"), ["x", "y"]);
    // A CTE's own query doesn't see the one that uses it.
    assert_eq!(
        names("WITH a AS (SELECT nom| FROM clientes) SELECT * FROM a, ordenes"),
        ["nombre"]
    );
    assert_eq!(
        names("SELECT d.| FROM (SELECT id, fecha dia FROM ordenes) d"),
        ["id", "dia"]
    );
}

#[test]
fn procedures_and_their_parameters() {
    for marked in ["EXEC |", "EXECUTE |", "DECLARE @r int; EXEC @r = |"] {
        assert_eq!(
            names(marked),
            ["cobrar", "ventas.facturar", "dbo", "ventas"],
            "{marked}"
        );
    }
    assert_eq!(names("EXEC cobrar |"), ["@cliente", "@total"]);
    assert_eq!(names("EXEC cobrar @to|"), ["@total"]);
    assert_eq!(names("EXEC dbo.cobrar @cliente = 1, |"), ["@total"]);
    assert_eq!(
        names("DECLARE @x int; EXEC @x = cobrar @total = 1, @|"),
        ["@cliente", "@x"]
    );
    assert_eq!(names("DECLARE @x int; EXEC cobrar @cliente = @|"), ["@x"]);
    assert_eq!(inserts("EXEC cobrar\nSELE|")[0], "SELECT");
    assert_eq!(at("EXEC cobrar |").1.items[0].kind, ItemKind::Variable);
}

#[test]
fn a_dot_gives_the_objects_columns() {
    let ordenes = ["id", "serie", "cliente_id", "fecha"];
    for marked in [
        "SELECT o.| FROM dbo.ordenes AS o",
        "SELECT o.| FROM ordenes o WHERE 1 = 1",
        "SELECT [o].| FROM [dbo].[ordenes] [o]",
        "SELECT ordenes.| FROM ordenes",
        "SELECT dbo.ordenes.| FROM ordenes",
        "SELECT * FROM clientes c JOIN ordenes O ON c.id = o.|",
        "UPDATE o SET o.| FROM ordenes o",
        "DELETE o FROM ordenes o WHERE o.|",
        "SELECT * FROM clientes c, ordenes o WITH (NOLOCK) WHERE o.|",
        "MERGE ordenes AS o USING clientes c ON o.|",
        "SELECT * FROM ordenes o WHERE EXISTS (SELECT 1 FROM clientes WHERE o.|)",
        "SELECT * FROM (SELECT o.| FROM ordenes o) x",
    ] {
        assert_eq!(names(marked), ordenes, "{marked}");
    }
    assert_eq!(
        names("SELECT d.uni| FROM [Order Details] d"),
        ["[Unit Price]"]
    );
    assert_eq!(names("SELECT c.o| FROM clientes c")[0], "[Order]");
    assert_eq!(names("SELECT r.| FROM recientes(3) r"), ["id", "dia"]);
    let column = &at("SELECT c.| FROM clientes c").1.items[0];
    assert_eq!(
        (column.kind, column.detail.as_str()),
        (ItemKind::Column, "int")
    );
    for marked in [
        "SELECT x.| FROM ordenes o",
        "SELECT o.| FROM ordenes o2\nGO\nSELECT 1 FROM ordenes o",
        "SELECT 1 FROM ordenes o; SELECT o.|",
        "SELECT 1 FROM ordenes o SELECT o.|",
        "SELECT otra.dbo.ordenes.|",
        "SELECT o.x.| FROM ordenes o",
    ] {
        assert!(inserts(marked).is_empty(), "{marked}");
    }
}

#[test]
fn a_triggers_inserted_and_deleted_are_its_table() {
    let body = "CREATE TRIGGER t ON dbo.clientes AFTER UPDATE AS\nBEGIN\n";
    assert_eq!(
        names(&format!("{body}SELECT i.| FROM inserted i\nEND")),
        ["id", "nombre", "[Order]"]
    );
    assert_eq!(
        names(&format!("{body}SELECT deleted.no| FROM deleted\nEND")),
        ["nombre"]
    );
    assert_eq!(names(&format!("{body}SELECT 1 FROM ins|"))[0], "inserted");
    assert!(inserts("SELECT i.| FROM inserted i").is_empty());
}

#[test]
fn a_join_offers_its_foreign_key_first() {
    for (marked, condition) in [
        (
            "SELECT * FROM clientes c JOIN ordenes o ON |",
            "o.cliente_id = c.id",
        ),
        (
            "SELECT * FROM ordenes o JOIN clientes AS c ON |",
            "o.cliente_id = c.id",
        ),
        (
            "SELECT * FROM ordenes JOIN clientes ON cli|",
            "ordenes.cliente_id = clientes.id",
        ),
        (
            "SELECT * FROM clientes c JOIN ordenes o ON o.cliente_id = c.id \
                 LEFT JOIN lineas l ON | WHERE 1 = 1",
            "l.orden = o.id AND l.serie = o.serie",
        ),
    ] {
        let (_, found) = at(marked);
        assert_eq!(found.items[0].insert, condition, "{marked}");
        assert!(found.items[0].detail.starts_with("FK_"));
    }
    assert!(!names("SELECT * FROM lineas l JOIN clientes c ON |")[0].contains('='));
}

#[test]
fn elsewhere_the_statements_columns_variables_and_words() {
    assert_eq!(
        names("SELECT | FROM clientes c JOIN ordenes o ON 1 = 1"),
        [
            "c.id",
            "nombre",
            "[Order]",
            "o.id",
            "serie",
            "cliente_id",
            "fecha",
            "dbo.iva"
        ]
    );
    assert_eq!(names("SELECT no| FROM clientes"), ["nombre"]);
    // Only the statement the cursor is in.
    for marked in [
        "SELECT * FROM clientes\nGO\nSELECT fec| FROM ordenes",
        "SELECT * FROM clientes; SELECT fec| FROM ordenes; SELECT 1 FROM clientes",
        "SELECT * FROM clientes SELECT fec| FROM ordenes UPDATE clientes SET id = 1",
        "INSERT INTO lineas (orden) SELECT fec| FROM ordenes",
        "UPDATE ordenes SET fec| = 1",
        "INSERT INTO ordenes (id, fec|",
        "ALTER TABLE ordenes DROP COLUMN fec|",
        "CREATE INDEX i ON ordenes (fec|",
    ] {
        assert_eq!(names(marked), ["fecha"], "{marked}");
    }
    assert_eq!(
        names("SELECT nombre FROM clientes UNION SELECT nom| FROM ordenes"),
        [""; 0]
    );
    // A subquery sees the outer query too.
    assert_eq!(
        names("SELECT 1 FROM clientes WHERE EXISTS (SELECT 1 FROM ordenes WHERE nom|)"),
        ["nombre"]
    );
    assert_eq!(
        names("DECLARE @uno int = 1, @dos nvarchar(10); SELECT @|"),
        ["@uno", "@dos"]
    );
    let two = &at("DECLARE @uno int = 1, @dos nvarchar(10); SELECT @d|")
        .1
        .items[0];
    assert_eq!(
        (two.kind, two.detail.as_str()),
        (ItemKind::Variable, "nvarchar(10)")
    );
    assert_eq!(
        names("CREATE PROCEDURE p @mes int = 3, @otro date AS SELECT @|"),
        ["@mes", "@otro"]
    );
    assert_eq!(names("DECLARE @uno int\nGO\nSELECT @|"), [""; 0]);
    assert_eq!(inserts("sel|")[0], "SELECT");
    assert_eq!(inserts("SELECT coal|")[0], "COALESCE");
    assert_eq!(at("SELECT coal|").1.items[0].kind, ItemKind::Function);
    assert_eq!(inserts("SELECT 1\nGO|")[0], "GO");
}

#[test]
fn a_prefix_goes_before_a_word_inside_and_that_before_the_rest() {
    let schema = Schema {
        objects: ["xord", "o_r_d", "misOrdenes", "sub_orden", "ORDENES", "ord"]
            .map(|name| object(Kind::Table, "dbo", name, ""))
            .into(),
        links: vec![],
    };
    let script = "SELECT * FROM ord";
    let found = complete(script, script.len(), &schema, 1000);
    let labels: Vec<_> = found.items.iter().map(|i| i.label.as_str()).collect();
    assert_eq!(
        labels,
        ["ord", "ORDENES", "misOrdenes", "sub_orden", "xord", "o_r_d"]
    );
    let few = complete(script, script.len(), &schema, 2);
    assert_eq!(few.items, found.items[..2]);
}

#[test]
fn no_cursor_panics() {
    let script = "SELECT 'ñ', [ñ], c.ñ -- ñ\nFROM clientes ñ JOIN ( \"€\r\nGO\nEXEC p @ñ = ";
    for cursor in 0..script.len() + 3 {
        let found = complete(script, cursor, &shop(), 10);
        assert!(script.get(found.range.clone()).is_some(), "{cursor}");
        if !script.is_char_boundary(cursor) {
            assert_eq!(found.items, [], "{cursor}");
        }
    }
    for script in [
        "",
        "(",
        ")",
        ".",
        "..",
        "WITH",
        "WITH a",
        "ON",
        "FROM (",
        "EXEC @a =",
    ] {
        complete(script, script.len(), &shop(), 10);
        complete(script, 0, &shop(), 10);
    }
}

#[test]
fn a_large_script_and_schema_stay_quick() {
    let columns = (0..20).map(|n| format!("col{n}")).collect::<Vec<_>>();
    let columns = columns.join(",");
    let objects = (0..5000)
        .map(|n| object(Kind::Table, "dbo", &format!("tabla_{n:04}"), &columns))
        .collect();
    let schema = Schema {
        objects,
        links: vec![],
    };
    let line = "SELECT a.col1, a.col2 FROM dbo.tabla_0001 a WHERE a.col3 = 'x' -- nota\n";
    let script = format!("{}SELECT tab", line.repeat(5000));
    let started = std::time::Instant::now();
    for ending in [
        " FROM tab",
        " FROM tabla_4999 t WHERE col",
        " FROM tabla_4999 t WHERE t.",
    ] {
        let script = format!("{script}{ending}");
        let found = complete(&script, script.len(), &schema, 50);
        assert!((20..=50).contains(&found.items.len()), "{ending}");
    }
    // Milliseconds in release; loose, for a busy debug run.
    assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
}

#[test]
fn where_an_alias_can_go_only_what_follows_is_offered() {
    for (marked, expected) in [
        ("SELECT * FROM clientes c|", &[][..]),
        ("SELECT * FROM clientes cl|", &[]),
        ("SELECT * FROM clientes AS cr|", &[]),
        ("SELECT * FROM clientes AS |", &[]),
        ("SELECT * FROM clientes cr|", &["CROSS JOIN", "CROSS APPLY"]),
        ("SELECT * FROM clientes c wh|", &["WHERE"]),
        ("SELECT * FROM clientes [wh|", &[]),
        (
            "SELECT * FROM (SELECT 1 a) in|",
            &["INNER JOIN", "INTERSECT"],
        ),
        ("SELECT * FROM recientes(3) wi|", &["WITH"]),
        ("SELECT * FROM clientes c JOIN ordenes o|", &[]),
        ("SELECT * FROM clientes c JOIN ordenes on|", &["ON"]),
        ("SELECT id n|", &[]),
        ("SELECT id ne|", &[]),
        ("SELECT id AS ne|", &[]),
        ("SELECT * fr|", &["FROM"]),
        ("SELECT COUNT(*) fr|", &["FROM"]),
        ("SELECT CASE WHEN 1 = 1 th|", &["THEN"]),
        ("SELECT CASE id WHEN 1 THEN 2 el|", &["ELSE"]),
        ("SELECT id FROM clientes ORDER BY id de|", &["DESC"]),
        ("SELECT id FROM clientes ORDER BY id DESC of|", &["OFFSET"]),
        (
            "SELECT id FROM clientes WHERE id = 1 or|",
            &["OR", "ORDER BY"],
        ),
        (
            "SELECT id FROM clientes WHERE id is|",
            &["IS NULL", "IS NOT NULL"],
        ),
        ("SELECT id FROM clientes GROUP BY id ha|", &["HAVING"]),
        (
            "SELECT ROW_NUMBER() OVER (PARTITION BY id or|",
            &["ORDER BY"],
        ),
        ("UPDATE clientes se|", &["SET"]),
        ("UPDATE clientes SET id = 1 wh|", &["WHERE"]),
        ("INSERT INTO clientes va|", &["VALUES"]),
        ("INSERT INTO clientes (id) se|", &["SELECT"]),
        ("DELETE clientes wh|", &["WHERE"]),
        ("MERGE clientes us|", &["USING"]),
    ] {
        assert_eq!(inserts(marked), expected, "{marked}");
    }
    assert!(inserts("SELECT * FROM clientes |").contains(&"WHERE".into()));
}

#[test]
fn a_value_is_still_offered_where_one_goes() {
    for (marked, first) in [
        ("SELECT nom| FROM clientes", "nombre"),
        ("SELECT TOP 10 nom| FROM clientes", "nombre"),
        ("SELECT TOP (10) nom| FROM clientes", "nombre"),
        ("SELECT DISTINCT nom| FROM clientes", "nombre"),
        ("SELECT id, nom| FROM clientes", "nombre"),
        ("SELECT id * can| FROM lineas", "cantidad"),
        ("SELECT * FROM clientes WHERE nom|", "nombre"),
        ("SELECT CASE WHEN nom| FROM clientes", "nombre"),
        ("UPDATE clientes SET nom|", "nombre"),
        ("DECLARE @a nvar|", "NVARCHAR"),
        ("SELECT CAST(1 AS nvar|", "NVARCHAR"),
        ("SELECT id FROM clientes ORDER BY nom|", "nombre"),
        ("CREATE VIEW v AS sel|", "SELECT"),
    ] {
        assert_eq!(inserts(marked).first().unwrap(), first, "{marked}");
    }
}

#[test]
fn a_new_line_can_start_a_statement() {
    let first = |marked: &str| inserts(marked).first().cloned();
    assert_eq!(first("SELECT * FROM clientes\nsel|").unwrap(), "SELECT");
    assert_eq!(first("SELECT id\nfr|").unwrap(), "FROM");
    assert_eq!(
        first("SELECT id FROM clientes\nWHERE id = 1\n  upd|").unwrap(),
        "UPDATE"
    );
    assert_eq!(first("SELECT * FROM clientes sel|"), None);
    // Still no function, nor from one letter.
    assert_eq!(first("SELECT * FROM clientes\nc|"), None);
    assert_eq!(first("SELECT * FROM clientes\ncoal|"), None);
}

#[test]
fn a_word_already_whole_is_told() {
    let whole = |marked: &str| {
        let (script, found) = at(marked);
        is_whole(&script[found.range.clone()], &found)
    };
    for marked in [
        "SELECT * from|",
        "SELECT * FROM Clientes|",
        "SELECT * FROM facturas|",
        "SELECT * FROM [Order Details|]",
        "SELECT o.id FROM clientes c JOIN ordenes o ON 1 = 1 ORDER BY id|",
        "BEGIN TRAN|",
        "SELECT Order|",
        "SELECT 1|",
        "SELECT * FROM nada|",
    ] {
        assert!(whole(marked), "{marked}");
    }
    for marked in [
        "SELECT * FROM cli|",
        "sel|",
        "SELECT * FROM |",
        "SELECT * FROM [cli|",
    ] {
        assert!(!whole(marked), "{marked}");
    }
}
