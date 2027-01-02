//! What a run left on the server: looking at it, and dropping what can be
//! proved to be of the run when the person says so. For a run that was cut, and
//! for the record an app that died left behind.

use serde::{Deserialize, Serialize};

use super::super::script::server::{self, Identity, Photo};
use super::super::script::{Batch, Failure, MARK, Phase};
use super::{Cut, End, Left, Step, Wait, Why, asking};
use crate::sql::results::ResultSet;
use crate::sql::table_script::cell;
use crate::sql::{ident, literal};

/// What the app writes on this computer before anything is made, and takes out
/// when nothing is left. It has names of databases and nothing of their
/// contents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// A random GUID, which is also the mark of its databases.
    pub run: String,
    /// The server's own name, and the login as the server says it.
    pub server: String,
    pub login: String,
    /// What was about to start.
    pub step: Phase,
    /// The database with the lists, and with all the real data when it was
    /// restored.
    pub copy: Named,
    /// The snapshot of a live source, and the source's number.
    pub photo: Option<Named>,
    pub source: Option<u32>,
    pub new: Option<Named>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    pub name: String,
    /// Its number and its time, once the server said them.
    pub made: Option<(u32, String)>,
}

impl Named {
    pub(super) fn new(name: &str) -> Self {
        Self {
            name: name.into(),
            made: None,
        }
    }
}

impl Record {
    fn named(&self, what: What) -> Option<&Named> {
        match what {
            What::Photo => self.photo.as_ref(),
            What::Copy => Some(&self.copy),
            What::New => self.new.as_ref(),
        }
    }
}

/// The databases of a run, in the order they are dropped: the real data first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum What {
    Photo,
    Copy,
    New,
}

const ALL: [What; 3] = [What::Photo, What::Copy, What::New];

/// One that is still there, or may be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remains {
    pub what: What,
    /// The one it has now.
    pub name: String,
    pub size: Option<u64>,
    /// Empty when it can't be seen.
    pub created: String,
    pub is: Is,
    /// Its mark can't be read until it is online.
    pub offline: bool,
    id: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Is {
    /// Proved: it can be dropped.
    Ours,
    /// It has the random name of the run, whose answer was lost, and no proof,
    /// as one left half restored: only a person who writes its name drops it.
    Unproved,
    /// It can't be told whether it is there, or whether it is the one the run
    /// made: the app doesn't drop it, and its record stays.
    Unknown,
    /// It has one of the run's names and is another's: nothing says that the
    /// run made it. The app never drops it.
    Foreign,
    /// The new one, finished and open.
    Finished,
}

#[derive(Debug)]
enum Doing {
    Connect,
    /// That this is the server of the record, seen by who can see it.
    Who,
    Look,
    Waiting,
    Drop(Vec<What>),
    DropSeen(What),
    Open(Vec<Batch>),
    Save(Box<Doing>),
    Forget,
    Over(End),
}

/// Driven as a [`Run`](super::Run).
#[derive(Debug)]
pub struct Cleanup {
    record: Record,
    doing: Doing,
    remains: Vec<Remains>,
    /// Whether the login sees the databases of others.
    sees_all: bool,
    /// The last thing that went wrong.
    pub(super) why: Option<Why>,
}

const MASTER: &str = "master";

impl Cleanup {
    /// For a record of an app that was closed, once connected to its server.
    pub fn new(record: Record) -> Self {
        Self {
            record,
            doing: Doing::Who,
            remains: Vec::new(),
            sees_all: false,
            why: None,
        }
    }

    pub(super) fn after(record: Record, why: Why) -> Self {
        let lost = why == Why::Lost;
        Self {
            doing: if lost { Doing::Connect } else { Doing::Who },
            why: Some(why),
            ..Self::new(record)
        }
    }

    pub fn record(&self) -> &Record {
        &self.record
    }

    pub(super) fn is_waiting(&self) -> bool {
        matches!(self.doing, Doing::Waiting)
    }

