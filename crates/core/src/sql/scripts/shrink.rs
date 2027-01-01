//! Giving the disk what a database's files don't use: its log, or its data.
//! A shrink that falls short gives no error, so what came of one is only known
//! by reading the sizes again ([`fell_short`]).

use super::super::results::ResultSet;
use super::super::{ident, literal};
use super::{Missing, columns, in_database, not_system};

#[cfg(test)]
mod tests;

/// The server's: 128 pages.
pub const MB: u64 = 1024 * 1024;

/// What a file is left with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum To {
    /// Without what is free at its end: nothing moves.
    Tail,
    /// In MB. Of a data file, what is past it moves to the gaps before.
    Size(u64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileShrink {
    /// The logical one.
    pub name: String,
    /// In bytes.
    pub used: u64,
    pub to: To,
}

/// Shrinks some files of a database: its logs, or its data ones.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shrink {
    pub database: String,
    /// Changes its recovery model first. Never by itself: it ends the log's
    /// backups.
    pub to_simple: bool,
    /// Its recovery model is already `SIMPLE`: what its log has is let go at a
    /// checkpoint.
    pub is_simple: bool,
    pub files: Vec<FileShrink>,
    /// Rebuilds every index after: moving data leaves them out of order.
    pub rebuild: bool,
}

/// The smallest size that is accepted for a file with `used` bytes, in MB: a
/// quarter more, and 8 MB at least, or it would have to grow again at once.
pub fn least(used: u64) -> u64 {
    let used = used.div_ceil(MB);
    used + used.div_ceil(4).max(8)
}

/// The size to propose for a log, in MB: twice what it has in use and no less
/// than 256, as it will need that much again.
pub fn log_size(used: u64) -> u64 {
    (used.div_ceil(MB) * 2).max(256).max(least(used))
}

/// The same for a data file, which only grows with its data.
pub fn data_size(used: u64) -> u64 {
    let used = used.div_ceil(MB);
    used + used.div_ceil(4).max(64)
}

/// Whether a file that had to have `target` MB and has `after` bytes is clearly
/// larger. A log is only cut where one of its parts ends, so a little more is
/// what was asked for. It can be much more: since SQL Server 2022 a growth of up to
/// 64 MB is a single part, which stays whole if the target falls inside it.
pub fn fell_short(after: u64, target: u64) -> bool {
    after > (target + target.div_ceil(10).max(8)) * MB
}

impl Shrink {
    pub fn script(&self) -> Result<String, Missing> {
        let database = not_system(&self.database)?;
        if self.files.is_empty() && !self.to_simple {
            return Err(Missing::File);
        }
        let mut batches = Vec::new();
        if self.to_simple {
            batches.push(format!(
                "-- Its log isn't backed up any more, and the database can only be restored to a full or differential backup.
ALTER DATABASE {} SET RECOVERY SIMPLE;",
                ident(database)
            ));
        }
        let mut shrinks = Vec::new();
        if self.to_simple || self.is_simple {
            shrinks.push("-- What the log has is let go at a checkpoint.\nCHECKPOINT;".to_owned());
        }
        let mut told = None;
        for file in &self.files {
            let (comment, to) = match file.to {
                To::Tail => (
                    "-- Only what is free at the end of each file: nothing moves.",
                    "TRUNCATEONLY".to_owned(),
                ),
                To::Size(size) if size < least(file.used) => return Err(Missing::Size),
                To::Size(size) => ("-- To this size, in MB.", size.to_string()),
            };
            if told != Some(comment) {
                shrinks.push(comment.to_owned());
                told = Some(comment);
            }
            let name = literal(&file.name);
            shrinks.push(format!("DBCC SHRINKFILE ({name}, {to});"));
        }
        batches.push(shrinks.join("\n"));
        if self.rebuild {
            batches.push(REBUILD.to_owned());
        }
        Ok(in_database(database, &batches.join("\nGO\n")))
    }
}

