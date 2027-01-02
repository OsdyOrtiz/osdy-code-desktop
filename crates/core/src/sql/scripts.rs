//! The T-SQL behind the Database screen's forms. Each function returns the text
//! the form shows before it runs, so it reads as someone would write it by
//! hand; every name and value goes in quoted. The queries that fill the forms
//! are here too.

use serde::{Deserialize, Serialize};

use super::results::ResultSet;
use super::tokens::{Kind, pieces};
use super::{ident, literal, qualified};

pub mod shrink;

/// The field a script can't be written without: empty, or not valid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    Name,
    Database,
    Schema,
    Path,
    Position,
    Password,
    Collation,
    Login,
    Principal,
    Permission,
    /// A file to shrink.
    File,
    /// One smaller than what the file has in use.
    Size,
    /// The database is offline.
    Online,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recovery {
    Full,
    Simple,
    BulkLogged,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CreateDatabase {
    pub name: String,
    /// Empty: the server's default.
    pub collation: String,
    /// `None`: the model database's.
    pub recovery: Option<Recovery>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BackupKind {
    #[default]
    Full,
    Differential,
    Log,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Backup {
    pub database: String,
    /// On the server's disk, not this computer's.
    pub path: String,
    /// Leaves the chain of scheduled backups as it was.
    pub copy_only: bool,
    pub compression: bool,
    pub kind: BackupKind,
}

/// A file of the database inside a backup.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BackupFile {
    pub logical: String,
    pub physical: String,
    pub is_log: bool,
}

/// One of the backups a file holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BackupSet {
    pub position: u32,
    pub database: String,
    pub kind: String,
    /// As the server wrote it; empty if the backup didn't finish.
    pub finished: String,
}

/// Where the server keeps its files by default; empty when it doesn't say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DefaultPaths {
    pub data: String,
    pub log: String,
    pub backup: String,
    /// The server's clock, `yyyymmdd_hhmm`.
    pub now: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Restore {
    pub target: String,
    pub path: String,
    /// Which of the file's backups, from 1.
    pub position: u32,
    /// Logical name, new physical name.
    pub moves: Vec<(String, String)>,
    /// Without it the script refuses a name that is taken.
    pub replace: bool,
    /// Only with `replace`: there is nobody to disconnect otherwise.
    pub close_connections: bool,
    /// Leaves the database waiting for another backup.
    pub no_recovery: bool,
}

/// Whether a script carries the password or asterisks. What the screen shows
/// is always `Masked`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Secret {
    Shown,
    Masked,
    /// `<password>`, for a script whose password nobody knows. It isn't valid
    /// SQL: run as it is, it can't make a login anybody could guess.
    ToType,
}

#[derive(Clone, PartialEq, Eq)]
pub enum LoginKind {
    Sql {
        password: String,
        enforce_policy: bool,
        /// Change it on the first sign-in; the server then demands the policy.
        must_change: bool,
    },
    Windows,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateLogin {
    /// `DOMAIN\user` for a Windows login.
    pub name: String,
    pub kind: LoginKind,
    /// Empty: the server's default.
    pub default_database: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CreateUser {
    pub database: String,
    pub name: String,
    pub login: String,
    /// Empty: the server's default.
    pub default_schema: String,
    pub roles: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Grant,
    GrantWithGrantOption,
    Deny,
    Revoke,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Securable {
    Server,
    Database(String),
    Schema {
        database: String,
        name: String,
    },
    Object {
        database: String,
        schema: String,
        name: String,
    },
}

/// Takes a database offline, or brings it back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SetState {
    pub database: String,
    pub offline: bool,
    /// Only to take it offline. Everyone in it is cut off and what they hadn't
    /// committed is undone; without it the script fails if someone is.
    pub close_connections: bool,
}

/// Takes a database out of the server and leaves its files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Detach {
    pub database: String,
    /// Nobody can be using it, so there is nobody to cut off.
    pub offline: bool,
    /// As in [`SetState`].
    pub close_connections: bool,
    /// Its files too, from the server's disk, for good: only of this one.
    pub delete: Option<Seen>,
}

/// Which database has a name, as another may take it later.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub id: u32,
    /// As the server writes it, to compare it there.
    pub created: String,
}

/// A database's file, on the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseFile {
    pub path: String,
    pub is_log: bool,
}

/// Brings back a database from its files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Attach {
    pub name: String,
    /// The primary one first.
    pub files: Vec<String>,
    /// Its log is lost, and the server makes a new one.
    pub rebuild_log: bool,
}

/// What a primary file says of its database.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrimaryName {
    /// Empty if it doesn't say.
    pub name: String,
    /// From an older server to this one's version, for good.
    pub upgrade: Option<(String, String)>,
}

/// Something in a folder of the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderEntry {
    pub path: String,
    pub name: String,
    pub is_file: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Instance {
    /// Whether this login is an administrator.
    pub sysadmin: bool,
    /// Empty: the default one.
    pub instance: String,
}

/// Why the server couldn't attach a database, or read its file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachTrouble {
    /// It isn't allowed to open the file.
    Denied,
    /// Another program has it open.
    InUse,
    NotFound,
    /// The database is from a newer server.
    Newer,
    /// There is a database with that name.
    Taken,
}

/// Why the server couldn't open a path. It goes there as the account it runs as,
/// so what it can't do says nothing of the person's own permissions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskTrouble {
    Denied,
    NotFound,
    /// The other computer, or what it shares.
    Network,
}

/// Someone else's connection to a database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub id: i32,
    pub login: String,
    /// Empty for what the client didn't say.
    pub host: String,
    pub program: String,
    /// It uses the database from another one.
    pub elsewhere: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sessions {
    pub found: Vec<Session>,
    /// Whether this login may see other people's sessions. Without it, none
    /// found doesn't mean that nobody is there.
    pub complete: bool,
}

fn required(value: &str, missing: Missing) -> Result<&str, Missing> {
    if value.trim().is_empty() {
        Err(missing)
    } else {
        Ok(value)
    }
}

/// `WITH a,` and one option per line after it.
fn with(options: &[String]) -> String {
    format!("WITH {}", options.join(",\n    "))
}

impl CreateDatabase {
    pub fn script(&self) -> Result<String, Missing> {
        self.script_with("")
    }

    /// `files`: the `ON` clause, on its own lines.
    pub(super) fn script_with(&self, files: &str) -> Result<String, Missing> {
        let name = ident(required(&self.name, Missing::Name)?);
        let mut script = format!("CREATE DATABASE {name}{files}");
        if !self.collation.is_empty() {
            // A bare word: there is no way to quote it.
            let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
            if !self.collation.chars().all(word) {
                return Err(Missing::Collation);
            }
            script.push_str(&format!("\nCOLLATE {}", self.collation));
        }
        script.push(';');
        if let Some(recovery) = self.recovery {
            let recovery = match recovery {
                Recovery::Full => "FULL",
                Recovery::Simple => "SIMPLE",
                Recovery::BulkLogged => "BULK_LOGGED",
            };
            script.push_str(&format!(
                "\n-- Not on a database that already had this name.\n\
                 IF @@ERROR = 0\n    ALTER DATABASE {name} SET RECOVERY {recovery};"
            ));
        }
        Ok(script)
    }
}

impl SetState {
    /// From `master`: a session in the database would be using it itself.
    pub fn script(&self) -> Result<String, Missing> {
        let database = ident(not_system(&self.database)?);
        let (comment, state) = match (self.offline, self.close_connections) {
            (false, _) => ("", "ONLINE"),
            (true, true) => (
                "-- Cuts off everyone who is using it and undoes what they had not committed.\n",
                "OFFLINE WITH ROLLBACK IMMEDIATE",
            ),
            // Without either the script waits for them, however long.
            (true, false) => (
                "-- Fails at once, changing nothing, if someone is using it.\n",
                "OFFLINE WITH NO_WAIT",
            ),
        };
        Ok(in_database(
            "master",
            &format!("{comment}ALTER DATABASE {database} SET {state};"),
        ))
    }
}

/// Which database has that name now: see [`Seen`].
pub fn seen_query(database: &str) -> String {
    format!(
        "SELECT database_id, CONVERT(nvarchar(30), create_date, 126) AS created FROM sys.databases WHERE name = {};",
        literal(database)
    )
}

pub fn parse_seen(rows: &ResultSet) -> Option<Seen> {
    let row = rows.rows.first()?;
    Some(Seen {
        id: row.first()?.as_deref()?.parse().ok()?,
        created: row.get(1)?.as_deref()?.to_owned(),
    })
}

impl Detach {
    /// From `master`, as [`SetState`].
    pub fn script(&self) -> Result<String, Missing> {
        let database = not_system(&self.database)?;
        if let Some(seen) = &self.delete {
            return self.delete_script(database, seen);
        }
        let detach = format!("EXEC sp_detach_db @dbname = {};", literal(database));
        let sql = if self.closes() {
            format!(
                "-- Cuts off everyone who is using it and undoes what they had not committed.
BEGIN TRY
    ALTER DATABASE {} SET SINGLE_USER WITH ROLLBACK IMMEDIATE;
    {detach}
END TRY
BEGIN CATCH
    -- A failed detach leaves it closed to everyone else: open it again, and tell why it failed.
{}
    THROW;
END CATCH;",
                ident(database),
                reopen_script(database, CLOSED, "    ")
            )
        } else if self.offline {
            detach
        } else {
            format!(
                "-- While someone is using it, fails after about 20 seconds and changes nothing.\n{detach}"
            )
        };
        Ok(in_database("master", &sql))
    }

    /// The server deletes the files itself, but not those of one that is
    /// offline: it would only forget them.
    fn delete_script(&self, database: &str, seen: &Seen) -> Result<String, Missing> {
        if self.offline {
            return Err(Missing::Online);
        }
        let drop = format!("DROP DATABASE {};", ident(database));
        let (name, id) = (literal(database), seen.id);
        let checked = format!(
            "IF NOT EXISTS (SELECT 1 FROM sys.databases WHERE name = {name} AND database_id = {id}
      AND CONVERT(nvarchar(30), create_date, 126) = {})
    THROW 50000, N'This is not the database that was chosen: nothing was deleted.', 1;
IF DATABASEPROPERTYEX({name}, N'Status') <> N'ONLINE'
    OR EXISTS (SELECT 1 FROM sys.master_files WHERE database_id = {id} AND state <> 0)
    THROW 50000, N'The database, or one of its files, is not online, so it would stay on the disk: nothing was deleted.', 1;",
            literal(&seen.created)
        );
        let sql = if self.closes() {
            format!(
                "-- Deletes the database and its files. There is no undo. Cuts off everyone who is using it.
{checked}
BEGIN TRY
    ALTER DATABASE {} SET SINGLE_USER WITH ROLLBACK IMMEDIATE;
    {drop}
END TRY
BEGIN CATCH
    -- It wasn't deleted, and is closed to everyone else: open it again, and tell why it failed.
{}
    THROW;
END CATCH;",
                ident(database),
                reopen_script(database, CLOSED, "    ")
            )
        } else {
            format!(
                "-- Deletes the database and its files. There is no undo. While someone is using it, fails and changes nothing.\n{checked}\n{drop}"
            )
        };
        Ok(in_database("master", &sql))
    }

    fn closes(&self) -> bool {
        self.close_connections && !self.offline
    }

    /// What to run if it didn't end well: a cancel skips the script's `CATCH`,
    /// and what that one does may have failed.
    pub fn after_cancel(&self) -> Option<String> {
        self.closes()
            .then(|| reopen_script(&self.database, CLOSED, ""))
    }
}

impl Attach {
    /// From `master`. The new database is its login's, and the service broker stays
    /// as it was: neither is asked for.
    pub fn script(&self) -> Result<String, Missing> {
        let name = ident(required(&self.name, Missing::Name)?);
        if self.files.is_empty() {
            return Err(Missing::Path);
        }
        let files = self.files.iter().map(|path| {
            let path = literal(required(path, Missing::Path)?);
            Ok(format!("(FILENAME = {path})"))
        });
        let files = files.collect::<Result<Vec<_>, _>>()?.join(",\n    ");
        let (comment, how) = match self.rebuild_log {
            true => (
                "-- Without its log: the server makes a new one. It fails if the database wasn't closed cleanly.\n",
                "ATTACH_REBUILD_LOG",
            ),
            false => ("", "ATTACH"),
        };
        let sql = format!("{comment}CREATE DATABASE {name}\nON  {files}\nFOR {how};");
        Ok(in_database("master", &sql))
    }
}

/// What a detached database's primary file says of it. The statement isn't
/// documented, and needs more than most logins may: whoever asks has to manage
/// without its answer.
pub fn primary_files_query(path: &str) -> String {
    format!(
        "DBCC CHECKPRIMARYFILE({}, 3) WITH NO_INFOMSGS;",
        literal(path)
    )
}

/// Every file of the database, the primary one first, where it was before.
pub fn parse_primary_files(set: &ResultSet) -> Vec<DatabaseFile> {
    /// As in `sysfiles.status`.
    const LOG: i64 = 0x40;
    let rows = columns(set, ["status", "filename"]).into_iter();
    rows.map(|[status, path]| DatabaseFile {
        path: path.trim_end().to_owned(),
        is_log: status.parse().is_ok_and(|status: i64| status & LOG != 0),
    })
    .collect()
}

