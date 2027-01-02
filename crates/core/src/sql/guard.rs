//! What the Database screen asks about before a script runs: statements that
//! lose data when they are a mistake, and, on a connection marked as
//! production, anything that isn't only reading. A help against slips, not a
//! permission system: dynamic SQL and what a procedure does aren't seen, and
//! the server's permissions stay the only real limit.

use super::batches::{Batch, split};
use super::tokens::{Kind, Token, tokens};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Danger {
    /// `DROP TABLE`, with the word after `DROP`: the kind of object, or a
    /// constraint's own name.
    Drop(String),
    Truncate,
    DeleteAll,
    UpdateAll,
    Restore,
    /// `ALTER DATABASE … SET` that cuts people off: offline, for one or a few
    /// users, or closing what is open. And `sp_detach_db`.
    Unavailable,
    /// `ALTER DATABASE … SET RECOVERY SIMPLE`: its log can't be backed up from
    /// then on, and it can't be restored to a moment in time.
    EndsLogBackups,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub danger: Danger,
    /// The script's 0-based line.
    pub line: usize,
}

/// Words that can only start another statement.
const STARTS: &[&str] = &[
    "ALTER", "BACKUP", "BEGIN", "COMMIT", "CREATE", "DECLARE", "DELETE", "DENY", "DROP", "ELSE",
    "END", "EXEC", "EXECUTE", "GRANT", "IF", "INSERT", "MERGE", "PRINT", "RESTORE", "RETURN",
    "REVOKE", "ROLLBACK", "SELECT", "TRUNCATE", "UPDATE", "USE", "WHILE",
];

const WRITES: &[&str] = &[
    "ALTER",
    "BACKUP",
    "BULK",
    "CREATE",
    "DBCC",
    "DELETE",
    "DENY",
    "DISABLE",
    "DROP",
    "ENABLE",
    "EXEC",
    "EXECUTE",
    "GRANT",
    "INSERT",
    "INTO",
    "KILL",
    "MERGE",
    "OPENQUERY",
    "OPENROWSET",
    "RECONFIGURE",
    "RESTORE",
    "REVERT",
    "REVOKE",
    "SHUTDOWN",
    "TRUNCATE",
    "UPDATE",
    "UPDATETEXT",
    "WRITETEXT",
];

/// What a batch that only reads can start with. Any other first word is a
/// procedure called without `EXEC`.
const READS: &[&str] = &[
    "BEGIN",
    "COMMIT",
    "DECLARE",
    "IF",
    "PRINT",
    "RAISERROR",
    "ROLLBACK",
    "SELECT",
    "SET",
    "USE",
    "WAITFOR",
    "WHILE",
    "WITH",
];

/// The script's dangerous statements, in order.
pub fn findings(script: &str) -> Vec<Finding> {
    split(script).iter().flat_map(in_batch).collect()
}

/// Whether the script does anything besides reading.
pub fn writes(script: &str) -> bool {
    split(script).iter().any(|batch| {
        let tokens = tokens(&batch.sql);
        let calls = tokens
            .iter()
            .find(|token| !token.symbol(";") && !token.symbol("("))
            .is_some_and(|first| !first.is_any(READS));
        // `NEXT VALUE FOR` moves its sequence on.
        let next =
            |words: &[Token]| words[0].is("NEXT") && words[1].is("VALUE") && words[2].is("FOR");
        calls || tokens.iter().any(|token| token.is_any(WRITES)) || tokens.windows(3).any(next)
    })
}

/// Whether the script may change which objects a database holds, or their
/// columns: `CREATE`, `ALTER`, `DROP`, `SELECT … INTO` and `sp_rename`.
pub fn defines(script: &str) -> bool {
    split(script).iter().any(|batch| {
        let tokens = tokens(&batch.sql);
        // Whose `INTO` it would be: an `INSERT` fills what is there.
        let mut selects = false;
        tokens.iter().enumerate().any(|(at, token)| {
            if token.is_any(&["SELECT", "INSERT", "MERGE", "UPDATE", "DELETE", "FETCH"]) {
                selects = token.is("SELECT");
            }
            let renames = is_procedure(token, "sp_rename");
            token.is_any(&["CREATE", "ALTER", "DROP"])
                || renames
                || (selects && token.is("INTO") && !temporary(&tokens, at + 1))
        })
    })
}

