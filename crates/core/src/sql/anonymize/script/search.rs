//! Looking for the real values of the changed columns in what stays as it is,
//! before the new database exists: copying them is what would leak them.

use super::{
    BINARY, Batch, ColumnId, DataType, Filled, Kind, LOOSE, List, Phase, Problem, Rule, Script,
    Trouble, Way, shapes,
};
use crate::sql::dump::structure::Piece;
use crate::sql::literal;
use crate::sql::tokens::{self, pieces};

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
/// The pieces of code looked at in one batch.
const MOST_PIECES: usize = 500;
/// A longer piece of code goes in several, each with the end of the one before.
const PIECE: usize = 390;
const REPEATED: usize = 64;

/// What the search for real values covered.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Coverage {
    /// How many that stay as they are were searched.
    pub columns: usize,
    /// The tables whose texts were looked inside only in part of their rows.
    pub sampled: Vec<String>,
}

/// Texts to look inside of: a query with the row (`id`), the place (`c`) and
/// the text (`t`), and where each place is.
struct Texts {
    sql: String,
    places: Vec<(String, Vec<ColumnId>)>,
}

impl Script<'_> {
    pub(super) fn real_values(&self) -> Vec<Batch> {
        let mut batches = self.known();
        for table in &self.tables {
            batches.extend(self.whole_and_emails(table));
            if let Some(texts) = texts(table) {
                let purpose = "Real values inside the texts that stay";
                let place = table.of.qualified();
                let [words, numbers] = [self.words_inside(&texts), self.numbers_inside(&texts)];
                for found in [words, numbers] {
                    batches.push(self.inside(purpose, &place, &texts, found));
                }
            }
        }
        batches.extend(self.in_code());
        batches.extend(self.fixed_texts());
        self.proved(batches)
    }

    /// What was looked at of what stays.
    pub fn coverage(&self) -> Coverage {
        let searched = |table: &&Filled| table.ways.iter().any(is_searched);
        let tables = self.tables.iter().filter(searched);
        let columns = self.tables.iter().flat_map(|table| &table.ways);
        let sampled = tables.filter(|table| table.rows > MOST_ROWS);
        Coverage {
            columns: columns.filter(|way| is_searched(way)).count(),
            sampled: sampled.map(|table| table.of.qualified()).collect(),
        }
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
                "SELECT CONVERT(varchar(64), canon) {BINARY}, LEN(canon) FROM osdy_anon.{name} \
                 WHERE LEN(canon) >= {SHORTEST_INSIDE} AND canon {BINARY} NOT LIKE N'%[^0-9]%'"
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
WHERE LEN(w.b) >= 3 AND NOT EXISTS (SELECT 1 FROM {pair} AS p WHERE p.a = w.a AND p.b = w.b);",
            self.pairs(texts)
        )
    }

    /// Each word of `texts`, of three letters or more, and the one after it.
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
WHERE LEN(p.a) >= 3",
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

    /// Pairs of words of a real name, and single words that are a whole value.
    fn words_inside(&self, texts: &Texts) -> (Vec<(Trouble, &'static str)>, String) {
        let from = format!(
            "({}) AS w
LEFT JOIN {} AS r ON r.a = w.a AND r.b = w.b
LEFT JOIN {} AS v ON v.v = w.a AND LEN(w.a) >= {SHORTEST}
WHERE r.a IS NOT NULL OR v.v IS NOT NULL",
            self.pairs(&texts.sql),
            self.temporary("pair"),
            self.temporary("real")
        );
        let found = vec![
            (Trouble::NameInside, "r.a IS NOT NULL"),
            (Trouble::WordInside, "v.v IS NOT NULL"),
        ];
        (found, from)
    }

    /// In the digits of a text without what goes between them. Any place they
    /// start at counts: what is before may be the code of a country, or a zero.
    fn numbers_inside(&self, texts: &Texts) -> (Vec<(Trouble, &'static str)>, String) {
        let signs = ["-", " ", ".", "(", ")"].iter();
        let clean = signs.fold(format!("x.t {BINARY}"), |text, mark| {
            format!("REPLACE({text}, N'{mark}', N'')")
        });
        let run = "[0-9]".repeat(SHORTEST_INSIDE as usize);
        let digits = self.temporary("digits");
        let from = format!(
            "(SELECT x.id, x.c, {clean} AS t FROM ({}) AS x WHERE x.t LIKE N'%[0-9]%') AS w
JOIN {} AS n ON n.i <= LEN(w.t) AND SUBSTRING(w.t, n.i, {SHORTEST_INSIDE}) LIKE N'{run}'
CROSS JOIN (SELECT DISTINCT size FROM {digits}) AS z
JOIN {digits} AS r ON r.v = CONVERT(varchar(64), SUBSTRING(w.t, n.i, z.size)) {BINARY}",
            texts.sql,
            self.temporary("n")
        );
        (vec![(Trouble::NumberInside, "1 = 1")], from)
    }

    /// The rows `w` of `from` in each place, for each trouble and its test.
    fn inside(
        &self,
        purpose: &'static str,
        place: &str,
        texts: &Texts,
        (found, from): (Vec<(Trouble, &'static str)>, String),
    ) -> Batch {
        let mut asked = Vec::new();
        for (at, (place, columns)) in texts.places.iter().enumerate() {
            for (trouble, test) in &found {
                let problem = Problem {
                    // In code there is only one thing to do with any of them.
                    trouble: if columns.is_empty() {
                        Trouble::InCode
                    } else {
                        *trouble
                    },
                    place: place.clone(),
                    columns: columns.clone(),
                };
                let count =
                    format!("COUNT_BIG(DISTINCT CASE WHEN w.c = {at} AND {test} THEN w.id END)");
                asked.push((problem, count));
            }
        }
        self.counting(Phase::Search, purpose, place.into(), asked, &from)
    }

    /// The fixed texts that are one of the real values, or a name known only
    /// by its pairs of words, as one that is in two columns.
    fn fixed_texts(&self) -> Option<Batch> {
        let (real, pair) = (self.temporary("real"), self.temporary("pair"));
        let asked = self.tables.iter().flat_map(|table| {
            let fixed = table.changed().filter(|(_, way)| way.rule == Rule::Fixed);
            fixed.map(|(_, way)| {
                let text = literal(way.fixed);
                let pairs = self.pairs(&format!(
                    "SELECT 0 AS id, 0 AS c, LEFT({text}, {START}) AS t"
                ));
                let count = format!(
                    "(SELECT COUNT_BIG(*) FROM {real} AS r\n    WHERE r.v = {text} {LOOSE})
    + (SELECT CASE WHEN COUNT_BIG(*) > 0 AND COUNT_BIG(r.a) = COUNT_BIG(*) THEN 1 ELSE 0 END
    FROM ({pairs}) AS w
    LEFT JOIN {pair} AS r ON r.a = w.a AND r.b = w.b
    WHERE LEN(w.b) >= 3)"
                );
                (table.problem(Trouble::FixedReal, way), count)
            })
        });
        let asked: Vec<_> = asked.collect();
        let purpose = "Real values written in the code";
        let from = "(SELECT 1 AS x) AS one";
        (!asked.is_empty())
            .then(|| self.counting(Phase::Search, purpose, String::new(), asked, from))
    }

    /// The code that is copied as it is, whole: the texts and numbers of
    /// modules, defaults, checks, filters and computed columns, and their
    /// comments. And inside what a person wrote as a fixed text.
    fn in_code(&self) -> Vec<Batch> {
        let structure = self.source.structure;
        let mut code = Vec::new();
        for table in &structure.tables {
            let checks = table.checks.iter().flat_map(|check| &check.create);
            let all = table.create.iter().chain(&table.keys).chain(checks);
            let all = all.flat_map(|sql| said(sql)).collect::<Vec<_>>();
            code.push((table.qualified(), Vec::new(), all));
        }
        let first = structure.first.iter().filter_map(|piece| match piece {
            Piece::Object(object) => Some(object),
            Piece::Table(_) => None,
        });
        for object in first.chain(&structure.last) {
            let all = said(&object.batches[object.create]);
            code.push((object.name.clone(), Vec::new(), all));
        }
        for table in &self.tables {
            for (_, way) in table.changed().filter(|(_, way)| way.rule == Rule::Fixed) {
                let text = vec![way.fixed.to_owned()];
                code.push((table.place(&way.of.name), vec![way.id], text));
            }
        }
        code.retain(|(_, _, texts)| !texts.is_empty());

        let mut batches = Vec::new();
        while !code.is_empty() {
            let mut count = 0;
            let fits = code.iter().take_while(|(_, _, texts)| {
                let fits = count < MOST_PIECES;
                count += texts.len();
                fits
            });
            let (mut rows, mut places) = (Vec::new(), Vec::new());
            let fits = fits.count();
            for (place, columns, texts) in code.drain(..fits) {
                for text in texts.iter().flat_map(|text| parts(text)) {
                    let email = u8::from(shapes::is_strong(Kind::Email, &text, true));
                    rows.push(format!(
                        "({}, {}, {email}, {})",
                        rows.len(),
                        places.len(),
                        literal(&text)
                    ));
                }
                places.push((place, columns));
            }
            let sql = format!(
                "SELECT x.id, x.c, LEFT(x.t, {START}) AS t, x.e\nFROM (VALUES {}) AS x (id, c, e, t)",
                rows.join(",\n        ")
            );
            let texts = Texts { sql, places };
            let whole = (
                vec![(Trouble::RealValue, "(w.e = 1 OR r.v IS NOT NULL)")],
                format!(
                    "({}) AS w\nLEFT JOIN {} AS r ON r.v = w.t {LOOSE}",
                    texts.sql,
                    self.temporary("real")
                ),
            );
            let inside = [self.words_inside(&texts), self.numbers_inside(&texts)];
            for found in [whole].into_iter().chain(inside) {
                batches.push(self.inside("Real values written in the code", "", &texts, found));
            }
        }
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

/// The texts of the columns that stay, the ones with more than a word.
fn texts(table: &Filled) -> Option<Texts> {
    // `Ana Paz`.
    let roomy = |way: &&Way| match way.data {
        DataType::Text(room) => room.is_none_or(|room| room > SHORTEST),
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
            let column = way.column("s");
            (
                format!("LEFT(CONVERT(nvarchar(400), {column}), {START}) {LOOSE} AS t{at}"),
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
WHERE LEN(x.t) > {SHORTEST}",
        read.join(", "),
        table.of.qualified(),
        values.join(", ")
    );
    let places = ways.iter();
    let places = places.map(|way| (table.place(&way.of.name), vec![way.id]));
    Some(Texts {
        sql,
        places: places.collect(),
    })
}

/// What a piece of code says: its texts, its comments and its long numbers.
fn said(sql: &str) -> Vec<String> {
    let mut found = Vec::new();
    for piece in pieces(sql) {
        let text = piece.text;
        let inside = |quote: char| {
            let text = text.strip_prefix(quote).unwrap_or(text);
            let text = text.strip_suffix(quote).unwrap_or(text);
            text.replace(&format!("{quote}{quote}"), &quote.to_string())
        };
        let digits = text.bytes().filter(u8::is_ascii_digit).count();
        let text = match piece.kind {
            tokens::Kind::Text => inside('\''),
            // A text, when `QUOTED_IDENTIFIER` is off.
            tokens::Kind::Quoted if text.starts_with('"') => inside('"'),
            tokens::Kind::Comment => text
                .trim_matches(|c| "-/*".contains(c) || char::is_whitespace(c))
                .to_owned(),
            tokens::Kind::Word if digits >= SHORTEST as usize => text.to_owned(),
            _ => continue,
        };
        if text.chars().count() >= 3 {
            found.push(text);
        }
    }
    found
}

/// A long text in pieces that fit in what is looked at.
fn parts(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let starts = (0..chars.len()).step_by(PIECE - REPEATED);
    let starts = starts.filter(|at| *at == 0 || at + REPEATED < chars.len());
    let parts = starts.map(|at| chars[at..chars.len().min(at + PIECE)].iter().collect());
    parts.collect()
}