    fn one(&self, what: What, is: Is) -> Option<&Remains> {
        let mut remains = self.remains.iter();
        remains.find(|one| one.what == what && one.is == is)
    }

    /// The one that is proved.
    pub(super) fn ours(&self, what: What) -> Option<&Remains> {
        self.one(what, Is::Ours)
    }

    /// Whether the run's own is there, or may be.
    pub(super) fn is_there(&self, what: What) -> bool {
        let mut remains = self.remains.iter();
        remains.any(|one| one.what == what && one.is != Is::Foreign)
    }

    /// Whether the name of the new one is taken, by the run's or by another.
    pub(super) fn is_new_taken(&self) -> bool {
        self.remains.iter().any(|one| one.what == What::New)
    }

    /// Whether it is as it was made: the run knows it by its name.
    pub(super) fn is_as_made(&self, what: What) -> bool {
        let made = self.record.named(what).map(|one| &one.name);
        self.ours(what).is_some_and(|one| Some(&one.name) == made)
    }

    /// What to do now; the same until it is answered.
    pub fn step(&self) -> Step {
        match &self.doing {
            Doing::Connect => Step::Connect,
            Doing::Waiting => Step::Wait(Wait::Left(self.left(false))),
            Doing::Save(_) => Step::Save(self.record.clone()),
            Doing::Forget => Step::Forget(self.record.run.clone()),
            Doing::Over(end) => Step::End(end.clone()),
            _ => self.batch().map_or(Step::Connect, Step::Run),
        }
    }

    pub(super) fn left(&self, retry: bool) -> Left {
        let opens = self.record.step == Phase::Open
            && self.remains.iter().all(|one| one.what == What::New)
            && self.ours(What::New).is_some();
        Left {
            why: self.why.clone(),
            remains: self.remains.clone(),
            retry,
            opens,
        }
    }

    fn batch(&self) -> Option<Batch> {
        let ask =
            |place: &str, sql| asking(Phase::Ask, "What is left on the server", place, MASTER, sql);
        Some(match &self.doing {
            Doing::Who => ask("", WHO.into()),
            Doing::Look => ask(&ident(&self.record.copy.name), look_query(&self.record)),
            Doing::Drop(all) => self.drop_batch(*all.first()?)?,
            Doing::DropSeen(what) => {
                let one = self.one(*what, Is::Unproved)?;
                server::drop_seen(&one.name, one.id, &one.created)
            }
            Doing::Open(batches) => batches.first()?.clone(),
            _ => return None,
        })
    }

    fn drop_batch(&self, what: What) -> Option<Batch> {
        let one = self.ours(what)?;
        if what == What::Photo {
            return Some(server::drop_photo(&Photo {
                name: one.name.clone(),
                id: one.id,
                created: one.created.clone(),
                of: self.record.source?,
            }));
        }
        Some(server::drop_database(&one.name, &self.identity(one)))
    }

    fn identity(&self, one: &Remains) -> Identity {
        Identity {
            id: one.id,
            created: one.created.clone(),
            run: self.record.run.clone(),
        }
    }

    /// The rows of the last [`Step::Run`].
    pub fn answer(&mut self, rows: &ResultSet) {
        match std::mem::replace(&mut self.doing, Doing::Who) {
            Doing::Who => {
                let who = rows.rows.first();
                if who.is_none_or(|who| cell(who, 0) != Some(&self.record.server)) {
                    // Here nothing would be found, and the record has to stay.
                    self.doing = Doing::Over(End::OtherServer);
                    return;
                }
                self.sees_all = who.is_some_and(|who| cell(who, 1) == Some("1"));
                self.look();
            }
            Doing::Look => match self.take_seen(rows) {
                Ok(()) => self.settle(),
                Err(()) => self.unreadable(),
            },
            Doing::Drop(mut all) => {
                if !is_gone(rows) {
                    return self.failed_drop(None);
                }
                let what = all.remove(0);
                self.remains
                    .retain(|one| one.what != what || one.is != Is::Ours);
                match all.is_empty() {
                    true => self.settle(),
                    false => self.doing = Doing::Drop(all),
                }
            }
            Doing::DropSeen(what) => {
                if !is_gone(rows) {
                    return self.failed_drop(None);
                }
                self.remains
                    .retain(|one| one.what != what || one.is != Is::Unproved);
                self.settle();
            }
            Doing::Open(mut batches) => {
                batches.remove(0);
                if batches.is_empty() {
                    self.look();
                } else {
                    self.doing = Doing::Open(batches);
                }
            }
            other => self.doing = other,
        }
    }

