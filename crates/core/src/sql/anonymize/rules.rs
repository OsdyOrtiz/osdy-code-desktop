//! The T-SQL that invents the new values, for SQL Server 2012 and later: each
//! distinct real value gets one drawn at random. It runs in the temporary
//! database, in the schema `osdy_anon`.
//!
//! In order, each text a batch of its own: [`setup`]; and for each [`List`],
//! [`create`], filling it with the real values, and [`draw`], which leaves
//! `fresh` (or `shift`) in all of its rows or fails. Every statement has to be
//! its own transaction: that lets the log be reused between them.
//!
//! What filling a list leaves: `original`, as text and without blanks; in the
//! lists of digits, `cap`, the largest value of the smallest integer or money
//! type it is in (money without its point), `NULL` for other types; and in
//! the ones of words, `room`, the characters of the shortest column it is in,
//! at most 400.

use super::names;
use super::words::{GIVEN, OPENINGS, PLACES, SURNAMES, TRADES};
use crate::sql::literal;

/// The characters each form takes at most, as the tests count them.
pub(super) const SHORT_NAME_ROOM: u32 = 22;
pub(super) const NAME_ROOM: u32 = 34;
pub(super) const WIDE_NAME_ROOM: u32 = 45;
pub(super) const SHORT_COMPANY_ROOM: u32 = 24;
pub(super) const COMPANY_ROOM: u32 = 37;
pub(super) const WIDE_COMPANY_ROOM: u32 = 49;
pub(super) const SHORT_ADDRESS_ROOM: u32 = 29;
pub(super) const ADDRESS_ROOM: u32 = 53;
/// `u.1001@correo.invalid`, with up to seven digits.
pub(super) const EMAIL_ROOM: u32 = 24;

const BINARY: &str = "COLLATE Latin1_General_100_BIN2";
/// The draws until every value has its own. At least a quarter of each one is
/// good, so a list that needs them all has something wrong.
const ROUNDS: u32 = 60;
/// Under these digits a phone is an extension or an emergency's.
const PHONE_DIGITS: u32 = 7;

/// A kind of value: the same real one gets the same invented one everywhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum List {
    Number,
    Phone,
    Email,
    Name,
    Given,
    Surname,
    Company,
    Address,
    /// The shift of each day.
    Day,
}

impl List {
    pub const ALL: [Self; 9] = [
        Self::Number,
        Self::Phone,
        Self::Email,
        Self::Name,
        Self::Given,
        Self::Surname,
        Self::Company,
        Self::Address,
        Self::Day,
    ];

    /// Its table in `osdy_anon`.
    pub fn table(self) -> &'static str {
        match self {
            Self::Number => "number",
            Self::Phone => "phone",
            Self::Email => "email",
            Self::Name => "name",
            Self::Given => "given",
            Self::Surname => "surname",
            Self::Company => "company",
            Self::Address => "address",
            Self::Day => "day",
        }
    }
}

/// The name of a collation, which goes in the script without quotes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collation(String);

impl Collation {
    pub fn new(name: &str) -> Option<Self> {
        let is = |c: char| c.is_ascii_alphanumeric() || c == '_';
        (!name.is_empty() && name.chars().all(is)).then(|| Self(name.into()))
    }

    pub fn name(&self) -> &str {
        &self.0
    }

    /// How many differences it ignores: capitals, accents.
    pub(super) fn ignores(&self) -> usize {
        let name = self.0.to_ascii_uppercase();
        ["_CI", "_AI"]
            .iter()
            .filter(|part| name.contains(**part))
            .count()
    }
}