/// The logs of several databases, one after the other: the first error stops
/// the rest.
pub fn script(shrinks: &[Shrink]) -> Result<String, Missing> {
    if shrinks.is_empty() {
        return Err(Missing::Database);
    }
    let scripts = shrinks.iter().map(Shrink::script);
    Ok(scripts.collect::<Result<Vec<_>, _>>()?.join("\nGO\n"))
}

/// Of the database it runs in. One table that can't be rebuilt doesn't stop the
/// others.
const REBUILD: &str =
    "-- Every index in order again. It needs room, and the files may grow with it.
DECLARE @rebuild nvarchar(max);
DECLARE tables CURSOR LOCAL STATIC FOR
    SELECT N'ALTER INDEX ALL ON ' + QUOTENAME(s.name) + N'.' + QUOTENAME(t.name) + N' REBUILD;'
    FROM sys.tables AS t
    JOIN sys.schemas AS s ON s.schema_id = t.schema_id
    WHERE t.is_ms_shipped = 0 AND ISNULL(OBJECTPROPERTY(t.object_id, 'TableIsMemoryOptimized'), 0) = 0
        AND EXISTS (SELECT 1 FROM sys.indexes AS i WHERE i.object_id = t.object_id AND i.index_id > 0);
OPEN tables;
FETCH NEXT FROM tables INTO @rebuild;
WHILE @@FETCH_STATUS = 0
BEGIN
    EXEC (@rebuild);
    FETCH NEXT FROM tables INTO @rebuild;
END;
CLOSE tables;
DEALLOCATE tables;";

/// Why a log keeps what it has: `log_reuse_wait_desc`, as the server left it
/// the last time it tried to let it go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wait {
    Nothing,
    LogBackup,
    /// Someone's is open.
    Transaction,
    /// A backup or a restore is running.
    Backup,
    /// Replication or change data capture hasn't read it.
    Replication,
    /// A replica of its availability group is behind, or its mirror.
    Replica,
    /// The server is at it: a moment later it won't.
    Moment,
    Other(String),
}

impl Wait {
    pub fn of(description: &str) -> Self {
        match description {
            "" | "NOTHING" => Self::Nothing,
            "LOG_BACKUP" => Self::LogBackup,
            "ACTIVE_TRANSACTION" => Self::Transaction,
            "ACTIVE_BACKUP_OR_RESTORE" => Self::Backup,
            "REPLICATION" => Self::Replication,
            "AVAILABILITY_REPLICA" | "DATABASE_MIRRORING" => Self::Replica,
            "CHECKPOINT"
            | "OLDEST_PAGE"
            | "LOG_SCAN"
            | "DATABASE_SNAPSHOT_CREATION"
            | "XTP_CHECKPOINT" => Self::Moment,
            other => Self::Other(other.to_owned()),
        }
    }
}

/// Who needs a database's log, which is what changing its recovery model to
/// `SIMPLE` takes away.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Needs {
    /// It is in an availability group.
    pub group: bool,
    pub mirror: bool,
    /// Copied to another server by log shipping; `None` if this login can't
    /// see it.
    pub shipping: Option<bool>,
    /// It publishes by replication, or has change data capture: both go on
    /// with `SIMPLE`, and keep the log until they read it.
    pub replication: bool,
}

/// Why `SIMPLE` can't be offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tied {
    /// The server refuses it.
    Group,
    /// The same.
    Mirror,
    /// Its copy on the other server would stop.
    Shipping,
    /// This login can't see whether it is shipped.
    Unseen,
}

impl Needs {
    pub fn tied(&self) -> Option<Tied> {
        match self {
            Self { group: true, .. } => Some(Tied::Group),
            Self { mirror: true, .. } => Some(Tied::Mirror),
            Self {
                shipping: Some(true),
                ..
            } => Some(Tied::Shipping),
            Self { shipping: None, .. } => Some(Tied::Unseen),
            _ => None,
        }
    }
}

