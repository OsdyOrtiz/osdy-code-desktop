//! A database's page: its space, backups, largest tables and plain facts.
//!
//! One query for each part, from any database of the server, so that each can
//! fail alone: [`facts_query`], [`space_query`], [`backups_query`] and
//! [`tables_query`]. What this login can't see comes back as a [`Part`] that
//! says so, never as a zero. They only read, and only the server's catalog.
//! [`issues`] is what deserves a word. Dates and ages are by the server's clock.

use std::collections::BTreeMap;

use super::results::ResultSet;
use super::scripts::{Recovery, is_system};
use super::{ident, literal};

#[cfg(test)]
mod tests;

/// Days without a full or a differential backup that make the last one old, and
/// without one of the log that make it missing.
pub const OLD_DAYS: u64 = 7;
/// Percentage of use that makes a log or a filegroup nearly full, of all it can
/// become; and a disk, of its size.
pub const NEARLY_FULL: u64 = 90;
/// How many tables [`tables_query`] names.
pub const LARGEST: usize = 8;

const PAGE: u64 = 8192;
const DAY: u64 = 86_400;

/// A part of the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part<T> {
    Known(T),
    /// This login needs that permission to see it.
    Denied(&'static str),
    /// The database isn't open to this login: [`Facts::state`] tells whether it
    /// isn't to anybody.
    Closed,
    /// The service makes the backups (Azure) and keeps no history to read.
    Managed,
    /// Not an answer to its query.
    Unknown,
}

/// When something happened.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stamp {
    /// `yyyy-mm-dd hh:mm:ss`, the server's local time.
    pub at: String,
    /// How long ago, as the server counts it.
    pub seconds: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Online,
    Offline,
    Restoring,
    Recovering,
    RecoveryPending,
    Suspect,
    Emergency,
    /// As the server writes it.
    Other(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    pub name: String,
    pub state: State,
    pub recovery: Recovery,
    /// Compatibility level: see [`Facts::product`].
    pub level: u32,
    /// `None` for a database that isn't open.
    pub collation: Option<String>,
    /// `None` when its login is gone or can't be seen.
    pub owner: Option<String>,
    /// `yyyy-mm-dd hh:mm:ss`. A restore or an attach also create it.
    pub created: String,
    /// Why its log can't be emptied, as the server writes it: `NOTHING`,
    /// `LOG_BACKUP`, `ACTIVE_TRANSACTION`…
    pub log_wait: String,
    /// Whether this login can use it now.
    pub open: bool,
    /// Neither `tempdb` nor a snapshot can be backed up.
    pub backs_up: bool,
    /// The server's clock when it answered.
    pub read_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Data,
    Log,
    /// A folder: FILESTREAM or tables in memory. Its size isn't always known.
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Growth {
    Never,
    Bytes(u64),
    Percent(u32),
}

/// The disk a file is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    /// `D:\`, or `/` on Linux.
    pub mount: String,
    pub total: u64,
    pub free: u64,
}

/// Why a file can't grow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stuck {
    Fixed,
    Limit,
    /// The disk has no room for its next step.
    Disk,
}

/// Sizes in bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub name: String,
    pub path: String,
    pub kind: FileKind,
    /// 0 for a log.
    pub filegroup: u32,
    pub size: u64,
    /// `None` if the database isn't open.
    pub used: Option<u64>,
    pub growth: Growth,
    /// `None`: no limit.
    pub limit: Option<u64>,
    /// `None` when not allowed ([`Space::volumes_denied`]) or not told.
    pub volume: Option<Volume>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Space {
    /// The data ones first.
    pub files: Vec<File>,
    /// The disks need `VIEW SERVER STATE`.
    pub volumes_denied: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Backup {
    pub finished: Stamp,
    /// What it takes in its file, compressed if it is.
    pub bytes: u64,
}

/// By this server's history: a replica's backups, and those of before a rename,
/// aren't there. Damaged ones are left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Backups {
    pub full: Option<Backup>,
    /// The last one made from `full`: one from another can't be restored on it.
    pub differential: Option<Backup>,
    pub log: Option<Backup>,
    /// A copy-only full one later than `full`. Doesn't count: nothing continues
    /// from it, and it's usually made to be taken away.
    pub copy_only: Option<Backup>,
    /// Up to when it can be recovered, if the files are well: the full one, its
    /// differential and the log's up to the first that is missing. Earlier than
    /// `log` means there's a gap.
    pub reach: Option<Stamp>,
    /// Whether the log waits for its backups. `Some(false)` under full recovery:
    /// it needs a full backup first, and until then empties by itself.
    pub log_started: Option<bool>,
}