/// The schema, the numbers from 1 to 400 and the words.
pub fn setup() -> Vec<String> {
    let mails: Vec<_> = GIVEN.iter().map(|word| names::plain(word)).collect();
    let mails: Vec<_> = mails.iter().map(String::as_str).collect();
    let lists = [
        ("given", &GIVEN[..]),
        ("surname", &SURNAMES[..]),
        ("opening", &OPENINGS[..]),
        ("trade", &TRADES[..]),
        ("place", &PLACES[..]),
        ("mail", &mails[..]),
    ];
    let rows: Vec<_> = lists
        .into_iter()
        .flat_map(|(kind, words)| {
            let words = words.iter().enumerate();
            words.map(move |(at, word)| format!("('{kind}', {at}, {})", literal(word)))
        })
        .collect();
    let mut batches = vec![
        // Alone in its batch, or the server refuses it: what runs it puts the
        // proof of its database before.
        "EXEC (N'CREATE SCHEMA osdy_anon;');".into(),
        "CREATE TABLE osdy_anon.n (i int NOT NULL PRIMARY KEY);
INSERT INTO osdy_anon.n (i)
SELECT TOP (400) ROW_NUMBER() OVER (ORDER BY (SELECT 1)) FROM sys.all_columns;
CREATE TABLE osdy_anon.word (
    kind varchar(10) NOT NULL, r int NOT NULL, text nvarchar(40) NOT NULL, PRIMARY KEY (kind, r));"
            .into(),
    ];
    // An `INSERT` takes 1,000 rows at most.
    batches.extend(rows.chunks(500).map(|rows| {
        let rows = rows.join(",\n");
        format!("INSERT INTO osdy_anon.word (kind, r, text) VALUES\n{rows};")
    }));
    batches
}

/// The tables of a list, empty. `collation`: the least sensitive of its
/// columns', which tells what the same value is: two that a foreign key takes
/// for equal have to change to the same. Days don't use it.
pub fn create(list: List, collation: &Collation) -> String {
    let (name, same) = (list.table(), &collation.0);
    match list {
        List::Day => {
            "CREATE TABLE osdy_anon.day (original date NOT NULL PRIMARY KEY, shift smallint NULL);"
                .into()
        }
        List::Number | List::Phone => format!(
            "CREATE TABLE osdy_anon.{name} (
    original nvarchar(400) {BINARY} NOT NULL PRIMARY KEY,
    cap decimal(38, 0) NULL,
    canon nvarchar(64) COLLATE {same} NULL,
    zeros int NULL,
    how tinyint NULL,
    fresh nvarchar(400) {BINARY} NULL);
CREATE TABLE osdy_anon.{name}_canon (
    canon nvarchar(64) COLLATE {same} NOT NULL PRIMARY KEY,
    pattern varchar(64) {BINARY} NULL,
    cap decimal(38, 0) NULL,
    seed binary(64) NULL,
    round int NULL,
    how tinyint NOT NULL DEFAULT 0,
    fresh nvarchar(64) COLLATE {same} NULL);"
        ),
        _ => {
            format!(
                "CREATE TABLE osdy_anon.{name} (
    original nvarchar(400) {BINARY} NOT NULL PRIMARY KEY,
    room int NOT NULL,
    canon nvarchar(400) COLLATE {same} NULL,
    how tinyint NULL,
    fresh nvarchar(400) {BINARY} NULL);
CREATE TABLE osdy_anon.{name}_canon (
    canon nvarchar(400) COLLATE {same} NOT NULL PRIMARY KEY,
    room int NOT NULL,
    seed binary(64) NULL,
    round int NULL,
    how tinyint NOT NULL DEFAULT 0,
    fresh nvarchar(400) COLLATE {same} NULL);"
            )
        }
    }
}

