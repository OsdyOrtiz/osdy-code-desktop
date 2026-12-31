//! The batches that write an import: all of it or nothing.

use std::collections::BTreeSet;

use super::columns::{Check, Destination, Fill, Import, PrimaryKey, Target, check, check_rows};
use super::{Row, Table};
use crate::sql::batches::Batch;
use crate::sql::rows::{Kind, WRITTEN};
use crate::sql::{ident, literal, qualified};

/// What an `INSERT … VALUES` takes.
pub const MAX_ROWS: usize = 1000;
/// About how many bytes a batch has at most. A longer row goes alone.
pub const MAX_BATCH: usize = 512 * 1024;

/// Undoes an import that stopped halfway, and nothing else: to send whenever
/// the batches didn't reach their end. Closing the connection does the same.
pub const UNDO: &str = "IF @@TRANCOUNT > 0 AND OBJECT_ID(N'tempdb..#osdy_import') IS NOT NULL
    ROLLBACK TRANSACTION;";

/// The batches of an import, one at a time. To send in order on a connection
/// of its own, stopping at the first one with an error; then, or if someone
/// cancels between two of them, [`UNDO`]. Only [`WRITTEN`] says that it was
/// done: a connection lost during the last batch can have written it or not.
///
/// - The first one refuses a session with a transaction open, as
///   [`rows::script`](crate::sql::rows::script) does and for the same reason,
///   and opens the one that all the others share. With `XACT_ABORT`, an error
///   or a cancel undoes it all, the new table too.
/// - An error in one batch doesn't stop the server from running the next, and
///   some, as one of syntax, don't undo anything. So `#osdy_import`, which
///   exists only as long as the transaction does, counts batches and rows:
///   each batch refuses to run without it or out of its turn, and the last one
///   commits only if every row is there.
/// - A `varchar` turns what its code page lacks into `?` without a word, so a
///   batch checks those characters before writing them.
pub struct Batches<'a> {
    writer: Writer<'a>,
    rows: &'a [Row],
    total: usize,
    /// Batches given so far.
    step: usize,
    done: bool,
}

/// Everything to write, once every value is known to fit.
pub fn batches<'a>(table: &'a Table, import: &'a Import) -> Result<Batches<'a>, Check> {
    let check = check(table, import);
    if !check.is_ok() {
        return Err(check);
    }
    Ok(Batches {
        writer: Writer::new(import),
        rows: &table.rows,
        total: table.rows.len(),
        step: 0,
        done: false,
    })
}

impl Batches<'_> {
    /// The rows in the batches given so far.
    pub fn given(&self) -> usize {
        self.total - self.rows.len()
    }
}

impl Iterator for Batches<'_> {
    type Item = Batch;

    fn next(&mut self) -> Option<Batch> {
        if self.done {
            return None;
        }
        let sql = if self.step == 0 {
            self.writer.first()
        } else if self.rows.is_empty() {
            self.done = true;
            self.writer.last(self.step, self.total)
        } else {
            let (sql, taken) = self
                .writer
                .insert(self.step, self.rows, MAX_ROWS, MAX_BATCH);
            self.rows = &self.rows[taken..];
            sql
        };
        self.step += 1;
        Some(Batch {
            sql,
            line: 0,
            count: 1,
        })
    }
}

/// The script with only its first rows, to read. It says so, and running it
/// writes nothing unless it has them all. `Err` when it can't be written, or
/// those rows can't: only they are checked.
pub fn preview(table: &Table, import: &Import) -> Result<String, Check> {
    const ROWS: usize = 5;
    const BYTES: usize = 8 * 1024;
    let first = &table.rows[..table.rows.len().min(ROWS)];
    let check = check_rows(table, first, import);
    if !check.is_ok() {
        return Err(check);
    }
    let writer = Writer::new(import);
    let total = table.rows.len();
    let (insert, shown) = writer.insert(1, first, ROWS, BYTES);
    // The first row goes whatever its length: here it wouldn't be read.
    let (insert, shown) = if insert.len() > 2 * BYTES {
        (String::new(), 0)
    } else {
        (insert, shown)
    };
    let mut script = String::new();
    if shown < total {
        script.push_str(&format!(
            "-- Shortened, to read it: {} of {} rows. They are sent in several batches,\n\
             -- all of them or none.\n",
            thousands(shown),
            thousands(total)
        ));
    }
    script.push_str(&writer.first());
    script.push_str("\nGO\n");
    if shown > 0 {
        script.push_str(&insert);
        script.push('\n');
    }
    if shown < total {
        let more = thousands(total - shown);
        script.push_str(&format!("-- … {more} more rows\n"));
    }
    script.push_str("GO\n");
    script.push_str(&writer.last(2, total));
    Ok(script)
}