    /// It was all looked at, or dropped.
    fn settle(&mut self) {
        let ours = |one: &Remains| !matches!(one.is, Is::Foreign | Is::Finished);
        self.doing = if self.remains.iter().any(ours) {
            Doing::Save(Box::new(Doing::Waiting))
        } else {
            Doing::Forget
        };
    }

    fn look(&mut self) {
        self.remains.clear();
        self.doing = Doing::Look;
    }

    /// Whose one of the rows of [`look_query`] is. `None`: it has nothing to do
    /// with the run.
    fn seen(&mut self, row: &[Option<String>]) -> Result<Option<Remains>, ()> {
        let id: u32 = cell(row, 1).and_then(|id| id.parse().ok()).ok_or(())?;
        let created = cell(row, 2).ok_or(())?.to_owned();
        let named = match cell(row, 3) {
            Some("0") => Some(What::Photo),
            Some("1") => Some(What::Copy),
            Some("2") => Some(What::New),
            _ => None,
        };
        let (mark, read) = (cell(row, 4), cell(row, 5) == Some("1"));
        let of: Option<u32> = cell(row, 6).and_then(|of| of.parse().ok());
        // As `sys.databases` has it: 0 is online, 6 offline.
        let state = cell(row, 8);
        let (online, offline) = (state == Some("0"), state == Some("6"));
        let marked = mark == Some(&self.record.run);

        let made = |what| self.record.named(what)?.made.as_ref();
        let same_id = |what| made(what).is_some_and(|(known, _)| *known == id);
        let same = |what| made(what).is_some_and(|(known, at)| *known == id && *at == created);
        // Its time changes with its name; its number and its mark don't.
        let renamed =
            |what| what != What::Photo && named.is_none() && same_id(what) && (marked || !read);
        let by_number = ALL.into_iter().find(|what| same(*what));
        let by_number = by_number.or_else(|| ALL.into_iter().find(|what| renamed(*what)));
        let what = by_number.or(named).or(marked.then_some(What::Copy));
        let Some(what) = what else {
            return Ok(None);
        };
        let (same, known) = (same(what), made(what).is_some());
        let is = match what {
            What::Photo if same && of.is_some() && of == self.record.source => Is::Ours,
            What::Photo if !known && of.is_some() => Is::Unproved,
            What::Photo => Is::Foreign,
            // Its mark is enough when its answer was lost; not against it.
            _ if marked && (same || renamed(what) || !known && named == Some(what)) => Is::Ours,
            What::New if same && read && mark.is_none() && self.record.step == Phase::Open => {
                Is::Finished
            }
            // Dropped while it is offline, its files would stay. Online, what
            // it is can be known by who can read its mark.
            What::Copy if !known && mark.is_none() && (read || !online && !offline) => Is::Unproved,
            _ if marked || !read || same && mark.is_none() => Is::Unknown,
            _ => Is::Foreign,
        };
        let one = Remains {
            what,
            name: cell(row, 0).ok_or(())?.to_owned(),
            size: cell(row, 7).and_then(|size| size.parse().ok()),
            created: created.clone(),
            is,
            offline,
            id,
        };
        if is == Is::Ours && !known {
            let named = match what {
                What::Photo => self.record.photo.as_mut(),
                What::Copy => Some(&mut self.record.copy),
                What::New => self.record.new.as_mut(),
            };
            if let Some(named) = named {
                named.made = Some((id, created));
            }
        }
        Ok(Some(one))
    }