/// Its name and version, for [`parse_primary_name`].
pub fn primary_name_query(path: &str) -> String {
    let ask = format!(
        "DBCC CHECKPRIMARYFILE({}, 2) WITH NO_INFOMSGS;",
        literal(path)
    );
    format!(
        "SET NOCOUNT ON;
DECLARE @found TABLE (property sql_variant, value sql_variant);
INSERT @found EXEC ({});
SELECT CONVERT(nvarchar(128), property) AS property, CONVERT(nvarchar(4000), value) AS value,
    CONVERT(nvarchar(20), DATABASEPROPERTYEX(N'master', 'Version')) AS server
FROM @found;",
        literal(&ask)
    )
}

pub fn parse_primary_name(set: &ResultSet) -> PrimaryName {
    let rows = columns(set, ["property", "value", "server"]);
    let of = |name: &str| rows.iter().find(|[property, ..]| property == name);
    let name = of("Database name").map(|[_, name, _]| name.trim_end().to_owned());
    let versions = of("Database version").and_then(|[_, version, server]| {
        let (version, server) = (version.trim().parse().ok()?, server.parse().ok()?);
        (version < server).then(|| (release(version), release(server)))
    });
    PrimaryName {
        name: name.unwrap_or_default(),
        upgrade: versions,
    }
}

/// The server whose databases have this internal version.
fn release(version: u32) -> String {
    let year = match version {
        611 | 612 => "2005",
        655 => "2008",
        660 | 661 => "2008 R2",
        706 => "2012",
        782 => "2014",
        852 => "2016",
        868 | 869 => "2017",
        904 => "2019",
        957 => "2022",
        998 => "2025",
        other => return format!("SQL Server ({other})"),
    };
    format!("SQL Server {year}")
}

/// Everyone may run `xp_fileexist`, but it only tells the truth of a missing file
/// to an administrator.
pub fn file_exists_query(path: &str) -> String {
    format!(
        "SET NOCOUNT ON;
DECLARE @found TABLE (is_file int, is_folder int, has_parent int);
INSERT @found EXEC master.dbo.xp_fileexist {};
SELECT CASE WHEN is_file = 1 OR is_folder = 1 THEN 1
    WHEN IS_SRVROLEMEMBER(N'sysadmin') = 1 THEN 0 END AS found
FROM @found;",
        literal(path)
    )
}

/// `None` when it can't be known.
pub fn parse_file_exists(set: &ResultSet) -> Option<bool> {
    let [found] = columns(set, ["found"]).pop()?;
    match found.as_str() {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

/// The folders and the `.mdf` files in one of the server's folders, or its drives
/// for an empty one. Someone who isn't an administrator may get nothing at all.
pub fn folder_query(folder: &str) -> String {
    if folder.is_empty() {
        // SQL Server 2017 or later, and not for everyone: it also has the disks
        // mounted in a folder.
        return "IF OBJECT_ID(N'sys.dm_os_enumerate_fixed_drives') IS NOT NULL
    AND 1 IN (HAS_PERMS_BY_NAME(NULL, NULL, 'VIEW SERVER STATE'),
        HAS_PERMS_BY_NAME(NULL, NULL, 'VIEW SERVER PERFORMANCE STATE'))
    EXEC (N'SELECT fixed_drive_path AS drive FROM sys.dm_os_enumerate_fixed_drives ORDER BY drive;');
ELSE
    EXEC master.dbo.xp_fixeddrives;"
            .to_owned();
    }
    format!(
        "SET NOCOUNT ON;
DECLARE @found TABLE (name nvarchar(4000), depth int, is_file int);
INSERT @found EXEC master.dbo.xp_dirtree {}, 1, 1;
SELECT name, is_file
FROM @found
WHERE is_file = 0 OR LOWER(name) LIKE N'%.mdf'
ORDER BY is_file, name;",
        literal(folder)
    )
}

/// What [`folder_query`] found in the same `folder`.
pub fn parse_folder(folder: &str, set: &ResultSet) -> Vec<FolderEntry> {
    if folder.is_empty() {
        let drives = columns(set, ["drive"]).into_iter();
        let drives = drives.map(|[drive]| match drive.len() {
            1 => format!("{drive}:\\"),
            _ => drive,
        });
        return drives
            .map(|drive| FolderEntry {
                path: drive.clone(),
                name: drive,
                is_file: false,
            })
            .collect();
    }
    let rows = columns(set, ["name", "is_file"]).into_iter();
    rows.map(|[name, is_file]| FolderEntry {
        path: in_folder(folder, &name),
        name,
        is_file: is_file == "1",
    })
    .collect()
}

/// The folders down to `folder`, itself included: what each is called and its path.
pub fn folder_way(folder: &str) -> Vec<(String, String)> {
    let separator = if folder.starts_with('/') { '/' } else { '\\' };
    let mut parts = folder.split(separator).filter(|part| !part.is_empty());
    let root = if separator == '/' {
        ("/".to_owned(), "/".to_owned())
    } else if folder.starts_with("\\\\") {
        // A share is as far up as it goes.
        let share: Vec<_> = parts.by_ref().take(2).collect();
        let share = format!("\\\\{}", share.join("\\"));
        (share.clone(), share)
    } else if let Some(drive) = parts.next() {
        (drive.to_owned(), format!("{drive}\\"))
    } else {
        return Vec::new();
    };
    let mut way = vec![root];
    for part in parts {
        let path = in_folder(&way[way.len() - 1].1, part);
        way.push((part.to_owned(), path));
    }
    way
}

/// Where to look for what is typed: the folder of a file, or the folder itself.
/// Empty for a name without a folder.
pub fn folder_of(path: &str) -> String {
    let whole = path.starts_with('/') || path.starts_with("\\\\") || path.get(1..2) == Some(":");
    if !whole {
        return String::new();
    }
    let mut way = folder_way(path);
    let is_file = way.last().is_some_and(|(name, _)| name.contains('.'));
    if is_file && way.len() > 1 && !path.ends_with(['\\', '/']) {
        way.pop();
    }
    way.pop().map(|(_, folder)| folder).unwrap_or_default()
}

/// Only Linux tells two paths apart by their case.
pub fn same_path(a: &str, b: &str) -> bool {
    a == b || !a.starts_with('/') && a.to_lowercase() == b.to_lowercase()
}

/// Every file of the server's databases, as far as this login can see.
pub fn attached_files_query() -> String {
    "SELECT DB_NAME(database_id) AS [database], physical_name AS path\nFROM sys.master_files;"
        .to_owned()
}

/// Each database with one of its files.
pub fn parse_attached_files(set: &ResultSet) -> Vec<(String, String)> {
    let rows = columns(set, ["database", "path"]).into_iter();
    rows.map(|[database, path]| (database, path)).collect()
}

pub fn instance_query() -> String {
    "SELECT IS_SRVROLEMEMBER(N'sysadmin') AS sysadmin,
    CONVERT(nvarchar(128), SERVERPROPERTY('InstanceName')) AS instance;"
        .to_owned()
}

pub fn parse_instance(set: &ResultSet) -> Instance {
    let row = columns(set, ["sysadmin", "instance"]).pop();
    let [sysadmin, instance] = row.unwrap_or_default();
    Instance {
        sysadmin: sysadmin == "1",
        instance,
    }
}

/// From the server's error, whatever its language.
pub fn attach_trouble(number: u32, text: &str) -> Option<AttachTrouble> {
    match number {
        948 => return Some(AttachTrouble::Newer),
        1801 => return Some(AttachTrouble::Taken),
        5120 | 5123 | 5133 => {}
        _ => return None,
    }
    match system_error(text)? {
        2 | 3 => Some(AttachTrouble::NotFound),
        5 => Some(AttachTrouble::Denied),
        32 => Some(AttachTrouble::InUse),
        _ => None,
    }
}

/// Of a backup's file, or of a database's, from the server's error.
pub fn disk_trouble(number: u32, text: &str) -> Option<DiskTrouble> {
    if !matches!(number, 3201..=3203 | 3634 | 5120 | 5123 | 5133) {
        return None;
    }
    match system_error(text)? {
        2 | 3 | 15 => Some(DiskTrouble::NotFound),
        5 | 65 | 1326 => Some(DiskTrouble::Denied),
        51 | 53 | 64 | 67 | 1231 => Some(DiskTrouble::Network),
        _ => None,
    }
}

/// The account the server runs as. It needs `VIEW SERVER STATE`.
pub fn service_account_query() -> String {
    "SELECT TOP (1) service_account AS account
FROM sys.dm_server_services
WHERE filename LIKE N'%sqlservr.exe%';"
        .to_owned()
}

pub fn parse_service_account(set: &ResultSet) -> Option<String> {
    let [account] = columns(set, ["account"]).pop()?;
    (!account.is_empty()).then_some(account)
}

/// Whether `account` only exists in the server's computer, and so another one
/// sees that computer's own (`DOMAIN\COMPUTER$`) instead.
pub fn goes_as_computer(account: &str) -> bool {
    let account = account.to_lowercase();
    let own = [
        "localsystem",
        "nt authority\\system",
        "nt authority\\network service",
        "nt authority\\networkservice",
    ];
    account.starts_with("nt service\\") || own.contains(&account.as_str())
}

/// The operating system's error, which is always as `5(Access is denied.)`.
fn system_error(text: &str) -> Option<u32> {
    let quoted = text.split(['"', '\'']);
    // A path may have the same.
    let said = quoted.filter(|part| !part.contains(['\\', '/']));
    said.flat_map(|part| part.match_indices('(').map(move |(at, _)| &part[..at]))
        .find_map(|before| {
            let digits = before.trim_end_matches(|c: char| c.is_ascii_digit()).len();
            before[digits..].parse().ok()
        })
}

/// For a Windows command prompt: lets the service of this `instance` (empty: the
/// default one) open each file. Empty for what has no such command.
pub fn grant_commands(files: &[String], instance: &str) -> String {
    let service = match instance {
        "" => "MSSQLSERVER".to_owned(),
        name => format!("MSSQL${name}"),
    };
    // A name can come from the file itself: none may end the quotes.
    let plain = |path: &&String| {
        !path.starts_with('/') && !path.contains(|c: char| c == '"' || c.is_control())
    };
    let commands = files.iter().filter(plain);
    let commands =
        commands.map(|path| format!("icacls \"{path}\" /grant \"NT Service\\{service}:F\""));
    commands.collect::<Vec<_>>().join("\n")
}

/// A system database is refused as if none had been chosen.
fn not_system(database: &str) -> Result<&str, Missing> {
    let database = required(database, Missing::Database)?;
    match is_system(database) {
        true => Err(Missing::Database),
        false => Ok(database),
    }
}

/// Whether `database` is one of the server's own, by any of the names the
/// server would take for it: it ignores trailing spaces, and most ignore case.
pub(super) fn is_system(database: &str) -> bool {
    let name = database.trim_end();
    let mut own = ["master", "model", "msdb", "tempdb"].iter();
    own.any(|own| own.eq_ignore_ascii_case(name))
}

/// Who else is in a database, for [`parse_sessions`]: whose current one it is,
/// and who holds it from another, which only the locks tell. The app's other
/// connections are among them. A script that only names it from another database
/// holds nothing between its statements, and can't be seen then.
pub fn sessions_query(database: &str) -> String {
    let id = &format!("DB_ID({})", literal(database));
    let sessions = |complete: u8, elsewhere: &str, held: &str| {
        format!(
            "SELECT v.complete, s.session_id, s.login_name, s.host_name, s.program_name,{elsewhere} AS elsewhere
FROM (SELECT {complete} AS complete) AS v
LEFT JOIN sys.dm_exec_sessions AS s ON (s.database_id = {id}{held})
    AND s.is_user_process = 1 AND s.session_id <> @@SPID
ORDER BY s.login_name, s.session_id;"
        )
    };
    let all = sessions(
        1,
        &format!("\n    CASE WHEN s.database_id = {id} THEN 0 ELSE 1 END"),
        &format!(
            "\n    OR s.session_id IN (SELECT l.request_session_id FROM sys.dm_tran_locks AS l
        WHERE l.resource_type = N'DATABASE' AND l.resource_database_id = {id})"
        ),
    );
    // Without permission the server shows a login only its own sessions, and
    // reading the locks fails: as a text, that isn't even looked at. SQL
    // Server 2022 has a narrower one; older ones answer NULL for it.
    format!(
        "IF 1 IN (HAS_PERMS_BY_NAME(NULL, NULL, 'VIEW SERVER STATE'),
        HAS_PERMS_BY_NAME(NULL, NULL, 'VIEW SERVER PERFORMANCE STATE'))
    EXEC ({});
ELSE
    {}",
        literal(&all),
        sessions(0, " 0", "")
    )
}

pub fn parse_sessions(set: &ResultSet) -> Sessions {
    let names = [
        "complete",
        "session_id",
        "login_name",
        "host_name",
        "program_name",
        "elsewhere",
    ];
    let rows = columns(set, names);
    Sessions {
        complete: rows.first().is_some_and(|[complete, ..]| complete == "1"),
        found: rows
            .into_iter()
            .filter_map(|[_, id, login, host, program, elsewhere]| {
                Some(Session {
                    id: id.parse().ok()?,
                    login,
                    host,
                    program,
                    elsewhere: elsewhere == "1",
                })
            })
            .collect(),
    }
}