/// `24,310`.
fn thousands(number: usize) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

struct Writer<'a> {
    import: &'a Import,
    title: String,
    /// The ones that are filled.
    targets: Vec<(Target<'a>, Fill)>,
}

impl<'a> Writer<'a> {
    fn new(import: &'a Import) -> Self {
        let targets = import.targets().into_iter();
        let filled = targets.filter_map(|target| target.fill.map(|fill| (target, fill)));
        Self {
            import,
            title: format!(
                "{}.{}",
                ident(&import.database),
                qualified(&import.schema, &import.table)
            ),
            targets: filled.collect(),
        }
    }

    fn first(&self) -> String {
        // `ANSI_WARNINGS`: a text that is too long is an error, never cut.
        let mut sql = String::from(
            "IF @@TRANCOUNT > 0 OR (@@OPTIONS & 2) <> 0
BEGIN
    -- Stopping halfway would undo that transaction too.
    RAISERROR(N'Nothing was written: this session has a transaction open, \
             or IMPLICIT_TRANSACTIONS on.', 16, 1);
    RETURN;
END;
SET XACT_ABORT, NOCOUNT, ANSI_WARNINGS ON;
BEGIN TRANSACTION;
-- What is written so far. It goes away with the transaction.
CREATE TABLE #osdy_import (batch int NOT NULL, written bigint NOT NULL);
INSERT INTO #osdy_import (batch, written) VALUES (0, 0);",
        );
        if let Destination::New(new) = &self.import.to {
            let mut lines = Vec::new();
            if let Some(id) = &new.id {
                lines.push(format!("{} int IDENTITY(1,1) NOT NULL", ident(id)));
            }
            for target in self.import.targets() {
                let null = if target.nullable { "NULL" } else { "NOT NULL" };
                lines.push(format!("{} {} {null}", ident(target.name), target.declared));
            }
            let key: Vec<_> = match &new.primary {
                PrimaryKey::None => Vec::new(),
                PrimaryKey::Id => new.id.iter().map(|id| ident(id)).collect(),
                PrimaryKey::Columns(key) => {
                    let names = key.iter().map(|at| ident(&new.columns[*at].name));
                    names.collect()
                }
            };
            if !key.is_empty() {
                lines.push(format!("PRIMARY KEY ({})", key.join(", ")));
            }
            sql.push_str(&format!(
                "\n\nCREATE TABLE {} (\n    {}\n);",
                self.title,
                lines.join(",\n    ")
            ));
        }
        sql
    }