fn is_procedure(token: &Token, name: &str) -> bool {
    is_name(token) && (token.text.trim_matches(['[', ']', '"'])).eq_ignore_ascii_case(name)
}

fn is_name(token: &Token) -> bool {
    matches!(token.kind, Kind::Word | Kind::Quoted)
}

/// Whether the name at `at` ends a call: after `EXEC`, or first in the batch.
fn called(tokens: &[Token], at: usize) -> bool {
    let mut first = at;
    // `master.dbo.`, `sys.`, and `master..`, which has no schema.
    while first > 0 && tokens[first - 1].symbol(".") {
        first -= 1;
        if first > 0 && is_name(&tokens[first - 1]) {
            first -= 1;
        }
    }
    // `EXEC @result = `
    if first > 1 && tokens[first - 1].symbol("=") {
        first -= 2;
    }
    first == 0 || tokens[first - 1].is_any(&["EXEC", "EXECUTE"])
}

fn in_batch(batch: &Batch) -> Vec<Finding> {
    let tokens = tokens(&batch.sql);
    if defines_module(&tokens) {
        return Vec::new();
    }
    (0..tokens.len())
        .filter_map(|at| {
            let danger = danger(&tokens, at)?;
            let before = &batch.sql[..tokens[at].start];
            Some(Finding {
                danger,
                line: batch.line + before.matches('\n').count(),
            })
        })
        .collect()
}

/// A procedure's body is stored, not run.
fn defines_module(tokens: &[Token]) -> bool {
    let mut words = tokens.iter();
    let creates = words
        .next()
        .is_some_and(|word| word.is_any(&["CREATE", "ALTER"]));
    creates
        && words
            .find(|word| !word.is_any(&["OR", "ALTER"]))
            .is_some_and(|word| word.is_any(&["FUNCTION", "PROC", "PROCEDURE", "TRIGGER", "VIEW"]))
}

fn danger(tokens: &[Token], at: usize) -> Option<Danger> {
    let token = &tokens[at];
    let next = tokens.get(at + 1);
    if is_procedure(token, "sp_detach_db") {
        return called(tokens, at).then_some(Danger::Unavailable);
    }
    if token.is("DROP") {
        // `ALTER ROLE … DROP MEMBER` loses no object.
        let what = next
            .filter(|next| matches!(next.kind, Kind::Word | Kind::Quoted) && !next.is("MEMBER"))?;
        // Only these can be temporary. `DROP TABLE #a, b`: one that isn't is
        // enough.
        let mut all_temporary = what.is_any(&["TABLE", "PROC", "PROCEDURE"]);
        let mut starts = true;
        for at in at + 2..tokens.len() {
            let token = &tokens[at];
            if token.symbol(";") || token.is_any(STARTS) {
                break;
            }
            if token.is_any(&["IF", "EXISTS"]) {
                continue;
            }
            all_temporary &= !starts || temporary(tokens, at);
            starts = token.symbol(",");
        }
        let word = match what.kind {
            Kind::Word => what.text.to_uppercase(),
            _ => what.text.to_owned(),
        };
        return (!all_temporary).then_some(Danger::Drop(word));
    }
    if token.is("TRUNCATE") {
        next.filter(|next| next.is("TABLE"))?;
        return (!temporary(tokens, at + 2)).then_some(Danger::Truncate);
    }
    if token.is("ALTER") {
        next.filter(|next| next.is("DATABASE"))?;
        let rest = &tokens[at + 2..];
        return match cuts_off(rest) {
            true => Some(Danger::Unavailable),
            false => ends_log_backups(rest).then_some(Danger::EndsLogBackups),
        };
    }
    if token.is("RESTORE") {
        return next
            .is_some_and(|next| next.is_any(&["DATABASE", "LOG"]))
            .then_some(Danger::Restore);
    }
    let whole = if token.is("DELETE") {
        Danger::DeleteAll
    } else if token.is("UPDATE") {
        // `UPDATE STATISTICS`, and `UPDATE(column)` in a trigger.
        if next.is_some_and(|next| next.is("STATISTICS") || next.symbol("(")) {
            return None;
        }
        Danger::UpdateAll
    } else {
        return None;
    };
    // `ON DELETE CASCADE`, `GRANT SELECT, UPDATE`, `WHEN MATCHED THEN DELETE`.
    let clause = &[
        "AFTER", "DENY", "FOR", "GRANT", "OF", "ON", "REVOKE", "THEN",
    ];
    let previous = at.checked_sub(1).map(|at| &tokens[at]);
    if previous.is_some_and(|token| token.is_any(clause) || token.symbol(",")) {
        return None;
    }
    let mut depth = 0;
    let mut target = None;
    for (at, token) in tokens.iter().enumerate().skip(at + 1) {
        if token.symbol("(") {
            depth += 1;
        } else if token.symbol(")") {
            depth -= 1;
        } else if depth == 0 {
            if token.symbol(";") || token.is_any(STARTS) {
                break;
            }
            if token.is("WHERE") {
                return None;
            }
            if target.is_none() && !token.is_any(&["TOP", "PERCENT", "FROM"]) && !number(token) {
                target = Some(at);
            }
        }
    }
    (!target.is_some_and(|at| temporary(tokens, at))).then_some(whole)
}

