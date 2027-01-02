//! Who is connected to a server, what they run and who blocks whom.
//!
//! [`activity_query`] is the one to ask every few seconds, and [`Activity`] says
//! the rest from its answer. What is asked apart, and only when it's needed:
//! [`objects_query`] names what the blocked sessions wait for, as that takes a
//! look inside each database; [`held_query`] tells what one session has changed
//! and holds. Times are by the server's clock.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

use super::properties::{Stamp, number, rows, seconds, stamp, text, yes};
use super::results::ResultSet;
use super::{ident, literal};

#[cfg(test)]
mod tests;

/// What is kept of each text, in characters: a batch may have megabytes.
pub const TEXT: u64 = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Running,
    /// Another one blocks it: see [`Wait::blocker`].
    Waiting,
    /// Runs nothing.
    Idle,
    /// Undoing what it did, with the percentage if the server gives one.
    RollingBack(Option<u8>),
}

/// Who another session waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Blocker {
    /// It may have left, or not be visible: see [`Chain::present`].
    Session(i32),
    /// -2: a distributed transaction that no session has any more.
    Distributed,
    /// -3: a transaction whose undoing waits for the database to recover.
    Recovery,
    /// -4, or another the server can't name right now.
    Unknown,
}

/// What a session waits for.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Resource {
    Object {
        database: i32,
        object: i32,
    },
    /// Rows, or a page of them, of a table or an index.
    Rows {
        database: i32,
        hobt: i64,
    },
    /// As the server writes it.
    Other(String),
}

/// What a session wants a lock for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    Read,
    Write,
    /// To change the table itself, or to be sure that nobody does.
    Structure,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wait {
    /// As the server calls it: `LCK_M_S`, `PAGEIOLATCH_SH`…
    pub kind: String,
    pub seconds: u64,
    /// `None`: not for another session (the disk, its own threads…).
    pub blocker: Option<Blocker>,
    pub resource: Option<Resource>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Transaction {
    /// `None` without permission.
    pub since: Option<Stamp>,
    /// Bytes of log it has written, more or less what undoing it takes.
    pub log: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub id: i32,
    pub login: String,
    /// Empty for what the client didn't say.
    pub host: String,
    pub program: String,
    pub database: String,
    pub state: State,
    /// Running, or doing nothing.
    pub seconds: u64,
    pub wait: Option<Wait>,
    /// The one running now.
    pub statement: Option<String>,
    /// The whole batch, or the last one of an idle session. `None` without
    /// permission.
    pub batch: Option<String>,
    /// Only its first [`TEXT`] characters are in `batch`.
    pub batch_cut: bool,
    /// Open by the person or the program, until they end it.
    pub transaction: Option<Transaction>,
    /// This app's, from this computer: the explorer, a query, this very one.
    pub own: bool,
    /// The server's.
    pub system: bool,
    /// `yyyy-mm-ddThh:mm:ss.mmm`. With `id`, what tells it from any other.
    pub login_time: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Activity {
    pub sessions: Vec<Session>,
    /// Otherwise this login only sees its own, and there may be blocked ones it
    /// doesn't: see [`Activity::grant_script`].
    pub complete: bool,
    /// The server's clock, `yyyy-mm-dd hh:mm:ss`.
    pub read_at: String,
}

/// A session that waits, under the one it waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub session: i32,
    /// From 1: it waits for the chain's head.
    pub level: usize,
    /// How many wait behind it, directly or not.
    pub blocks: usize,
    /// The last one of those that wait for the same.
    pub last: bool,
}

/// Everyone who waits because of `head`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chain {
    pub head: Blocker,
    /// Whether the head is in [`Activity::sessions`].
    pub present: bool,
    /// The head waits for one of its own: a deadlock the server hasn't cut yet.
    pub cycle: bool,
    /// Each one before those that wait for it, who has waited longest first.
    pub lines: Vec<Line>,
}

/// The name behind a [`Resource`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectName {
    pub schema: String,
    pub name: String,
    /// The index whose rows they are; `None` for the table itself.
    pub index: Option<String>,
}

/// Why there is no script to cut a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    OfThisApp,
    OfTheServer,
    /// Without its number and login time it can't be told from another.
    Unknown,
}