/// Whether the server can make compressed backups, from its version and
/// edition. One that isn't known answers by itself.
pub fn can_compress(version: &str) -> bool {
    let edition = version.to_lowercase();
    !edition.contains("express") && !edition.contains("web edition")
}

/// Keeps an open transaction's changes, and undoes them. Inside another one
/// the first only closes the inner; the second undoes all of them.
pub const COMMIT: &str = "COMMIT TRANSACTION;";
pub const ROLLBACK: &str = "ROLLBACK TRANSACTION;";

impl Backup {
    /// Neither `INIT` nor `FORMAT`: a file that exists gets one more backup,
    /// it never loses the ones it has.
    pub fn script(&self) -> Result<String, Missing> {
        let database = ident(required(&self.database, Missing::Database)?);
        let path = literal(required(&self.path, Missing::Path)?);
        let differential = self.kind == BackupKind::Differential;
        let what = match self.kind {
            BackupKind::Full | BackupKind::Differential => "DATABASE",
            BackupKind::Log => "LOG",
        };
        let options: Vec<_> = [
            (differential, "DIFFERENTIAL"),
            // The server refuses the two together.
            (self.copy_only && !differential, "COPY_ONLY"),
            (self.compression, "COMPRESSION"),
            (true, "CHECKSUM"),
            (true, "STATS = 5"),
        ]
        .into_iter()
        .filter(|(on, _)| *on)
        .map(|(_, option)| option.to_owned())
        .collect();
        Ok(format!(
            "BACKUP {what} {database}\nTO DISK = {path}\n{};",
            with(&options)
        ))
    }
}

/// `position`: which of the backups the file holds, as each has its own files.
pub fn backup_files_query(path: &str, position: u32) -> String {
    format!(
        "RESTORE FILELISTONLY FROM DISK = {} WITH FILE = {position};",
        literal(path)
    )
}

pub fn backup_sets_query(path: &str) -> String {
    format!("RESTORE HEADERONLY FROM DISK = {};", literal(path))
}

/// The rows' values under `names`, `NULL` as empty; nothing if a column isn't
/// there. By name because each version of the server adds columns.
fn columns<const N: usize>(set: &ResultSet, names: [&str; N]) -> Vec<[String; N]> {
    let at = names.map(|name| set.columns.iter().position(|column| column == name));
    if at.contains(&None) {
        return Vec::new();
    }
    set.rows
        .iter()
        .map(|row| at.map(|at| at.and_then(|at| row.get(at)?.clone()).unwrap_or_default()))
        .collect()
}

pub fn parse_backup_files(set: &ResultSet) -> Vec<BackupFile> {
    columns(set, ["LogicalName", "PhysicalName", "Type"])
        .into_iter()
        .map(|[logical, physical, kind]| BackupFile {
            logical,
            physical,
            is_log: kind == "L",
        })
        .collect()
}

pub fn parse_backup_sets(set: &ResultSet) -> Vec<BackupSet> {
    let names = ["Position", "DatabaseName", "BackupType", "BackupFinishDate"];
    columns(set, names)
        .into_iter()
        .filter_map(|[position, database, kind, finished]| {
            let kind = match kind.as_str() {
                "1" => "Full",
                "2" => "Log",
                "4" => "File",
                "5" => "Differential",
                "6" => "Differential file",
                "7" => "Partial",
                "8" => "Differential partial",
                other => other,
            };
            Some(BackupSet {
                position: position.parse().ok()?,
                database,
                kind: kind.to_owned(),
                finished,
            })
        })
        .collect()
}

pub fn default_paths_query() -> String {
    "SELECT CAST(SERVERPROPERTY('InstanceDefaultDataPath') AS nvarchar(4000)) AS [data],
    CAST(SERVERPROPERTY('InstanceDefaultLogPath') AS nvarchar(4000)) AS [log],
    CAST(SERVERPROPERTY('InstanceDefaultBackupPath') AS nvarchar(4000)) AS [backup],
    CONVERT(char(8), SYSDATETIME(), 112)
        + '_' + REPLACE(CONVERT(char(5), SYSDATETIME(), 108), ':', '') AS [now];"
        .to_owned()
}

pub fn parse_default_paths(set: &ResultSet) -> DefaultPaths {
    let row = columns(set, ["data", "log", "backup", "now"]).pop();
    let [data, log, backup, now] = row.unwrap_or_default();
    DefaultPaths {
        data,
        log,
        backup,
        now,
    }
}

/// A new backup's file, in the server's folder for them and named after its
/// database, its kind and the server's time.
pub fn backup_path(paths: &DefaultPaths, database: &str, kind: BackupKind) -> String {
    let extension = match kind {
        BackupKind::Full | BackupKind::Differential => "bak",
        BackupKind::Log => "trn",
    };
    let name = file_name(database);
    in_folder(&paths.backup, &format!("{name}_{}.{extension}", paths.now))
}

/// `name` without what a file's name can't have.
fn file_name(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect()
}

/// With the server's separator, not this computer's. Without a folder the
/// server puts it in its own.
pub fn in_folder(folder: &str, file: &str) -> String {
    if folder.is_empty() {
        return file.to_owned();
    }
    let separator = if folder.contains('\\') { '\\' } else { '/' };
    let folder = folder.trim_end_matches(separator);
    format!("{folder}{separator}{file}")
}

/// Where each file of a backup goes when it is restored as `target`: the paths
/// inside the backup are another database's, or another computer's.
pub fn move_files(
    files: &[BackupFile],
    target: &str,
    data_dir: &str,
    log_dir: &str,
) -> Vec<(String, String)> {
    let name = file_name(target);
    let (mut data, mut logs) = (0, 0);
    files
        .iter()
        .map(|file| {
            let (dir, count, stem, first, rest) = if file.is_log {
                (log_dir, &mut logs, format!("{name}_log"), "ldf", "ldf")
            } else {
                (data_dir, &mut data, name.clone(), "mdf", "ndf")
            };
            let file_name = match *count {
                0 => format!("{stem}.{first}"),
                n => format!("{stem}_{n}.{rest}"),
            };
            *count += 1;
            (file.logical.clone(), in_folder(dir, &file_name))
        })
        .collect()
}

impl Restore {
    pub fn script(&self) -> Result<String, Missing> {
        let target = ident(required(&self.target, Missing::Name)?);
        let path = literal(required(&self.path, Missing::Path)?);
        if self.position == 0 {
            return Err(Missing::Position);
        }
        let mut options = vec![format!("FILE = {}", self.position)];
        for (logical, physical) in &self.moves {
            let physical = required(physical, Missing::Path)?;
            options.push(format!(
                "MOVE {} TO {}",
                literal(logical),
                literal(physical)
            ));
        }
        if self.replace {
            options.push("REPLACE".into());
        }
        if self.no_recovery {
            options.push("NORECOVERY".into());
        }
        options.push("STATS = 5".into());
        let restore = format!(
            "RESTORE DATABASE {target}\nFROM DISK = {path}\n{};",
            with(&options)
        );
        if !self.replace {
            return Ok(in_database(
                "master",
                &format!(
                    "-- Without REPLACE the server can still overwrite a database that is there: one in SIMPLE recovery that this backup came from.
IF DB_ID({name}) IS NOT NULL
BEGIN
    RAISERROR(N'There is already a database named “%s”: nothing was restored.', 16, 1, {name});
    RETURN;
END;
{restore}",
                    name = literal(&self.target)
                ),
            ));
        }
        if !self.close_connections {
            return Ok(in_database("master", &restore));
        }
        // After NORECOVERY the database is RESTORING, so the last check only
        // acts there when the RESTORE failed.
        Ok(in_database(
            "master",
            &format!(
                "-- A failed RESTORE must not end the batch: its last statement still has to run.
SET XACT_ABORT OFF;
ALTER DATABASE {target} SET SINGLE_USER WITH ROLLBACK IMMEDIATE;
{restore}
-- Restored or not. No TRY/CATCH: it would keep only the last error, not the cause.
{}",
                reopen_script(&self.target, "", "")
            ),
        ))
    }

    /// What to run after cancelling a restore that closed the connections: the
    /// cancel also skipped the script's own last statement.
    pub fn after_cancel(&self) -> Option<String> {
        (self.replace && self.close_connections).then(|| reopen_script(&self.target, "", ""))
    }
}

/// One that only some logins may enter, or already open again, isn't what a
/// detach left closed.
const CLOSED: &str = " AND user_access_desc = N'SINGLE_USER'";

/// Only while the database is `also` so. Each of its lines after `indent`: a
/// name may have lines of its own.
fn reopen_script(database: &str, also: &str, indent: &str) -> String {
    format!(
        "{indent}IF EXISTS (SELECT 1 FROM sys.databases WHERE name = {} AND state_desc = N'ONLINE'{also})
{indent}    ALTER DATABASE {} SET MULTI_USER;",
        literal(database),
        ident(database)
    )
}

/// Whether a batch goes to another database, or tried to: also when it is badly
/// written, as the server then ran nothing of it.
pub fn changes_database(batch: &str) -> bool {
    let mut pieces = pieces(batch);
    // A missing quote turns what is text and what isn't inside out.
    let broken = pieces.iter().any(|piece| {
        let next = batch[piece.end()..].chars().next();
        let glued = next.is_some_and(char::is_alphanumeric);
        let open = !piece.closed() && !piece.text.starts_with("--");
        open || piece.kind == Kind::Text && glued
    });
    if broken {
        let is_word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '@' | '#' | '$');
        let mut words = batch.split(|c| !is_word(c));
        return words.any(|word| word.eq_ignore_ascii_case("USE"));
    }
    pieces.retain(|piece| piece.kind != Kind::Comment);
    let is_symbol = |at: usize, symbol| pieces.get(at).is_some_and(|piece| piece.symbol(symbol));
    let is_word = |at: usize, word| pieces.get(at).is_some_and(|piece| piece.is(word));
    // Whether each open parenthesis is an `OPTION`'s.
    let mut open = Vec::new();
    (0..pieces.len()).any(|at| {
        if is_symbol(at, "(") {
            open.push(at > 0 && is_word(at - 1, "OPTION"));
        } else if is_symbol(at, ")") {
            open.pop();
        }
        // `OPTION (USE HINT('a'), USE PLAN N'…')`, and a column of a table.
        let hint = open.last() == Some(&true)
            && (is_word(at + 1, "HINT") && is_symbol(at + 2, "(") || is_word(at + 1, "PLAN"));
        let column = at > 0 && is_symbol(at - 1, ".");
        pieces[at].is("USE") && !hint && !column
    })
}

fn in_database(database: &str, sql: &str) -> String {
    format!("USE {}\nGO\n{sql}", ident(database))
}

/// By hand so the password can't reach a log.
impl std::fmt::Debug for LoginKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Sql {
                password: _,
                enforce_policy,
                must_change,
            } => f
                .debug_struct("Sql")
                .field("enforce_policy", enforce_policy)
                .field("must_change", must_change)
                .finish_non_exhaustive(),
            Self::Windows => f.write_str("Windows"),
        }
    }
}

fn password_literal(password: &str, secret: Secret) -> Result<String, Missing> {
    if password.is_empty() {
        return Err(Missing::Password);
    }
    Ok(match secret {
        Secret::Shown => literal(password),
        Secret::Masked => literal("********"),
        Secret::ToType => "<password>".into(),
    })
}

impl CreateLogin {
    pub fn script(&self, secret: Secret) -> Result<String, Missing> {
        let mut script = format!(
            "CREATE LOGIN {}",
            ident(required(&self.name, Missing::Name)?)
        );
        let mut options = Vec::new();
        if !self.default_database.is_empty() {
            options.push(format!(
                "DEFAULT_DATABASE = {}",
                ident(&self.default_database)
            ));
        }
        match &self.kind {
            LoginKind::Sql {
                password,
                enforce_policy,
                must_change,
            } => {
                let password = password_literal(password, secret)?;
                let change = if *must_change { " MUST_CHANGE" } else { "" };
                options.insert(0, format!("PASSWORD = {password}{change}"));
                // MUST_CHANGE is refused without both checks.
                let policy = if *enforce_policy || *must_change {
                    "ON"
                } else {
                    "OFF"
                };
                options.push(format!("CHECK_POLICY = {policy}"));
                if *must_change {
                    options.push("CHECK_EXPIRATION = ON".into());
                }
            }
            LoginKind::Windows => script.push_str("\nFROM WINDOWS"),
        }
        if !options.is_empty() {
            script.push('\n');
            script.push_str(&with(&options));
        }
        script.push(';');
        Ok(script)
    }
}

pub fn change_password(
    login: &str,
    password: &str,
    unlock: bool,
    secret: Secret,
) -> Result<String, Missing> {
    let login = ident(required(login, Missing::Login)?);
    let password = password_literal(password, secret)?;
    let unlock = if unlock { " UNLOCK" } else { "" };
    Ok(format!(
        "ALTER LOGIN {login} WITH PASSWORD = {password}{unlock};"
    ))
}

pub fn set_login_enabled(login: &str, enabled: bool) -> String {
    let state = if enabled { "ENABLE" } else { "DISABLE" };
    format!("ALTER LOGIN {} {state};", ident(login))
}