/// Sizes in bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub schema: String,
    pub name: String,
    /// An indexed view: it takes space as a table does.
    pub is_view: bool,
    /// About: the server doesn't count them exactly.
    pub rows: u64,
    /// The heap or the clustered index, with the long values.
    pub data: u64,
    pub total: u64,
}

/// `largest` + [`Tables::other_tables`] + [`Tables::system`] = `used`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tables {
    pub largest: Vec<Table>,
    /// Every table and indexed view.
    pub count: u64,
    /// In use in the data files.
    pub used: u64,
    all: u64,
    /// Otherwise there are tables this login can't see, and their space is in
    /// [`Tables::system`]. It takes `VIEW DEFINITION`.
    pub complete: bool,
}

/// What deserves a word, as data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Issue {
    /// The only one then.
    NotOnline(State),
    /// The logs use [`NEARLY_FULL`] % of all they can become. `wait` as
    /// [`Facts::log_wait`].
    LogNearlyFull {
        used: u64,
        limit: u64,
        wait: String,
    },
    /// As the log, for the files of one filegroup.
    DataNearlyFull {
        files: Vec<String>,
        used: u64,
        limit: u64,
    },
    NeverBackedUp,
    /// The last full or differential one, [`OLD_DAYS`] ago or more.
    OldBackup(Stamp),
    /// Under full or bulk-logged recovery, no log backup in [`OLD_DAYS`].
    /// `needs_full`: the server will refuse one until there is a full backup.
    NoLogBackups {
        last: Option<Stamp>,
        needs_full: bool,
    },
    DiskNearlyFull(Volume),
}

impl Facts {
    /// The version its compatibility level comes from.
    pub fn product(&self) -> Option<&'static str> {
        Some(match self.level {
            80 => "SQL Server 2000",
            90 => "SQL Server 2005",
            100 => "SQL Server 2008",
            110 => "SQL Server 2012",
            120 => "SQL Server 2014",
            130 => "SQL Server 2016",
            140 => "SQL Server 2017",
            150 => "SQL Server 2019",
            160 => "SQL Server 2022",
            170 => "SQL Server 2025",
            _ => return None,
        })
    }
}

impl File {
    pub fn free_inside(&self) -> Option<u64> {
        Some(self.size.saturating_sub(self.used?))
    }

    /// As far as is known.
    pub fn stuck(&self) -> Option<Stuck> {
        let step = match self.growth {
            Growth::Never => return Some(Stuck::Fixed),
            Growth::Bytes(bytes) => bytes,
            Growth::Percent(percent) => self.size / 100 * u64::from(percent),
        };
        if self.limit.is_some_and(|limit| limit <= self.size) {
            return Some(Stuck::Limit);
        }
        let free = self.volume.as_ref()?.free;
        (free < step).then_some(Stuck::Disk)
    }

    /// The most it can measure; `None` when there is no telling.
    fn most(&self) -> Option<u64> {
        if self.stuck().is_some() {
            return Some(self.size);
        }
        let disk = self.volume.as_ref().map(|volume| self.size + volume.free);
        disk.into_iter().chain(self.limit).min()
    }
}

impl Table {
    pub fn indexes(&self) -> u64 {
        self.total.saturating_sub(self.data)
    }
}

impl Tables {
    /// What the tables that aren't in `largest` take.
    pub fn other_tables(&self) -> u64 {
        let named: u64 = self.largest.iter().map(|table| table.total).sum();
        self.all.saturating_sub(named)
    }