/// Gives each value of a list its invented one. `in_numbers`: some column of
/// the list isn't text, so a phone can't start with a zero.
pub fn draw(list: List, in_numbers: bool) -> String {
    let given = "JOIN osdy_anon.word AS g ON g.kind = 'given' AND g.r = {1} % 120";
    let surname = "JOIN osdy_anon.word AS a ON a.kind = 'surname' AND a.r = {3} % 150";
    match list {
        List::Number => digits("number", None),
        List::Phone => digits("phone", Some(if in_numbers { '1' } else { '0' })),
        List::Day => DAYS.into(),
        List::Email => emails(),
        List::Name => drawn(&Form {
            list: "name",
            few: (NAME_ROOM, 120 * 150 * 150),
            whole: (WIDE_NAME_ROOM, NAME_ROOM),
            text: &format!(
                "CASE
            WHEN c.room >= {WIDE_NAME_ROOM} AND @many = 1
                THEN g.text + N' ' + h.text + N' ' + a.text + N' ' + b.text
            WHEN c.room >= {NAME_ROOM} THEN g.text + N' ' + a.text + N' ' + b.text
            WHEN c.room >= {SHORT_NAME_ROOM} THEN g.text + N' ' + a.text
            ELSE g.text END"
            ),
            words: &format!(
                "{given}
    {surname}
    JOIN osdy_anon.word AS b ON b.kind = 'surname' AND b.r = {{5}} % 150
    JOIN osdy_anon.word AS h ON h.kind = 'given' AND h.r = (g.r + 1 + {{7}} % 119) % 120"
            ),
        }),
        List::Given => drawn(&Form {
            list: "given",
            few: (u32::MAX, 0),
            whole: (u32::MAX, u32::MAX),
            text: "g.text",
            words: given,
        }),
        List::Surname => drawn(&Form {
            list: "surname",
            few: (u32::MAX, 0),
            whole: (u32::MAX, u32::MAX),
            text: "a.text",
            words: surname,
        }),
        List::Company => drawn(&Form {
            list: "company",
            few: (COMPANY_ROOM, 30 * 200 * 199),
            whole: (WIDE_COMPANY_ROOM, COMPANY_ROOM),
            text: &format!(
                "CASE
            WHEN c.room >= {WIDE_COMPANY_ROOM} AND @many = 1
                THEN o.text + N' ' + e.text + N', ' + a.text + N' y ' + b.text
            WHEN c.room >= {COMPANY_ROOM} THEN o.text + N' ' + a.text + N' y ' + b.text
            WHEN c.room >= {SHORT_COMPANY_ROOM} THEN o.text + N' ' + a.text
            ELSE a.text END"
            ),
            words: "JOIN osdy_anon.word AS o ON o.kind = 'opening' AND o.r = {1} % 30
    JOIN osdy_anon.word AS a ON a.kind = 'trade' AND a.r = {3} % 200
    JOIN osdy_anon.word AS b ON b.kind = 'trade' AND b.r = (a.r + 1 + {5} % 199) % 200
    JOIN osdy_anon.word AS e ON e.kind = 'trade' AND e.r = {7} % 200",
        }),
        List::Address => drawn(&Form {
            list: "address",
            // The short form, for the ones without room for the whole one.
            few: (SHORT_ADDRESS_ROOM, 80 * 9999),
            // None repeats: without enough of them, the run stops here.
            whole: (SHORT_ADDRESS_ROOM, SHORT_ADDRESS_ROOM),
            text: &format!(
                "p.text
            + CASE WHEN c.room >= {ADDRESS_ROOM}
                THEN N', ' + CONVERT(nvarchar(2), 1 + {{3}} % 30) + N'.ª calle, '
                    + CONVERT(nvarchar(2), 1 + {{5}} % 25) + N' avenida' ELSE N'' END
            + N', casa ' + CONVERT(nvarchar(4), 1 + {{7}} % 9999)"
            ),
            words: "JOIN osdy_anon.word AS p ON p.kind = 'place' AND p.r = {1} % 80",
        }),
    }
}

/// Rounds of draws: each throws away the ones in `bad` and goes for them
/// again.
fn rounds(table: &str, pending: &str, draw: &str, bad: &str) -> String {
    format!(
        "DECLARE @round int = 0;
WHILE @round < {ROUNDS} AND EXISTS (SELECT 1 FROM osdy_anon.{table} WHERE {pending})
BEGIN
    SET @round += 1;
    UPDATE osdy_anon.{table} SET seed = CRYPT_GEN_RANDOM(64), round = @round
    WHERE {pending};
    {draw}
    UPDATE c SET fresh = NULL
    FROM osdy_anon.{table} AS c
    WHERE c.round = @round
      AND ({bad});
END;"
    )
}