impl CreateUser {
    pub fn script(&self) -> Result<String, Missing> {
        let database = required(&self.database, Missing::Database)?;
        let name = ident(required(&self.name, Missing::Name)?);
        let login = ident(required(&self.login, Missing::Login)?);
        let mut script = format!("CREATE USER {name} FOR LOGIN {login}");
        if !self.default_schema.is_empty() {
            let schema = ident(&self.default_schema);
            script.push_str(&format!(" WITH DEFAULT_SCHEMA = {schema}"));
        }
        script.push(';');
        if !self.roles.is_empty() {
            script.push_str(
                "\n-- Not to a user that already had this name.\nIF @@ERROR = 0\nBEGIN\n",
            );
            for role in &self.roles {
                let role = ident(role);
                script.push_str(&format!("    ALTER ROLE {role} ADD MEMBER {name};\n"));
            }
            script.push_str("END;");
        }
        Ok(in_database(database, &script))
    }
}

fn members(kind: &str, member: &str, add: &[String], remove: &[String]) -> String {
    let line = |role: &String, action: &str| {
        format!(
            "ALTER {kind} {} {action} MEMBER {};",
            ident(role),
            ident(member)
        )
    };
    let added = add.iter().map(|role| line(role, "ADD"));
    let removed = remove.iter().map(|role| line(role, "DROP"));
    added.chain(removed).collect::<Vec<_>>().join("\n")
}

/// Empty when nothing changes.
pub fn server_role_members(login: &str, add: &[String], remove: &[String]) -> String {
    members("SERVER ROLE", login, add, remove)
}

/// Empty when nothing changes.
pub fn database_role_members(
    database: &str,
    user: &str,
    add: &[String],
    remove: &[String],
) -> String {
    let changes = members("ROLE", user, add, remove);
    if changes.is_empty() {
        return changes;
    }
    in_database(database, &changes)
}

/// What can be given on a securable, the usual first. Not every permission
/// the server knows: the rest is rare enough to write by hand.
pub fn permissions_for(securable: &Securable) -> &'static [&'static str] {
    match securable {
        Securable::Server => &[
            "CONNECT SQL",
            "VIEW ANY DATABASE",
            "VIEW ANY DEFINITION",
            "VIEW SERVER STATE",
            "CONNECT ANY DATABASE",
            "SELECT ALL USER SECURABLES",
            "CREATE ANY DATABASE",
            "ALTER ANY DATABASE",
            "ALTER ANY LOGIN",
            "ALTER ANY SERVER ROLE",
            "ALTER ANY CONNECTION",
            "ALTER ANY LINKED SERVER",
            "ALTER SERVER STATE",
            "ALTER SETTINGS",
            "ALTER TRACE",
            "ADMINISTER BULK OPERATIONS",
            "CONTROL SERVER",
        ],
        Securable::Database(_) => &[
            "CONNECT",
            "SELECT",
            "INSERT",
            "UPDATE",
            "DELETE",
            "EXECUTE",
            "REFERENCES",
            "VIEW DEFINITION",
            "VIEW DATABASE STATE",
            "SHOWPLAN",
            "CREATE TABLE",
            "CREATE VIEW",
            "CREATE PROCEDURE",
            "CREATE FUNCTION",
            "CREATE SCHEMA",
            "CREATE ROLE",
            "ALTER ANY SCHEMA",
            "ALTER ANY USER",
            "ALTER ANY ROLE",
            "BACKUP DATABASE",
            "BACKUP LOG",
            "ALTER",
            "CONTROL",
        ],
        Securable::Schema { .. } | Securable::Object { .. } => &[
            "SELECT",
            "INSERT",
            "UPDATE",
            "DELETE",
            "EXECUTE",
            "REFERENCES",
            "VIEW DEFINITION",
            "ALTER",
            "TAKE OWNERSHIP",
            "CONTROL",
        ],
    }
}

pub fn permission_script(
    change: Change,
    permissions: &[&str],
    securable: &Securable,
    principal: &str,
) -> Result<String, Missing> {
    // Permission names go in unquoted, so only the known ones do.
    let known = permissions_for(securable);
    if permissions.is_empty() || permissions.iter().any(|name| !known.contains(name)) {
        return Err(Missing::Permission);
    }
    let principal = ident(required(principal, Missing::Principal)?);
    let (database, on) = match securable {
        Securable::Server => ("master", String::new()),
        Securable::Database(database) => (required(database, Missing::Database)?, String::new()),
        Securable::Schema { database, name } => (
            required(database, Missing::Database)?,
            format!(" ON SCHEMA::{}", ident(required(name, Missing::Schema)?)),
        ),
        Securable::Object {
            database,
            schema,
            name,
        } => {
            let database = required(database, Missing::Database)?;
            let schema = required(schema, Missing::Schema)?;
            let name = required(name, Missing::Name)?;
            (database, format!(" ON OBJECT::{}", qualified(schema, name)))
        }
    };
    let what = format!("{}{on}", permissions.join(", "));
    let sql = match change {
        Change::Grant => format!("GRANT {what} TO {principal};"),
        Change::GrantWithGrantOption => {
            format!("GRANT {what} TO {principal} WITH GRANT OPTION;")
        }
        Change::Deny => format!("DENY {what} TO {principal};"),
        Change::Revoke => format!(
            "-- CASCADE: also from whoever got it from them. A permission given with
-- GRANT OPTION can't be revoked without it.
REVOKE {what} FROM {principal} CASCADE;"
        ),
    };
    Ok(in_database(database, &sql))
}

/// How `permissions_query` names a permission that can be passed on.
pub const WITH_GRANT_OPTION: &str = "GRANT_WITH_GRANT_OPTION";

/// Several changes in one script, from what `current` (`parse_permissions`)
/// says. A permission that can be passed on is revoked before it is denied or
/// given without that option: the server refuses the first and ignores the
/// second.
pub fn change_permissions(
    current: &[(String, String)],
    changes: &[(&str, Change)],
    securable: &Securable,
    principal: &str,
) -> Result<String, Missing> {
    let passes_on = |name: &str| {
        let mut current = current.iter();
        current.any(|(given, state)| given == name && state == WITH_GRANT_OPTION)
    };
    let kinds = [
        Change::Revoke,
        Change::Grant,
        Change::GrantWithGrantOption,
        Change::Deny,
    ];
    let mut scripts = Vec::new();
    for kind in kinds {
        let permissions: Vec<_> = changes
            .iter()
            .filter(|(name, change)| {
                let first = matches!(change, Change::Grant | Change::Deny) && passes_on(name);
                *change == kind || (kind == Change::Revoke && first)
            })
            .map(|(name, _)| *name)
            .collect();
        if !permissions.is_empty() {
            scripts.push(permission_script(kind, &permissions, securable, principal)?);
        }
    }
    if scripts.is_empty() {
        return Err(Missing::Permission);
    }
    Ok(scripts.join("\nGO\n"))
}

/// Name and state (`GRANT`, `DENY`, `WITH_GRANT_OPTION`) of each.
pub fn parse_permissions(set: &ResultSet) -> Vec<(String, String)> {
    columns(set, ["permission", "state"])
        .into_iter()
        .map(|[name, state]| (name, state))
        .collect()
}

/// The permissions given to `principal` itself on `securable`, not the ones it
/// has through a role or a wider securable.
pub fn permissions_query(securable: &Securable, principal: &str) -> String {
    let (from, scope, condition) = match securable {
        Securable::Server => ("sys".to_owned(), "server", "p.class = 100".to_owned()),
        Securable::Database(database) => (sys(database), "database", "p.class = 0".to_owned()),
        Securable::Schema { database, name } => (
            sys(database),
            "database",
            format!(
                "p.class = 3 AND p.major_id = (SELECT schema_id FROM {}.schemas WHERE name = {})",
                sys(database),
                literal(name)
            ),
        ),
        Securable::Object {
            database,
            schema,
            name,
        } => (
            sys(database),
            "database",
            // minor_id is the column, for a permission on just one.
            format!(
                "p.class = 1 AND p.minor_id = 0 AND p.major_id = OBJECT_ID({})",
                literal(&format!("{}.{}", ident(database), qualified(schema, name)))
            ),
        ),
    };
    format!(
        "SELECT DISTINCT p.permission_name AS [permission], p.state_desc AS [state]
FROM {from}.{scope}_permissions AS p
JOIN {from}.{scope}_principals AS g ON g.principal_id = p.grantee_principal_id
WHERE g.name = {}
    AND {condition}
ORDER BY [permission];",
        literal(principal)
    )
}

/// A database's catalog, from whichever one the connection is in.
fn sys(database: &str) -> String {
    format!("{}.sys", ident(database))
}

/// Logins or users: SQL, Windows, Windows group, and Microsoft Entra's two.
const PEOPLE: &str = "type IN ('S', 'U', 'G', 'E', 'X') AND name NOT LIKE N'##%'";
/// Without `public`: everyone is in it, and its members can't be changed.
const ROLES: &str = "type = 'R' AND name NOT LIKE N'##%' AND name <> N'public'";
const NOT_BUILT_IN: &str = "name NOT IN (N'sys', N'INFORMATION_SCHEMA', N'guest')";

fn names(from: &str, condition: &str) -> String {
    format!("SELECT name\nFROM {from}\nWHERE {condition}\nORDER BY name;")
}

/// What a query of names answered.
pub fn parse_names(set: &ResultSet) -> Vec<String> {
    let names = columns(set, ["name"]).into_iter();
    names.map(|[name]| name).collect()
}

pub fn logins_query() -> String {
    names("sys.server_principals", PEOPLE)
}

pub fn server_roles_query() -> String {
    names("sys.server_principals", ROLES)
}

pub fn databases_query() -> String {
    "SELECT name\nFROM sys.databases\nORDER BY name;".to_owned()
}

/// Where a database's files are, the primary one first; none for a login that
/// can't see them.
pub fn database_files_query(database: &str) -> String {
    format!(
        "SELECT physical_name AS path, type
FROM sys.master_files
WHERE database_id = DB_ID({})
ORDER BY file_id;",
        literal(database)
    )
}

pub fn parse_database_files(set: &ResultSet) -> Vec<DatabaseFile> {
    let rows = columns(set, ["path", "type"]).into_iter();
    rows.map(|[path, kind]| DatabaseFile {
        path,
        is_log: kind == "1",
    })
    .collect()
}

pub fn users_query(database: &str) -> String {
    names(
        &format!("{}.database_principals", sys(database)),
        &format!("{PEOPLE}\n    AND {NOT_BUILT_IN}"),
    )
}

pub fn database_roles_query(database: &str) -> String {
    names(&format!("{}.database_principals", sys(database)), ROLES)
}

pub fn schemas_query(database: &str) -> String {
    names(&format!("{}.schemas", sys(database)), NOT_BUILT_IN)
}

fn roles_of(from: &str, scope: &str, member: &str) -> String {
    format!(
        "SELECT r.name
FROM {from}.{scope}_role_members AS m
JOIN {from}.{scope}_principals AS r ON r.principal_id = m.role_principal_id
JOIN {from}.{scope}_principals AS p ON p.principal_id = m.member_principal_id
WHERE p.name = {}
ORDER BY r.name;",
        literal(member)
    )
}

pub fn login_roles_query(login: &str) -> String {
    roles_of("sys", "server", login)
}

pub fn user_roles_query(database: &str, user: &str) -> String {
    roles_of(&sys(database), "database", user)
}

/// How far a session's `BACKUP` or `RESTORE` is, asked from another session:
/// the driver only hands over its messages at the end.
pub fn progress_query(session: i32) -> String {
    format!(
        "SELECT percent_complete, command FROM sys.dm_exec_requests WHERE session_id = {session};"
    )
}

