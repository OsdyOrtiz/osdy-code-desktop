//! The databases of a run: the temporary one from its backup, the mark that
//! says whose they are, the proof before dropping one, and the space.

use super::{Answer, Batch, MARK, Phase};
use crate::sql::results::ResultSet;
use crate::sql::scripts::{Missing, Restore};
use crate::sql::table_script::cell;
use crate::sql::{ident, literal};

fn batch(phase: Phase, purpose: &'static str, database: &str, name: &str, sql: String) -> Batch {
    Batch {
        phase,
        purpose,
        place: ident(name),
        database: database.into(),
        sql,
        answer: Answer::Nothing,
        may_fail: false,
    }
}

/// The batch that restores a backup as `target`, closed from the start.
///
/// Never over another database. `REPLACE` isn't there, but that isn't enough: a
/// backup of its same family overwrites one in `SIMPLE` recovery without it, so
/// the batch itself looks first. `moves` gives every file a new place.
pub fn restore(
    target: &str,
    path: &str,
    position: u32,
    moves: Vec<(String, String)>,
) -> Result<Batch, Missing> {
    if moves.is_empty() {
        return Err(Missing::Path);
    }
    let restore = Restore {
        target: target.into(),
        path: path.into(),
        position,
        moves,
        ..Restore::default()
    };
    let script = restore.script()?;
    let sql = script.strip_prefix("USE [master]\nGO\n");
    let sql = sql.and_then(|sql| sql.strip_suffix("STATS = 5;"));
    let sql = sql.ok_or(Missing::Database)?;
    let sql = format!(
        "IF DB_ID({}) IS NOT NULL
BEGIN
    RAISERROR(N'There is already a database with this name: nothing was restored.', 16, 1);
    RETURN;
END;
{sql}RESTRICTED_USER,\n    STATS = 5;",
        literal(target)
    );
    let purpose = "The temporary copy, with the real data";
    Ok(batch(Phase::Restore, purpose, "master", target, sql))
}