    /// The server's own objects, and the room set aside for what will come.
    pub fn system(&self) -> u64 {
        self.used.saturating_sub(self.all)
    }
}

impl Issue {
    /// Whether the database stops, or its data has no copy at all.
    pub fn urgent(&self) -> bool {
        matches!(
            self,
            Self::LogNearlyFull { .. } | Self::DataNearlyFull { .. } | Self::NeverBackedUp
        )
    }
}

/// The urgent ones first. What isn't known is never an issue.
pub fn issues(facts: &Facts, space: &Part<Space>, backups: &Part<Backups>) -> Vec<Issue> {
    if facts.state != State::Online {
        return vec![Issue::NotOnline(facts.state.clone())];
    }
    let mut found = Vec::new();
    if let Part::Known(space) = space {
        space_issues(facts, space, &mut found);
    }
    if let (Part::Known(backups), true) = (backups, facts.backs_up) {
        backup_issues(facts, backups, &mut found);
    }
    found.sort_by_key(|issue| !issue.urgent());
    found
}

fn space_issues(facts: &Facts, space: &Space, found: &mut Vec<Issue>) {
    let logs = space.files.iter().filter(|file| file.kind == FileKind::Log);
    if let Some((used, limit)) = nearly_full(logs) {
        let wait = facts.log_wait.clone();
        found.push(Issue::LogNearlyFull { used, limit, wait });
    }
    let mut groups = BTreeMap::<u32, Vec<&File>>::new();
    for file in space
        .files
        .iter()
        .filter(|file| file.kind == FileKind::Data)
    {
        groups.entry(file.filegroup).or_default().push(file);
    }
    for files in groups.values() {
        if let Some((used, limit)) = nearly_full(files.iter().copied()) {
            let files = files.iter().map(|file| file.name.clone()).collect();
            found.push(Issue::DataNearlyFull { files, used, limit });
        }
    }
    let mut disks = BTreeMap::new();
    for volume in space.files.iter().filter_map(|file| file.volume.as_ref()) {
        disks.entry(&volume.mount).or_insert(volume);
    }
    let full = disks.into_values().filter(|volume| {
        let used = volume.total.saturating_sub(volume.free);
        volume.total > 0 && is_nearly_full(used, volume.total)
    });
    found.extend(full.cloned().map(Issue::DiskNearlyFull));
}

/// What these files use together of all they can become.
fn nearly_full<'a>(files: impl Iterator<Item = &'a File>) -> Option<(u64, u64)> {
    let (mut used, mut limit) = (0, 0);
    for file in files {
        used += file.used?;
        limit += file.most()?;
    }
    (limit > 0 && is_nearly_full(used, limit)).then_some((used, limit))
}

fn is_nearly_full(used: u64, limit: u64) -> bool {
    u128::from(used) * 100 >= u128::from(limit) * u128::from(NEARLY_FULL)
}

fn backup_issues(facts: &Facts, backups: &Backups, found: &mut Vec<Issue>) {
    let old = |stamp: &Stamp| stamp.seconds >= OLD_DAYS * DAY;
    let Some(full) = &backups.full else {
        // Nor does the log wait for anything until the first one.
        found.push(Issue::NeverBackedUp);
        return;
    };
    let last = backups.differential.as_ref().unwrap_or(full);
    if old(&last.finished) {
        found.push(Issue::OldBackup(last.finished.clone()));
    }
    // `model` comes under full recovery, and nobody writes in it.
    if facts.recovery == Recovery::Simple || is_system(&facts.name) {
        return;
    }
    let last = backups.log.as_ref().map(|log| log.finished.clone());
    if last.as_ref().is_none_or(old) {
        found.push(Issue::NoLogBackups {
            last,
            needs_full: backups.log_started == Some(false),
        });
    }
}

