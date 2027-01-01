//! Looking for the real values of the changed columns in what stays as it is,
//! before the new database exists: copying them is what would leak them.

use super::{BINARY, Batch, DataType, Filled, List, Phase, Problem, Script, Trouble, Way, shapes};
use crate::sql::dump::structure::Piece;
use crate::sql::literal;
use crate::sql::tokens::{Kind, tokens};

/// Who looks for a name finds it with other capitals and accents.
const LOOSE: &str = "COLLATE Latin1_General_100_CI_AI";
/// With more rows than these, what is inside the texts is looked for in a
/// sample of as many.
const MOST_ROWS: u64 = 1_000_000;
/// The characters looked at of each text: with a space at each side, as many
/// as `osdy_anon.n` has.
const START: u32 = 398;
/// Shorter, a number is anybody's.
const SHORTEST: u32 = 6;
/// The same, inside a text.
const SHORTEST_INSIDE: u32 = 8;
/// The literals compared in one batch.
const MOST_LITERALS: usize = 500;

impl Script<'_> {
    pub(super) fn real_values(&self) -> Vec<Batch> {
        let mut batches = self.known();
        for table in &self.tables {
            batches.extend(self.whole_and_emails(table));
            batches.extend(self.names_inside(table));
            batches.extend(self.numbers_inside(table));
        }
        batches.extend(self.in_code());
        batches
    }

    fn uses(&self, lists: &[List]) -> bool {
        let mut listed = self.tables.iter().flat_map(Filled::listed);
        listed.any(|(_, _, list)| lists.contains(&list))
    }

    /// The real values, to be looked for: whole, as pairs of words of a name,
    /// and the digits alone.
    fn known(&self) -> Vec<Batch> {
        let batch = |sql: String| Batch {
            database: self.names.temporary.clone(),
            ..self.batch(Phase::Search, "Real values to look for", sql)
        };
        let mut batches = vec![batch(format!(
            "CREATE TABLE osdy_anon.real (v nvarchar(400) {LOOSE} NOT NULL PRIMARY KEY);
CREATE TABLE osdy_anon.digits (v varchar(64) {BINARY} NOT NULL PRIMARY KEY, size int NOT NULL);
CREATE TABLE osdy_anon.pair (
    a nvarchar(100) {LOOSE} NOT NULL, b nvarchar(100) {LOOSE} NOT NULL, PRIMARY KEY (a, b));"
        ))];
        let (mut whole, mut digits) = (Vec::new(), Vec::new());
        for list in [List::Phone, List::Number] {
            if !self.uses(&[list]) {
                continue;
            }
            let name = list.table();
            for column in ["original", "canon"] {
                whole.push(format!(
                    "SELECT CONVERT(nvarchar(400), {column}) {LOOSE} AS v FROM osdy_anon.{name} \
                     WHERE how <> 2 AND LEN({column}) >= {SHORTEST}"
                ));
            }
            digits.push(format!(
                "SELECT canon, LEN(canon) FROM osdy_anon.{name} \
                 WHERE LEN(canon) >= {SHORTEST_INSIDE} AND canon NOT LIKE '%[^0-9]%'"
            ));
        }
        for list in [List::Email, List::Name, List::Company, List::Address] {
            if self.uses(&[list]) {
                whole.push(format!(
                    "SELECT original {LOOSE} FROM osdy_anon.{}",
                    list.table()
                ));
            }
        }
        if !whole.is_empty() {
            let whole = whole.join("\nUNION\n");
            batches.push(batch(format!("INSERT INTO osdy_anon.real (v)\n{whole};")));
        }
        if !digits.is_empty() {
            let digits = digits.join("\nUNION\n");
            batches.push(batch(format!(
                "INSERT INTO osdy_anon.digits (v, size)\n{digits};"
            )));
        }
        if self.uses(&[List::Name]) {
            let names = format!(
                "SELECT ROW_NUMBER() OVER (ORDER BY original) AS id, 0 AS c, \
                 LEFT(original, {START}) AS t FROM {}",
                self.temporary(List::Name.table())
            );
            batches.push(batch(self.add_pairs(&names)));
        }
        // Who is in two columns is written as one in a text.
        for table in &self.tables {
            let of = |wanted| table.listed().filter(move |(_, _, list)| *list == wanted);
            for (_, given, _) in of(List::Given) {
                for (_, surname, _) in of(List::Surname) {
                    let names = format!(
                        "SELECT ROW_NUMBER() OVER (ORDER BY (SELECT 1)) AS id, 0 AS c, \
                         LEFT({} + N' ' + {}, {START}) AS t FROM {} AS s",
                        given.key("s"),
                        surname.key("s"),
                        table.of.qualified()
                    );
                    batches.push(Batch {
                        database: self.names.source.clone(),
                        place: table.of.qualified(),
                        ..batch(self.add_pairs(&names))
                    });
                }
            }
        }
        batches
    }

    fn add_pairs(&self, texts: &str) -> String {
        let pair = self.temporary("pair");
        format!(
            "INSERT INTO {pair} (a, b)
SELECT DISTINCT w.a, w.b
FROM ({}) AS w
WHERE NOT EXISTS (SELECT 1 FROM {pair} AS p WHERE p.a = w.a AND p.b = w.b);",
            self.pairs(texts)
        )
    }

    /// Each two words in a row, of three letters or more, of `texts`: rows of
    /// `id`, `c` and `t`.
    fn pairs(&self, texts: &str) -> String {
        let marks = [
            "N','",
            "N'.'",
            "N';'",
            "N':'",
            "N'('",
            "N')'",
            "N'\"'",
            "N'/'",
            "NCHAR(9)",
            "NCHAR(10)",
            "NCHAR(13)",
        ];
        let clean = marks.iter().fold(format!("x.t {BINARY}"), |text, mark| {
            format!("REPLACE({text}, {mark}, N' ')")
        });
        // `ABS`: the server may cut a word before it throws away the places that
        // don't start one, and a length under 0 is an error.
        format!(
            "SELECT p.id, p.c, p.a, p.b
FROM (SELECT w.id, w.c, w.word AS a, LEAD(w.word) OVER (PARTITION BY w.id, w.c ORDER BY w.i) AS b
      FROM (SELECT t.id, t.c, n.i,
                   LEFT(SUBSTRING(t.t, n.i + 1, ABS(CHARINDEX(N' ', t.t, n.i + 1) - n.i - 1)), 100) {LOOSE} AS word
            FROM (SELECT x.id, x.c, N' ' + {clean} + N' ' AS t
                  FROM ({texts}) AS x) AS t
            JOIN {} AS n ON n.i < DATALENGTH(t.t) / 2
            WHERE SUBSTRING(t.t, n.i, 1) = N' ' AND SUBSTRING(t.t, n.i + 1, 1) <> N' ') AS w) AS p
WHERE LEN(p.a) >= 3 AND LEN(p.b) >= 3",
            self.temporary("n")
        )
    }

    /// In all the rows: a cell that is a real value, and what looks like an
    /// email.
    fn whole_and_emails(&self, table: &Filled) -> Option<Batch> {
        let place = table.of.qualified();
        let (mut asked, mut from) = (Vec::new(), format!("{place} AS s"));
        let kept = table.ways.iter().enumerate();
        for (at, way) in kept.filter(|(_, way)| is_searched(way)) {
            from.push_str(&format!(
                "\nLEFT JOIN {} AS r{at} ON r{at}.v = CONVERT(nvarchar(400), {}) {LOOSE}",
                self.temporary("real"),
                way.column("s")
            ));
            asked.push((
                table.problem(Trouble::RealValue, way),
                format!("COUNT_BIG(r{at}.v)"),
            ));
            if way.is_text() {
                asked.push((
                    table.problem(Trouble::EmailInside, way),
                    format!(
                        "COUNT_BIG(CASE WHEN {} LIKE N'%_@_%._%' THEN 1 END)",
                        way.column("s")
                    ),
                ));
            }
        }
        let purpose = "Real values in what stays as it is";
        (!asked.is_empty()).then(|| self.counting(Phase::Search, purpose, place, asked, &from))
    }

    fn names_inside(&self, table: &Filled) -> Option<Batch> {
        if !self.uses(&[List::Name, List::Given]) {
            return None;
        }
        // `Ana Paz`.
        let (ways, texts) = texts(table, 7, "x.t LIKE N'%_ _%'")?;
        let from = format!(
            "({}) AS w\nJOIN {} AS r ON r.a = w.a AND r.b = w.b",
            self.pairs(&texts),
            self.temporary("pair")
        );
        Some(self.inside(table, Trouble::NameInside, &ways, &from))
    }

    /// In the digits of a text without what goes between them. Any place they
    /// start at counts: what is before may be the code of a country, or a zero.
    fn numbers_inside(&self, table: &Filled) -> Option<Batch> {
        if !self.uses(&[List::Phone, List::Number]) {
            return None;
        }
        let (ways, texts) = texts(table, SHORTEST_INSIDE, "x.t LIKE N'%[0-9]%'")?;
        let clean = ["-", " ", ".", "(", ")"]
            .iter()
            .fold(format!("x.t {BINARY}"), |text, mark| {
                format!("REPLACE({text}, N'{mark}', N'')")
            });
        let run = "[0-9]".repeat(SHORTEST_INSIDE as usize);
        let digits = self.temporary("digits");
        let from = format!(
            "(SELECT x.id, x.c, {clean} AS t FROM ({texts}) AS x) AS w
JOIN {} AS n ON n.i <= LEN(w.t) AND SUBSTRING(w.t, n.i, {SHORTEST_INSIDE}) LIKE N'{run}'
CROSS JOIN (SELECT DISTINCT size FROM {digits}) AS z
JOIN {digits} AS r ON r.v = CONVERT(varchar(64), SUBSTRING(w.t, n.i, z.size)) {BINARY}",
            self.temporary("n")
        );
        Some(self.inside(table, Trouble::NumberInside, &ways, &from))
    }

    /// The rows of `w` of each column, by its place in `ways`.
    fn inside(&self, table: &Filled, trouble: Trouble, ways: &[&Way], from: &str) -> Batch {
        let asked = ways.iter().enumerate().map(|(at, way)| {
            let count = format!("COUNT_BIG(DISTINCT CASE WHEN w.c = {at} THEN w.id END)");
            (table.problem(trouble, way), count)
        });
        self.counting(
            Phase::Search,
            "Real values inside the texts that stay",
            table.of.qualified(),
            asked.collect(),
            from,
        )
    }

    /// The literals of modules, defaults, checks, filters and computed columns,
    /// which are copied as they are.
    fn in_code(&self) -> Vec<Batch> {
        let structure = self.source.structure;
        let mut code = Vec::new();
        for table in &structure.tables {
            let checks = table.checks.iter().flat_map(|check| &check.create);
            let all = table.create.iter().chain(&table.keys).chain(checks);
            code.push((table.qualified(), all.collect::<Vec<_>>()));
        }
        let first = structure.first.iter().filter_map(|piece| match piece {
            Piece::Object(object) => Some(object),
            Piece::Table(_) => None,
        });
        for object in first.chain(&structure.last) {
            code.push((object.name.clone(), object.batches.iter().collect()));
        }
        let mut batches = Vec::new();
        let (mut asked, mut values) = (Vec::new(), Vec::new());
        let mut flush = |asked: &mut Vec<_>, values: &mut Vec<String>| {
            if asked.is_empty() {
                return;
            }
            let from = format!(
                "(VALUES {}) AS x (c, v)\nJOIN {} AS r ON r.v = x.v {LOOSE}",
                values.join(",\n        "),
                self.temporary("real")
            );
            let purpose = "Real values written in the code";
            let asked = std::mem::take(asked);
            values.clear();
            batches.push(self.counting(Phase::Search, purpose, String::new(), asked, &from));
        };
        for (place, texts) in code {
            let own: Vec<_> = texts.into_iter().flat_map(|sql| literals(sql)).collect();
            if own.is_empty() {
                continue;
            }
            let at = asked.len();
            values.extend(own.iter().map(|text| format!("({at}, {})", literal(text))));
            let problem = Problem {
                trouble: Trouble::InCode,
                place,
                columns: Vec::new(),
            };
            let count = format!("COUNT_BIG(CASE WHEN x.c = {at} THEN 1 END)");
            asked.push((problem, count));
            if values.len() >= MOST_LITERALS {
                flush(&mut asked, &mut values);
            }
        }
        flush(&mut asked, &mut values);
        batches
    }
}

