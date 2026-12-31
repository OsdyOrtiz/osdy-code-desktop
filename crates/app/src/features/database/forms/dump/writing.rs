//! Writing the script away from the window: what `sql::dump` asks for, read on
//! the form's connection and written as it comes. A script that stops halfway
//! leaves nothing: its file has another name until it is whole, and is removed.

use std::fs::File;
use std::io::{BufWriter, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_channel::Sender;
use gentle_core::sql::dump::{Dump, LeftOut, Origin, Plan, Step, TableData};
use gentle_core::sql::results::ResultSet;

use crate::features::database::driver::{Driver, Message, StreamEnd, Streamed};

/// The most text that goes to the editor or the clipboard.
pub(super) const MOST_TEXT: usize = 4 * 1024 * 1024;

pub(super) enum To {
    File(PathBuf),
    /// Whole, for the editor or the clipboard.
    Text,
}

pub(super) struct Job {
    pub(super) driver: Arc<Driver>,
    pub(super) plan: Plan,
    pub(super) origin: Origin,
    pub(super) to: To,
    /// Set before `Driver::cancel`: what is sent after that would run.
    pub(super) stop: Arc<AtomicBool>,
    pub(super) progress: Sender<Progress>,
}

/// How far it is.
pub(super) struct Progress {
    pub(super) table: String,
    pub(super) rows: u64,
    /// The table's last word.
    pub(super) done: bool,
}

#[derive(Debug, Default)]
pub(super) struct Whole {
    /// Each table with its rows, as many as the server sent.
    pub(super) tables: Vec<(String, u64)>,
    pub(super) left_out: Vec<LeftOut>,
    /// The tables whose data was asked for and isn't there.
    pub(super) without_data: Vec<String>,
    /// Those, and what else was asked for and isn't there whole.
    pub(super) lacking: Vec<String>,
    /// What isn't dropped first, as it wouldn't come back.
    pub(super) kept: Vec<String>,
    /// Unless it went to a file.
    pub(super) text: Option<String>,
}

#[derive(Debug)]
pub(super) struct Stopped {
    pub(super) why: Why,
    /// The unfinished file, when it couldn't be removed.
    pub(super) left: Option<PathBuf>,
}

#[derive(Debug)]
pub(super) enum Why {
    Cancelled,
    Server(Message),
    Lost,
    /// Past [`MOST_TEXT`].
    TooLong,
    /// A list of the catalog that doesn't fit in a result.
    TooMany,
    /// A value of this table, in this row, didn't come as asked.
    Unreadable(String, u64),
    /// The rows written of this table aren't the ones the server sent.
    Miscounted(String),
    File(String),
}

impl From<std::io::Error> for Why {
    fn from(error: std::io::Error) -> Self {
        Self::File(error.to_string())
    }
}

pub(super) async fn write(job: Job) -> Result<Whole, Stopped> {
    let mut out = match Out::new(&job.to) {
        Ok(out) => out,
        Err(why) => return Err(Stopped { why, left: None }),
    };
    let mut begun = None;
    let filled = job.fill(&mut out, &mut begun).await;
    if filled.is_err() {
        // Also what a table that is left halfway was still sending.
        job.driver.cancel();
    }
    if let Some(after) = begun.filter(|_| !matches!(filled, Err(Why::Lost))) {
        // It closes the reading transaction, which wrote nothing. Twice, as a
        // late `cancel` can stop the first.
        for _ in 0..2 {
            if let Ok(Ok(_)) = job.driver.query(after.into()).recv().await {
                break;
            }
        }
    }
    match filled.and_then(|whole| job.go_on().map(|()| whole)) {
        Ok(whole) => out.finish(whole),
        Err(why) => Err(out.discard(why)),
    }
}

impl Job {
    /// `begun`: what closes the transaction it reads in, once it is open.
    async fn fill(&self, out: &mut Out, begun: &mut Option<&'static str>) -> Result<Whole, Why> {
        let links = self.ask(self.plan.query()).await?;
        let mut dump = Dump::new(self.plan.clone(), &links, &self.origin);
        let mut tables = Vec::new();
        let mut before = Some(dump.before()).filter(|sql| !sql.is_empty());
        loop {
            match dump.step() {
                Step::Write(text) => out.write(&text)?,
                Step::Query(sql) => dump.answer(&self.ask(sql).await?),
                Step::Rows(data) => {
                    if let Some(sql) = before.take() {
                        *begun = Some(dump.after());
                        self.ask(sql.into()).await?;
                    }
                    tables.push(self.rows(*data, out).await?);
                }
                Step::End => break,
            }
            self.go_on()?;
        }
        Ok(Whole {
            tables,
            left_out: dump.left_out().to_vec(),
            without_data: dump.without_data().to_vec(),
            lacking: dump.lacking(),
            kept: dump.kept(),
            text: None,
        })
    }

    fn go_on(&self) -> Result<(), Why> {
        if self.stop.load(Ordering::SeqCst) {
            Err(Why::Cancelled)
        } else {
            Ok(())
        }
    }

    /// Stops what was sent if someone asked to stop just before it.
    fn sent(&self) {
        if self.stop.load(Ordering::SeqCst) {
            self.driver.cancel();
        }
    }

    async fn ask(&self, sql: String) -> Result<ResultSet, Why> {
        let answer = self.driver.query(sql);
        self.sent();
        let answer = answer.recv().await;
        self.go_on()?;
        match answer {
            Ok(Ok(set)) if set.truncated() => Err(Why::TooMany),
            Ok(Ok(set)) => Ok(set),
            Ok(Err(message)) => Err(Why::Server(message)),
            Err(_) => Err(Why::Lost),
        }
    }

    /// One table's data, and how many rows it had.
    async fn rows(&self, mut data: TableData, out: &mut Out) -> Result<(String, u64), Why> {
        let table = data.table().to_owned();
        let tell = |rows, done| {
            let table = table.clone();
            // Closed only when nobody looks any more.
            let _ = self.progress.try_send(Progress { table, rows, done });
        };
        tell(0, false);
        let rows = self.driver.stream(data.select().to_owned());
        self.sent();
        out.write(data.header())?;
        loop {
            let next = rows.recv().await;
            self.go_on()?;
            match next {
                Ok(Streamed::Rows(chunk)) => {
                    let before = data.total();
                    let text = data
                        .rows(&chunk)
                        .map_err(|at| Why::Unreadable(table.clone(), before + at.row as u64 + 1))?;
                    out.write(&text)?;
                    tell(data.total(), false);
                }
                Ok(Streamed::End(end)) => match end {
                    StreamEnd::Whole(total) if total == data.total() => break,
                    StreamEnd::Whole(_) => return Err(Why::Miscounted(table)),
                    StreamEnd::Cancelled => return Err(Why::Cancelled),
                    StreamEnd::Failed(message) => return Err(Why::Server(message)),
                    StreamEnd::Lost(_) => return Err(Why::Lost),
                },
                Err(_) => return Err(Why::Lost),
            }
        }
        out.write(&data.footer())?;
        tell(data.total(), true);
        Ok((table, data.total()))
    }
}

/// Where the script goes while it is written.
enum Out {
    File {
        file: BufWriter<File>,
        partial: PathBuf,
        path: PathBuf,
    },
    Text(String),
}

impl Out {
    fn new(to: &To) -> Result<Self, Why> {
        let To::File(path) = to else {
            return Ok(Self::Text(String::new()));
        };
        let partial = partial(path)?;
        let mut file = BufWriter::new(File::create_new(&partial)?);
        // Its mark, which Management Studio and sqlcmd need.
        file.write_all("\u{feff}".as_bytes())?;
        Ok(Self::File {
            file,
            partial,
            path: path.clone(),
        })
    }

    fn write(&mut self, more: &str) -> Result<(), Why> {
        match self {
            Self::File { file, .. } => file.write_all(more.as_bytes())?,
            Self::Text(text) if text.len() + more.len() > MOST_TEXT => return Err(Why::TooLong),
            Self::Text(text) => text.push_str(more),
        }
        Ok(())
    }

    /// The script is whole: its file takes its name.
    fn finish(self, whole: Whole) -> Result<Whole, Stopped> {
        let (file, partial, path) = match self {
            Self::Text(text) => {
                return Ok(Whole {
                    text: Some(text),
                    ..whole
                });
            }
            Self::File {
                file,
                partial,
                path,
            } => (file, partial, path),
        };
        let written = file
            .into_inner()
            .map_err(std::io::IntoInnerError::into_error)
            .and_then(|file| file.sync_all())
            .and_then(|()| std::fs::rename(&partial, &path));
        written.map_err(|error| removed(error.into(), partial))?;
        Ok(whole)
    }

    fn discard(self, why: Why) -> Stopped {
        match self {
            Self::File { file, partial, .. } => {
                // Closed first: Windows doesn't remove an open one.
                drop(file);
                removed(why, partial)
            }
            Self::Text(_) => Stopped { why, left: None },
        }
    }
}

fn removed(why: Why, partial: PathBuf) -> Stopped {
    let left = std::fs::remove_file(&partial).err().map(|_| partial);
    Stopped { why, left }
}

/// A name of its own beside the file: `ventas.sql.1f3a.incomplete`.
fn partial(path: &Path) -> Result<PathBuf, Why> {
    let own = getrandom::u32().map_err(|error| Why::File(error.to_string()))?;
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".{own:x}.incomplete"));
    Ok(path.with_file_name(name))
}
