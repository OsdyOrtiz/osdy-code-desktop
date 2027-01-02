//! The databases of a run: the temporary one from its backup, the mark that
//! says whose they are, the proof before dropping one, and the space.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::{Answer, Batch, Collation, MARK, Phase, Problem, Trouble};
use crate::sql::results::ResultSet;
use crate::sql::scripts::{BackupFile, Missing, Restore, same_path};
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

/// The batch that restores a backup as `target`, closed from the start, and
/// says which one it made: its answer is for [`parse_identity`].
///
/// Never over another database. `REPLACE` isn't there, but that isn't enough: a
/// backup of its same family overwrites one in `SIMPLE` recovery without it, so
/// the batch itself looks first ([`Restore::script`]). Every one of `files` has a new place of its own
/// in `moves`: the others would go where the original's are.
pub fn restore(
    target: &str,
    run: &str,
    path: &str,
    position: u32,
    files: &[BackupFile],
    moves: Vec<(String, String)>,
) -> Result<Batch, Missing> {
    let places: HashSet<_> = moves.iter().map(|(_, to)| to.to_lowercase()).collect();
    let moved = |file: &BackupFile| {
        let to = moves.iter().find(|(logical, _)| *logical == file.logical);
        to.is_some_and(|(_, to)| !same_path(to, &file.physical))
    };
    if files.is_empty() || places.len() != files.len() || !files.iter().all(moved) {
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
    let (name, text) = (ident(target), literal(target));
    // Its own triggers would run with the mark.
    let sql = format!(
        "{sql}RESTRICTED_USER,\n    STATS = 5;
IF @@ERROR <> 0 RETURN;
IF EXISTS (SELECT 1 FROM sys.databases WHERE name = {text} AND is_read_only = 1)
    ALTER DATABASE {name} SET READ_WRITE WITH ROLLBACK IMMEDIATE;
EXEC {name}.sys.sp_executesql N'DISABLE TRIGGER ALL ON DATABASE;';
{}",
        mark_and_identify(target, run)
    );
    let purpose = "The temporary copy, with the real data";
    Ok(Batch {
        answer: Answer::Identity,
        ..batch(Phase::Restore, purpose, "master", target, sql)
    })
}

/// Makes an empty database, closed and marked, and says which one it is. The
/// server decides whether its name is taken; in the same batch it is closed and
/// marked, so nobody finds it otherwise.
pub(in crate::sql::anonymize) fn create(
    phase: Phase,
    purpose: &'static str,
    database: &str,
    collation: &Collation,
    run: &str,
) -> Batch {
    let name = ident(database);
    let sql = format!(
        "IF DB_ID({}) IS NOT NULL
BEGIN
    RAISERROR(N'There is already a database with this name: nothing was created.', 16, 1);
    RETURN;
END;
CREATE DATABASE {name} COLLATE {};
IF @@ERROR <> 0 RETURN;
ALTER DATABASE {name} SET RESTRICTED_USER WITH ROLLBACK IMMEDIATE;
{}",
        literal(database),
        collation.name(),
        mark_and_identify(database, run)
    );
    Batch {
        answer: Answer::Identity,
        ..batch(phase, purpose, "master", database, sql)
    }
}

/// Opens a database to everyone. Without its mark, which goes last, it isn't of
/// the run any more.
pub(in crate::sql::anonymize) fn open(database: &str, made: &Identity) -> Vec<Batch> {
    let name = ident(database);
    let open = format!("ALTER DATABASE {name} SET MULTI_USER;");
    let unmark = format!("EXEC {name}.sys.sp_dropextendedproperty @name = N'{MARK}';");
    let all = [("Open to everyone", open), ("Without its mark", unmark)];
    let batches = all.map(|(purpose, sql)| {
        let mut batch = batch(Phase::Open, purpose, "master", database, sql);
        prove(&mut batch, database, made);
        batch
    });
    batches.into()
}

/// A snapshot of a live database. It can't have a mark: what it is of, its
/// number and its time say which one it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Photo {
    pub name: String,
    pub id: u32,
    pub created: String,
    /// The number of its source.
    pub of: u32,
}

/// The snapshot `photo` of `database`, whose data files are `files` (logical
/// and physical name), for [`parse_photo`]. Its own go beside them.
pub fn take_photo(photo: &str, database: &str, files: &[(String, String)]) -> Batch {
    let suffix = photo.rsplit('_').next().unwrap_or_default();
    let files = files.iter().map(|(logical, physical)| {
        let own = format!("{physical}.{suffix}.ss");
        format!("(NAME = {}, FILENAME = {})", ident(logical), literal(&own))
    });
    let (name, text) = (ident(photo), literal(photo));
    let sql = format!(
        "IF DB_ID({text}) IS NOT NULL
BEGIN
    RAISERROR(N'There is already a database with this name: nothing was created.', 16, 1);
    RETURN;
END;
CREATE DATABASE {name} ON {}
AS SNAPSHOT OF {};
IF @@ERROR <> 0 RETURN;
SELECT database_id, CONVERT(nvarchar(30), create_date, 126) AS created, source_database_id
FROM sys.databases WHERE name = {text};",
        files.collect::<Vec<_>>().join(",\n    "),
        ident(database)
    );
    Batch {
        answer: Answer::Identity,
        ..batch(
            Phase::Restore,
            "The source as it is now",
            "master",
            photo,
            sql,
        )
    }
}

