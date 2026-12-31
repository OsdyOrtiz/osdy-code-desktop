//! Sending an import, a batch at a time, away from the window. Only the words
//! its last batch prints say that it was written.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_channel::{Receiver, Sender};
use gentle_core::sql::import::{Import, Table, UNDO, batches};
use gentle_core::sql::rows::WRITTEN;

use crate::features::database::driver::{Driver, Event, Finished, Message, OnError, Problem};

pub(super) struct Job {
    pub(super) driver: Arc<Driver>,
    /// All of the connection's, for as long as this takes.
    pub(super) events: Receiver<Event>,
    pub(super) table: Arc<Table>,
    pub(super) import: Arc<Import>,
    /// Set before `Driver::cancel`: what is sent after that would run.
    pub(super) stop: Arc<AtomicBool>,
    /// The rows the server took so far.
    pub(super) progress: Sender<usize>,
}

#[derive(Debug)]
pub(super) struct Ended {
    pub(super) how: How,
    /// What the server said against it.
    pub(super) said: Vec<Message>,
    /// The connection died.
    pub(super) lost: Option<Problem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum How {
    Written,
    /// Nothing was, for sure: stopped by someone, or by an error.
    Stopped,
    Failed,
    /// It isn't known whether it was.
    Unknown,
}

/// How one batch ended.
enum End {
    Done,
    /// The server refused it.
    Failed,
    /// Stopped, or an error that isn't the server's.
    Cut,
    Lost(Problem),
}

pub(super) async fn send(job: Job) -> Ended {
    let mut said = Vec::new();
    let total = job.table.rows.len();
    let mut end = End::Cut;
    // Whether the batch that ended was the one that keeps it all.
    let mut last = false;
    let mut written = false;
    // It was checked before: it isn't written with a value that doesn't fit.
    if let Ok(mut batches) = batches(&job.table, &job.import) {
        let mut first = true;
        while !job.stop.load(Ordering::SeqCst) {
            let before = batches.given();
            let Some(batch) = batches.next() else {
                break;
            };
            last = !first && before == total;
            first = false;
            job.driver.run(vec![batch], OnError::Stop);
            if job.stop.load(Ordering::SeqCst) {
                job.driver.cancel();
            }
            end = job.batch(last, &mut written, &mut said).await;
            if !matches!(end, End::Done) {
                break;
            }
            // Closed only when nobody looks any more.
            let _ = job.progress.try_send(batches.given());
        }
    }
    let stopped = job.stop.load(Ordering::SeqCst);
    let nothing = if stopped { How::Stopped } else { How::Failed };
    let ended = |how, lost| Ended { how, said, lost };
    if written {
        let lost = match end {
            End::Lost(problem) => Some(problem),
            _ => None,
        };
        return ended(How::Written, lost);
    }
    match end {
        // Without the last batch, the server undoes what it had.
        End::Lost(problem) if !last => ended(nothing, Some(problem)),
        End::Lost(problem) => ended(How::Unknown, Some(problem)),
        end => {
            let undone = matches!(job.driver.query(UNDO.into()).recv().await, Ok(Ok(_)));
            // Halfway through the last one it may already have kept it.
            let known = undone && (!last || matches!(end, End::Failed));
            ended(if known { nothing } else { How::Unknown }, None)
        }
    }
}

impl Job {
    async fn batch(&self, last: bool, written: &mut bool, said: &mut Vec<Message>) -> End {
        let mut own = false;
        let lost = |problem: Option<Problem>| {
            End::Lost(problem.unwrap_or(Problem {
                kind: crate::features::database::driver::ProblemKind::Other,
                detail: String::new(),
            }))
        };
        loop {
            match self.events.recv().await {
                Ok(Event::Message(message)) if message.error => {
                    own |= message.number == 0;
                    said.push(message);
                }
                Ok(Event::Message(message)) => *written |= last && message.text == WRITTEN,
                // `Lost` comes next.
                Ok(Event::Finished(Finished { lost: true, .. })) => {}
                Ok(Event::Finished(finished)) => {
                    return if finished.cancelled || own {
                        End::Cut
                    } else if finished.failed {
                        End::Failed
                    } else {
                        End::Done
                    };
                }
                Ok(Event::Lost(problem)) => return lost(Some(problem)),
                Ok(_) => {}
                Err(_) => return lost(None),
            }
        }
    }
}