    /// All there is of the run, or `Err` when the answer isn't one.
    fn take_seen(&mut self, rows: &ResultSet) -> Result<(), ()> {
        if rows.truncated() {
            return Err(());
        }
        for row in &rows.rows {
            let one = self.seen(row)?;
            self.remains.extend(one);
        }
        self.remains.sort_by_key(|one| one.what);
        if self.sees_all {
            return Ok(());
        }
        // Who doesn't see them all can't say that one is gone.
        for what in ALL {
            let hidden = self.record.named(what).filter(|_| !self.is_there(what));
            if let Some(named) = hidden {
                self.remains.push(Remains {
                    what,
                    name: named.name.clone(),
                    size: None,
                    created: String::new(),
                    is: Is::Unknown,
                    offline: false,
                    id: 0,
                });
            }
        }
        Ok(())
    }

    /// The last [`Step`] didn't work.
    pub fn fail(&mut self, cut: Cut) {
        match (&self.doing, cut) {
            // Nobody knows what is there: the record stays for another day.
            (Doing::Connect, _) | (Doing::Who | Doing::Look, Cut::Stopped | Cut::Local) => {
                self.leave();
            }
            (Doing::Over(_), _) => {}
            (_, Cut::Lost) => self.doing = Doing::Connect,
            (Doing::Drop(_) | Doing::DropSeen(_) | Doing::Open(_), cut) => {
                self.failed_drop(Some(cut));
            }
            // What was looked at is known all the same; and a record that can't
            // be taken out finds nothing the next time.
            (Doing::Save(_) | Doing::Forget, _) => self.done(),
            (Doing::Who | Doing::Look, Cut::Error(number)) => {
                self.why = self.failure(number).or(self.why.take());
                self.leave();
            }
            (Doing::Waiting, _) => {}
        }
    }

    fn failure(&self, number: u32) -> Option<Why> {
        let failure: Option<Failure> = self.batch().map(|batch| batch.failure(number));
        failure.map(Why::Failed)
    }

    /// Looks again at what there is, and lets the person say.
    fn failed_drop(&mut self, cut: Option<Cut>) {
        self.why = match cut {
            Some(Cut::Error(number)) => self.failure(number),
            Some(_) => Some(Why::Stopped),
            None => Some(Why::StillThere),
        };
        self.doing = Doing::Who;
    }

    fn unreadable(&mut self) {
        self.why = Some(Why::Unanswered);
        self.leave();
    }

    /// The app did what a [`Step::Save`], a [`Step::Forget`] or a
    /// [`Step::Connect`] asks for.
    pub fn done(&mut self) {
        self.doing = match std::mem::replace(&mut self.doing, Doing::Who) {
            Doing::Save(next) => *next,
            Doing::Forget => Doing::Over(End::Stopped(self.left(false))),
            Doing::Connect => Doing::Who,
            other => other,
        };
    }

    /// Drops what is proved to be of the run, the real data first.
    pub fn clean(&mut self) {
        self.drop_all(&[What::Photo, What::Copy, What::New]);
    }

    pub(super) fn drop_all(&mut self, all: &[What]) {
        if !self.is_waiting() {
            return;
        }
        let ours = |what: &&What| self.ours(**what).is_some();
        let all: Vec<_> = all.iter().filter(ours).copied().collect();
        if !all.is_empty() {
            self.doing = Doing::Drop(all);
        }
    }

    /// Drops one without proof, when what the person wrote is its name.
    pub fn drop_named(&mut self, written: &str) -> bool {
        let is = |one: &&Remains| one.is == Is::Unproved && one.name == written;
        let Some(one) = self.remains.iter().find(is).filter(|_| self.is_waiting()) else {
            return false;
        };
        self.doing = Doing::DropSeen(one.what);
        true
    }