pub fn parse_photo(name: &str, rows: &ResultSet) -> Option<Photo> {
    let row = rows.rows.first()?;
    Some(Photo {
        name: name.into(),
        id: cell(row, 0)?.parse().ok()?,
        created: cell(row, 1)?.into(),
        of: cell(row, 2)?.parse().ok()?,
    })
}

/// Dropping it never touches its source.
pub fn drop_photo(photo: &Photo) -> Batch {
    let test = format!(
        "source_database_id = {} AND database_id = {}\n      \
         AND CONVERT(nvarchar(30), create_date, 126) = {}",
        photo.of,
        photo.id,
        literal(&photo.created)
    );
    let drop = format!("DROP DATABASE {};", ident(&photo.name));
    dropped(
        &photo.name,
        format!("{}{drop}", only_if(&photo.name, &test)),
    )
}

/// Drops one that has no proof, as one left half restored, because a person
/// wrote its name. Only the one they saw: by its number and its time.
pub(in crate::sql::anonymize) fn drop_seen(database: &str, id: u32, created: &str) -> Batch {
    let test = format!(
        "database_id = {id}\n      AND CONVERT(nvarchar(30), create_date, 126) = {}",
        literal(created)
    );
    let name = ident(database);
    // One that isn't online takes no options; offline, its files would stay.
    let sql = format!(
        "{}IF DATABASEPROPERTYEX({}, N'Status') = N'ONLINE' AND DB_ID({}) NOT IN
    (SELECT database_id FROM sys.databases WHERE source_database_id IS NOT NULL)
BEGIN
{}END;
DROP DATABASE {name};",
        only_if(database, &format!("{test} AND state <> 6")),
        literal(database),
        literal(database),
        alone(database, id, created, None)
    );
    dropped(database, sql)
}

/// Takes a database for this session alone, from inside it: while the session
/// is there nobody can rename it, so what is looked at is what is closed, and
/// another's is never altered. The session is out again when the text ends, and
/// another may take the name: the rest of the batch goes on only with the one
/// that was taken.
fn alone(database: &str, id: u32, created: &str, run: Option<&str>) -> String {
    let created = literal(created);
    let marked = run.map(|run| {
        format!(
            "\n    AND EXISTS (SELECT 1 FROM sys.extended_properties WHERE class = 0 AND name = N'{MARK}'
      AND CONVERT(nvarchar(36), value) = {})",
            literal(run)
        )
    });
    let take = format!(
        "USE {};
IF DB_ID() = {id}
    AND EXISTS (SELECT 1 FROM sys.databases WHERE database_id = DB_ID()
      AND CONVERT(nvarchar(30), create_date, 126) = {created}){}
    ALTER DATABASE CURRENT SET SINGLE_USER WITH ROLLBACK IMMEDIATE;",
        ident(database),
        marked.unwrap_or_default()
    );
    format!(
        "EXEC ({});
IF NOT EXISTS (SELECT 1 FROM sys.databases WHERE name = {} AND database_id = {id}
      AND CONVERT(nvarchar(30), create_date, 126) = {created} AND user_access = 1)
BEGIN
    RAISERROR(N'It could not be taken, or another database has this name now: it was not dropped.', 16, 1);
    RETURN;
END;
",
        literal(&take),
        literal(database)
    )
}

/// What refuses the rest of its batch unless the database called so passes.
fn only_if(database: &str, test: &str) -> String {
    format!(
        "IF NOT EXISTS (SELECT 1 FROM sys.databases WHERE name = {} AND {test})
BEGIN
    RAISERROR(N'This is not the database this run made: nothing was done.', 16, 1);
    RETURN;
END;
",
        literal(database)
    )
}

/// The batch of a `DROP`, which says whether it is gone.
fn dropped(database: &str, sql: String) -> Batch {
    let there = Problem {
        trouble: Trouble::StillThere,
        place: ident(database),
        columns: Vec::new(),
    };
    let sql = format!(
        "{sql}\nSELECT COUNT_BIG(*) AS n0 FROM sys.databases WHERE name = {};",
        literal(database)
    );
    Batch {
        answer: Answer::Counts(vec![there]),
        ..batch(Phase::Drop, "With the real data", "master", database, sql)
    }
}

/// Takes the lists out, so they can be made again.
pub(super) const NO_LISTS: &str = "DECLARE @sql nvarchar(max) = N'';
SELECT @sql += N'DROP TABLE osdy_anon.' + QUOTENAME(t.name) + N';'
FROM sys.tables AS t JOIN sys.schemas AS s ON s.schema_id = t.schema_id WHERE s.name = N'osdy_anon';
EXEC (@sql);
IF SCHEMA_ID(N'osdy_anon') IS NOT NULL EXEC (N'DROP SCHEMA osdy_anon;');";

