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

/// One that is still there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remains {
    pub what: What,
    pub name: String,
    pub size: Option<u64>,
    pub created: String,
    pub is: Is,
    id: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Is {
    /// Proved: it can be dropped.
    Ours,
    /// It has the random name of the run and no proof, as one left half
    /// restored: only a person who writes its name drops it.
    Unproved,
    /// It has the name that was wanted for the new one, and nothing says that
    /// the run made it. The app never drops it.
    Foreign,
    /// The new one, finished and open.
    Finished,
}

#[derive(Debug)]
enum Doing {
    Connect,
    /// That this is the server of the record, seen by who can see it.
    Who,
    Look(Vec<What>),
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

    pub(super) fn remains(&self, what: What) -> Option<&Remains> {
        self.remains.iter().find(|one| one.what == what)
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
            && self
                .remains(What::New)
                .is_some_and(|new| new.is == Is::Ours);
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
            Doing::Look(all) => {
                let name = &self.record.named(*all.first()?)?.name;
                ask(&ident(name), look_query(name))
            }
            Doing::Drop(all) => self.drop_batch(*all.first()?)?,
            Doing::DropSeen(what) => {
                let one = self.remains(*what)?;
                server::drop_seen(&one.name, one.id, &one.created)
            }
            Doing::Open(batches) => batches.first()?.clone(),
            _ => return None,
        })
    }

    fn drop_batch(&self, what: What) -> Option<Batch> {
        let one = self.remains(what).filter(|one| one.is == Is::Ours)?;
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
            Doing::Who => match self.is_its_server(rows) {
                true => self.look(),
                // Here nothing would be found, and the record has to stay.
                false => self.doing = Doing::Over(End::OtherServer),
            },
            Doing::Look(mut all) => {
                let what = all.remove(0);
                match self.seen(what, rows) {
                    Ok(Some(one)) => self.remains.push(one),
                    Ok(None) => {}
                    Err(()) => return self.unreadable(),
                }
                self.doing = Doing::Look(all);
                self.settle();
            }
            Doing::Drop(mut all) => {
                if !is_gone(rows) {
                    return self.failed_drop(None);
                }
                let what = all.remove(0);
                self.remains.retain(|one| one.what != what);
                self.doing = Doing::Drop(all);
                self.settle();
            }
            Doing::DropSeen(what) => {
                if !is_gone(rows) {
                    return self.failed_drop(None);
                }
                self.remains.retain(|one| one.what != what);
                self.doing = Doing::Drop(Vec::new());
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

    /// Goes on when a list is over.
    fn settle(&mut self) {
        let (Doing::Look(all) | Doing::Drop(all)) = &self.doing else {
            return;
        };
        if !all.is_empty() {
            return;
        }
        let ours = |one: &Remains| matches!(one.is, Is::Ours | Is::Unproved);
        self.doing = if self.remains.iter().any(ours) {
            Doing::Save(Box::new(Doing::Waiting))
        } else {
            Doing::Forget
        };
    }

    fn look(&mut self) {
        self.remains.clear();
        let all = [What::Photo, What::Copy, What::New].into_iter();
        let all = all.filter(|what| self.record.named(*what).is_some());
        self.doing = Doing::Look(all.collect());
    }

    fn is_its_server(&self, rows: &ResultSet) -> bool {
        rows.rows.first().is_some_and(|row| {
            let same = |at, wanted: &str| cell(row, at) == Some(wanted);
            // Who can't see them all sees its own, if it's the same one.
            same(0, &self.record.server) && (same(2, "1") || same(1, &self.record.login))
        })
    }

    /// What is there with the name of `what`, and whose it is.
    fn seen(&mut self, what: What, rows: &ResultSet) -> Result<Option<Remains>, ()> {
        let Some(row) = rows.rows.first() else {
            return Ok(None);
        };
        let id: u32 = cell(row, 0).and_then(|id| id.parse().ok()).ok_or(())?;
        let created = cell(row, 1).ok_or(())?.to_owned();
        let marked = cell(row, 2) == Some(&self.record.run);
        let named = self.record.named(what).ok_or(())?;
        let same = named.made == Some((id, created.clone()));
        let of = cell(row, 3).and_then(|of| of.parse().ok());
        let finished = self.record.step == Phase::Open && same;
        let is = match what {
            What::Photo if same && of.is_some() && of == self.record.source => Is::Ours,
            // Its mark is enough when its answer was lost; not against it.
            What::Copy | What::New if marked && (same || named.made.is_none()) => Is::Ours,
            What::New if finished && cell(row, 2).is_none() => Is::Finished,
            What::New => Is::Foreign,
            _ => Is::Unproved,
        };
        let one = Remains {
            what,
            name: named.name.clone(),
            size: cell(row, 4).and_then(|size| size.parse().ok()),
            created: created.clone(),
            is,
            id,
        };
        if is == Is::Ours {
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

    /// The last [`Step`] didn't work.
    pub fn fail(&mut self, cut: Cut) {
        match (&self.doing, cut) {
            // Nobody knows what is there: the record stays for another day.
            (Doing::Connect, _) | (Doing::Who | Doing::Look(_), Cut::Stopped | Cut::Local) => {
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
            (Doing::Who | Doing::Look(_), Cut::Error(number)) => {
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
        let ours = |what: &&What| self.remains(**what).is_some_and(|one| one.is == Is::Ours);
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
        let new = self.remains(What::New).filter(|_| self.is_waiting());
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
        let new = self.remains(What::New);
        matches!(self.doing, Doing::Over(_)) && new.is_some_and(|new| new.is == Is::Finished)
    }
}

pub(super) fn is_gone(rows: &ResultSet) -> bool {
    matches!(&rows.rows[..], [row] if cell(row, 0) == Some("0"))
}

const WHO: &str = "SELECT CONVERT(nvarchar(128), SERVERPROPERTY('ServerName')) AS name,
    SUSER_SNAME() AS login, HAS_PERMS_BY_NAME(NULL, NULL, 'VIEW ANY DATABASE') AS sees_all;";

/// A row with what there is called `name`, or none.
fn look_query(name: &str) -> String {
    let mark = literal(&format!(
        "SELECT @found = CONVERT(nvarchar(36), value) FROM sys.extended_properties
      WHERE class = 0 AND name = N'{MARK}'"
    ));
    format!(
        "DECLARE @found nvarchar(36);
IF DATABASEPROPERTYEX({text}, N'Status') = N'ONLINE' AND HAS_DBACCESS({text}) = 1
    EXEC {name}.sys.sp_executesql {mark}, N'@found nvarchar(36) OUTPUT', @found OUTPUT;
SELECT d.database_id, CONVERT(nvarchar(30), d.create_date, 126) AS created, @found AS run, d.source_database_id,
    (SELECT SUM(CONVERT(bigint, f.size)) * 8192 FROM sys.master_files AS f WHERE f.database_id = d.database_id) AS size
FROM sys.databases AS d WHERE d.name = {text};",
        text = literal(name),
        name = ident(name)
    )
}