/// For [`parse_facts`]. Answers for an offline database too.
pub fn facts_query(database: &str) -> String {
    format!(
        "SELECT d.name, d.state_desc AS state, d.recovery_model_desc AS recovery, d.compatibility_level AS level,
    d.collation_name AS collation, SUSER_SNAME(d.owner_sid) AS owner,
    CONVERT(nvarchar(19), d.create_date, 120) AS created, d.log_reuse_wait_desc AS log_wait,
    ISNULL(HAS_DBACCESS(d.name), 0) AS is_open,
    CASE WHEN d.name = N'tempdb' OR d.source_database_id IS NOT NULL THEN 0 ELSE 1 END AS backs_up,
    CONVERT(nvarchar(19), GETDATE(), 120) AS now
FROM sys.databases AS d
WHERE d.database_id = DB_ID({});",
        literal(database)
    )
}

/// `None` if it isn't there, or this login can't see that it is.
pub fn parse_facts(set: &ResultSet) -> Option<Facts> {
    let names = [
        "name",
        "state",
        "recovery",
        "level",
        "collation",
        "owner",
        "created",
        "log_wait",
        "is_open",
        "backs_up",
        "now",
    ];
    let row = rows(set, names)?.pop()?;
    let [
        name,
        state,
        recovery,
        level,
        collation,
        owner,
        created,
        wait,
        open,
        backs_up,
        now,
    ] = row;
    Some(Facts {
        name: text(name),
        state: match state? {
            "ONLINE" => State::Online,
            "OFFLINE" => State::Offline,
            "RESTORING" => State::Restoring,
            "RECOVERING" => State::Recovering,
            "RECOVERY_PENDING" => State::RecoveryPending,
            "SUSPECT" => State::Suspect,
            "EMERGENCY" => State::Emergency,
            other => State::Other(other.to_owned()),
        },
        recovery: match recovery? {
            "FULL" => Recovery::Full,
            "SIMPLE" => Recovery::Simple,
            "BULK_LOGGED" => Recovery::BulkLogged,
            _ => return None,
        },
        level: number(level)?,
        collation: collation.map(str::to_owned),
        owner: owner.map(str::to_owned),
        created: text(created),
        log_wait: text(wait),
        open: yes(open),
        backs_up: yes(backs_up),
        read_at: text(now),
    })
}

/// `sp_executesql` inside `database`, for an `EXEC @run`. Written out after the
/// `EXEC`, the server would open the database to compile even the branch that
/// doesn't run, and refuse the whole query when it is offline (942).
fn run_in(database: &str) -> String {
    let name = literal(&format!("{}.sys.sp_executesql", ident(database)));
    format!("DECLARE @run nvarchar(300) = {name};")
}

/// For [`parse_space`]. What is used is only known from inside the database; the
/// disks are asked apart, as many logins may not.
pub fn space_query(database: &str) -> String {
    let id = format!("DB_ID({})", literal(database));
    let files = |used: &str, from: &str| {
        format!(
            "SELECT f.file_id, f.name, f.physical_name, f.type, f.data_space_id, f.size, {used}, f.growth, f.is_percent_growth, f.max_size
FROM {from};"
        )
    };
    let volumes = |id: &str, from: &str| {
        format!(
            "SELECT f.file_id, v.volume_mount_point, v.total_bytes, v.available_bytes
FROM {from}
CROSS APPLY sys.dm_os_volume_stats({id}, f.file_id) AS v{};",
            if from.contains("master_files") {
                format!("\nWHERE f.database_id = {id}")
            } else {
                String::new()
            }
        )
    };
    let run = run_in(database);
    format!(
        "SET NOCOUNT ON;
{run}
DECLARE @denied bit = 0;
DECLARE @files TABLE (file_id int, name sysname, path nvarchar(260), type int, filegroup int, size bigint,
    used bigint, growth bigint, is_percent bit, max_size bigint);
DECLARE @volumes TABLE (file_id int, mount nvarchar(512), total bigint, free bigint);
IF HAS_DBACCESS({name}) = 1
    INSERT @files EXEC @run {files_inside};
ELSE
    INSERT @files EXEC ({files_outside});
BEGIN TRY
    IF HAS_DBACCESS({name}) = 1
        INSERT @volumes EXEC @run {volumes_inside};
    ELSE
        INSERT @volumes EXEC ({volumes_outside});
END TRY
BEGIN CATCH
    -- Without permission; any other error is a server that can't tell.
    IF ERROR_NUMBER() IN (297, 300)
        SET @denied = 1;
END CATCH;
SELECT CASE @denied WHEN 1 THEN 0 ELSE 1 END AS volumes, f.name, f.path, f.type, f.filegroup, f.size, f.used,
    f.growth, f.is_percent, f.max_size, v.mount, v.total, v.free
FROM (SELECT 1 AS one) AS o
LEFT JOIN @files AS f ON 1 = 1
LEFT JOIN @volumes AS v ON v.file_id = f.file_id
ORDER BY CASE f.type WHEN 1 THEN 1 ELSE 0 END, f.file_id;",
        name = literal(database),
        files_inside = literal(&files(
            "CONVERT(bigint, FILEPROPERTY(f.name, 'SpaceUsed'))",
            "sys.database_files AS f"
        )),
        files_outside = literal(&files(
            "NULL",
            &format!("sys.master_files AS f\nWHERE f.database_id = {id}")
        )),
        volumes_inside = literal(&volumes("DB_ID()", "sys.database_files AS f")),
        volumes_outside = literal(&volumes(&id, "sys.master_files AS f")),
    )
}