/// What goes right after: nothing of the restored one hides rows, and its log
/// stays small.
pub fn after_restore(target: &str, made: &Identity) -> Vec<Batch> {
    let name = ident(target);
    let mut batches = vec![
        batch(
            Phase::Restore,
            "Its options",
            "master",
            target,
            format!(
                "ALTER DATABASE {name} SET RECOVERY SIMPLE;
DECLARE @level nvarchar(10) =
    (SELECT CONVERT(nvarchar(10), compatibility_level) FROM sys.databases WHERE name = N'master');
EXEC({} + @level);",
                literal(&format!("ALTER DATABASE {name} SET COMPATIBILITY_LEVEL = "))
            ),
        ),
        // Security policies came with SQL Server 2016.
        batch(
            Phase::Restore,
            "Its security policies, off",
            target,
            target,
            "IF EXISTS (SELECT 1 FROM sys.all_objects WHERE name = N'security_policies')
    EXEC(N'DECLARE @sql nvarchar(max) = N'''';
SELECT @sql += N''ALTER SECURITY POLICY '' + QUOTENAME(s.name) + N''.'' + QUOTENAME(p.name)
             + N'' WITH (STATE = OFF);''
FROM sys.security_policies AS p JOIN sys.schemas AS s ON s.schema_id = p.schema_id
WHERE p.is_enabled = 1;
EXEC(@sql);');"
                .into(),
        ),
    ];
    for batch in &mut batches {
        prove(batch, target, made);
    }
    batches
}

/// Marks a database that the same batch has just made, over the mark that a
/// backup of another run would bring, and says which one it is.
pub(super) fn mark_and_identify(database: &str, run: &str) -> String {
    let identify = format!(
        "IF EXISTS (SELECT 1 FROM sys.extended_properties WHERE class = 0 AND name = N'{MARK}')
    EXEC sys.sp_dropextendedproperty @name = N'{MARK}';
EXEC sys.sp_addextendedproperty @name = N'{MARK}', @value = {};
SELECT d.database_id, CONVERT(nvarchar(30), d.create_date, 126) AS created,
       (SELECT CONVERT(nvarchar(36), value) FROM sys.extended_properties
        WHERE class = 0 AND name = N'{MARK}') AS run
FROM sys.databases AS d WHERE d.database_id = DB_ID();",
        literal(run)
    );
    format!(
        "EXEC {}.sys.sp_executesql {};",
        ident(database),
        literal(&identify)
    )
}

/// What proves that a database is the one that was made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub id: u32,
    /// As `CONVERT(…, 126)` writes it.
    pub created: String,
    pub run: String,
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

/// Puts before a batch what makes the server refuse it when `database` isn't
/// the one that was made: by its number, its time and its mark.
pub(super) fn prove(batch: &mut Batch, database: &str, made: &Identity) {
    let (name, text) = (ident(database), literal(database));
    let mark = literal(&format!(
        "SELECT @found = CONVERT(nvarchar(36), value) FROM sys.extended_properties
      WHERE class = 0 AND name = N'{MARK}'"
    ));
    batch.sql = format!(
        "DECLARE @found nvarchar(36);
IF DATABASEPROPERTYEX({text}, N'Status') = N'ONLINE'
    EXEC {name}.sys.sp_executesql {mark}, N'@found nvarchar(36) OUTPUT', @found OUTPUT;
IF @found IS NULL OR @found <> {} OR NOT EXISTS (
    SELECT 1 FROM sys.databases WHERE name = {text} AND database_id = {}
      AND CONVERT(nvarchar(30), create_date, 126) = {})
BEGIN
    RAISERROR(N'This is not the database this run made: nothing was done.', 16, 1);
    RETURN;
END;
{}",
        literal(&made.run),
        made.id,
        literal(&made.created),
        batch.sql
    );
}

/// Drops a database of the run, the temporary or an unfinished new one, and
/// says whether it is gone. Online, as its files go with it.
pub fn drop_database(database: &str, made: &Identity) -> Batch {
    let name = ident(database);
    let sql = format!(
        "{}DROP DATABASE {name};",
        alone(database, made.id, &made.created, Some(&made.run))
    );
    let mut batch = dropped(database, sql);
    prove(&mut batch, database, made);
    batch
}

/// The space of all the disks with databases, for [`parse_space`].
pub(in crate::sql::anonymize) const VOLUMES: &str =
    "SELECT v.volume_mount_point, MIN(v.available_bytes) AS available_bytes, MAX(v.total_bytes) AS total_bytes
FROM sys.master_files AS f
CROSS APPLY sys.dm_os_volume_stats(f.database_id, f.file_id) AS v
GROUP BY v.volume_mount_point;";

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
    /// What is left free for the rest of the server: 5%, from 2 to 10 GB.
    pub fn floor(&self) -> u64 {
        (self.total / 20).clamp(2 << 30, 10 << 30)
    }

    /// Nothing more is filled with this.
    pub fn is_short(&self) -> bool {
        self.free < self.floor()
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