/// How cutting a session is going.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cut {
    Gone,
    /// It still holds what it had, and can't be stopped.
    RollingBack(Option<u8>),
    /// Just after cutting it this may be for a moment.
    StillThere,
    /// This login can't see.
    Unknown,
}

impl Session {
    /// What it runs, or ran last. Empty when it isn't known.
    pub fn text(&self) -> &str {
        let text = self.statement.as_ref().or(self.batch.as_ref());
        text.map_or("", String::as_str)
    }

    pub fn blocker(&self) -> Option<Blocker> {
        self.wait.as_ref()?.blocker
    }

    /// Cuts the session off: what it hadn't committed is undone. The server
    /// gives the number to someone else as soon as a session leaves, so the
    /// script first checks that it's the same one.
    pub fn kill_script(&self) -> Result<String, Refused> {
        if self.own {
            return Err(Refused::OfThisApp);
        }
        if self.system {
            return Err(Refused::OfTheServer);
        }
        let (id, time) = self.identity()?;
        Ok(format!(
            "-- Closes the connection of session {id} and undoes what it had not committed.
-- Only if it is still the same session: the server reuses the numbers.
IF EXISTS (SELECT 1 FROM sys.dm_exec_sessions
    WHERE session_id = {id}
        AND login_time = '{time}'
        AND is_user_process = 1
        AND session_id <> @@SPID)
    KILL {id};
ELSE
    SELECT 0 AS cut;"
        ))
    }

    /// After [`Session::kill_script`] found it, for [`parse_cut`].
    pub fn cut_query(&self) -> Result<String, Refused> {
        let (id, time) = self.identity()?;
        Ok(format!(
            "SELECT CASE WHEN {MAY_SEE} THEN 1 ELSE 0 END AS complete, s.session_id, r.command,
    CONVERT(int, r.percent_complete) AS done
FROM (SELECT 1 AS one) AS o
LEFT JOIN sys.dm_exec_sessions AS s ON s.session_id = {id} AND s.login_time = '{time}'
LEFT JOIN sys.dm_exec_requests AS r ON r.session_id = s.session_id;"
        ))
    }

    /// Both go in the script as they are.
    fn identity(&self) -> Result<(i32, &str), Refused> {
        const SHAPE: &[u8] = b"0000-00-00T00:00:00.000";
        let time = self.login_time.as_bytes();
        let same = |(byte, shape): (&u8, &u8)| match shape {
            b'0' => byte.is_ascii_digit(),
            _ => byte == shape,
        };
        let valid = matches!(time.len(), 19 | 23) && time.iter().zip(SHAPE).all(same);
        if valid && self.id > 0 {
            Ok((self.id, &self.login_time))
        } else {
            Err(Refused::Unknown)
        }
    }
}

impl Wait {
    /// `None` if it isn't for a lock.
    pub fn want(&self) -> Option<Want> {
        let mode = self.kind.strip_prefix("LCK_M_")?;
        let mode = mode
            .trim_end_matches("_LOW_PRIORITY")
            .trim_end_matches("_ABORT_BLOCKERS");
        Some(match mode {
            "S" | "IS" | "RS_S" => Want::Read,
            "SCH_S" | "SCH_M" => Want::Structure,
            _ => Want::Write,
        })
    }
}

impl Resource {
    /// From a waiting task's description or a request's `wait_resource`.
    fn parse(resource: &str) -> Self {
        let resource = resource.trim();
        Self::known(resource).unwrap_or_else(|| Self::Other(resource.to_owned()))
    }

    fn known(resource: &str) -> Option<Self> {
        let (kind, rest) = resource.split_once(' ')?;
        // `keylock hobtid=… dbid=6 id=… mode=X associatedObjectId=…`
        let of = |name: &str| {
            let mut pairs = rest.split(' ').filter_map(|pair| pair.split_once('='));
            pairs.find(|(key, _)| *key == name).map(|(_, value)| value)
        };
        // `KEY: 6:72057594043105280 (8194443284a0)`
        let mut parts = rest.split([':', ' ']);
        let (first, second) = (parts.next(), parts.next());
        Some(match kind {
            "objectlock" => Self::Object {
                database: number(of("dbid"))?,
                object: number(of("objid"))?,
            },
            "keylock" | "pagelock" | "ridlock" | "hobtlock" => Self::Rows {
                database: number(of("dbid"))?,
                hobt: number(of("associatedObjectId")).filter(|hobt| *hobt > 0)?,
            },
            "OBJECT:" => Self::Object {
                database: number(first)?,
                object: number(second)?,
            },
            "KEY:" => Self::Rows {
                database: number(first)?,
                hobt: number(second)?,
            },
            _ => return None,
        })
    }
}