/// Equal to a real one, or to another that was drawn.
fn taken(table: &str) -> String {
    format!(
        "EXISTS (SELECT 1 FROM osdy_anon.{table} AS r WHERE r.canon = c.fresh)
        OR EXISTS (SELECT 1 FROM osdy_anon.{table} AS o WHERE o.how = 0 AND o.fresh = c.fresh
                   AND (o.round < c.round OR (o.round = c.round AND o.canon < c.canon)))"
    )
}

/// Nothing goes on with a value that has none, or that kept its own.
fn all_changed(list: &str) -> String {
    format!(
        "IF EXISTS (SELECT 1 FROM osdy_anon.{list}
           WHERE fresh IS NULL OR how <> 2 AND fresh = original)
    RAISERROR(N'The list \"{list}\" has values without an invented one: nothing was copied.', 16, 1);"
    )
}

/// What isn't a letter nor a digit: the signs of ASCII. All the rest may say
/// something and changes, a letter of any alphabet for one of A to Z.
fn is_sign(c: &str) -> String {
    format!("{c} LIKE N'[ -~]' AND {c} NOT LIKE N'[0-9A-Za-z]'")
}

/// Numbers and phones: each digit for a digit and each letter for a letter.
/// `first`, for phones: the digit no number of the region starts with.
fn digits(list: &str, first: Option<char>) -> String {
    // A phone keeps the code of its country, and the zeros before it: none of
    // them is a number with its zeros lost.
    let (skip, zeros) = match first {
        None => (
            "0".into(),
            format!(
                "CASE WHEN canon {BINARY} LIKE N'%[^0-9]%' THEN 0 \
                 ELSE PATINDEX(N'%[^0]%', canon {BINARY} + N'x') - 1 END"
            ),
        ),
        Some(_) => (code("m"), "0".into()),
    };
    let (starts, space) = match first {
        None => (String::new(), String::new()),
        Some(first) => (
            format!(
                "
            WHEN n.i = 1 AND c.pattern NOT LIKE '%A%' AND LEN(c.pattern) >= {PHONE_DIGITS} THEN '{first}'"
            ),
            format!(
                "
    WHEN k.letters = 0 AND k.size >= {PHONE_DIGITS} THEN POWER(CONVERT(float, 10), k.size - 1)"
            ),
        ),
    };
    let draw = format!(
        "UPDATE c SET fresh = x.text
    FROM osdy_anon.{list}_canon AS c
    CROSS APPLY (SELECT CASE
            WHEN SUBSTRING(c.pattern, n.i, 1) = 'A' THEN CHAR(65 + CONVERT(int, SUBSTRING(c.seed, n.i, 1)) % 26){starts}
            WHEN n.i = 1 AND c.pattern NOT LIKE '%A%' THEN CHAR(49 + CONVERT(int, SUBSTRING(c.seed, n.i, 1))
                % CASE WHEN LEN(CONVERT(varchar(38), c.cap)) = LEN(c.pattern)
                       THEN CONVERT(int, LEFT(CONVERT(varchar(38), c.cap), 1)) ELSE 9 END)
            ELSE CHAR(48 + CONVERT(int, SUBSTRING(c.seed, n.i, 1)) % 10) END AS [text()]
        FROM osdy_anon.n AS n WHERE n.i <= LEN(c.pattern) ORDER BY n.i FOR XML PATH('')) AS x (text)
    WHERE c.how = 0 AND c.round = @round;"
    );
    let bad = format!(
        "{}
        OR CASE WHEN c.cap IS NULL OR c.fresh LIKE '%[^0-9]%' THEN 0
                WHEN CONVERT(decimal(38, 0), c.fresh) > c.cap THEN 1 ELSE 0 END = 1",
        taken(&format!("{list}_canon"))
    );
    let rounds = rounds(
        &format!("{list}_canon"),
        "how = 0 AND fresh IS NULL",
        &draw,
        &bad,
    );
    let end = all_changed(list);
    let signs = (' '..='~').filter(|c| !c.is_ascii_alphanumeric());
    let canon = signs.fold(
        format!("SUBSTRING(m.original, 1 + {skip}, 400)"),
        |text, c| format!("REPLACE({text}, {}, N'')", literal(&c.to_string())),
    );
    let (sign, char_sign) = (is_sign("q.ch"), is_sign("SUBSTRING(m.original, n.i, 1)"));
    format!(
        "-- What makes two of them the same number: letters and digits, without the zeros before.
UPDATE m SET canon = UPPER({canon})
FROM osdy_anon.{list} AS m;
UPDATE osdy_anon.{list} SET zeros = {zeros};
UPDATE osdy_anon.{list} SET canon = SUBSTRING(canon, zeros + 1, 64);
-- Only zeros and signs: they are nobody's.
UPDATE osdy_anon.{list} SET how = 2, fresh = original, canon = N''
WHERE canon {BINARY} NOT LIKE N'%[^0]%';

INSERT INTO osdy_anon.{list}_canon (canon, cap, pattern)
SELECT d.canon, d.cap, x.text
FROM (SELECT canon, MIN(cap) AS cap FROM osdy_anon.{list} WHERE canon <> N'' GROUP BY canon) AS d
CROSS APPLY (SELECT CASE WHEN SUBSTRING(d.canon, n.i, 1) {BINARY} LIKE N'[0-9]' THEN '9' ELSE 'A' END AS [text()]
             FROM osdy_anon.n AS n WHERE n.i <= LEN(d.canon) ORDER BY n.i FOR XML PATH('')) AS x (text);

-- Where more than a quarter of the possible ones is used, they are dealt among themselves.
WITH k AS (SELECT pattern, COUNT_BIG(*) AS used, LEN(pattern) AS size,
                  LEN(pattern) - LEN(REPLACE(pattern, 'A', '')) AS letters,
                  MIN(CASE WHEN LEN(CONVERT(varchar(38), cap)) = LEN(pattern) THEN CONVERT(float, cap) END) AS cap
           FROM osdy_anon.{list}_canon GROUP BY pattern)
UPDATE c SET how = 1
FROM osdy_anon.{list}_canon AS c JOIN k ON k.pattern = c.pattern
WHERE 4.0 * k.used > CASE{space}
    WHEN k.letters = 0 AND k.cap IS NOT NULL THEN k.cap - POWER(CONVERT(float, 10), k.size - 1) + 1
    WHEN k.letters = 0 THEN 9 * POWER(CONVERT(float, 10), k.size - 1)
    ELSE POWER(CONVERT(float, 26), k.letters) * POWER(CONVERT(float, 10), k.size - k.letters) END;

{rounds}

-- Each takes the next one's, among the ones that fit in the same types.
UPDATE osdy_anon.{list}_canon SET seed = CRYPT_GEN_RANDOM(64) WHERE how = 1;
WITH o AS (SELECT canon, pattern, ISNULL(cap, -1) AS cap,
                  ROW_NUMBER() OVER (PARTITION BY pattern, cap ORDER BY seed, canon) AS r,
                  COUNT(*) OVER (PARTITION BY pattern, cap) AS u
           FROM osdy_anon.{list}_canon WHERE how = 1)
UPDATE c SET fresh = b.canon
FROM osdy_anon.{list}_canon AS c JOIN o AS a ON a.canon = c.canon
JOIN o AS b ON b.pattern = a.pattern AND b.cap = a.cap AND b.r = a.r % a.u + 1
WHERE a.u > 1;

-- Each with its own signs, zeros and case.
UPDATE m SET how = c.how, fresh = x.v.value('.', 'nvarchar(400)')
FROM osdy_anon.{list} AS m JOIN osdy_anon.{list}_canon AS c ON c.canon = m.canon
CROSS APPLY (SELECT CASE
        WHEN q.i <= {skip} THEN q.ch
        WHEN {sign} THEN q.ch
        WHEN q.k <= m.zeros THEN N'0'
        WHEN q.ch <> UPPER(q.ch) THEN LOWER(SUBSTRING(c.fresh, q.k - m.zeros, 1)) {BINARY}
        ELSE SUBSTRING(c.fresh, q.k - m.zeros, 1) {BINARY} END AS [text()]
    FROM (SELECT n.i, SUBSTRING(m.original, n.i, 1) AS ch,
                 SUM(CASE WHEN n.i <= {skip} OR {char_sign} THEN 0 ELSE 1 END)
                     OVER (ORDER BY n.i ROWS UNBOUNDED PRECEDING) AS k
          FROM osdy_anon.n AS n WHERE n.i <= LEN(m.original)) AS q
    ORDER BY q.i FOR XML PATH(''), TYPE) AS x (v)
WHERE c.fresh IS NOT NULL;

{end}"
    )
}