/// For [`parse_needs`]. What its backups say is in
/// [`super::super::properties::backups_query`].
pub fn needs_query(database: &str) -> String {
    let name = literal(database);
    // As a text, `msdb` isn't looked at for who may not read it.
    format!(
        "DECLARE @shipping int;
IF HAS_PERMS_BY_NAME(N'msdb.dbo.log_shipping_primary_databases', N'OBJECT', N'SELECT') = 1
    EXEC sp_executesql N'SELECT @shipping = COUNT(*) FROM msdb.dbo.log_shipping_primary_databases WHERE primary_database = @name;',
        N'@name sysname, @shipping int OUTPUT', @name = {name}, @shipping = @shipping OUTPUT;
SELECT CASE WHEN d.replica_id IS NULL THEN 0 ELSE 1 END AS in_group,
    CASE WHEN m.mirroring_guid IS NULL THEN 0 ELSE 1 END AS mirror,
    CASE WHEN @shipping > 0 THEN 1 ELSE @shipping END AS shipping,
    CASE WHEN 1 IN (d.is_published, d.is_merge_published, d.is_cdc_enabled) THEN 1 ELSE 0 END AS published
FROM sys.databases AS d
LEFT JOIN sys.database_mirroring AS m ON m.database_id = d.database_id
WHERE d.database_id = DB_ID({name});"
    )
}

pub fn parse_needs(set: &ResultSet) -> Option<Needs> {
    let names = ["in_group", "mirror", "shipping", "published"];
    let [group, mirror, shipping, replication] = columns(set, names).pop()?;
    Some(Needs {
        group: group == "1",
        mirror: mirror == "1",
        shipping: (!shipping.is_empty()).then(|| shipping == "1"),
        replication: replication == "1",
    })
}

/// The oldest transaction that keeps a database's log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Oldest {
    pub session: i32,
    pub login: String,
    /// Empty for what the client didn't say.
    pub host: String,
    pub program: String,
    /// `yyyy-mm-dd hh:mm:ss`, the server's local time.
    pub since: String,
}

/// For [`parse_oldest`]. It needs `VIEW SERVER STATE`.
pub fn oldest_query(database: &str) -> String {
    format!(
        "SELECT TOP (1) s.session_id, s.login_name, s.host_name, s.program_name,
    CONVERT(nvarchar(19), d.database_transaction_begin_time, 120) AS since
FROM sys.dm_tran_database_transactions AS d
JOIN sys.dm_tran_session_transactions AS t ON t.transaction_id = d.transaction_id
JOIN sys.dm_exec_sessions AS s ON s.session_id = t.session_id
WHERE d.database_id = DB_ID({}) AND d.database_transaction_begin_time IS NOT NULL
ORDER BY d.database_transaction_begin_time;",
        literal(database)
    )
}

pub fn parse_oldest(set: &ResultSet) -> Option<Oldest> {
    let names = [
        "session_id",
        "login_name",
        "host_name",
        "program_name",
        "since",
    ];
    let [session, login, host, program, since] = columns(set, names).pop()?;
    Some(Oldest {
        session: session.parse().ok()?,
        login,
        host,
        program,
        since,
    })
}

/// A database's log, all of its files together. Sizes in bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Log {
    pub database: String,
    pub size: u64,
    pub used: u64,
    /// As the server names it: `FULL`, `SIMPLE`, `BULK_LOGGED`.
    pub recovery: String,
    pub wait: Wait,
    /// `None` when there are several, or this login can't see which: each has
    /// a size of its own, and that is for the database's own form.
    pub file: Option<String>,
}

impl Log {
    /// What the proposed size gives back; 0 when it is about that already.
    pub fn spare(&self) -> u64 {
        let size = log_size(self.used);
        match fell_short(self.size, size) {
            true => self.size - size * MB,
            false => 0,
        }
    }