/// From 0 to 100; `None` when the session isn't there, or can't be seen.
pub fn parse_progress(set: &ResultSet) -> Option<f32> {
    let [percent] = columns(set, ["percent_complete"]).pop()?;
    percent.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::super::batches::split;
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    fn result(columns: &[&str], rows: &[&[Option<&str>]]) -> ResultSet {
        let mut set = ResultSet::new(strings(columns));
        for row in rows {
            set.push(row.iter().map(|value| value.map(str::to_owned)).collect());
        }
        set
    }

    #[test]
    fn only_editions_known_not_to_compress_are_told() {
        for version in [
            "16.0.1000.6 Express Edition (64-bit)",
            "15.0.2000.5 Express Edition with Advanced Services (64-bit)",
            "13.0.1601.5 Web Edition (64-bit)",
        ] {
            assert!(!can_compress(version), "{version}");
        }
        for version in [
            "16.0.1000.6 Standard Edition (64-bit)",
            "16.0.1000.6 Enterprise Edition: Core-based Licensing (64-bit)",
            "16.0.1000.6 Developer Edition (64-bit)",
            "16.0.1000.6 Enterprise Evaluation Edition (64-bit)",
            "12.0.2000.8 SQL Azure",
            "",
        ] {
            assert!(can_compress(version), "{version}");
        }
    }

    #[test]
    fn a_new_database_takes_the_servers_defaults_unless_told() {
        let mut new = CreateDatabase {
            name: "Sales]1".into(),
            ..Default::default()
        };
        assert_eq!(new.script().unwrap(), "CREATE DATABASE [Sales]]1];");
        new.collation = "Latin1_General_100_CI_AS".into();
        new.recovery = Some(Recovery::BulkLogged);
        assert_eq!(
            new.script().unwrap(),
            "CREATE DATABASE [Sales]]1]
COLLATE Latin1_General_100_CI_AS;
-- Not on a database that already had this name.
IF @@ERROR = 0
    ALTER DATABASE [Sales]]1] SET RECOVERY BULK_LOGGED;"
        );
        new.collation = "x; DROP DATABASE y".into();
        assert_eq!(new.script(), Err(Missing::Collation));
        new.name = " ".into();
        assert_eq!(new.script(), Err(Missing::Name));
    }

    #[test]
    fn a_backup_writes_the_options_its_kind_takes() {
        let mut backup = Backup {
            database: "Sales".into(),
            path: "/var/opt/it's.bak".into(),
            copy_only: true,
            compression: true,
            kind: BackupKind::Full,
        };
        assert_eq!(
            backup.script().unwrap(),
            "BACKUP DATABASE [Sales]
TO DISK = N'/var/opt/it''s.bak'
WITH COPY_ONLY,
    COMPRESSION,
    CHECKSUM,
    STATS = 5;"
        );
        backup.kind = BackupKind::Differential;
        assert_eq!(
            backup.script().unwrap(),
            "BACKUP DATABASE [Sales]
TO DISK = N'/var/opt/it''s.bak'
WITH DIFFERENTIAL,
    COMPRESSION,
    CHECKSUM,
    STATS = 5;"
        );
        backup.kind = BackupKind::Log;
        backup.compression = false;
        assert_eq!(
            backup.script().unwrap(),
            "BACKUP LOG [Sales]
TO DISK = N'/var/opt/it''s.bak'
WITH COPY_ONLY,
    CHECKSUM,
    STATS = 5;"
        );
        backup.path.clear();
        assert_eq!(backup.script(), Err(Missing::Path));
        backup.database.clear();
        assert_eq!(backup.script(), Err(Missing::Database));
    }

    #[test]
    fn a_backup_never_overwrites_the_file() {
        for kind in [BackupKind::Full, BackupKind::Differential, BackupKind::Log] {
            for (copy_only, compression) in [(false, false), (true, true)] {
                let script = Backup {
                    database: "a".into(),
                    path: "b".into(),
                    copy_only,
                    compression,
                    kind,
                }
                .script()
                .unwrap();
                assert!(!script.contains("INIT") && !script.contains("FORMAT"));
            }
        }
    }

    #[test]
    fn what_a_backup_holds_is_read_by_column_name() {
        assert_eq!(
            backup_files_query("C:\\it's.bak", 2),
            "RESTORE FILELISTONLY FROM DISK = N'C:\\it''s.bak' WITH FILE = 2;"
        );
        assert_eq!(
            backup_sets_query("C:\\it's.bak"),
            "RESTORE HEADERONLY FROM DISK = N'C:\\it''s.bak';"
        );
        let files = result(
            &["Type", "LogicalName", "Size", "PhysicalName"],
            &[
                &[Some("D"), Some("Sales"), Some("8"), Some("C:\\s.mdf")],
                &[Some("L"), Some("Sales_log"), None, Some("C:\\s.ldf")],
                &[Some("S"), Some("Docs"), None, Some("C:\\docs")],
            ],
        );
        let file = |logical: &str, physical: &str, is_log| BackupFile {
            logical: logical.into(),
            physical: physical.into(),
            is_log,
        };
        assert_eq!(
            parse_backup_files(&files),
            [
                file("Sales", "C:\\s.mdf", false),
                file("Sales_log", "C:\\s.ldf", true),
                file("Docs", "C:\\docs", false),
            ]
        );
        let sets = result(
            &["BackupType", "Position", "DatabaseName", "BackupFinishDate"],
            &[
                &[Some("1"), Some("1"), Some("Sales"), Some("2025-01-02")],
                &[Some("5"), Some("2"), Some("Sales"), None],
                &[Some("2"), Some("3"), Some("Sales"), Some("2025-01-04")],
                &[Some("42"), Some("4"), Some("Sales"), Some("2025-01-05")],
            ],
        );
        let sets: Vec<_> = parse_backup_sets(&sets)
            .into_iter()
            .map(|set| (set.position, set.database, set.kind, set.finished))
            .collect();
        let set = |position, kind: &str, finished: &str| {
            (position, "Sales".into(), kind.into(), finished.into())
        };
        assert_eq!(
            sets,
            [
                set(1, "Full", "2025-01-02"),
                set(2, "Differential", ""),
                set(3, "Log", "2025-01-04"),
                set(4, "42", "2025-01-05"),
            ]
        );
        let other = result(&["Message"], &[&[Some("x")]]);
        assert_eq!(parse_backup_files(&other), []);
        assert_eq!(parse_backup_sets(&other), []);
    }

    #[test]
    fn the_servers_folders_come_in_one_row() {
        assert_eq!(
            default_paths_query(),
            "SELECT CAST(SERVERPROPERTY('InstanceDefaultDataPath') AS nvarchar(4000)) AS [data],
    CAST(SERVERPROPERTY('InstanceDefaultLogPath') AS nvarchar(4000)) AS [log],
    CAST(SERVERPROPERTY('InstanceDefaultBackupPath') AS nvarchar(4000)) AS [backup],
    CONVERT(char(8), SYSDATETIME(), 112)
        + '_' + REPLACE(CONVERT(char(5), SYSDATETIME(), 108), ':', '') AS [now];"
        );
        let answer = |backup| {
            parse_default_paths(&result(
                &["data", "log", "backup", "now"],
                &[&[
                    Some("D:\\d\\"),
                    Some("D:\\l"),
                    backup,
                    Some("20250131_0905"),
                ]],
            ))
        };
        let paths = answer(Some("D:\\b\\"));
        assert_eq!((&*paths.data, &*paths.log), ("D:\\d\\", "D:\\l"));
        assert_eq!(
            backup_path(&paths, "Sa:les", BackupKind::Full),
            "D:\\b\\Sa_les_20250131_0905.bak"
        );
        let linux = DefaultPaths {
            backup: "/var/opt/mssql/data".into(),
            ..paths
        };
        assert_eq!(
            backup_path(&linux, "Sales", BackupKind::Log),
            "/var/opt/mssql/data/Sales_20250131_0905.trn"
        );
        // Older servers don't say, and take a bare name in their own folder.
        assert_eq!(
            backup_path(&answer(None), "Sales", BackupKind::Differential),
            "Sales_20250131_0905.bak"
        );
        assert_eq!(
            parse_default_paths(&ResultSet::default()),
            DefaultPaths::default()
        );
    }

    #[test]
    fn restored_files_are_named_after_the_target_in_the_servers_folders() {
        let files: Vec<_> = [
            ("a", false),
            ("a_log", true),
            ("b", false),
            ("b_log", true),
            ("c", false),
        ]
        .map(|(logical, is_log)| BackupFile {
            logical: logical.into(),
            physical: "D:\\old".into(),
            is_log,
        })
        .into();
        let moves = |target, data, log| {
            move_files(&files, target, data, log)
                .into_iter()
                .map(|(logical, physical)| format!("{logical} {physical}"))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            moves("New", "C:\\Data\\", "E:\\Logs"),
            [
                "a C:\\Data\\New.mdf",
                "a_log E:\\Logs\\New_log.ldf",
                "b C:\\Data\\New_1.ndf",
                "b_log E:\\Logs\\New_log_1.ldf",
                "c C:\\Data\\New_2.ndf",
            ]
        );
        assert_eq!(
            moves("a/b\\c:d*e?\"<>|\nñ", "/var/opt/mssql/data", "/logs/")[..2],
            [
                "a /var/opt/mssql/data/a_b_c_d_e______ñ.mdf",
                "a_log /logs/a_b_c_d_e______ñ_log.ldf",
            ]
        );
    }

    #[test]
    fn a_restore_picks_its_backup_and_moves_the_files() {
        let mut restore = Restore {
            target: "New".into(),
            path: "/b/it's.bak".into(),
            position: 2,
            moves: vec![("a'b".into(), "/d/New.mdf".into())],
            close_connections: true,
            ..Default::default()
        };
        assert_eq!(
            restore.script().unwrap(),
            "USE [master]
GO
-- Without REPLACE the server can still overwrite a database that is there: one in SIMPLE recovery that this backup came from.
IF DB_ID(N'New') IS NOT NULL
BEGIN
    RAISERROR(N'There is already a database named “%s”: nothing was restored.', 16, 1, N'New');
    RETURN;
END;
RESTORE DATABASE [New]
FROM DISK = N'/b/it''s.bak'
WITH FILE = 2,
    MOVE N'a''b' TO N'/d/New.mdf',
    STATS = 5;"
        );
        // In the same batch: nothing can make the database in between, and a
        // failed check has to stop the restore.
        restore.target = "It's]".into();
        let batches = split(&restore.script().unwrap());
        assert_eq!(batches.len(), 2);
        assert!(batches[1].sql.contains("IF DB_ID(N'It''s]') IS NOT NULL"));
        assert!(batches[1].sql.contains("RESTORE DATABASE [It's]]]"));
        restore.moves[0].1.clear();
        assert_eq!(restore.script(), Err(Missing::Path));
        restore.position = 0;
        assert_eq!(restore.script(), Err(Missing::Position));
        restore.path.clear();
        assert_eq!(restore.script(), Err(Missing::Path));
        restore.target.clear();
        assert_eq!(restore.script(), Err(Missing::Name));
    }

    #[test]
    fn a_failed_restore_gives_the_database_back_to_everyone() {
        let mut restore = Restore {
            target: "It's]".into(),
            path: "/b.bak".into(),
            position: 1,
            replace: true,
            close_connections: true,
            ..Default::default()
        };
        let script = restore.script().unwrap();
        assert_eq!(
            script,
            "USE [master]
GO
-- A failed RESTORE must not end the batch: its last statement still has to run.
SET XACT_ABORT OFF;
ALTER DATABASE [It's]]] SET SINGLE_USER WITH ROLLBACK IMMEDIATE;
RESTORE DATABASE [It's]]]
FROM DISK = N'/b.bak'
WITH FILE = 1,
    REPLACE,
    STATS = 5;
-- Restored or not. No TRY/CATCH: it would keep only the last error, not the cause.
IF EXISTS (SELECT 1 FROM sys.databases WHERE name = N'It''s]' AND state_desc = N'ONLINE')
    ALTER DATABASE [It's]]] SET MULTI_USER;"
        );
        assert_eq!(split(&script).len(), 2);

        // Waiting for another backup it isn't online, and the same check
        // leaves it alone.
        restore.no_recovery = true;
        assert_eq!(
            restore.script().unwrap(),
            script.replace("REPLACE,\n", "REPLACE,\n    NORECOVERY,\n")
        );

        restore.close_connections = false;
        assert!(!restore.script().unwrap().contains("_USER"));
    }

    fn login(password: &str, enforce_policy: bool, must_change: bool) -> CreateLogin {
        CreateLogin {
            name: "ana]".into(),
            kind: LoginKind::Sql {
                password: password.into(),
                enforce_policy,
                must_change,
            },
            default_database: "Sales".into(),
        }
    }

    #[test]
    fn a_login_is_written_for_its_kind() {
        assert_eq!(
            login("p'w", false, false).script(Secret::Shown).unwrap(),
            "CREATE LOGIN [ana]]]
WITH PASSWORD = N'p''w',
    DEFAULT_DATABASE = [Sales],
    CHECK_POLICY = OFF;"
        );
        // The server refuses MUST_CHANGE without both checks.
        assert_eq!(
            login("p'w", false, true).script(Secret::Shown).unwrap(),
            "CREATE LOGIN [ana]]]
WITH PASSWORD = N'p''w' MUST_CHANGE,
    DEFAULT_DATABASE = [Sales],
    CHECK_POLICY = ON,
    CHECK_EXPIRATION = ON;"
        );
        let mut windows = CreateLogin {
            name: "CORP\\ana".into(),
            kind: LoginKind::Windows,
            default_database: "Sales".into(),
        };
        assert_eq!(
            windows.script(Secret::Shown).unwrap(),
            "CREATE LOGIN [CORP\\ana]
FROM WINDOWS
WITH DEFAULT_DATABASE = [Sales];"
        );
        windows.default_database.clear();
        assert_eq!(
            windows.script(Secret::Shown).unwrap(),
            "CREATE LOGIN [CORP\\ana]\nFROM WINDOWS;"
        );
        windows.name.clear();
        assert_eq!(windows.script(Secret::Shown), Err(Missing::Name));
        assert_eq!(
            login("", true, false).script(Secret::Masked),
            Err(Missing::Password)
        );
    }

    #[test]
    fn the_preview_never_has_the_password() {
        let login = login("S3'cret", true, true);
        let changed = |secret| change_password("ana", "S3'cret", true, secret).unwrap();
        for (shown, masked) in [
            (
                login.script(Secret::Shown).unwrap(),
                login.script(Secret::Masked).unwrap(),
            ),
            (changed(Secret::Shown), changed(Secret::Masked)),
        ] {
            assert!(!masked.contains("S3") && !masked.contains("cret"));
            assert_eq!(masked, shown.replace("N'S3''cret'", "N'********'"));
        }
        let debug = format!("{login:?}");
        assert!(!debug.contains("S3") && debug.contains("must_change: true"));
    }

    #[test]
    fn an_existing_login_changes_password_or_is_switched_off() {
        assert_eq!(
            change_password("a]", "p'w", false, Secret::Shown).unwrap(),
            "ALTER LOGIN [a]]] WITH PASSWORD = N'p''w';"
        );
        assert_eq!(
            change_password("a", "p", true, Secret::Shown).unwrap(),
            "ALTER LOGIN [a] WITH PASSWORD = N'p' UNLOCK;"
        );
        let refused = |login, password| change_password(login, password, false, Secret::Shown);
        assert_eq!(refused("", "p"), Err(Missing::Login));
        assert_eq!(refused("a", ""), Err(Missing::Password));
        assert_eq!(set_login_enabled("a]", true), "ALTER LOGIN [a]]] ENABLE;");
        assert_eq!(set_login_enabled("a", false), "ALTER LOGIN [a] DISABLE;");
    }

    #[test]
    fn a_user_joins_its_roles_only_if_it_was_created() {
        let mut user = CreateUser {
            database: "Sales".into(),
            name: "ana]".into(),
            login: "CORP\\ana".into(),
            default_schema: "dbo".into(),
            roles: strings(&["db_datareader", "it's]"]),
        };
        assert_eq!(
            user.script().unwrap(),
            "USE [Sales]
GO
CREATE USER [ana]]] FOR LOGIN [CORP\\ana] WITH DEFAULT_SCHEMA = [dbo];
-- Not to a user that already had this name.
IF @@ERROR = 0
BEGIN
    ALTER ROLE [db_datareader] ADD MEMBER [ana]]];
    ALTER ROLE [it's]]] ADD MEMBER [ana]]];
END;"
        );
        user.default_schema.clear();
        user.roles.clear();
        assert_eq!(
            user.script().unwrap(),
            "USE [Sales]\nGO\nCREATE USER [ana]]] FOR LOGIN [CORP\\ana];"
        );
        user.login.clear();
        assert_eq!(user.script(), Err(Missing::Login));
        user.name.clear();
        assert_eq!(user.script(), Err(Missing::Name));
        user.database.clear();
        assert_eq!(user.script(), Err(Missing::Database));
    }

    #[test]
    fn only_the_roles_that_change_are_written() {
        let (add, remove) = (strings(&["a]", "b"]), strings(&["c"]));
        assert_eq!(
            server_role_members("ana", &add, &remove),
            "ALTER SERVER ROLE [a]]] ADD MEMBER [ana];
ALTER SERVER ROLE [b] ADD MEMBER [ana];
ALTER SERVER ROLE [c] DROP MEMBER [ana];"
        );
        assert_eq!(
            database_role_members("Sales", "ana", &add, &remove),
            "USE [Sales]
GO
ALTER ROLE [a]]] ADD MEMBER [ana];
ALTER ROLE [b] ADD MEMBER [ana];
ALTER ROLE [c] DROP MEMBER [ana];"
        );
        assert_eq!(server_role_members("ana", &[], &[]), "");
        assert_eq!(database_role_members("Sales", "ana", &[], &[]), "");
    }

    fn securables() -> [Securable; 4] {
        [
            Securable::Server,
            Securable::Database("Sa]les".into()),
            Securable::Schema {
                database: "Sa]les".into(),
                name: "it's".into(),
            },
            Securable::Object {
                database: "Sa]les".into(),
                schema: "it's".into(),
                name: "Orders".into(),
            },
        ]
    }

    #[test]
    fn a_permission_is_written_on_its_securable() {
        let [server, database, schema, object] = securables();
        let script =
            |change, permissions: &[&str], on| permission_script(change, permissions, on, "ana]");
        assert_eq!(
            script(
                Change::Grant,
                &["VIEW SERVER STATE", "CONNECT SQL"],
                &server
            )
            .unwrap(),
            "USE [master]\nGO\nGRANT VIEW SERVER STATE, CONNECT SQL TO [ana]]];"
        );
        assert_eq!(
            script(Change::GrantWithGrantOption, &["CREATE TABLE"], &database).unwrap(),
            "USE [Sa]]les]\nGO\nGRANT CREATE TABLE TO [ana]]] WITH GRANT OPTION;"
        );
        assert_eq!(
            script(Change::Deny, &["SELECT"], &schema).unwrap(),
            "USE [Sa]]les]\nGO\nDENY SELECT ON SCHEMA::[it's] TO [ana]]];"
        );
        assert_eq!(
            script(Change::Revoke, &["SELECT", "EXECUTE"], &object).unwrap(),
            "USE [Sa]]les]
GO
-- CASCADE: also from whoever got it from them. A permission given with
-- GRANT OPTION can't be revoked without it.
REVOKE SELECT, EXECUTE ON OBJECT::[it's].[Orders] FROM [ana]]] CASCADE;"
        );
    }

    #[test]
    fn a_permission_that_can_be_passed_on_is_revoked_before_it_is_reduced() {
        let [_, database, ..] = securables();
        let current = parse_permissions(&result(
            &["permission", "state"],
            &[
                &[Some("SELECT"), Some("GRANT_WITH_GRANT_OPTION")],
                &[Some("INSERT"), Some("GRANT_WITH_GRANT_OPTION")],
                &[Some("UPDATE"), Some("GRANT")],
                &[Some("EXECUTE"), Some("GRANT_WITH_GRANT_OPTION")],
            ],
        ));
        let changes = [
            ("SELECT", Change::Deny),
            ("INSERT", Change::Grant),
            ("UPDATE", Change::Deny),
            ("EXECUTE", Change::GrantWithGrantOption),
            ("DELETE", Change::Revoke),
        ];
        assert_eq!(
            change_permissions(&current, &changes, &database, "ana").unwrap(),
            "USE [Sa]]les]
GO
-- CASCADE: also from whoever got it from them. A permission given with
-- GRANT OPTION can't be revoked without it.
REVOKE SELECT, INSERT, DELETE FROM [ana] CASCADE;
GO
USE [Sa]]les]
GO
GRANT INSERT TO [ana];
GO
USE [Sa]]les]
GO
GRANT EXECUTE TO [ana] WITH GRANT OPTION;
GO
USE [Sa]]les]
GO
DENY SELECT, UPDATE TO [ana];"
        );
        assert_eq!(
            change_permissions(&current, &[], &database, "ana"),
            Err(Missing::Permission)
        );
        assert_eq!(
            change_permissions(&current, &changes, &database, ""),
            Err(Missing::Principal)
        );
    }

    #[test]
    fn only_a_levels_own_permissions_are_accepted() {
        let refused = |permissions: &[&str], on: &Securable| {
            permission_script(Change::Grant, permissions, on, "ana")
        };
        for (securable, valid) in securables().iter().zip([
            "VIEW ANY DATABASE",
            "BACKUP DATABASE",
            "CONTROL",
            "VIEW DEFINITION",
        ]) {
            assert!(refused(permissions_for(securable), securable).is_ok());
            assert!(refused(&[valid], securable).is_ok());
            for wrong in [&[][..], &["x TO y; --"], &[valid, "SELECT; --"]] {
                assert_eq!(refused(wrong, securable), Err(Missing::Permission));
            }
        }
        assert_eq!(
            refused(&["CREATE TABLE"], &Securable::Server),
            Err(Missing::Permission)
        );
        assert_eq!(
            permission_script(Change::Grant, &["CONNECT SQL"], &Securable::Server, ""),
            Err(Missing::Principal)
        );
        let on = |database: &str, schema: &str, name: &str| {
            refused(
                &["SELECT"],
                &Securable::Object {
                    database: database.into(),
                    schema: schema.into(),
                    name: name.into(),
                },
            )
        };
        assert_eq!(on("", "s", "n"), Err(Missing::Database));
        assert_eq!(on("d", "", "n"), Err(Missing::Schema));
        assert_eq!(on("d", "s", ""), Err(Missing::Name));
    }

    #[test]
    fn a_principals_explicit_permissions_are_read_where_they_live() {
        let [server, database, schema, object] =
            securables().map(|securable| permissions_query(&securable, "a'na"));
        assert_eq!(
            server,
            "SELECT DISTINCT p.permission_name AS [permission], p.state_desc AS [state]
FROM sys.server_permissions AS p
JOIN sys.server_principals AS g ON g.principal_id = p.grantee_principal_id
WHERE g.name = N'a''na'
    AND p.class = 100
ORDER BY [permission];"
        );
        let scoped = |condition: &str| {
            format!(
                "SELECT DISTINCT p.permission_name AS [permission], p.state_desc AS [state]
FROM [Sa]]les].sys.database_permissions AS p
JOIN [Sa]]les].sys.database_principals AS g ON g.principal_id = p.grantee_principal_id
WHERE g.name = N'a''na'
    AND {condition}