/// The characters of the country's code a phone starts with, `+504` or
/// `(504)`: it says nothing of anyone. In parentheses and without the sign it
/// could be a city's, so the rest has to be a whole number of that country.
fn code(alias: &str) -> String {
    let whole = |digits: usize| "%[0-9]".repeat(digits);
    let starts = [
        ("+50[2-7]".to_owned(), 4),
        ("+52".into(), 3),
        ("+34".into(), 3),
        ("+1".into(), 2),
        ("(+50[2-7])".into(), 6),
        ("(+52)".into(), 5),
        ("(+34)".into(), 5),
        ("(+1)".into(), 4),
        (format!("(50[2-7]){}", whole(8)), 5),
        (format!("(52){}", whole(10)), 4),
        (format!("(34){}", whole(9)), 4),
        (format!("(1){}", whole(10)), 3),
    ];
    // Exactly as many digits, not one more.
    let more = |start: &str| match start.contains('+') {
        true => String::new(),
        false => format!(" AND {alias}.original NOT LIKE N'{start}%[0-9]%'"),
    };
    let cases = starts.map(|(start, size)| {
        format!(
            "\n            WHEN {alias}.original LIKE N'{start}%'{} THEN {size}",
            more(&start)
        )
    });
    format!("CASE{} ELSE 0 END", cases.concat())
}

