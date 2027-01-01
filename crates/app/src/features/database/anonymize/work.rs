//! Doing what a run says: its batches one by one on a connection of their own,
//! each in its database. What the server answers goes back to the run, and its
//! words only to the page.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use gentle_core::sql::anonymize::run::{Cleanup, Cut, Progress, Run, Step};
use gentle_core::sql::catalog::use_database;
use gentle_core::sql::results::ResultSet;

use crate::features::database::driver::{Driver, Event};

pub(super) type Dial = Rc<dyn Fn() -> (Driver, Receiver<Event>)>;

/// A run, or only the cleaning of one that was left behind.
pub(super) enum Engine {
    Run(Box<Run>),
    Cleanup(Box<Cleanup>),
}

impl Engine {
    pub(super) fn step(&self) -> Step {
        match self {
            Self::Run(run) => run.step(),
            Self::Cleanup(cleanup) => cleanup.step(),
        }
    }

    pub(super) fn run(&self) -> Option<&Run> {
        match self {
            Self::Run(run) => Some(run),
            Self::Cleanup(_) => None,
        }
    }

    pub(super) fn run_mut(&mut self) -> Option<&mut Run> {
        match self {
            Self::Run(run) => Some(run),
            Self::Cleanup(_) => None,
        }
    }

    pub(super) fn progress(&self) -> Option<Progress> {
        self.run()?.progress()
    }

    pub(super) fn leaves_something(&self) -> bool {
        match self {
            Self::Run(run) => run.leaves_something(),
            Self::Cleanup(cleanup) => !matches!(cleanup.step(), Step::End(_)),
        }
    }

    pub(super) fn fail(&mut self, cut: Cut) {
        match self {
            Self::Run(run) => run.fail(cut),
            Self::Cleanup(cleanup) => cleanup.fail(cut),
        }
    }

    pub(super) fn take(&mut self, did: &Did) {
        match (self, did) {
            (Self::Run(run), Did::Rows(rows, took)) => run.answer(rows, *took),
            (Self::Cleanup(cleanup), Did::Rows(rows, _)) => cleanup.answer(rows),
            (Self::Run(run), Did::Done) => run.done(),
            (Self::Cleanup(cleanup), Did::Done) => cleanup.done(),
            (engine, Did::Cut(cut, _)) => engine.fail(*cut),
        }
    }

    pub(super) fn clean(&mut self) {
        match self {
            Self::Run(run) => run.clean(),
            Self::Cleanup(cleanup) => cleanup.clean(),
        }
    }

    pub(super) fn leave(&mut self) {
        match self {
            Self::Run(run) => run.leave(),
            Self::Cleanup(cleanup) => cleanup.leave(),
        }
    }

    pub(super) fn drop_named(&mut self, written: &str) -> bool {
        match self {
            Self::Run(run) => run.drop_named(written),
            Self::Cleanup(cleanup) => cleanup.drop_named(written),
        }
    }
}

/// What came of a step. Its rows are real and its words may be: it has no
/// `Debug`.
pub(super) enum Did {
    Rows(ResultSet, Duration),
    Done,
    /// With the server's own words, for the screen.
    Cut(Cut, Option<String>),
}

struct Link {
    driver: Driver,
    /// `@@SPID`.
    session: i32,
    /// The current one.
    database: RefCell<String>,
}

/// The connection of a run.
pub(super) struct Hands {
    dial: Dial,
    link: RefCell<Option<Rc<Link>>>,
    /// One connects at a time.
    dialing: smol::lock::Mutex<()>,
    stop: Cell<bool>,
}

impl Hands {
    /// `dial` opens connections in `master`.
    pub(super) fn new(dial: Dial) -> Self {
        Self {
            dial,
            link: RefCell::new(None),
            dialing: smol::lock::Mutex::new(()),
            stop: Cell::new(false),
        }
    }

    /// Of its connection, while there is one.
    pub(super) fn session(&self) -> Option<i32> {
        self.link.borrow().as_ref().map(|link| link.session)
    }

    /// Stop what runs, or else the next step. The server undoes what it was
    /// doing, and only then it is told.
    pub(super) fn stop(&self) {
        self.stop.set(true);
        if let Some(link) = &*self.link.borrow() {
            link.driver.cancel();
        }
    }

    /// Whether it was asked to stop and nothing was there to be stopped.
    pub(super) fn is_stopped(&self) -> bool {
        self.stop.take()
    }

    async fn link(&self) -> Result<Rc<Link>, String> {
        let _alone = self.dialing.lock().await;
        if let Some(link) = &*self.link.borrow() {
            return Ok(link.clone());
        }
        let (driver, events) = (self.dial)();
        let session = loop {
            match events.recv().await {
                Ok(Event::Connected(session)) => break session,
                Ok(Event::Refused(problem) | Event::Lost(problem)) => return Err(problem.detail),
                Ok(_) => {}
                Err(_) => return Err(String::new()),
            }
        };
        let link = Rc::new(Link {
            driver,
            session: session.id,
            database: RefCell::new(session.database),
        });
        *self.link.borrow_mut() = Some(link.clone());
        Ok(link)
    }

    fn cut(&self, cut: Cut, words: String) -> Did {
        self.stop.set(false);
        Did::Cut(cut, Some(words).filter(|words| !words.is_empty()))
    }

    async fn ask(&self, link: &Link, sql: String) -> Result<ResultSet, Did> {
        match link.driver.query(sql).recv().await {
            Ok(Ok(rows)) => Ok(rows),
            // It isn't the server's: it stopped.
            Ok(Err(error)) if error.number == 0 && self.stop.get() => {
                Err(self.cut(Cut::Stopped, String::new()))
            }
            Ok(Err(error)) => {
                let words = format!("{}: {}", error.number, error.text);
                Err(self.cut(Cut::Error(error.number), words))
            }
            Err(_) => {
                *self.link.borrow_mut() = None;
                Err(self.cut(Cut::Lost, String::new()))
            }
        }
    }

    /// Something the page asks by itself, in no database.
    pub(super) async fn query(&self, sql: String) -> Result<ResultSet, String> {
        let link = self.link().await?;
        match self.ask(&link, sql).await {
            Ok(rows) => Ok(rows),
            Err(Did::Cut(_, words)) => Err(words.unwrap_or_default()),
            Err(_) => Err(String::new()),
        }
    }

    /// Does a [`Step::Run`] or a [`Step::Connect`].
    pub(super) async fn act(&self, step: &Step) -> Did {
        if self.stop.get() {
            return self.cut(Cut::Stopped, String::new());
        }
        let link = match self.link().await {
            Ok(link) => link,
            Err(why) => return self.cut(Cut::Lost, why),
        };
        let Step::Run(batch) = step else {
            return Did::Done;
        };
        if *link.database.borrow() != batch.database {
            if let Err(cut) = self.ask(&link, use_database(&batch.database)).await {
                return cut;
            }
            link.database.replace(batch.database.clone());
        }
        // It may have been asked to stop between both.
        if self.stop.get() {
            return self.cut(Cut::Stopped, String::new());
        }
        let started = Instant::now();
        match self.ask(&link, batch.sql.clone()).await {
            Ok(rows) => Did::Rows(rows, started.elapsed()),
            Err(cut) => cut,
        }
    }
}