pub fn parse_space(set: &ResultSet) -> Part<Space> {
    let names = [
        "volumes",
        "name",
        "path",
        "type",
        "filegroup",
        "size",
        "used",
        "growth",
        "is_percent",
        "max_size",
        "mount",
        "total",
        "free",
    ];
    let Some(rows) = rows(set, names) else {
        return Part::Unknown;
    };
    let Some(first) = rows.first() else {
        return Part::Unknown;
    };
    let volumes_denied = !yes(first[0]);
    let files: Vec<_> = rows.iter().filter_map(file).collect();
    if files.is_empty() {
        return Part::Denied("VIEW ANY DEFINITION");
    }
    Part::Known(Space {
        files,
        volumes_denied,
    })
}

fn file(row: &[Option<&str>; 13]) -> Option<File> {
    let [
        _,
        name,
        path,
        kind,
        filegroup,
        size,
        used,
        growth,
        percent,
        limit,
        mount,
        total,
        free,
    ] = *row;
    let growth = match number::<u64>(growth).unwrap_or_default() {
        0 => Growth::Never,
        percents if yes(percent) => Growth::Percent(u32::try_from(percents).ok()?),
        pages => Growth::Bytes(pages * PAGE),
    };
    Some(File {
        name: name?.to_owned(),
        path: text(path),
        kind: match kind? {
            "0" => FileKind::Data,
            "1" => FileKind::Log,
            _ => FileKind::Other,
        },
        filegroup: number(filegroup).unwrap_or_default(),
        size: number::<u64>(size)? * PAGE,
        used: number::<u64>(used).map(|pages| pages * PAGE),
        growth,
        // -1 is no limit; 0, that it doesn't grow, which `growth` already says.
        limit: number::<u64>(limit)
            .filter(|pages| *pages > 0)
            .map(|pages| pages * PAGE),
        volume: volume(mount, total, free),
    })
}

fn volume(mount: Option<&str>, total: Option<&str>, free: Option<&str>) -> Option<Volume> {
    Some(Volume {
        mount: mount?.to_owned(),
        total: number(total)?,
        free: number(free)?,
    })
}