/// Gathers the values a collation takes for the same.
fn gathered(list: &str) -> String {
    format!(
        "UPDATE osdy_anon.{list} SET canon = LTRIM(RTRIM(original));
INSERT INTO osdy_anon.{list}_canon (canon, room)
SELECT canon, MIN(room) FROM osdy_anon.{list} GROUP BY canon;"
    )
}

/// Gives the ones of a list what its distinct values got.
fn handed(list: &str) -> String {
    let end = all_changed(list);
    format!(
        "UPDATE m SET how = c.how, fresh = c.fresh
FROM osdy_anon.{list} AS m JOIN osdy_anon.{list}_canon AS c ON c.canon = m.canon;
{end}"
    )
}

/// `marta.1042@correo.invalid`: `.invalid` is reserved, no message reaches it.
/// A number is never used twice, so they don't repeat.
fn emails() -> String {
    let (gathered, handed) = (gathered("email"), handed("email"));
    let rounds = rounds(
        "email_canon",
        "fresh IS NULL",
        "WITH o AS (SELECT fresh, room, seed, N'.' + CONVERT(nvarchar(20),
                   @last + ROW_NUMBER() OVER (ORDER BY seed, canon)) + N'@correo.invalid' AS tail
               FROM osdy_anon.email_canon WHERE fresh IS NULL)
    UPDATE o SET fresh = CASE WHEN LEN(w.text + o.tail) <= o.room THEN w.text + o.tail
                              WHEN LEN(N'u' + o.tail) <= o.room THEN N'u' + o.tail END
    FROM o JOIN osdy_anon.word AS w
      ON w.kind = 'mail' AND w.r = CONVERT(int, SUBSTRING(o.seed, 33, 2)) % 120;
    SET @last += @@ROWCOUNT;",
        "EXISTS (SELECT 1 FROM osdy_anon.email_canon AS r WHERE r.canon = c.fresh)",
    );
    format!(
        "DECLARE @last bigint = 1000;
{gathered}
{rounds}
{handed}"
    )
}