/// Whether what follows `ALTER DATABASE` leaves people without it.
fn cuts_off(rest: &[Token]) -> bool {
    const STATES: &[&str] = &["OFFLINE", "EMERGENCY", "SINGLE_USER", "RESTRICTED_USER"];
    // Its name comes first, and can be any word.
    let Some(set) = rest.get(1).filter(|word| word.is("SET")) else {
        return false;
    };
    let mut before = set;
    for token in &rest[2..] {
        // `ROLLBACK` would start another statement.
        if token.is_any(STATES) || token.is("ROLLBACK") && before.is("WITH") {
            return true;
        }
        if token.symbol(";") || token.is_any(STARTS) {
            return false;
        }
        before = token;
    }
    false
}

/// Whether what follows `ALTER DATABASE` sets the `SIMPLE` recovery model.
fn ends_log_backups(rest: &[Token]) -> bool {
    if !rest.get(1).is_some_and(|word| word.is("SET")) {
        return false;
    }
    let mut statement = rest[2..]
        .iter()
        .take_while(|token| !token.symbol(";") && !token.is_any(STARTS));
    statement.any(|token| token.is("RECOVERY")) && statement.next().is_some_and(|w| w.is("SIMPLE"))
}

fn number(token: &Token) -> bool {
    token.text.bytes().all(|b| b.is_ascii_digit())
}