    /// What a batch after the first starts with. Without the import's own
    /// table there is nothing to undo, and the session's transaction, if it
    /// has one, is someone else's: `THROW` could undo that.
    fn turn(&self, condition: &str) -> String {
        format!(
            "IF OBJECT_ID(N'tempdb..#osdy_import') IS NULL
BEGIN
    RAISERROR(N'Nothing was written: the import had already stopped.', 16, 1);
    RETURN;
END;
IF @@TRANCOUNT <> 1 OR NOT EXISTS (SELECT 1 FROM #osdy_import WHERE {condition})
    THROW 50000, N'A part of the import is missing. Nothing was written.', 1;
"
        )
    }

    /// The rows that fit in a batch, at least one, and how many they are.
    fn insert(&self, step: usize, rows: &[Row], most: usize, bytes: usize) -> (String, usize) {
        let mut values = String::new();
        let mut taken = 0;
        // What a `varchar` may lack, for each column.
        let mut unsure = vec![BTreeSet::new(); self.targets.len()];
        for row in rows.iter().take(most) {
            let start = values.len();
            values.push_str(if taken == 0 { "\n    (" } else { ",\n    (" });
            for (at, (target, fill)) in self.targets.iter().enumerate() {
                if at > 0 {
                    values.push_str(", ");
                }
                // `check` wrote every one of them before.
                let written = target.write(row.cell(fill.column), *fill);
                let written = written.expect("an import with values that don't fit");
                match written {
                    Some(written) => values.push_str(&written),
                    // The column's type comes from all of its values here, and
                    // a number, as NULL alone may be, isn't made one of these.
                    None if taken == 0 && !becomes_a(target.kind) => {
                        values.push_str(&format!("CAST(NULL AS {})", target.declared));
                    }
                    None => values.push_str("NULL"),
                }
            }
            values.push(')');
            if taken > 0 && values.len() > bytes {
                values.truncate(start);
                break;
            }
            taken += 1;
            for ((target, fill), unsure) in self.targets.iter().zip(&mut unsure) {
                if matches!(target.kind, Kind::Text { unicode: false, .. }) {
                    let text = row.cell(fill.column).text();
                    unsure.extend(text.chars().filter(|c| !c.is_ascii()));
                }
            }
        }

        let lines = &rows[..taken];
        let lines = [lines.first(), lines.last()].map(|row| row.map_or(0, |row| row.line));
        let mut sql = format!("-- Lines {} to {} of the file.\n", lines[0], lines[1]);
        sql.push_str(&self.turn(&format!("batch = {}", step - 1)));
        for ((target, _), unsure) in self.targets.iter().zip(&unsure) {
            if !unsure.is_empty() {
                sql.push_str(&target.keeps(unsure));
            }
        }
        // Only for as long as it is needed: a session has it on for one table.
        let identity = |on: &str| {
            if self.import.fills_identity() {
                format!("SET IDENTITY_INSERT {} {on};\n", self.title)
            } else {
                String::new()
            }
        };
        let names: Vec<_> = self.targets.iter().map(|(t, _)| ident(t.name)).collect();
        sql.push_str(&format!(
            "{}INSERT INTO {} ({})\nVALUES{values};\n\
             UPDATE #osdy_import SET batch = {step}, written = written + @@ROWCOUNT;{}",
            identity("ON"),
            self.title,
            names.join(", "),
            match identity("OFF").trim_end() {
                "" => String::new(),
                off => format!("\n{off}"),
            }
        ));
        (sql, taken)
    }

    fn last(&self, step: usize, total: usize) -> String {
        format!(
            "{}DROP TABLE #osdy_import;\nCOMMIT TRANSACTION;\nPRINT {};",
            self.turn(&format!("batch = {} AND written = {total}", step - 1)),
            literal(WRITTEN)
        )
    }
}

impl Target<'_> {
    /// Stops unless the column's code page has all of these characters.
    fn keeps(&self, characters: &BTreeSet<char>) -> String {
        let text = literal(&characters.iter().collect::<String>());
        // A bare word: there is no way to quote it.
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let known = !self.collation.is_empty() && self.collation.chars().all(word);
        let collate = if known {
            format!(" COLLATE {}", self.collation)
        } else {
            String::new()
        };
        let message = format!(
            "{} is {}, which can't hold some characters of these rows. Nothing was written.",
            ident(self.name).replace(char::is_control, " "),
            self.declared
        );
        format!(
            "IF CONVERT(varbinary(max), CONVERT(nvarchar(max), CONVERT(varchar(max), {text}{collate})))
    <> CONVERT(varbinary(max), CONVERT(nvarchar(max), {text}))
    THROW 50000, {}, 1;\n",
            // A lone % would start a mark, as in RAISERROR.
            literal(&message.replace('%', "%%"))
        )
    }
}

/// Whether the server turns a number into this kind by itself.
fn becomes_a(kind: Kind) -> bool {
    !matches!(
        kind,
        Kind::Date | Kind::Time(_) | Kind::DateTime2(_) | Kind::DateTimeOffset(_) | Kind::Guid
    )
}