/// What goes right after: nothing of the restored one runs by itself or hides
/// rows, and it is marked. Until its mark is read back, it isn't the run's.
pub fn after_restore(target: &str, run: &str) -> Vec<Batch> {
    let name = ident(target);
    let own = |purpose, sql: &str| batch(Phase::Restore, purpose, target, target, sql.into());
    vec![
        batch(
            Phase::Restore,
            "Its options",
            "master",
            target,
            format!(
                "IF EXISTS (SELECT 1 FROM sys.databases WHERE name = {} AND is_read_only = 1)
    ALTER DATABASE {name} SET READ_WRITE WITH ROLLBACK IMMEDIATE;
ALTER DATABASE {name} SET RECOVERY SIMPLE;
DECLARE @level nvarchar(10) =
    (SELECT CONVERT(nvarchar(10), compatibility_level) FROM sys.databases WHERE name = N'master');
EXEC({} + @level);",
                literal(target),
                literal(&format!("ALTER DATABASE {name} SET COMPATIBILITY_LEVEL = "))
            ),
        ),
        own("Its triggers, off", "DISABLE TRIGGER ALL ON DATABASE;"),
        // Security policies came with SQL Server 2016.
        own(
            "Its security policies, off",
            "IF EXISTS (SELECT 1 FROM sys.all_objects WHERE name = N'security_policies')
    EXEC(N'DECLARE @sql nvarchar(max) = N'''';
SELECT @sql += N''ALTER SECURITY POLICY '' + QUOTENAME(s.name) + N''.'' + QUOTENAME(p.name)
             + N'' WITH (STATE = OFF);''
FROM sys.security_policies AS p JOIN sys.schemas AS s ON s.schema_id = p.schema_id
WHERE p.is_enabled = 1;
EXEC(@sql);');",
        ),
        mark(Phase::Restore, target, run),
        identify(Phase::Restore, target),
    ]
}

pub(super) fn mark(phase: Phase, database: &str, run: &str) -> Batch {
    batch(
        phase,
        "The mark of this run",
        database,
        database,
        format!(
            "EXEC sys.sp_addextendedproperty @name = N'{MARK}', @value = {};",
            literal(run)
        ),
    )
}

/// What proves, with the mark, that a database is the one that was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub id: u32,
    /// As `CONVERT(…, 126)` writes it.
    pub created: String,
    pub run: String,
}

pub(super) fn identify(phase: Phase, database: &str) -> Batch {
    Batch {
        answer: Answer::Identity,
        ..batch(
            phase,
            "Which one it is",
            database,
            database,
            format!(
                "SELECT d.database_id, CONVERT(nvarchar(30), d.create_date, 126) AS created,
       (SELECT CONVERT(nvarchar(36), value) FROM sys.extended_properties
        WHERE class = 0 AND name = N'{MARK}') AS run
FROM sys.databases AS d WHERE d.name = {};",
                literal(database)
            ),
        )
    }
}

/// `None` without a mark, too.
pub fn parse_identity(rows: &ResultSet) -> Option<Identity> {
    let row = rows.rows.first()?;
    Some(Identity {
        id: cell(row, 0)?.parse().ok()?,
        created: cell(row, 1)?.into(),
        run: cell(row, 2)?.into(),
    })
}

/// Drops a database of the run, the temporary or an unfinished new one. The
/// proof is in the same batch: without the run's mark and the time it was
/// created at, the server refuses. Online, as its files go with it.
pub fn drop_database(database: &str, made: &Identity) -> Batch {
    let (name, text) = (ident(database), literal(database));
    let mark = literal(&format!(
        "SELECT @found = CONVERT(nvarchar(36), value) FROM sys.extended_properties
      WHERE class = 0 AND name = N'{MARK}'"
    ));
    let sql = format!(
        "DECLARE @found nvarchar(36);
IF DATABASEPROPERTYEX({text}, N'Status') = N'ONLINE'
    EXEC {name}.sys.sp_executesql {mark}, N'@found nvarchar(36) OUTPUT', @found OUTPUT;
IF @found IS NULL OR @found <> {} OR NOT EXISTS (
    SELECT 1 FROM sys.databases WHERE name = {text}
      AND CONVERT(nvarchar(30), create_date, 126) = {})
BEGIN
    RAISERROR(N'This is not the database this run made: nothing was dropped.', 16, 1);
    RETURN;
END;
ALTER DATABASE {name} SET SINGLE_USER WITH ROLLBACK IMMEDIATE;
DROP DATABASE {name};",
        literal(&made.run),
        literal(&made.created)
    );
    batch(Phase::Drop, "With the real data", "master", database, sql)
}

/// The space of the disks a database has its files in, for [`parse_space`].
/// It asks for `VIEW SERVER STATE`.
pub fn space_query(database: &str) -> String {
    format!(
        "SELECT DISTINCT v.volume_mount_point, v.available_bytes, v.total_bytes
FROM sys.master_files AS f
CROSS APPLY sys.dm_os_volume_stats(f.database_id, f.file_id) AS v
WHERE f.database_id = DB_ID({});",
        literal(database)
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Space {
    pub volume: String,
    pub free: u64,
    pub total: u64,
}

impl Space {
    /// Nothing more is filled with this: under 5% or 2 GB.
    pub fn is_short(&self) -> bool {
        self.free < self.total / 20 || self.free < 2 << 30
    }
}

pub fn parse_space(rows: &ResultSet) -> Vec<Space> {
    let rows = rows.rows.iter().filter_map(|row| {
        Some(Space {
            volume: cell(row, 0)?.into(),
            free: cell(row, 1)?.parse().ok()?,
            total: cell(row, 2)?.parse().ok()?,
        })
    });
    rows.collect()
}

/// One number, in bytes: what the new database may take, its log included. The
/// largest index is built apart from the rows, and sorted.
pub fn size_query(source: &str) -> String {
    let db = ident(source);
    format!(
        "SELECT CONVERT(bigint, 8192 * (1.1 * COALESCE(SUM(i.used), 0) + 1.2 * COALESCE(MAX(i.used), 0))) AS bytes
FROM (SELECT SUM(a.used_pages) AS used
      FROM {db}.sys.partitions AS p
      JOIN {db}.sys.tables AS t ON t.object_id = p.object_id
      JOIN {db}.sys.allocation_units AS a ON a.container_id =
           CASE a.type WHEN 2 THEN p.partition_id ELSE p.hobt_id END
      GROUP BY p.object_id, p.index_id) AS i;"
    )
}