/// `#temp`, `[#temp]` and `@variable`: gone with the session anyway.
/// Not the `[#database]` a longer name starts with.
fn temporary(tokens: &[Token], at: usize) -> bool {
    let Some(token) = tokens.get(at) else {
        return false;
    };
    if tokens.get(at + 1).is_some_and(|next| next.symbol(".")) {
        return false;
    }
    match token.kind {
        Kind::Word => token.text.starts_with(['#', '@']),
        Kind::Quoted => token.text[1..].starts_with('#'),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dangers(script: &str) -> Vec<Danger> {
        findings(script).into_iter().map(|f| f.danger).collect()
    }

    #[test]
    fn statements_that_lose_data_are_found() {
        for (script, danger) in [
            ("DROP TABLE dbo.a", Danger::Drop("TABLE".into())),
            (
                "drop database if exists [a]",
                Danger::Drop("DATABASE".into()),
            ),
            ("ALTER TABLE a DROP COLUMN b", Danger::Drop("COLUMN".into())),
            ("DROP INDEX IX ON dbo.a", Danger::Drop("INDEX".into())),
            (
                "ALTER TABLE a DROP CONSTRAINT b",
                Danger::Drop("CONSTRAINT".into()),
            ),
            ("ALTER TABLE a DROP [PK_a]", Danger::Drop("[PK_a]".into())),
            ("DROP TABLE #a, dbo.b", Danger::Drop("TABLE".into())),
            // Only tables and procedures can be temporary, by their own name.
            ("DROP DATABASE [#a]", Danger::Drop("DATABASE".into())),
            ("DROP INDEX [#a] ON b", Danger::Drop("INDEX".into())),
            ("DROP TABLE #a, [#b].dbo.c", Danger::Drop("TABLE".into())),
            ("TRUNCATE TABLE [#a].dbo.b", Danger::Truncate),
            ("DELETE [#a].dbo.b", Danger::DeleteAll),
            ("TRUNCATE TABLE a", Danger::Truncate),
            ("DELETE FROM a", Danger::DeleteAll),
            ("DELETE TOP (10) a", Danger::DeleteAll),
            ("UPDATE a SET b = 1", Danger::UpdateAll),
            ("RESTORE DATABASE a FROM DISK = N'x'", Danger::Restore),
            // The next statement's WHERE isn't this one's.
            ("DELETE a SELECT * FROM b WHERE c = 1", Danger::DeleteAll),
            (
                "UPDATE a SET b = (SELECT 1 FROM c WHERE d = 1)",
                Danger::UpdateAll,
            ),
            ("DELETE a -- WHERE b = 1", Danger::DeleteAll),
            ("UPDATE a SET [where] = 'WHERE'", Danger::UpdateAll),
        ] {
            assert_eq!(dangers(script), [danger], "{script}");
        }
    }

    #[test]
    fn a_database_that_stops_being_available_is_found_once() {
        for script in [
            "ALTER DATABASE a SET OFFLINE",
            "alter database [a] set offline with rollback immediate",
            "ALTER DATABASE CURRENT SET EMERGENCY;",
            "ALTER DATABASE a SET SINGLE_USER WITH NO_WAIT",
            "ALTER DATABASE a SET RESTRICTED_USER",
            "ALTER DATABASE a SET READ_ONLY WITH ROLLBACK AFTER 5 SECONDS",
            "EXEC sp_detach_db @dbname = N'a'",
            "execute SP_DETACH_DB 'a', 'true'",
            "sp_detach_db 'a'",
            "SELECT 1\nGO\n[master]..[sp_detach_db] a",
            "SELECT 1; EXEC master.dbo.sp_detach_db 'a'",
            "EXEC master..sp_detach_db 'a'",
            "EXEC sys.[sp_detach_db] 'a'",
            "EXEC [master].\"sys\" . sp_detach_db 'a'",
            "DECLARE @r int; EXEC @r = sys.sp_detach_db 'a'",
        ] {
            assert_eq!(dangers(script), [Danger::Unavailable], "{script}");
        }
        for script in [
            "ALTER DATABASE a SET ONLINE",
            "ALTER DATABASE a SET MULTI_USER",
            "ALTER DATABASE a SET RECOVERY BULK_LOGGED; SELECT 1 AS offline, 2 AS simple",
            "ALTER DATABASE a SET READ_ONLY WITH NO_WAIT",
            "ALTER DATABASE a SET RECOVERY FULL ROLLBACK",
            "ALTER DATABASE [offline] MODIFY NAME = b",
            "ALTER DATABASE [a] SET RECOVERY FULL -- OFFLINE",
            "ALTER TABLE a SET (LOCK_ESCALATION = AUTO)",
            "EXEC sp_helptext 'sp_detach_db'",
            "EXEC sp_helptext sp_detach_db",
            "GRANT EXECUTE ON sp_detach_db TO b",
            "SELECT [sp_detach_db] FROM a -- EXEC sp_detach_db",
            "CREATE PROCEDURE p AS EXEC sp_detach_db 'a'",
            "EXEC sp_attach_db 'a', N'x'",
        ] {
            assert_eq!(dangers(script), [], "{script}");
        }
    }

    #[test]
    fn a_recovery_model_that_ends_the_logs_backups_is_found() {
        for script in [
            "ALTER DATABASE a SET RECOVERY SIMPLE",
            "alter database [simple] set recovery simple with no_wait;",
            "ALTER DATABASE CURRENT SET AUTO_CLOSE OFF, RECOVERY SIMPLE",
        ] {
            assert_eq!(dangers(script), [Danger::EndsLogBackups], "{script}");
        }
        for script in [
            "ALTER DATABASE a SET RECOVERY FULL; SELECT 1 AS simple",
            "ALTER DATABASE simple SET RECOVERY FULL",
            "ALTER DATABASE a SET RECOVERY FULL -- SIMPLE",
            "SELECT recovery, simple FROM a",
            // It loses nothing. It does write: see `writes`.
            "DBCC SHRINKFILE (N'a_log', 256)",
            "DBCC SHRINKDATABASE (a)",
        ] {
            assert_eq!(dangers(script), [], "{script}");
        }
    }

    #[test]
    fn everyday_statements_are_not() {
        for script in [
            "SELECT * FROM a",
            "DELETE FROM a WHERE b = 1",
            "UPDATE a SET b = 1 FROM a JOIN c ON a.i = c.i WHERE c.d = 1",
            "UPDATE STATISTICS a",
            "DROP TABLE IF EXISTS #t",
            "DROP TABLE #t, [#u] SELECT 1",
            "TRUNCATE TABLE #t",
            "DELETE @t",
            "DELETE FROM [#t]",
            "GRANT SELECT, UPDATE, DELETE ON a TO b",
            "CREATE TABLE a(i int REFERENCES b(i) ON DELETE CASCADE ON UPDATE CASCADE)",
            "CREATE OR ALTER PROCEDURE p AS DELETE FROM a; DROP TABLE b",
            "ALTER ROLE r DROP MEMBER m",
            "MERGE a USING b ON a.i = b.i WHEN MATCHED THEN UPDATE SET i = 1;",
            "RESTORE FILELISTONLY FROM DISK = N'x'",
            // Neither takes the place of a database that is there.
            "CREATE DATABASE a",
            "CREATE DATABASE a ON (FILENAME = N'x') FOR ATTACH_REBUILD_LOG",
            "SELECT 'DROP TABLE a' /* DELETE a */",
        ] {
            assert_eq!(dangers(script), [], "{script}");
        }
    }

    #[test]
    fn a_script_that_changes_what_the_database_holds_is_told() {
        for script in [
            "CREATE TABLE a(i int)",
            "SELECT 1\nGO\nalter table a ADD b int",
            "IF 1 = 1 DROP VIEW v",
            "SELECT * INTO b FROM a",
            "EXEC sp_rename 'a', 'b'",
            "sys.[sp_rename] 'a', 'b'",
        ] {
            assert!(defines(script), "{script}");
        }
        for script in [
            "",
            "INSERT INTO a SELECT * FROM b",
            "SELECT [create], 'DROP TABLE a' FROM a -- ALTER",
            "SELECT * INTO #t FROM a",
            "SELECT 1; UPDATE a SET b = 1 OUTPUT deleted.b INTO @t WHERE c = 1",
            "MERGE INTO a USING b ON a.i = b.i WHEN MATCHED THEN DELETE;",
        ] {
            assert!(!defines(script), "{script}");
        }
    }

    #[test]
    fn a_finding_knows_its_line_in_the_whole_script() {
        let script = "SELECT 1\nGO\n\nSELECT 2\nDELETE a";
        assert_eq!(findings(script)[0].line, 4);
    }

    #[test]
    fn only_reading_scripts_run_unasked_on_production() {
        for script in [
            "SELECT * FROM a",
            "USE b\nGO\nWITH c AS (SELECT 1 x) SELECT * FROM c",
            "DECLARE @a int = 1; IF @a = 1 PRINT 'update'",
            "SELECT next, value FROM a",
            "",
        ] {
            assert!(!writes(script), "{script}");
        }
        for script in [
            "INSERT a VALUES (1)",
            "SELECT * INTO b FROM a",
            "EXEC p",
            "sp_rename 'a', 'b'",
            "SELECT 1\nGO\n[dbo].[p]",
            "ALTER LOGIN a DISABLE",
            "SELECT NEXT VALUE FOR dbo.s",
            "CREATE PROCEDURE p AS SELECT 1",
            "CREATE DATABASE a ON (FILENAME = N'x') FOR ATTACH",
            "DBCC SHRINKFILE (N'a_log', 256)",
            "dbcc shrinkdatabase (a, TRUNCATEONLY)",
            "ALTER DATABASE a SET RECOVERY SIMPLE",
            "ALTER DATABASE a SET RECOVERY FULL",
        ] {
            assert!(writes(script), "{script}");
        }
    }
}
