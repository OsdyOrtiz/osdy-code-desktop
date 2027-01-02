//! What is asked before anything is made: to the server, to the backup and to
//! a live source. And why a run can't even start.

use super::super::rules::Collation;
use crate::sql::results::ResultSet;
use crate::sql::scripts::folder_query;
use crate::sql::table_script::cell;
use crate::sql::{ident, literal};

/// Why a run doesn't start, with nothing made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reject {
    /// The new database's name is taken, or can't be one.
    Name,
    /// The login may not create databases.
    MayNotCreate,
    /// A server that restores no backups from its disks, as Azure's.
    Server,
    NotABackup,
    /// Only whole backups: this one is a log's, or of some files.
    NotFull,
    /// It was cut, or the server says it is damaged.
    Damaged,
    /// Made by a newer server than this one.
    Newer,
    /// In several files at once: how many.
    Striped(u32),
    /// Encrypted, or of an encrypted database, and this server doesn't have
    /// its certificate.
    Encrypted,
    /// The bytes it takes restored and the ones there are.
    NoRoom {
        need: u64,
        free: u64,
    },
    NoSource,
    /// Not its owner, in the source or in the restored copy.
    NotOwner,
    /// This edition takes no snapshots.
    NoSnapshots,
    /// The source has something a snapshot can't have.
    NotForSnapshots,
    /// A security policy may hide rows of a live source.
    Policies,
}

impl Reject {
    /// An English key for the app's `t()`.
    pub fn text(&self) -> &'static str {
        match self {
            Self::Name => "There is already a database with that name, or it can't be one.",
            Self::MayNotCreate => "Your login may not create databases on this server.",
            Self::Server => "This server doesn't restore backups from its own disks.",
            Self::NotABackup => "The file has no backup that can be read.",
            Self::NotFull => "It isn't a full backup.",
            Self::Damaged => "The backup was cut or is damaged.",
            Self::Newer => "The backup comes from a newer version of SQL Server than this one.",
            Self::Striped(_) => {
                "The backup is split in several files: only whole ones can be used."
            }
            Self::Encrypted => {
                "The backup is encrypted and this server doesn't have its certificate."
            }
            Self::NoRoom { .. } => "The server has no room for the temporary copy.",
            Self::NoSource => "The database isn't available.",
            Self::NotOwner => "Your login isn't an owner of the database.",
            Self::NoSnapshots => "This edition of SQL Server takes no snapshots: use a backup.",
            Self::NotForSnapshots => {
                "The database has files that a snapshot can't have: use a backup."
            }
            Self::Policies => "A security policy may hide rows of this database: use a backup.",
        }
    }
}

/// The server, as it says it is.
#[derive(Debug, Clone, Default)]
pub(super) struct Server {
    /// Its own name, whatever the connection calls it.
    pub name: String,
    pub login: String,
    /// Of its databases' format: it doesn't take a newer one.
    pub format: u32,
    /// Its databases' highest level.
    pub level: u16,
    pub data: String,
    pub log: String,
    pub year: u32,
    snapshots: bool,
}

/// `SUSER_SNAME`, and not the connection's user: with Windows it has none.
pub(super) fn server_query(new: &str) -> String {
    format!(
        "SELECT CONVERT(nvarchar(128), SERVERPROPERTY('ServerName')) AS name, SUSER_SNAME() AS login,
    HAS_PERMS_BY_NAME(NULL, NULL, 'CREATE ANY DATABASE') AS may_create,
    CONVERT(int, DATABASEPROPERTYEX(N'master', 'Version')) AS format,
    (SELECT compatibility_level FROM sys.databases WHERE name = N'master') AS level,
    CONVERT(int, SERVERPROPERTY('EngineEdition')) AS edition,
    CONVERT(nvarchar(128), SERVERPROPERTY('ProductVersion')) AS version,
    CONVERT(nvarchar(4000), SERVERPROPERTY('InstanceDefaultDataPath')) AS data,
    CONVERT(nvarchar(4000), SERVERPROPERTY('InstanceDefaultLogPath')) AS log,
    CASE WHEN DB_ID({}) IS NULL THEN 0 ELSE 1 END AS taken,
    YEAR(SYSDATETIME()) AS year;",
        literal(new)
    )
}