ORDER BY [permission];"
            )
        };
        assert_eq!(database, scoped("p.class = 0"));
        assert_eq!(
            schema,
            scoped(
                "p.class = 3 AND p.major_id = \
                 (SELECT schema_id FROM [Sa]]les].sys.schemas WHERE name = N'it''s')"
            )
        );
        assert_eq!(
            object,
            scoped(
                "p.class = 1 AND p.minor_id = 0 \
                 AND p.major_id = OBJECT_ID(N'[Sa]]les].[it''s].[Orders]')"
            )
        );
    }

    #[test]
    fn the_pickers_list_names_without_the_internal_ones() {
        for (query, expected) in [
            (
                logins_query(),
                "SELECT name
FROM sys.server_principals
WHERE type IN ('S', 'U', 'G', 'E', 'X') AND name NOT LIKE N'##%'
ORDER BY name;",
            ),
            (
                server_roles_query(),
                "SELECT name
FROM sys.server_principals
WHERE type = 'R' AND name NOT LIKE N'##%' AND name <> N'public'
ORDER BY name;",
            ),
            (
                databases_query(),
                "SELECT name\nFROM sys.databases\nORDER BY name;",
            ),
            (
                users_query("a]"),
                "SELECT name
FROM [a]]].sys.database_principals
WHERE type IN ('S', 'U', 'G', 'E', 'X') AND name NOT LIKE N'##%'
    AND name NOT IN (N'sys', N'INFORMATION_SCHEMA', N'guest')
ORDER BY name;",
            ),
            (
                database_roles_query("a]"),
                "SELECT name
FROM [a]]].sys.database_principals
WHERE type = 'R' AND name NOT LIKE N'##%' AND name <> N'public'
ORDER BY name;",
            ),
            (
                schemas_query("a]"),
                "SELECT name
FROM [a]]].sys.schemas
WHERE name NOT IN (N'sys', N'INFORMATION_SCHEMA', N'guest')
ORDER BY name;",
            ),
            (
                login_roles_query("it's"),
                "SELECT r.name
FROM sys.server_role_members AS m
JOIN sys.server_principals AS r ON r.principal_id = m.role_principal_id
JOIN sys.server_principals AS p ON p.principal_id = m.member_principal_id
WHERE p.name = N'it''s'
ORDER BY r.name;",
            ),
            (
                user_roles_query("a]", "it's"),
                "SELECT r.name
FROM [a]]].sys.database_role_members AS m
JOIN [a]]].sys.database_principals AS r ON r.principal_id = m.role_principal_id
JOIN [a]]].sys.database_principals AS p ON p.principal_id = m.member_principal_id
WHERE p.name = N'it''s'
ORDER BY r.name;",
            ),
        ] {
            assert_eq!(query, expected);
        }
        let answer = result(&["name"], &[&[Some("a")], &[Some("b")]]);
        assert_eq!(parse_names(&answer), ["a", "b"]);
    }

    #[test]
    fn progress_is_asked_for_one_session() {
        assert_eq!(
            progress_query(53),
            "SELECT percent_complete, command FROM sys.dm_exec_requests WHERE session_id = 53;"
        );
        let columns = &["percent_complete", "command"];
        let answer = result(columns, &[&[Some("41.5"), Some("BACKUP DATABASE")]]);
        assert_eq!(parse_progress(&answer), Some(41.5));
        assert_eq!(parse_progress(&result(columns, &[])), None);
    }

    #[test]
    fn cancelling_a_restore_reopens_the_database_it_closed() {
        let mut restore = Restore {
            target: "a]b".into(),
            replace: true,
            ..Restore::default()
        };
        assert_eq!(restore.after_cancel(), None);
        restore.close_connections = true;
        assert_eq!(
            restore.after_cancel().unwrap(),
            "IF EXISTS (SELECT 1 FROM sys.databases WHERE name = N'a]b' AND state_desc = N'ONLINE')
    ALTER DATABASE [a]]b] SET MULTI_USER;"
        );
    }

    #[test]
    fn a_database_goes_offline_from_master_and_comes_back() {
        let state = |database: &str, offline, close_connections| {
            SetState {
                database: database.into(),
                offline,
                close_connections,
            }
            .script()
        };
        assert_eq!(
            state("It's]\nGO", true, true).unwrap(),
            "USE [master]
GO
-- Cuts off everyone who is using it and undoes what they had not committed.
ALTER DATABASE [It's]]\nGO] SET OFFLINE WITH ROLLBACK IMMEDIATE;"
        );
        assert_eq!(split(&state("It's]\nGO", true, true).unwrap()).len(), 2);
        assert_eq!(
            state("a", true, false).unwrap(),
            "USE [master]
GO
-- Fails at once, changing nothing, if someone is using it.
ALTER DATABASE [a] SET OFFLINE WITH NO_WAIT;"
        );
        for close_connections in [true, false] {
            assert_eq!(
                state("a", false, close_connections).unwrap(),
                "USE [master]\nGO\nALTER DATABASE [a] SET ONLINE;"
            );
        }
        // The server compares names without their trailing spaces.
        for refused in ["", " ", "master", "MODEL", "msdb ", "tempdb"] {
            for offline in [true, false] {
                assert_eq!(state(refused, offline, true), Err(Missing::Database));
            }
        }
        assert!(state("master2", true, true).is_ok());
    }

    #[test]
    fn a_database_is_detached_from_master_and_reopened_if_it_could_not_be() {
        let detach = |database: &str, close_connections| Detach {
            database: database.into(),
            offline: false,
            close_connections,
            delete: None,
        };
        let free = detach("It's]\nGO", false);
        assert_eq!(
            free.script().unwrap(),
            "USE [master]
GO
-- While someone is using it, fails after about 20 seconds and changes nothing.
EXEC sp_detach_db @dbname = N'It''s]\nGO';"
        );
        assert_eq!(free.after_cancel(), None);
        let closing = detach("It's]\nGO", true);
        let script = closing.script().unwrap();
        assert_eq!(
            script,
            "USE [master]
GO
-- Cuts off everyone who is using it and undoes what they had not committed.
BEGIN TRY
    ALTER DATABASE [It's]]\nGO] SET SINGLE_USER WITH ROLLBACK IMMEDIATE;
    EXEC sp_detach_db @dbname = N'It''s]\nGO';
END TRY
BEGIN CATCH
    -- A failed detach leaves it closed to everyone else: open it again, and tell why it failed.
    IF EXISTS (SELECT 1 FROM sys.databases WHERE name = N'It''s]\nGO' AND state_desc = N'ONLINE' AND user_access_desc = N'SINGLE_USER')
        ALTER DATABASE [It's]]\nGO] SET MULTI_USER;
    THROW;
END CATCH;"
        );
        // A cancel skips the CATCH.
        assert_eq!(
            closing.after_cancel().unwrap(),
            "IF EXISTS (SELECT 1 FROM sys.databases WHERE name = N'It''s]\nGO' AND state_desc = N'ONLINE' AND user_access_desc = N'SINGLE_USER')
    ALTER DATABASE [It's]]\nGO] SET MULTI_USER;"
        );
        // Whatever it was asked: there is nobody to cut off.
        let offline = Detach {
            offline: true,
            ..closing
        };
        let out = offline.script().unwrap();
        assert_eq!(
            out,
            "USE [master]\nGO\nEXEC sp_detach_db @dbname = N'It''s]\nGO';"
        );
        assert_eq!(offline.after_cancel(), None);
        for script in [free.script().unwrap(), script, out] {
            assert_eq!(split(&script).len(), 2);
        }
        for refused in ["", " ", "master", "MODEL", "msdb ", "tempdb"] {
            for close_connections in [true, false] {
                let refused = detach(refused, close_connections).script();
                assert_eq!(refused, Err(Missing::Database));
            }
        }
    }

    #[test]
    fn a_databases_files_are_asked_for_by_its_name() {
        assert_eq!(
            database_files_query("it's]"),
            "SELECT physical_name AS path, type
FROM sys.master_files
WHERE database_id = DB_ID(N'it''s]')
ORDER BY file_id;"
        );
        let rows: &[&[Option<&str>]] = &[
            &[Some("D:\\v.mdf"), Some("0")],
            &[Some("L:\\v.ldf"), Some("1")],
        ];
        assert_eq!(
            parse_database_files(&result(&["path", "type"], rows)),
            [file("D:\\v.mdf", false), file("L:\\v.ldf", true)]
        );
    }

    fn file(path: &str, is_log: bool) -> DatabaseFile {
        DatabaseFile {
            path: path.into(),
            is_log,
        }
    }

    #[test]
    fn a_database_is_attached_with_the_files_it_is_given() {
        let attach = Attach {
            name: "ventas".into(),
            files: strings(&["D:\\SQLData\\ventas.mdf", "L:\\SQLLogs\\ventas_log.ldf"]),
            rebuild_log: false,
        };
        assert_eq!(
            attach.script().unwrap(),
            "USE [master]
GO
CREATE DATABASE [ventas]
ON  (FILENAME = N'D:\\SQLData\\ventas.mdf'),
    (FILENAME = N'L:\\SQLLogs\\ventas_log.ldf')
FOR ATTACH;"
        );
        let several = Attach {
            name: "It's]".into(),
            files: strings(&["D:\\it's.mdf", "E:\\b.ndf", "L:\\a.ldf", "L:\\b.ldf"]),
            ..attach.clone()
        };
        assert_eq!(
            several.script().unwrap(),
            "USE [master]
GO
CREATE DATABASE [It's]]]
ON  (FILENAME = N'D:\\it''s.mdf'),
    (FILENAME = N'E:\\b.ndf'),
    (FILENAME = N'L:\\a.ldf'),
    (FILENAME = N'L:\\b.ldf')
FOR ATTACH;"
        );
        let rebuilt = Attach {
            files: strings(&["D:\\SQLData\\ventas.mdf"]),
            rebuild_log: true,
            ..attach.clone()
        };
        assert_eq!(
            rebuilt.script().unwrap(),
            "USE [master]
GO
-- Without its log: the server makes a new one. It fails if the database wasn't closed cleanly.
CREATE DATABASE [ventas]
ON  (FILENAME = N'D:\\SQLData\\ventas.mdf')
FOR ATTACH_REBUILD_LOG;"
        );
        let without = |name: &str, files: &[&str]| {
            let (name, files) = (name.into(), strings(files));
            Attach {
                name,
                files,
                rebuild_log: false,
            }
            .script()
        };
        assert_eq!(without(" ", &["D:\\a.mdf"]), Err(Missing::Name));
        assert_eq!(without("a", &[]), Err(Missing::Path));
        assert_eq!(without("a", &["D:\\a.mdf", " "]), Err(Missing::Path));
    }

    #[test]
    fn a_database_is_deleted_with_its_files_only_while_it_is_online() {
        let seen = Seen {
            id: 7,
            created: "2027-01-01T20:10:00.123".into(),
        };
        let delete = |database: &str, close_connections| Detach {
            database: database.into(),
            offline: false,
            close_connections,
            delete: Some(seen.clone()),
        };
        let free = delete("It's]", false);
        // Offline, the server would take it out and leave its files.
        assert_eq!(
            free.script().unwrap(),
            "USE [master]
GO
-- Deletes the database and its files. There is no undo. While someone is using it, fails and changes nothing.
IF NOT EXISTS (SELECT 1 FROM sys.databases WHERE name = N'It''s]' AND database_id = 7
      AND CONVERT(nvarchar(30), create_date, 126) = N'2027-01-01T20:10:00.123')
    THROW 50000, N'This is not the database that was chosen: nothing was deleted.', 1;
IF DATABASEPROPERTYEX(N'It''s]', N'Status') <> N'ONLINE'
    OR EXISTS (SELECT 1 FROM sys.master_files WHERE database_id = 7 AND state <> 0)
    THROW 50000, N'The database, or one of its files, is not online, so it would stay on the disk: nothing was deleted.', 1;
DROP DATABASE [It's]]];"
        );
        assert_eq!(free.after_cancel(), None);
        let closing = delete("It's]", true);
        let script = closing.script().unwrap();
        assert!(script.contains(
            "SET SINGLE_USER WITH ROLLBACK IMMEDIATE;\n    DROP DATABASE [It's]]];\nEND TRY"
        ));
        assert!(script.contains("SET MULTI_USER;\n    THROW;\nEND CATCH;"));
        assert!(!script.contains("sp_detach_db"));
        assert!(closing.after_cancel().unwrap().contains("SET MULTI_USER"));
        for refused in ["", "master", "msdb "] {
            assert_eq!(delete(refused, true).script(), Err(Missing::Database));
        }
        let offline = Detach {
            offline: true,
            ..delete("v", false)
        };
        assert_eq!(offline.script(), Err(Missing::Online));
        for script in [free.script().unwrap(), script] {
            assert_eq!(split(&script).len(), 2);
            assert!(!crate::sql::guard::findings(&script).is_empty());
        }
    }

    #[test]
    fn a_detached_databases_files_are_read_from_its_primary_one() {
        assert_eq!(
            primary_files_query("D:\\it's.mdf"),
            "DBCC CHECKPRIMARYFILE(N'D:\\it''s.mdf', 3) WITH NO_INFOMSGS;"
        );
        let answer = result(
            &["status", "fileid", "name", "filename"],
            &[
                &[Some("2"), Some("1"), Some("v  "), Some("D:\\v.mdf  ")],
                &[Some("1048642"), Some("2"), Some("v_log"), Some("L:\\v.ldf")],
                &[Some("2"), Some("3"), Some("v2"), Some("E:\\v.ndf")],
            ],
        );
        let expected = [
            file("D:\\v.mdf", false),
            file("L:\\v.ldf", true),
            file("E:\\v.ndf", false),
        ];
        assert_eq!(parse_primary_files(&answer), expected);
        assert_eq!(
            parse_primary_files(&result(&["IsMDF"], &[&[Some("1")]])),
            []
        );

        // As text: the driver may not read what it answers.
        assert_eq!(
            primary_name_query("D:\\it's.mdf"),
            "SET NOCOUNT ON;
DECLARE @found TABLE (property sql_variant, value sql_variant);
INSERT @found EXEC (N'DBCC CHECKPRIMARYFILE(N''D:\\it''''s.mdf'', 2) WITH NO_INFOMSGS;');
SELECT CONVERT(nvarchar(128), property) AS property, CONVERT(nvarchar(4000), value) AS value,
    CONVERT(nvarchar(20), DATABASEPROPERTYEX(N'master', 'Version')) AS server
FROM @found;"
        );
        let named = |version, server| {
            let value = |name, value| vec![Some(name), Some(value), Some(server)];
            let rows = [
                value("Database name", "ventas "),
                value("Database version", version),
                value("Collation", "53256"),
            ];
            let rows: Vec<_> = rows.iter().map(Vec::as_slice).collect();
            parse_primary_name(&result(&["property", "value", "server"], &rows))
        };
        let older = |from: &str, to: &str| Some((from.to_owned(), to.to_owned()));
        for (version, server, upgrade) in [
            ("904", "957", older("SQL Server 2019", "SQL Server 2022")),
            ("700", "957", older("SQL Server (700)", "SQL Server 2022")),
            ("957", "957", None),
            ("998", "957", None),
            ("x", "957", None),
        ] {
            let name = "ventas".into();
            assert_eq!(named(version, server), PrimaryName { name, upgrade });
        }
        assert_eq!(
            parse_primary_name(&ResultSet::default()),
            PrimaryName::default()
        );
    }

    #[test]
    fn a_file_nobody_can_look_for_is_neither_there_nor_missing() {
        assert_eq!(
            file_exists_query("L:\\it's.ldf"),
            "SET NOCOUNT ON;
DECLARE @found TABLE (is_file int, is_folder int, has_parent int);
INSERT @found EXEC master.dbo.xp_fileexist N'L:\\it''s.ldf';
SELECT CASE WHEN is_file = 1 OR is_folder = 1 THEN 1
    WHEN IS_SRVROLEMEMBER(N'sysadmin') = 1 THEN 0 END AS found
FROM @found;"
        );
        let found = |value| parse_file_exists(&result(&["found"], &[&[value]]));
        assert_eq!(found(Some("1")), Some(true));
        assert_eq!(found(Some("0")), Some(false));
        assert_eq!(found(None), None);
        assert_eq!(parse_file_exists(&ResultSet::default()), None);
    }

    #[test]
    fn the_servers_folders_are_listed_and_walked() {
        assert_eq!(
            folder_query("D:\\it's"),
            "SET NOCOUNT ON;
DECLARE @found TABLE (name nvarchar(4000), depth int, is_file int);
INSERT @found EXEC master.dbo.xp_dirtree N'D:\\it''s', 1, 1;
SELECT name, is_file
FROM @found
WHERE is_file = 0 OR LOWER(name) LIKE N'%.mdf'
ORDER BY is_file, name;"
        );
        let entry = |path: &str, name: &str, is_file| FolderEntry {
            path: path.into(),
            name: name.into(),
            is_file,
        };
        let listed = result(
            &["name", "is_file"],
            &[&[Some("Old"), Some("0")], &[Some("v.mdf"), Some("1")]],
        );
        let expected = [
            entry("D:\\Data\\Old", "Old", false),
            entry("D:\\Data\\v.mdf", "v.mdf", true),
        ];
        assert_eq!(parse_folder("D:\\Data", &listed), expected);
        // Its drives, as each version says them.
        assert_eq!(
            folder_query(""),
            "IF OBJECT_ID(N'sys.dm_os_enumerate_fixed_drives') IS NOT NULL
    AND 1 IN (HAS_PERMS_BY_NAME(NULL, NULL, 'VIEW SERVER STATE'),
        HAS_PERMS_BY_NAME(NULL, NULL, 'VIEW SERVER PERFORMANCE STATE'))
    EXEC (N'SELECT fixed_drive_path AS drive FROM sys.dm_os_enumerate_fixed_drives ORDER BY drive;');
ELSE
    EXEC master.dbo.xp_fixeddrives;"
        );
        let drives = result(&["drive", "MB free"], &[&[Some("D"), Some("9")]]);
        assert_eq!(parse_folder("", &drives), [entry("D:\\", "D:\\", false)]);
        let drives = result(&["drive"], &[&[Some("C:\\")], &[Some("D:\\mnt\\")]]);
        let expected = [
            entry("C:\\", "C:\\", false),
            entry("D:\\mnt\\", "D:\\mnt\\", false),
        ];
        assert_eq!(parse_folder("", &drives), expected);

        let way = |folder: &str| -> Vec<(String, String)> { folder_way(folder) };
        let steps = |steps: &[(&str, &str)]| -> Vec<(String, String)> {
            let owned = steps
                .iter()
                .map(|(name, to)| (name.to_string(), to.to_string()));
            owned.collect()
        };
        assert_eq!(way(""), []);
        assert_eq!(way("D:\\"), steps(&[("D:", "D:\\")]));
        assert_eq!(
            way("D:\\SQLData\\Old\\"),
            steps(&[
                ("D:", "D:\\"),
                ("SQLData", "D:\\SQLData"),
                ("Old", "D:\\SQLData\\Old")
            ])
        );
        assert_eq!(
            way("\\\\nas\\sql\\data"),
            steps(&[
                ("\\\\nas\\sql", "\\\\nas\\sql"),
                ("data", "\\\\nas\\sql\\data")
            ])
        );
        assert_eq!(
            way("/var/opt"),
            steps(&[("/", "/"), ("var", "/var"), ("opt", "/var/opt")])
        );
    }

    #[test]
    fn the_folder_of_what_is_typed_is_where_to_look() {
        for (typed, folder) in [
            ("D:\\b\\v.bak", "D:\\b"),
            ("D:\\v.bak", "D:\\"),
            ("D:\\b", "D:\\b"),
            ("D:\\b.old\\", "D:\\b.old"),
            ("\\\\nas.corp\\sql", "\\\\nas.corp\\sql"),
            ("\\\\nas.corp\\sql\\v.bak", "\\\\nas.corp\\sql"),
            ("/var/opt/v.bak", "/var/opt"),
            // Only the server knows where a bare name goes.
            ("v.bak", ""),
            ("", ""),
        ] {
            assert_eq!(folder_of(typed), folder, "{typed}");
        }
    }

    #[test]
    fn why_a_path_could_not_be_opened_is_known_in_any_language() {
        let said = |error: &str| {
            format!("Cannot open backup device '\\\\n\\5(a).bak'. Operating system error {error}.")
        };
        for (error, why) in [
            ("5(Access is denied.)", Some(DiskTrouble::Denied)),
            ("5(Acceso denegado.)", Some(DiskTrouble::Denied)),
            (
                "1326(The user name or password is incorrect.)",
                Some(DiskTrouble::Denied),
            ),
            (
                "2(The system cannot find the file specified.)",
                Some(DiskTrouble::NotFound),
            ),
            (
                "3(The system cannot find the path specified.)",
                Some(DiskTrouble::NotFound),
            ),
            (
                "53(The network path was not found.)",
                Some(DiskTrouble::Network),
            ),
            (
                "67(The network name cannot be found.)",
                Some(DiskTrouble::Network),
            ),
            ("112(There is not enough space on the disk.)", None),
        ] {
            assert_eq!(disk_trouble(3201, &said(error)), why, "{error}");
        }
        // Another error that happens to have something like it.
        assert_eq!(disk_trouble(3241, &said("5(x)")), None);
    }

    #[test]
    fn the_servers_account_is_told_only_if_it_says_it() {
        let sql = service_account_query();
        assert!(sql.contains("sys.dm_server_services") && sql.contains("sqlservr.exe"));
        let answer = |account| parse_service_account(&result(&["account"], &[&[account]]));
        assert_eq!(
            answer(Some("NT Service\\MSSQLSERVER")).as_deref(),
            Some("NT Service\\MSSQLSERVER")
        );
        assert_eq!(answer(None), None);
        assert_eq!(parse_service_account(&ResultSet::default()), None);

        for (account, as_computer) in [
            ("NT Service\\MSSQLSERVER", true),
            ("NT AUTHORITY\\NETWORK SERVICE", true),
            ("NT AUTHORITY\\NETWORKSERVICE", true),
            ("LocalSystem", true),
            // It has no name on the network.
            ("NT AUTHORITY\\LOCAL SERVICE", false),
            ("CORP\\sqlsvc", false),
            (".\\sql", false),
        ] {
            assert_eq!(goes_as_computer(account), as_computer, "{account}");
        }
    }

    #[test]
    fn the_same_file_is_told_by_its_path() {
        assert!(same_path("D:\\Data\\V.mdf", "d:\\data\\v.MDF"));
        assert!(!same_path("D:\\v.mdf", "E:\\v.mdf"));
        assert!(same_path("/var/v.mdf", "/var/v.mdf"));
        assert!(!same_path("/var/v.mdf", "/var/V.mdf"));
    }

    #[test]
    fn why_an_attach_failed_is_known_in_any_language() {
        for (number, text, why) in [
            (
                5120,
                "Unable to open the physical file \"D:\\old 32(a).mdf\". Operating system error 5: \"5(Access is denied.)\".",
                Some(AttachTrouble::Denied),
            ),
            (
                5123,
                "CREATE FILE encountered operating system error 32(The process cannot access the file because it is being used by another process.) while attempting to open or create the physical file 'D:\\v 5(a).mdf'.",
                Some(AttachTrouble::InUse),
            ),
            (
                5120,
                "No se puede abrir el archivo físico \"D:\\v.mdf\". Error 5 del sistema operativo: \"5(Acceso denegado.)\".",
                Some(AttachTrouble::Denied),
            ),
            (
                5133,
                "Directory lookup for the file \"D:\\v.mdf\" failed with the operating system error 2(The system cannot find the file specified.).",
                Some(AttachTrouble::NotFound),
            ),
            (
                5133,
                "Directory lookup for the file \"D:\\x\\v.mdf\" failed with the operating system error 3(The system cannot find the path specified.).",
                Some(AttachTrouble::NotFound),
            ),
            (
                948,
                "The database 'v' cannot be opened because it is version 998.",
                Some(AttachTrouble::Newer),
            ),
            (
                1801,
                "Database 'v' already exists.",
                Some(AttachTrouble::Taken),
            ),
            (
                262,
                "CREATE DATABASE permission denied in database 'master'.",
                None,
            ),
            (5171, "D:\\v 5(a).mdf is not a primary database file.", None),
        ] {
            assert_eq!(attach_trouble(number, text), why, "{text}");
        }
    }

    #[test]
    fn a_files_permission_is_given_to_the_servers_own_account() {
        let files = strings(&["D:\\it's a.mdf", "L:\\v.ldf"]);
        assert_eq!(
            grant_commands(&files, ""),
            "icacls \"D:\\it's a.mdf\" /grant \"NT Service\\MSSQLSERVER:F\"
icacls \"L:\\v.ldf\" /grant \"NT Service\\MSSQLSERVER:F\""
        );
        assert_eq!(
            grant_commands(&files[1..], "SQLEXPRESS"),
            "icacls \"L:\\v.ldf\" /grant \"NT Service\\MSSQL$SQLEXPRESS:F\""
        );
        // Neither another system's, nor one that ends the command's quotes.
        let others = strings(&["/var/v.mdf", "D:\\a\" & del x", "D:\\a\ndel x"]);
        assert_eq!(grant_commands(&others, ""), "");
    }

    #[test]
    fn what_the_form_asks_the_server_first() {
        assert_eq!(
            attached_files_query(),
            "SELECT DB_NAME(database_id) AS [database], physical_name AS path\nFROM sys.master_files;"
        );
        let answer = result(&["database", "path"], &[&[Some("v"), Some("D:\\v.mdf")]]);
        let expected = [("v".to_owned(), "D:\\v.mdf".to_owned())];
        assert_eq!(parse_attached_files(&answer), expected);
        assert_eq!(
            instance_query(),
            "SELECT IS_SRVROLEMEMBER(N'sysadmin') AS sysadmin,
    CONVERT(nvarchar(128), SERVERPROPERTY('InstanceName')) AS instance;"
        );
        let columns = ["sysadmin", "instance"];
        let named = result(&columns, &[&[Some("1"), Some("SQLEXPRESS")]]);
        let (sysadmin, instance) = (true, "SQLEXPRESS".into());
        assert_eq!(parse_instance(&named), Instance { sysadmin, instance });
        let default = result(&columns, &[&[Some("0"), None]]);
        assert_eq!(parse_instance(&default), Instance::default());
    }

    #[test]
    fn who_uses_a_database_is_told_with_whether_everyone_is_seen() {
        assert_eq!(
            sessions_query("it's]"),
            "IF 1 IN (HAS_PERMS_BY_NAME(NULL, NULL, 'VIEW SERVER STATE'),
        HAS_PERMS_BY_NAME(NULL, NULL, 'VIEW SERVER PERFORMANCE STATE'))
    EXEC (N'SELECT v.complete, s.session_id, s.login_name, s.host_name, s.program_name,
    CASE WHEN s.database_id = DB_ID(N''it''''s]'') THEN 0 ELSE 1 END AS elsewhere
FROM (SELECT 1 AS complete) AS v
LEFT JOIN sys.dm_exec_sessions AS s ON (s.database_id = DB_ID(N''it''''s]'')
    OR s.session_id IN (SELECT l.request_session_id FROM sys.dm_tran_locks AS l
        WHERE l.resource_type = N''DATABASE'' AND l.resource_database_id = DB_ID(N''it''''s]'')))
    AND s.is_user_process = 1 AND s.session_id <> @@SPID
ORDER BY s.login_name, s.session_id;');
ELSE
    SELECT v.complete, s.session_id, s.login_name, s.host_name, s.program_name, 0 AS elsewhere
FROM (SELECT 0 AS complete) AS v
LEFT JOIN sys.dm_exec_sessions AS s ON (s.database_id = DB_ID(N'it''s]'))
    AND s.is_user_process = 1 AND s.session_id <> @@SPID
ORDER BY s.login_name, s.session_id;"
        );
        let columns = &[
            "complete",
            "session_id",
            "login_name",
            "host_name",
            "program_name",
            "elsewhere",
        ];
        let answer = result(
            columns,
            &[
                &[
                    Some("1"),
                    Some("53"),
                    Some("ana"),
                    Some("PC"),
                    Some("app"),
                    Some("0"),
                ],
                &[Some("1"), Some("60"), Some("bob"), None, None, Some("1")],
            ],
        );
        let session = |id, login: &str, host: &str, program: &str| Session {
            id,
            login: login.into(),
            host: host.into(),
            program: program.into(),
            // Its current database is another, and it holds this one.
            elsewhere: id == 60,
        };
        assert_eq!(
            parse_sessions(&answer),
            Sessions {
                found: vec![session(53, "ana", "PC", "app"), session(60, "bob", "", "")],
                complete: true,
            }
        );
        let none = |complete| result(columns, &[&[Some(complete), None, None, None, None, None]]);
        for (answer, complete) in [
            (none("1"), true),
            (none("0"), false),
            (ResultSet::default(), false),
        ] {
            let found = Vec::new();
            assert_eq!(parse_sessions(&answer), Sessions { found, complete });
        }
    }

    #[test]
    fn a_batch_that_goes_to_a_database_is_known_however_it_is_written() {
        for batch in [
            "USE [a]]b]",
            "use Ventas;",
            "-- x\nUSE \"a b\" SELECT 1",
            "SELECT 1 USE b",
            "IF 1 = 1 USE a",
            "USE",
            "USE 'x'",
            "USE [",
            "USE [é",
            "USE N'x'",
            "USE hint",
            "SELECT (1 USE a",
            // A hint is only one inside its clause.
            "USE HINT('a')",
            "SELECT 1 USE HINT('a')",
            "SELECT (1) USE PLAN N'<a/>'",
            "SELECT 1 USE PLAN",
            "SELECT 1 OPTION (RECOMPILE) USE HINT('a')",
            "SELECT f(USE HINT('a'))",
            // The missing quote hides it.
            "PRINT 'a; USE b",
            "PRINT 'it's' + 'a'; USE b; PRINT 'c'",
            "/* a\nUSE b",
        ] {
            assert!(changes_database(batch), "{batch}");
        }
        for batch in [
            "",
            "SELECT 1",
            "SELECT 'USE a', [use], \"use\" -- USE b\n/* USE c */",
            "SELECT * FROM t OPTION (USE HINT('a'), USE PLAN N'<a/>')",
            "SELECT 1 option /* a */ (MAXDOP 1, /* b */ USE /* c */ HINT ('a', 'b'), USE PLAN N'x')",
            "SELECT a.use FROM a",
            "SELECT @use, #use, used",
            "SELECT 'a",
        ] {
            assert!(!changes_database(batch), "{batch}");
        }
    }
}