    /// Opens a new database that had already been checked, when the only thing
    /// left was opening it.
    pub fn open(&mut self) -> bool {
        let new = self.ours(What::New).filter(|_| self.is_waiting());
        let Some(new) = new.filter(|_| self.left(false).opens) else {
            return false;
        };
        self.doing = Doing::Open(server::open(&new.name, &self.identity(new)));
        true
    }

    /// Nothing else for now: the record stays, for the next time.
    pub fn leave(&mut self) {
        self.doing = Doing::Over(End::Stopped(self.left(false)));
    }

    /// Whether it ended with the new one finished.
    pub(super) fn is_finished(&self) -> bool {
        matches!(self.doing, Doing::Over(_)) && self.one(What::New, Is::Finished).is_some()
    }
}

pub(super) fn is_gone(rows: &ResultSet) -> bool {
    matches!(&rows.rows[..], [row] if cell(row, 0) == Some("0"))
}

const WHO: &str = "SELECT CONVERT(nvarchar(128), SERVERPROPERTY('ServerName')) AS name,
    HAS_PERMS_BY_NAME(NULL, NULL, 'VIEW ANY DATABASE') AS sees_all;";

/// A row for each database that may be of the run: with one of its names, with
/// one of its numbers or with its mark, whatever it is called now. Whether its
/// mark could be read goes apart: one that isn't online, or that this login
/// can't enter, isn't one without it.
fn look_query(record: &Record) -> String {
    let mark = literal(&format!(
        "SELECT @found = CONVERT(nvarchar(36), value) FROM sys.extended_properties
      WHERE class = 0 AND name = N'{MARK}'"
    ));
    let named = ALL.into_iter().enumerate();
    let named = named.filter_map(|(at, what)| Some((at, record.named(what)?)));
    let (mut names, mut ids) = (String::new(), String::new());
    for (at, one) in named {
        names.push_str(&format!(" WHEN d.name = {} THEN {at}", literal(&one.name)));
        if let Some((id, _)) = &one.made {
            ids.push_str(&format!(", {id}"));
        }
    }
    format!(
        "DECLARE @marks table (id int NOT NULL PRIMARY KEY, run nvarchar(36) NULL);
DECLARE @id int = 4, @inside nvarchar(300), @found nvarchar(36);
WHILE 1 = 1
BEGIN
    SELECT TOP (1) @id = database_id, @inside = QUOTENAME(name) + N'.sys.sp_executesql', @found = NULL
    FROM sys.databases WHERE database_id > @id AND state = 0 AND HAS_DBACCESS(name) = 1 ORDER BY database_id;
    IF @@ROWCOUNT = 0 BREAK;
    BEGIN TRY
        EXEC @inside {mark}, N'@found nvarchar(36) OUTPUT', @found OUTPUT;
        INSERT INTO @marks (id, run) VALUES (@id, @found);
    END TRY
    BEGIN CATCH
        SET @found = NULL;
    END CATCH;
END;
SELECT d.name, d.database_id, CONVERT(nvarchar(30), d.create_date, 126) AS created, w.named, m.run,
    CASE WHEN m.id IS NULL THEN 0 ELSE 1 END AS was_read, d.source_database_id,
    (SELECT SUM(CONVERT(bigint, f.size)) * 8192 FROM sys.master_files AS f WHERE f.database_id = d.database_id) AS size,
    d.state
FROM sys.databases AS d
CROSS APPLY (SELECT CASE{names} END AS named) AS w
LEFT JOIN @marks AS m ON m.id = d.database_id
WHERE w.named IS NOT NULL OR d.database_id IN (0{ids}) OR m.run = {run}
ORDER BY d.database_id;",
        run = literal(&record.run)
    )
}