/// `None` when it isn't an answer.
pub(super) fn server(rows: &ResultSet) -> Option<Result<Server, Reject>> {
    let row = rows.rows.first()?;
    let text = |at| cell(row, at).unwrap_or_default().to_owned();
    let number = |at| cell(row, at)?.parse::<u32>().ok();
    // Standard, Enterprise and Express; the others are Azure's.
    let edition = number(5)?;
    let version: Vec<u32> = text(6).split('.').filter_map(|n| n.parse().ok()).collect();
    let server = Server {
        name: text(0),
        login: text(1),
        format: number(3)?,
        level: number(4)?.try_into().ok()?,
        data: text(7),
        log: text(8),
        year: number(10)?,
        // From 2016 with its first service pack, or the largest edition.
        snapshots: edition == 3 || version >= vec![13, 0, 4001],
    };
    Some(if !(2..=4).contains(&edition) {
        Err(Reject::Server)
    } else if cell(row, 2) != Some("1") {
        Err(Reject::MayNotCreate)
    } else if cell(row, 9) != Some("0") {
        Err(Reject::Name)
    } else {
        Ok(server)
    })
}

/// A value by the name of its column: each version adds some.
fn named<'a>(set: &'a ResultSet, row: &'a [Option<String>], name: &str) -> Option<&'a str> {
    let at = set.columns.iter().position(|column| column == name)?;
    cell(row, at)
}

fn is(value: Option<&str>) -> bool {
    value.is_some_and(|value| matches!(value, "1" | "true" | "True"))
}

/// As [`folder_query`], with the backups of a folder instead of the databases'
/// files.
pub fn backup_files_query(folder: &str) -> String {
    folder_query(folder).replace("LIKE N'%.mdf'", "LIKE N'%.bak'")
}

pub(super) fn label_query(path: &str) -> String {
    format!("RESTORE LABELONLY FROM DISK = {};", literal(path))
}

pub(super) fn families(rows: &ResultSet) -> Option<u32> {
    named(rows, rows.rows.first()?, "FamilyCount")?.parse().ok()
}

/// One of the backups of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backup {
    pub position: u32,
    pub database: String,
    /// As the server writes it.
    pub finished: String,
    pub reject: Option<Reject>,
    /// What encrypted it.
    pub(super) key: Option<String>,
}

pub(super) fn backups(rows: &ResultSet, server: &Server) -> Vec<Backup> {
    let all = rows.rows.iter().filter_map(|row| {
        let value = |name| named(rows, row, name);
        let format: u32 = value("DatabaseVersion")?.parse().ok()?;
        let finished = value("BackupFinishDate").unwrap_or_default();
        let reject = if value("BackupType") != Some("1") {
            Some(Reject::NotFull)
        } else if finished.is_empty() || is(value("IsDamaged")) {
            Some(Reject::Damaged)
        } else if format > server.format {
            Some(Reject::Newer)
        } else {
            None
        };
        Some(Backup {
            position: value("Position")?.parse().ok()?,
            database: value("DatabaseName")?.into(),
            finished: finished.into(),
            reject,
            key: value("EncryptorThumbprint").and_then(thumbprint),
        })
    });
    all.collect()
}

fn thumbprint(text: &str) -> Option<String> {
    let digits = text.strip_prefix("0x")?;
    let hex = !digits.is_empty() && digits.bytes().all(|c| c.is_ascii_hexdigit());
    hex.then(|| text.to_owned())
}

/// The bytes the files take restored, the data's and the log's, and what
/// encrypts them on the disk.
pub(super) fn sizes(rows: &ResultSet) -> ([u64; 2], Vec<String>) {
    let (mut sizes, mut keys) = ([0; 2], Vec::new());
    for row in &rows.rows {
        let own = named(rows, row, "Size").and_then(|size| size.parse::<u64>().ok());
        let is_log = named(rows, row, "Type") == Some("L");
        sizes[usize::from(is_log)] += own.unwrap_or_default();
        keys.extend(named(rows, row, "TDEThumbprint").and_then(thumbprint));
    }
    keys.sort();
    keys.dedup();
    (sizes, keys)
}

/// How many of `keys`, which are thumbprints, this server lacks.
pub(super) fn keys_query(keys: &[String]) -> String {
    let keys: Vec<_> = keys.iter().map(|key| format!("({key})")).collect();
    format!(
        "SELECT COUNT(*) AS missing FROM (VALUES {}) AS k (thumbprint)
WHERE NOT EXISTS (SELECT 1 FROM [master].sys.certificates AS c WHERE c.thumbprint = k.thumbprint)
  AND NOT EXISTS (SELECT 1 FROM [master].sys.asymmetric_keys AS a WHERE a.thumbprint = k.thumbprint);",
        keys.join(", ")
    )
}