    pub fn shrink(&self, size: u64) -> Option<Shrink> {
        Some(Shrink {
            database: self.database.clone(),
            is_simple: self.recovery == "SIMPLE",
            files: vec![FileShrink {
                name: self.file.clone()?,
                used: self.used,
                to: To::Size(size),
            }],
            ..Shrink::default()
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Logs {
    /// The ones with most to give back first.
    pub found: Vec<Log>,
    /// Read from the server at once. Without permission for it, each database
    /// this login can enter was asked.
    pub complete: bool,
}

/// The logs of every database that can be written and isn't the server's own,
/// for [`parse_logs`]. From `master`: its names have the server's collation.
pub fn logs_query() -> String {
    let inside = literal(
        "SELECT DB_NAME(), SUM(CONVERT(bigint, size)) * 8192, SUM(CONVERT(bigint, FILEPROPERTY(name, 'SpaceUsed'))) * 8192,
    COUNT(*), MIN(name)
FROM sys.database_files WHERE type = 1;",
    );
    format!(
        "SET NOCOUNT ON;
DECLARE @complete bit = CASE WHEN 1 IN (HAS_PERMS_BY_NAME(NULL, NULL, 'VIEW SERVER STATE'),
    HAS_PERMS_BY_NAME(NULL, NULL, 'VIEW SERVER PERFORMANCE STATE')) THEN 1 ELSE 0 END;
DECLARE @logs TABLE (name sysname, size bigint, used bigint, files int, file_name sysname NULL);
IF @complete = 1
BEGIN
    DECLARE @space TABLE (name sysname, size float, used float, status int);
    INSERT @space EXEC (N'DBCC SQLPERF(LOGSPACE);');
    INSERT @logs
    SELECT s.name, s.size * 1048576, s.size * s.used / 100 * 1048576, f.files, f.file_name
    FROM @space AS s
    OUTER APPLY (SELECT COUNT(*) AS files, MIN(m.name) AS file_name FROM sys.master_files AS m
        WHERE m.database_id = DB_ID(s.name) AND m.type = 1) AS f;
END;
ELSE
BEGIN
    DECLARE @name sysname, @run nvarchar(300);
    DECLARE names CURSOR LOCAL STATIC FOR
        SELECT name FROM sys.databases WHERE database_id > 4 AND state = 0 AND HAS_DBACCESS(name) = 1;
    OPEN names;
    FETCH NEXT FROM names INTO @name;
    WHILE @@FETCH_STATUS = 0
    BEGIN
        SET @run = QUOTENAME(@name) + N'.sys.sp_executesql';
        BEGIN TRY
            INSERT @logs EXEC @run {inside};
        END TRY
        BEGIN CATCH
            -- One that can't be read isn't listed.
        END CATCH;
        FETCH NEXT FROM names INTO @name;
    END;
    CLOSE names;
    DEALLOCATE names;
END;
SELECT @complete AS complete, l.name, l.size, l.used, l.files, l.file_name,
    l.recovery_model_desc AS recovery, l.log_reuse_wait_desc AS wait
FROM (SELECT 1 AS one) AS o
LEFT JOIN (SELECT g.*, d.recovery_model_desc, d.log_reuse_wait_desc
    FROM @logs AS g
    JOIN sys.databases AS d ON d.database_id = DB_ID(g.name)
    WHERE d.database_id > 4 AND d.is_distributor = 0 AND d.source_database_id IS NULL
        AND d.state = 0 AND d.is_read_only = 0 AND HAS_DBACCESS(d.name) = 1) AS l ON 1 = 1;"
    )
}

pub fn parse_logs(set: &ResultSet) -> Logs {
    let names = [
        "complete",
        "name",
        "size",
        "used",
        "files",
        "file_name",
        "recovery",
        "wait",
    ];
    let rows = columns(set, names);
    let complete = rows.first().is_some_and(|[complete, ..]| complete == "1");
    let log = |[_, database, size, used, files, file, recovery, wait]: [String; 8]| {
        Some(Log {
            database,
            size: size.parse().ok()?,
            used: used.parse().ok()?,
            recovery,
            wait: Wait::of(&wait),
            file: (files == "1" && !file.is_empty()).then_some(file),
        })
    };
    let mut found: Vec<_> = rows.into_iter().filter_map(log).collect();
    found.sort_by(|a, b| {
        let size = |log: &Log| (log.spare(), log.size);
        size(b)
            .cmp(&size(a))
            .then_with(|| a.database.cmp(&b.database))
    });
    Logs { found, complete }
}