impl Activity {
    pub fn session(&self, id: i32) -> Option<&Session> {
        self.sessions.iter().find(|session| session.id == id)
    }

    fn blocked(&self) -> impl Iterator<Item = (&Session, &Wait, Blocker)> {
        let sessions = self.sessions.iter();
        sessions.filter_map(|session| {
            let wait = session.wait.as_ref()?;
            Some((session, wait, wait.blocker?))
        })
    }

    /// How many wait for another one.
    pub fn waiting(&self) -> usize {
        self.blocked().count()
    }

    /// In seconds.
    pub fn longest_wait(&self) -> Option<u64> {
        self.blocked().map(|(_, wait, _)| wait.seconds).max()
    }

    /// What the blocked ones wait for, each once.
    pub fn resources(&self) -> Vec<Resource> {
        let resources = self
            .blocked()
            .filter_map(|(_, wait, _)| wait.resource.clone());
        let resources: BTreeSet<_> = resources.collect();
        resources.into_iter().collect()
    }

    /// Who waits because of whom: the one that stops the most first.
    pub fn chains(&self) -> Vec<Chain> {
        let mut blocked: Vec<_> = self.blocked().collect();
        blocked.sort_by_key(|(session, wait, _)| (std::cmp::Reverse(wait.seconds), session.id));
        let mut behind = BTreeMap::<Blocker, Vec<i32>>::new();
        let mut waits_for = HashMap::new();
        for (session, _, blocker) in &blocked {
            behind.entry(*blocker).or_default().push(session.id);
            waits_for.insert(Blocker::Session(session.id), *blocker);
        }
        let present: HashSet<_> = self.sessions.iter().map(|session| session.id).collect();
        let mut seen = HashSet::new();
        let mut chain = |head: Blocker, cycle| Chain {
            head,
            present: matches!(head, Blocker::Session(id) if present.contains(&id)),
            cycle,
            lines: lines(head, &behind, &mut seen),
        };
        let heads = behind.keys().filter(|head| !waits_for.contains_key(head));
        let mut chains: Vec<_> = heads.map(|head| chain(*head, false)).collect();
        // Each waits for only one, so whoever has no head is in a cycle or
        // behind one. The first of `blocked` in it has waited the longest.
        let mut walked: HashSet<_> = chains
            .iter()
            .flat_map(|chain| {
                chain
                    .lines
                    .iter()
                    .map(|line| Blocker::Session(line.session))
            })
            .collect();
        for (session, ..) in &blocked {
            let mut at = Blocker::Session(session.id);
            let mut path = Vec::new();
            while walked.insert(at) {
                path.push(at);
                at = waits_for[&at];
            }
            let Some(start) = path.iter().position(|step| *step == at) else {
                continue;
            };
            let cycle = &path[start..];
            let first = blocked
                .iter()
                .map(|(session, ..)| Blocker::Session(session.id))
                .find(|one| cycle.contains(one));
            chains.extend(first.map(|head| chain(head, true)));
        }
        chains.sort_by_key(|chain| std::cmp::Reverse(chain.lines.len()));
        chains
    }

    /// For whoever manages the server to run. `None` if this login isn't known.
    pub fn grant_script(&self) -> Option<String> {
        let own = self.sessions.iter().find(|session| session.own)?;
        Some(format!(
            "USE [master];\nGRANT VIEW SERVER STATE TO {};",
            ident(&own.login)
        ))
    }
}

/// Everyone behind `head`, which isn't among them even if it waits for one.
fn lines(
    head: Blocker,
    behind: &BTreeMap<Blocker, Vec<i32>>,
    seen: &mut HashSet<Blocker>,
) -> Vec<Line> {
    seen.insert(head);
    let mut lines: Vec<Line> = Vec::new();
    let mut parents = Vec::new();
    let mut left = vec![(head, None, 0)];
    while let Some((at, parent, level)) = left.pop() {
        let mut index = None;
        if let (Blocker::Session(session), 1..) = (at, level) {
            index = Some(lines.len());
            parents.push(parent);
            lines.push(Line {
                session,
                level,
                blocks: 0,
                last: false,
            });
        }
        let waiting = behind.get(&at).into_iter().flatten();
        let waiting = waiting.map(|id| Blocker::Session(*id));
        let waiting: Vec<_> = waiting.filter(|one| seen.insert(*one)).collect();
        left.extend(waiting.into_iter().rev().map(|one| (one, index, level + 1)));
    }
    let mut closed = HashSet::new();
    for at in (0..lines.len()).rev() {
        lines[at].last = closed.insert(parents[at]);
        if let Some(parent) = parents[at] {
            lines[parent].blocks += lines[at].blocks + 1;
        }
    }
    lines
}