/// For [`parse_backups`]. Only the backups this server made, and of this
/// database rather than an earlier one with its name.
pub fn backups_query(database: &str) -> String {
    const OWN: &str = "b.database_name = @name
    AND b.server_name = CONVERT(nvarchar(128), SERVERPROPERTY('ServerName'))
    AND (@family IS NULL OR b.family_guid = @family) AND ISNULL(b.is_damaged, 0) = 0";
    const COUNTS: &str = "ISNULL(b.is_copy_only, 0) = 0";
    const LAST: &str = "ORDER BY b.backup_finish_date DESC, b.backup_set_id DESC";
    let history = format!(
        "SET NOCOUNT ON;
SET TRANSACTION ISOLATION LEVEL READ UNCOMMITTED;
DECLARE @name sysname = {name}, @family uniqueidentifier, @log_started bit;
DECLARE @full int, @differential int, @log int, @copy int;
DECLARE @uuid uniqueidentifier, @end numeric(25, 0), @gap numeric(25, 0), @from datetime, @reach datetime, @log_reach datetime;
SELECT @family = r.family_guid,
    @log_started = CASE WHEN r.family_guid IS NULL THEN NULL WHEN r.last_log_backup_lsn IS NULL THEN 0 ELSE 1 END
FROM sys.database_recovery_status AS r
WHERE r.database_id = DB_ID(@name);

SELECT TOP (1) @full = b.backup_set_id, @uuid = b.backup_set_uuid, @end = b.last_lsn,
    @from = b.backup_start_date, @reach = b.backup_finish_date
FROM msdb.dbo.backupset AS b
WHERE {OWN}
    AND {COUNTS} AND b.type = 'D'
{LAST};

SELECT TOP (1) @differential = b.backup_set_id, @end = b.last_lsn,
    @from = b.backup_start_date, @reach = b.backup_finish_date
FROM msdb.dbo.backupset AS b
WHERE {OWN}
    AND {COUNTS} AND b.type = 'I' AND b.differential_base_guid = @uuid
{LAST};

SELECT TOP (1) @log = b.backup_set_id
FROM msdb.dbo.backupset AS b
WHERE {OWN}
    AND {COUNTS} AND b.type = 'L'
{LAST};

SELECT TOP (1) @copy = b.backup_set_id
FROM msdb.dbo.backupset AS b
WHERE {OWN}
    AND b.is_copy_only = 1 AND b.type = 'D'
    AND (@full IS NULL OR b.backup_finish_date > (SELECT f.backup_finish_date FROM msdb.dbo.backupset AS f WHERE f.backup_set_id = @full))
{LAST};

-- Each log backup starts where the one before ended: the first that doesn't is a gap.
SELECT @gap = MIN(l.last_lsn)
FROM (SELECT b.first_lsn, b.last_lsn, LAG(b.last_lsn, 1, @end) OVER (ORDER BY b.last_lsn, b.backup_set_id) AS before
    FROM msdb.dbo.backupset AS b
    WHERE {OWN}
        AND {COUNTS} AND b.type = 'L' AND b.backup_finish_date >= @from AND b.last_lsn >= @end) AS l
WHERE l.first_lsn > l.before;

-- A log backup only has for sure what was there when it began.
SELECT TOP (1) @log_reach = b.backup_start_date
FROM msdb.dbo.backupset AS b
WHERE {OWN}
    AND {COUNTS} AND b.type = 'L' AND b.backup_finish_date >= @from AND b.last_lsn >= @end
    AND (@gap IS NULL OR b.last_lsn < @gap)
ORDER BY b.last_lsn DESC, b.backup_set_id DESC;
IF @log_reach > @reach
    SET @reach = @log_reach;

SELECT r.kind, CONVERT(nvarchar(19), r.moment, 120) AS moment, DATEDIFF(second, r.moment, GETDATE()) AS age,
    r.size, @log_started AS log_started
FROM (SELECT N'read' AS kind, CONVERT(datetime, NULL) AS moment, CONVERT(bigint, NULL) AS size
    UNION ALL
    SELECT N'reach', @reach, NULL WHERE @reach IS NOT NULL
    UNION ALL
    SELECT CASE b.backup_set_id WHEN @full THEN N'full' WHEN @differential THEN N'differential' WHEN @log THEN N'log' ELSE N'copy' END,
        b.backup_finish_date, CONVERT(bigint, ISNULL(b.compressed_backup_size, b.backup_size))
    FROM msdb.dbo.backupset AS b
    WHERE b.backup_set_id IN (@full, @differential, @log, @copy)) AS r;",
        name = literal(database)
    );
    let only = |kind: &str| {
        format!(
            "SELECT N'{kind}' AS kind, NULL AS moment, NULL AS age, NULL AS size, NULL AS log_started;"
        )
    };
    // As a text, the history isn't looked at by who may not read it, nor in
    // Azure SQL Database, which has none.
    format!(
        "IF CONVERT(int, SERVERPROPERTY('EngineEdition')) IN (5, 8)
    {}
ELSE IF HAS_PERMS_BY_NAME(N'msdb.dbo.backupset', N'OBJECT', N'SELECT') = 1
    EXEC ({});
ELSE
    {}",
        only("managed"),
        literal(&history),
        only("denied")
    )
}