/// The disk a folder is in: the one with the longest name that starts it.
/// `None` when nobody knows, as with one the server gives no name of.
fn disk_of<'a>(folder: &str, spaces: &'a [super::Space]) -> Option<&'a super::Space> {
    let folder = folder.to_lowercase();
    let holds = |space: &&super::Space| {
        !space.volume.is_empty() && folder.starts_with(&space.volume.to_lowercase())
    };
    let volume = spaces.iter().filter(holds);
    volume.max_by_key(|space| space.volume.len())
}

/// Its free bytes.
pub(super) fn free_in(folder: &str, spaces: &[super::Space]) -> Option<u64> {
    disk_of(folder, spaces).map(|space| space.free)
}

/// What `files`, each with its path or its folder, take of each disk, added up
/// when they share one. `None` for the ones whose disk nobody knows.
fn by_disk<'a>(
    files: &[(String, u64)],
    spaces: &'a [super::Space],
) -> Vec<(u64, Option<&'a super::Space>)> {
    let mut disks: Vec<(u64, Option<&super::Space>)> = Vec::new();
    for (path, size) in files {
        let disk = disk_of(path, spaces);
        match disks.iter_mut().find(|(_, known)| *known == disk) {
            Some((need, _)) => *need += size,
            None => disks.push((*size, disk)),
        }
    }
    disks
}

/// The first disk without room for its `files` and what is left free there: the
/// filling would stop under it.
pub(super) fn no_room(files: &[(String, u64)], spaces: &[super::Space]) -> Option<Reject> {
    by_disk(files, spaces).into_iter().find_map(|(need, disk)| {
        let (need, free) = (need + disk?.floor(), disk?.free);
        (need > free).then_some(Reject::NoRoom { need, free })
    })
}

/// The free bytes of all the disks where `files` go, if they are known.
pub(super) fn free_for(files: &[(String, u64)], spaces: &[super::Space]) -> Option<u64> {
    let disks = by_disk(files, spaces).into_iter();
    disks.map(|(_, disk)| Some(disk?.free)).sum()
}

/// A database that rows are read from.
#[derive(Debug, Clone)]
pub(super) struct Database {
    pub collation: Collation,
    pub level: u16,
    pub reject: Option<Reject>,
}

/// From `master`. `live`: also what keeps a snapshot from being taken of it.
pub(super) fn database_query(name: &str) -> String {
    // Security policies came with SQL Server 2016.
    let policies =
        literal("SELECT @policies = COUNT(*) FROM sys.security_policies WHERE is_enabled = 1");
    let inside = format!(
        "SET @owner = IS_MEMBER(N'db_owner');
SELECT @odd = COUNT(*) FROM sys.filegroups WHERE type IN ('FX', 'FD');
IF EXISTS (SELECT 1 FROM sys.all_objects WHERE name = N'security_policies')
    EXEC sys.sp_executesql {policies}, N'@policies int OUTPUT', @policies OUTPUT;"
    );
    format!(
        "DECLARE @owner int, @odd int = 0, @policies int = 0;
IF DATABASEPROPERTYEX({text}, N'Status') = N'ONLINE' AND HAS_DBACCESS({text}) = 1
    EXEC {name}.sys.sp_executesql {inside},
        N'@owner int OUTPUT, @odd int OUTPUT, @policies int OUTPUT', @owner OUTPUT, @odd OUTPUT, @policies OUTPUT;
SELECT collation_name, compatibility_level, @owner AS owner, @odd AS odd, @policies AS policies,
    CASE WHEN source_database_id IS NULL AND state = 0 THEN 1 ELSE 0 END AS usual
FROM sys.databases WHERE name = {text};",
        text = literal(name),
        name = ident(name),
        inside = literal(&inside)
    )
}

pub(super) fn database(rows: &ResultSet, live: Option<&Server>) -> Option<Database> {
    let row = rows.rows.first()?;
    let some = |at| cell(row, at) != Some("0");
    let reject = if cell(row, 5) != Some("1") {
        Some(Reject::NoSource)
    } else if cell(row, 2) != Some("1") {
        Some(Reject::NotOwner)
    } else {
        live.and_then(|server| {
            if !server.snapshots {
                Some(Reject::NoSnapshots)
            } else if some(3) {
                Some(Reject::NotForSnapshots)
            } else {
                some(4).then_some(Reject::Policies)
            }
        })
    };
    Some(Database {
        // One that isn't available has none.
        collation: Collation::new(cell(row, 0).unwrap_or("Latin1_General_CI_AS"))?,
        level: cell(row, 1)?.parse().ok()?,
        reject,
    })
}

pub(super) fn data_files_query(database: &str) -> String {
    format!(
        "SELECT name, physical_name FROM {}.sys.database_files WHERE type = 0 ORDER BY file_id;",
        ident(database)
    )
}