/// Without permission the server shows a login only its own sessions. SQL Server
/// 2022 has a narrower one, and Azure SQL Database one of its own; the rest
/// answer NULL for them.
const MAY_SEE: &str = "1 IN (HAS_PERMS_BY_NAME(NULL, NULL, 'VIEW SERVER STATE'),
        HAS_PERMS_BY_NAME(NULL, NULL, 'VIEW SERVER PERFORMANCE STATE'))
    OR CONVERT(int, SERVERPROPERTY('EngineEdition')) = 5
        AND EXISTS (SELECT 1 FROM sys.fn_my_permissions(NULL, N'DATABASE') WHERE permission_name = N'VIEW DATABASE STATE')";

/// The sessions that run something, wait, block others or have a transaction
/// open, and this app's, for [`parse_activity`]. Without permission, its own.
pub fn activity_query() -> String {
    // As a text, what isn't allowed isn't even looked at.
    format!(
        "IF {MAY_SEE}\n    EXEC ({});\nELSE\n    EXEC ({});",
        literal(&everyone()),
        literal(&only_own())
    )
}

/// How long ago, in SQL. The server writes 1900 for what hasn't happened, and
/// that many seconds don't fit.
fn age(moment: &str) -> String {
    format!("CASE WHEN {moment} > '20000101' THEN DATEDIFF(second, {moment}, @now) END")
}

/// What both queries start from: a row for each session and what it runs. With
/// several at once (MARS), the one that is blocked.
const START: &str = "me AS (
    SELECT ISNULL(host_name, N'') AS host_name, ISNULL(program_name, N'') AS program_name
    FROM sys.dm_exec_sessions
    WHERE session_id = @@SPID
), requests AS (
    SELECT *, ROW_NUMBER() OVER (PARTITION BY session_id
        ORDER BY CASE WHEN blocking_session_id <> 0 THEN 0 ELSE 1 END, start_time) AS place
    FROM sys.dm_exec_requests
), sessions AS (
    SELECT s.*, CASE WHEN s.session_id = @@SPID
        OR ISNULL(s.host_name, N'') = me.host_name AND ISNULL(s.program_name, N'') = me.program_name
        THEN 1 ELSE 0 END AS own
    FROM sys.dm_exec_sessions AS s
    CROSS JOIN me
)";

/// What both queries tell of a session, in the same way.
fn about() -> String {
    format!(
        "CONVERT(nvarchar(19), @now, 120) AS now, s.session_id, s.login_name, s.host_name, s.program_name,
    DB_NAME(ISNULL(r.database_id, s.database_id)) AS [database], CONVERT(nvarchar(23), s.login_time, 126) AS login_time,
    s.is_user_process AS is_user, s.own, CASE WHEN r.session_id IS NULL THEN 0 ELSE 1 END AS running,
    r.command, CONVERT(int, r.percent_complete) AS done,
    CASE WHEN r.session_id IS NULL THEN {} ELSE {} END AS seconds",
        age("ISNULL(s.last_request_end_time, s.login_time)"),
        age("r.start_time")
    )
}