pub fn parse_backups(set: &ResultSet) -> Part<Backups> {
    let names = ["kind", "moment", "age", "size", "log_started"];
    let rows = rows(set, names).unwrap_or_default();
    let is = |of: &str| rows.iter().any(|[kind, ..]| *kind == Some(of));
    if is("denied") {
        return Part::Denied("SELECT ON msdb.dbo.backupset");
    }
    if is("managed") {
        return Part::Managed;
    }
    if !is("read") {
        return Part::Unknown;
    }
    let mut found = Backups::default();
    for [kind, moment, age, size, started] in rows {
        let stamp = stamp(moment, age);
        let backup = stamp.clone().map(|finished| Backup {
            finished,
            bytes: number(size).unwrap_or_default(),
        });
        match kind {
            Some("read") => found.log_started = started.map(|started| started == "1"),
            Some("full") => found.full = backup,
            Some("differential") => found.differential = backup,
            Some("log") => found.log = backup,
            Some("copy") => found.copy_only = backup,
            Some("reach") => found.reach = stamp,
            _ => {}
        }
    }
    Part::Known(found)
}

/// For [`parse_tables`]. Counts pages from the catalog, reads no table, and
/// gives up with the server's error 1222 after five seconds if someone is
/// changing one and holds it.
pub fn tables_query(database: &str) -> String {
    let read = format!(
        "SET NOCOUNT ON;
SET TRANSACTION ISOLATION LEVEL READ UNCOMMITTED;
SET LOCK_TIMEOUT 5000;
WITH pages AS (
    -- What the server keeps apart for a table (XML or full-text indexes…) is that table's.
    SELECT ISNULL(NULLIF(i.parent_id, 0), p.object_id) AS object_id,
        SUM(CASE WHEN i.object_id IS NULL AND p.index_id < 2 THEN p.row_count ELSE 0 END) AS row_count,
        SUM(CASE WHEN i.object_id IS NULL AND p.index_id < 2
            THEN p.in_row_data_page_count + p.lob_used_page_count + p.row_overflow_used_page_count ELSE 0 END) AS data,
        SUM(p.used_page_count) AS total
    FROM sys.dm_db_partition_stats AS p
    LEFT JOIN sys.internal_tables AS i ON i.object_id = p.object_id
    GROUP BY ISNULL(NULLIF(i.parent_id, 0), p.object_id)
), tables AS (
    SELECT s.name AS [schema], o.name, CASE o.type WHEN 'V' THEN 1 ELSE 0 END AS is_view,
        p.row_count, p.data, p.total, COUNT(*) OVER () AS tables, SUM(p.total) OVER () AS all_tables
    FROM pages AS p
    JOIN sys.objects AS o ON o.object_id = p.object_id AND o.type IN ('U', 'V')
    JOIN sys.schemas AS s ON s.schema_id = o.schema_id
)
SELECT N'read' AS answer, u.used,
    CASE WHEN EXISTS (SELECT 1 FROM sys.fn_my_permissions(NULL, N'DATABASE') WHERE permission_name = N'VIEW DEFINITION')
        THEN 1 ELSE 0 END AS complete,
    t.tables, t.all_tables, t.[schema], t.name, t.is_view, t.row_count AS [rows], t.data, t.total
FROM (SELECT SUM(CONVERT(bigint, FILEPROPERTY(f.name, 'SpaceUsed'))) AS used
    FROM sys.database_files AS f WHERE f.type = 0) AS u
LEFT JOIN (SELECT TOP ({LARGEST}) * FROM tables ORDER BY total DESC, [schema], name) AS t ON 1 = 1
ORDER BY t.total DESC, t.[schema], t.name;"
    );
    let only = |answer: &str| {
        format!(
            "SELECT N'{answer}' AS answer, NULL AS complete, NULL AS used, NULL AS tables, NULL AS all_tables,
    NULL AS [schema], NULL AS name, NULL AS is_view, NULL AS [rows], NULL AS data, NULL AS total;"
        )
    };
    let inside = format!(
        "IF EXISTS (SELECT 1 FROM sys.fn_my_permissions(NULL, N'DATABASE')
    WHERE permission_name IN (N'VIEW DATABASE STATE', N'VIEW DATABASE PERFORMANCE STATE'))
    EXEC ({});
ELSE
    {}",
        literal(&read),
        only("denied")
    );
    format!(
        "{}
IF HAS_DBACCESS({}) = 1
    EXEC @run {};
ELSE
    {}",
        run_in(database),
        literal(database),
        literal(&inside),
        only("closed")
    )
}