/// Whether someone's value can be in a column that stays as it is. What is
/// computed comes from the others.
fn is_searched(way: &Way) -> bool {
    let holds = match way.data {
        DataType::Text(_) => true,
        DataType::Integer(max) => max >= shapes::SHORTEST_PHONE,
        DataType::Decimal { precision, scale } => precision >= 7 && scale == 0,
        _ => false,
    };
    holds && !way.changed() && !way.of.is_servers()
}

/// The texts of the columns that stay and have room for `shortest`, with the
/// query that gives each with its row and its place among them.
fn texts<'a>(table: &'a Filled, shortest: u32, like: &str) -> Option<(Vec<&'a Way<'a>>, String)> {
    let roomy = |way: &&Way| match way.data {
        DataType::Text(room) => room.is_none_or(|room| room >= shortest),
        _ => false,
    };
    let ways = table.ways.iter().filter(|way| is_searched(way));
    let ways: Vec<_> = ways.filter(roomy).collect();
    if ways.is_empty() {
        return None;
    }
    let named = ways.iter().enumerate();
    let (read, values): (Vec<_>, Vec<_>) = named
        .map(|(at, way)| {
            (
                format!(
                    "LEFT(CONVERT(nvarchar(400), {}), {START}) {LOOSE} AS t{at}",
                    way.column("s")
                ),
                format!("({at}, r.t{at})"),
            )
        })
        .unzip();
    let sample = match table.rows > MOST_ROWS {
        true => format!(" TABLESAMPLE ({MOST_ROWS} ROWS)"),
        false => String::new(),
    };
    let sql = format!(
        "SELECT r.id, x.c, x.t
FROM (SELECT ROW_NUMBER() OVER (ORDER BY (SELECT 1)) AS id, {}
      FROM {} AS s{sample}) AS r
CROSS APPLY (VALUES {}) AS x (c, t)
WHERE {like}",
        read.join(", "),
        table.of.qualified(),
        values.join(", ")
    );
    Some((ways, sql))
}

/// The texts a piece of code has in quotes, of three characters or more.
fn literals(sql: &str) -> Vec<String> {
    let found = tokens(sql).into_iter();
    let found = found.filter(|token| token.kind == Kind::Text && token.closed());
    let texts = found.map(|token| token.text[1..token.text.len() - 1].replace("''", "'"));
    texts
        .filter(|text| text.trim().chars().count() >= 3)
        .collect()
}