/// How a list of words makes its values.
struct Form<'a> {
    list: &'a str,
    /// The room a form that doesn't repeat needs, and how many there are of
    /// the one that runs out first.
    few: (u32, u64),
    /// The room to go on without repeating when they aren't enough, and when
    /// they are.
    whole: (u32, u32),
    /// The value, out of `words`. `{1}` is the number in the seed's bytes 1
    /// and 2.
    text: &'a str,
    words: &'a str,
}

/// Names, companies and addresses. The ones without room for a form that
/// doesn't repeat may coincide with others, real or not (`how` 1), but never
/// with their own.
fn drawn(form: &Form) -> String {
    let Form {
        list, text, words, ..
    } = form;
    let bytes = |text: &str| {
        [1, 3, 5, 7].iter().fold(text.to_owned(), |text, at| {
            let number = format!("CONVERT(int, SUBSTRING(c.seed, {at}, 2))");
            text.replace(&format!("{{{at}}}"), &number)
        })
    };
    let (gathered, handed) = (gathered(list), handed(list));
    let draw = format!(
        "UPDATE c SET fresh = {}
    FROM osdy_anon.{list}_canon AS c
    {}
    WHERE c.round = @round;",
        bytes(text),
        bytes(words)
    );
    let bad = format!(
        "c.fresh = c.canon
        OR c.how = 0 AND ({})",
        taken(&format!("{list}_canon"))
    );
    let rounds = rounds(&format!("{list}_canon"), "fresh IS NULL", &draw, &bad);
    // A list whose only form repeats has nothing to count.
    let repeats = if form.few.1 == 0 {
        format!("UPDATE osdy_anon.{list}_canon SET how = 1;")
    } else {
        format!(
            "DECLARE @many bit = CASE WHEN 4 * (SELECT COUNT_BIG(*) FROM osdy_anon.{list}_canon) > {}
    THEN 1 ELSE 0 END;
UPDATE osdy_anon.{list}_canon SET how = 1
WHERE room < CASE WHEN @many = 1 THEN {} ELSE {} END;",
            form.few.1, form.whole.0, form.whole.1
        )
    };
    format!(
        "{gathered}
{repeats}
{rounds}
{handed}"
    )
}

/// The days each day moves, from 180 before to 180 after. The ones that mean
/// none stay: the first and last of each type, 1900-01-01 and 1753-01-01. None
/// crosses them, which would leave its type, nor goes from the past to the
/// future.
const DAYS: &str = "DECLARE @today date = SYSDATETIME();
UPDATE osdy_anon.day SET shift = CONVERT(int, CRYPT_GEN_RANDOM(2)) % 360 - 180;
UPDATE osdy_anon.day SET shift = shift + 1 WHERE shift >= 0;
UPDATE osdy_anon.day SET shift = 0
WHERE original IN ('00010101', '17530101', '19000101', '20790606', '99991231');
UPDATE d SET shift = -d.shift
FROM osdy_anon.day AS d
WHERE d.shift > 0 AND d.original <= @today AND DATEDIFF(day, d.original, @today) < d.shift
   OR d.shift > 0 AND EXISTS (SELECT 1 FROM (VALUES (CONVERT(date, '20790606')), (CONVERT(date, '99991231'))) AS e (last)
        WHERE DATEDIFF(day, d.original, e.last) BETWEEN 1 AND d.shift)
   OR d.shift < 0 AND EXISTS (SELECT 1 FROM (VALUES (CONVERT(date, '00010101')), (CONVERT(date, '17530101')),
                             (CONVERT(date, '19000101'))) AS e (first)
        WHERE DATEDIFF(day, e.first, d.original) BETWEEN 1 AND -d.shift);
IF EXISTS (SELECT 1 FROM osdy_anon.day WHERE shift IS NULL)
    RAISERROR(N'The list \"day\" has days without a shift: nothing was copied.', 16, 1);";