pub fn parse_tables(set: &ResultSet) -> Part<Tables> {
    let names = [
        "answer",
        "complete",
        "used",
        "tables",
        "all_tables",
        "schema",
        "name",
        "is_view",
        "rows",
        "data",
        "total",
    ];
    let rows = rows(set, names).unwrap_or_default();
    let Some([answer, complete, used, count, all, ..]) = rows.first() else {
        return Part::Unknown;
    };
    match answer {
        Some("read") => {}
        Some("denied") => return Part::Denied("VIEW DATABASE STATE"),
        Some("closed") => return Part::Closed,
        _ => return Part::Unknown,
    }
    let bytes = |pages| number::<u64>(pages).unwrap_or_default() * PAGE;
    let largest = rows
        .iter()
        .filter_map(|[.., schema, name, is_view, rows, data, total]| {
            Some(Table {
                schema: text(*schema),
                name: (*name)?.to_owned(),
                is_view: yes(*is_view),
                rows: number(*rows)?,
                data: bytes(*data),
                total: bytes(*total),
            })
        })
        .collect();
    Part::Known(Tables {
        largest,
        count: number(*count).unwrap_or_default(),
        used: bytes(*used),
        all: bytes(*all),
        complete: yes(*complete),
    })
}

/// The values under `names`, whatever their order. `None` if one isn't there:
/// it's the answer to something else.
pub(super) fn rows<'a, const N: usize>(
    set: &'a ResultSet,
    names: [&str; N],
) -> Option<Vec<[Option<&'a str>; N]>> {
    let at = names.map(|name| set.columns.iter().position(|column| column == name));
    if at.contains(&None) {
        return None;
    }
    let value = |row: &'a Vec<Option<String>>, at: Option<usize>| row.get(at?)?.as_deref();
    let rows = set.rows.iter();
    Some(rows.map(|row| at.map(|at| value(row, at))).collect())
}

pub(super) fn number<T: std::str::FromStr>(value: Option<&str>) -> Option<T> {
    value?.parse().ok()
}

pub(super) fn text(value: Option<&str>) -> String {
    value.unwrap_or_default().to_owned()
}

pub(super) fn yes(value: Option<&str>) -> bool {
    value == Some("1")
}

/// Seconds as the server counted them: under zero if its clock was set back.
pub(super) fn seconds(value: Option<&str>) -> Option<u64> {
    number::<i64>(value).map(|seconds| seconds.max(0).unsigned_abs())
}

pub(super) fn stamp(at: Option<&str>, age: Option<&str>) -> Option<Stamp> {
    Some(Stamp {
        at: at?.to_owned(),
        seconds: seconds(age)?,
    })
}