/// Each part is read once and nothing waits for a lock: cheap enough for every
/// five seconds.
fn everyone() -> String {
    format!(
        "SET NOCOUNT ON;
SET TRANSACTION ISOLATION LEVEL READ UNCOMMITTED;
DECLARE @now datetime = GETDATE();
DECLARE @last TABLE (session_id int, handle varbinary(64));
DECLARE @waits TABLE (session_id int PRIMARY KEY, blocker int, wait_type nvarchar(60), wait_ms bigint, resource nvarchar(3072));
-- From SQL Server 2022 the connections have a permission of their own: without
-- it, what the idle ones ran last isn't told.
BEGIN TRY
    INSERT @last EXEC (N'SELECT session_id, most_recent_sql_handle FROM sys.dm_exec_connections
WHERE session_id IS NOT NULL AND parent_connection_id IS NULL;');
END TRY
BEGIN CATCH
    DELETE @last;
END CATCH;
-- By task: in a parallel query any of them may be the blocked one. Waiting for
-- itself, or for a latch whose owner isn't kept (-5), isn't being blocked.
INSERT @waits
SELECT w.session_id, w.blocking_session_id, w.wait_type, w.wait_duration_ms, w.resource_description
FROM (SELECT session_id, blocking_session_id, wait_type, wait_duration_ms, resource_description,
        ROW_NUMBER() OVER (PARTITION BY session_id
            ORDER BY CASE WHEN wait_type LIKE N'LCK%' THEN 0 ELSE 1 END, wait_duration_ms DESC) AS place
    FROM sys.dm_os_waiting_tasks
    WHERE session_id IS NOT NULL AND blocking_session_id NOT IN (0, -5) AND blocking_session_id <> session_id) AS w
WHERE w.place = 1;
WITH {START}, transactions AS (
    SELECT t.session_id, MIN(a.transaction_begin_time) AS began, SUM(d.written) AS written
    FROM sys.dm_tran_session_transactions AS t
    JOIN sys.dm_tran_active_transactions AS a ON a.transaction_id = t.transaction_id
    LEFT JOIN (SELECT transaction_id, SUM(database_transaction_log_bytes_used) AS written
        FROM sys.dm_tran_database_transactions
        GROUP BY transaction_id) AS d ON d.transaction_id = t.transaction_id
    WHERE t.is_user_transaction = 1
    GROUP BY t.session_id
)
SELECT 1 AS complete, {about},
    ISNULL(w.wait_type, r.wait_type) AS wait_type, ISNULL(w.wait_ms, r.wait_time) / 1000 AS wait,
    w.blocker, w.resource,
    CASE WHEN t.session_id IS NOT NULL OR s.open_transaction_count > 0 THEN 1 ELSE 0 END AS in_transaction,
    CONVERT(nvarchar(19), t.began, 120) AS since, {since} AS since_age, t.written AS log,
    CASE WHEN r.sql_handle IS NOT NULL THEN LEFT(SUBSTRING(q.text, r.statement_start_offset / 2 + 1,
        CASE WHEN r.statement_end_offset > r.statement_start_offset
            THEN (r.statement_end_offset - r.statement_start_offset) / 2 + 1 ELSE {TEXT} END), {TEXT}) END AS statement,
    LEFT(q.text, {TEXT}) AS batch, LEN(q.text) AS batch_length
FROM sessions AS s
LEFT JOIN requests AS r ON r.session_id = s.session_id AND r.place = 1
LEFT JOIN @waits AS w ON w.session_id = s.session_id
LEFT JOIN transactions AS t ON t.session_id = s.session_id
LEFT JOIN @last AS l ON l.session_id = s.session_id
OUTER APPLY sys.dm_exec_sql_text(ISNULL(r.sql_handle, l.handle)) AS q
WHERE s.is_user_process = 1 AND (r.session_id IS NOT NULL OR s.open_transaction_count > 0
        OR t.session_id IS NOT NULL OR s.own = 1)
    OR w.session_id IS NOT NULL
    OR EXISTS (SELECT 1 FROM @waits AS b WHERE b.blocker = s.session_id)
ORDER BY s.session_id;",
        about = about(),
        since = age("t.began"),
    )
}

/// The views that anyone may ask.
fn only_own() -> String {
    format!(
        "SET NOCOUNT ON;
DECLARE @now datetime = GETDATE();
WITH {START}
SELECT 0 AS complete, {about},
    r.wait_type, r.wait_time / 1000 AS wait, r.blocking_session_id AS blocker, r.wait_resource AS resource,
    CASE WHEN s.open_transaction_count > 0 THEN 1 ELSE 0 END AS in_transaction,
    NULL AS since, NULL AS since_age, NULL AS log, NULL AS statement, NULL AS batch, NULL AS batch_length
FROM sessions AS s
LEFT JOIN requests AS r ON r.session_id = s.session_id AND r.place = 1
WHERE s.is_user_process = 1
ORDER BY s.session_id;",
        about = about(),
    )
}

/// `None` if it isn't this query's answer.
pub fn parse_activity(set: &ResultSet) -> Option<Activity> {
    let names = [
        "complete",
        "now",
        "session_id",
        "login_name",
        "host_name",
        "program_name",
        "database",
        "login_time",
        "is_user",
        "own",
        "running",
        "command",
        "done",
        "seconds",
        "wait_type",
        "wait",
        "blocker",
        "resource",
        "in_transaction",
        "since",
        "since_age",
        "log",
        "statement",
        "batch",
        "batch_length",
    ];
    let rows = rows(set, names)?;
    let [complete, now, ..] = *rows.first()?;
    Some(Activity {
        sessions: rows.into_iter().filter_map(session).collect(),
        complete: yes(complete),
        read_at: text(now),
    })
}

fn session(row: [Option<&str>; 25]) -> Option<Session> {
    let [
        _,
        _,
        id,
        login,
        host,
        program,
        database,
        login_time,
        is_user,
        own,
        running,
        command,
        done,
        spent,
        wait_type,
        wait,
        blocker,
        resource,
        in_transaction,
        since,
        since_age,
        log,
        statement,
        batch,
        length,
    ] = row;
    let id = number(id)?;
    let blocker = number(blocker).and_then(|blocker| blocker_of(id, blocker));
    let wait = wait_type.map(|kind| Wait {
        kind: kind.to_owned(),
        seconds: seconds(wait).unwrap_or_default(),
        blocker,
        resource: resource
            .filter(|resource| !resource.trim().is_empty())
            .map(Resource::parse),
    });
    let state = match undone(command, done) {
        Some(done) => State::RollingBack(done),
        None if blocker.is_some() => State::Waiting,
        None if yes(running) => State::Running,
        None => State::Idle,
    };
    Some(Session {
        id,
        login: text(login),
        host: text(host),
        program: text(program),
        database: text(database),
        state,
        seconds: seconds(spent).unwrap_or_default(),
        wait,
        statement: statement.map(str::to_owned),
        batch: batch.map(str::to_owned),
        batch_cut: number::<u64>(length).is_some_and(|length| length > TEXT),
        transaction: yes(in_transaction).then(|| Transaction {
            since: stamp(since, since_age),
            log: number(log),
        }),
        own: yes(own),
        system: !yes(is_user),
        login_time: text(login_time),
    })
}

fn blocker_of(id: i32, blocker: i32) -> Option<Blocker> {
    match blocker {
        0 | -5 => None,
        _ if blocker == id => None,
        -2 => Some(Blocker::Distributed),
        -3 => Some(Blocker::Recovery),
        1.. => Some(Blocker::Session(blocker)),
        _ => Some(Blocker::Unknown),
    }
}

/// Whether the command undoes changes, and how much it has. Zero is also what
/// the server says when it doesn't count it.
fn undone(command: Option<&str>, done: Option<&str>) -> Option<Option<u8>> {
    let command = command?;
    let undoes = command == "KILLED/ROLLBACK" || command.starts_with("ROLLBACK");
    undoes.then(|| number(done).filter(|done| *done > 0))
}

/// Whether [`Session::kill_script`] answered that the session was gone, or its
/// number another's: it did nothing.
pub fn nothing_cut(set: &ResultSet) -> bool {
    rows(set, ["cut"]).is_some_and(|rows| rows.first() == Some(&[Some("0")]))
}

pub fn parse_cut(set: &ResultSet) -> Cut {
    let rows = rows(set, ["complete", "session_id", "command", "done"]).unwrap_or_default();
    let Some([complete, id, ..]) = rows.first() else {
        return Cut::Unknown;
    };
    if id.is_none() {
        return if yes(*complete) {
            Cut::Gone
        } else {
            Cut::Unknown
        };
    }
    let mut undone = rows
        .iter()
        .filter_map(|[.., command, done]| undone(*command, *done));
    undone.next().map_or(Cut::StillThere, Cut::RollingBack)
}

/// The names of these, each database on its own: one that can't be read, or is
/// being changed, leaves only its own without a name. A name doesn't change from
/// one look to the next, so ask only for the new ones. `None`: there are none
/// to ask for.
pub fn objects_query(resources: &[Resource]) -> Option<String> {
    let mut databases = BTreeMap::<i32, (Vec<String>, Vec<String>)>::new();
    for resource in resources {
        match resource {
            Resource::Object { database, object } => {
                let (objects, _) = databases.entry(*database).or_default();
                objects.push(object.to_string());
            }
            Resource::Rows { database, hobt } => {
                let (_, hobts) = databases.entry(*database).or_default();
                hobts.push(hobt.to_string());
            }
            Resource::Other(_) => {}
        }
    }
    if databases.is_empty() {
        return None;
    }
    let mut script = "SET NOCOUNT ON;
DECLARE @run nvarchar(300);
DECLARE @found TABLE (database_id int, hobt_id bigint, object_id int, [schema] sysname, name sysname, [index] sysname NULL);"
        .to_owned();
    for (database, (objects, hobts)) in databases {
        let mut asks = Vec::new();
        if !objects.is_empty() {
            asks.push(format!(
                "SELECT {database}, NULL, o.object_id, s.name, o.name, NULL
FROM sys.objects AS o
JOIN sys.schemas AS s ON s.schema_id = o.schema_id
WHERE o.object_id IN ({})",
                objects.join(", ")
            ));
        }
        if !hobts.is_empty() {
            asks.push(format!(
                "SELECT {database}, p.hobt_id, o.object_id, s.name, o.name, i.name
FROM sys.partitions AS p
JOIN sys.objects AS o ON o.object_id = p.object_id
JOIN sys.schemas AS s ON s.schema_id = o.schema_id
LEFT JOIN sys.indexes AS i ON i.object_id = p.object_id AND i.index_id = p.index_id
WHERE p.hobt_id IN ({})",
                hobts.join(", ")
            ));
        }
        let ask = format!(
            "SET TRANSACTION ISOLATION LEVEL READ UNCOMMITTED;\nSET LOCK_TIMEOUT 1000;\n{};",
            asks.join("\nUNION ALL\n")
        );
        let _ = write!(
            script,
            "
BEGIN TRY
    IF HAS_DBACCESS(DB_NAME({database})) = 1
    BEGIN
        SET @run = QUOTENAME(DB_NAME({database})) + N'.sys.sp_executesql';
        INSERT @found EXEC @run {};
    END;
END TRY
BEGIN CATCH
    -- Stays without a name.
    SET @run = NULL;
END CATCH;",
            literal(&ask)
        );
    }
    script.push_str(
        "\nSELECT database_id, hobt_id, object_id, [schema], name, [index]\nFROM @found;",
    );
    Some(script)
}

pub fn parse_objects(set: &ResultSet) -> HashMap<Resource, ObjectName> {
    let names = [
        "database_id",
        "hobt_id",
        "object_id",
        "schema",
        "name",
        "index",
    ];
    let rows = rows(set, names).unwrap_or_default().into_iter();
    rows.filter_map(|[database, hobt, object, schema, name, index]| {
        let database = number(database)?;
        let resource = match hobt {
            Some(hobt) => Resource::Rows {
                database,
                hobt: number(Some(hobt))?,
            },
            None => Resource::Object {
                database,
                object: number(object)?,
            },
        };
        let name = ObjectName {
            schema: text(schema),
            name: text(name),
            index: index.map(str::to_owned),
        };
        Some((resource, name))
    })
    .collect()
}

/// The tables where a session has changed something and holds it, for
/// [`parse_held`]; their names, with [`objects_query`]. Only for the session
/// being looked at, and only if [`Activity::complete`]: the server goes through
/// all its locks.
pub fn held_query(session: i32) -> String {
    format!(
        "SELECT DISTINCT TOP (50) l.resource_database_id AS database_id, l.resource_associated_entity_id AS object_id
FROM sys.dm_tran_locks AS l
WHERE l.request_session_id = {session} AND l.resource_type = N'OBJECT' AND l.request_status = N'GRANT'
    AND l.request_mode IN (N'IX', N'SIX', N'UIX', N'X', N'BU', N'Sch-M') AND l.resource_database_id <> 2;"
    )
}

pub fn parse_held(set: &ResultSet) -> Vec<Resource> {
    let rows = rows(set, ["database_id", "object_id"]);
    let rows = rows.unwrap_or_default().into_iter();
    rows.filter_map(|[database, object]| {
        Some(Resource::Object {
            database: number(database)?,
            object: number(object)?,
        })
    })
    .collect()
}
