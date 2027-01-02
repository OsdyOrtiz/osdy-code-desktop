//! One connection to SQL Server on its own thread, with the Tokio runtime the
//! driver needs. The screen sends it scripts and receives what the server
//! answers, in order, as events.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};
use gentle_core::sql::batches::Batch;
use gentle_core::sql::catalog::use_database;
use gentle_core::sql::connection::{Auth, Connection, Encryption};
use gentle_core::sql::plan::MAX_BYTES;
use gentle_core::sql::results::ResultSet;
use gentle_core::sql::scripts::changes_database;
use mssql_tds::connection::client_context::{ClientContext, TdsAuthenticationMethod};
use mssql_tds::connection::tds_client::{
    BatchErrorMode, ExecuteOptions, ResultSet as _, StatementResult, TdsClient,
};
use mssql_tds::connection_provider::tds_connection_provider::TdsConnectionProvider;
use mssql_tds::core::{CancelHandle, EncryptionSetting};
use mssql_tds::datatypes::sqldatatypes::TdsDataType;
use mssql_tds::error::{Error, SqlErrorInfo, SqlInfoMessage};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::values;
use crate::shared::i18n::t;

/// What SSMS sets on every connection, so a script does here what it does there.
const DEFAULTS: &str = "SET ANSI_NULLS, ANSI_PADDING, ANSI_WARNINGS, ARITHABORT, \
     CONCAT_NULL_YIELDS_NULL, QUOTED_IDENTIFIER ON; \
     SET NUMERIC_ROUNDABORT OFF; SET TEXTSIZE 2147483647;";

const SESSION: &str = "SELECT CAST(SERVERPROPERTY('ProductVersion') AS nvarchar(128)) + N' ' \
     + CAST(SERVERPROPERTY('Edition') AS nvarchar(128)), DB_NAME(), @@SPID, SUSER_SNAME();";

/// The name of the only column of a plan.
const SHOWPLAN: &str = "Microsoft SQL Server 2005 XML Showplan";
/// Each alone in its batch, as the server asks for.
const SHOWPLAN_ON: &str = "SET SHOWPLAN_XML ON;";
const SHOWPLAN_OFF: &str = "SET SHOWPLAN_XML OFF;";
const STATISTICS_ON: &str = "SET STATISTICS XML ON;";
const STATISTICS_OFF: &str = "SET STATISTICS XML OFF;";
/// Reads nothing and has a plan: how the session answers it says what it does
/// with what comes next, and where.
const PROBE: &str = "SELECT DB_NAME() AS osdy FROM (VALUES (1)) AS v (one);";
/// The plans that are kept of a run: a loop has one for each turn.
pub(super) const MAX_PLANS: usize = 500;

/// The execution plans to ask for with a script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plans {
    /// Of a script that doesn't run.
    Estimated,
    /// Of one that does, with what each step took.
    Actual,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Connected(Session),
    /// Connecting failed; the connection's thread ended.
    Refused(Problem),
    /// The next events are of the script's batch `at`, on `database`.
    Batch {
        at: usize,
        database: String,
    },
    /// The batch went to another database, as the server said on the way.
    Database(String),
    Result(ResultSet),
    /// Rows a statement changed.
    Affected(u64),
    Message(Message),
    /// A plan's XML, of the ones a run was asked for. It is no result.
    Plan(String),
    /// There are more plans, or larger, than what is kept.
    PlansCut,
    /// Why there will be no plans. Nothing of the script was sent.
    NoPlans(Message),
    /// The end of a `run`.
    Finished(Finished),
    /// The connection died; its thread ended.
    Lost(Problem),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    /// Product version and edition.
    pub version: String,
    pub database: String,
    /// `@@SPID`.
    pub id: i32,
    pub login: String,
    /// What goes after the sign-in is too, whatever was asked for: the server
    /// has its say.
    pub encrypted: bool,
}

/// `PRINT`, a warning or an error, as the server sent it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub text: String,
    pub number: u32,
    pub severity: i32,
    pub state: u8,
    pub procedure: Option<String>,
    /// The 0-based line in the whole script; `None` inside a procedure, whose
    /// lines are its own.
    pub line: Option<usize>,
    pub error: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished {
    pub elapsed: Duration,
    /// `cancel` left something undone.
    pub cancelled: bool,
    /// The server reported an error, or the connection died.
    pub failed: bool,
    /// The connection died: `Lost` comes next.
    pub lost: bool,
    /// The session has a transaction open.
    pub open_transaction: bool,
    /// The current one, after any `USE`.
    pub database: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub kind: ProblemKind,
    /// The server's or the driver's own words.
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProblemKind {
    /// The server refused the login or its database.
    Login,
    /// The encrypted channel could not be set up, nearly always because this
    /// computer can't verify the server's certificate.
    Certificate,
    Unreachable,
    /// Windows / Active Directory authentication failed on this computer.
    Kerberos,
    Timeout,
    /// The TDS driver gives up on a batch past 10,000 statements in a row that
    /// answer nothing (mssql-tds 0.5.0, `advance_to_result_boundary`): a loop
    /// of assignments. What it had done stays, unless it was in a transaction.
    SilentLoop,
    Other,
}

/// What [`Driver::stream`] gives.
#[derive(Debug, Clone, PartialEq)]
pub enum Streamed {
    /// The next rows, in their order.
    Rows(Vec<Vec<Option<String>>>),
    /// The last thing it gives. A channel that closes without it lost the
    /// connection.
    End(StreamEnd),
}

#[derive(Debug, Clone, PartialEq)]
pub enum StreamEnd {
    /// All of them were given, and how many they were.
    Whole(u64),
    /// `cancel`, or nobody took them any more.
    Cancelled,
    /// The server's error. The rows given before it aren't all.
    Failed(Message),
    /// The connection died: `Lost` comes among the events.
    Lost(Problem),
}

/// Whether the batches after one with an error still run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnError {
    /// As in SSMS, but after an error in a batch with a `USE`: what follows was
    /// written for that database, and may drop what has the same name in this
    /// one.
    Continue,
    /// For the forms' scripts, whose batches depend on the ones before: after a
    /// failed `USE` they would run in another database.
    Stop,
}

/// Dropping it cancels what is running, closes the connection and ends the
/// thread.
pub struct Driver {
    commands: UnboundedSender<Command>,
    cancel: Mutex<Arc<Cancel>>,
}

enum Command {
    Run {
        batches: Vec<Batch>,
        on_error: OnError,
        plans: Option<Plans>,
        cancel: Arc<Cancel>,
    },
    Query {
        sql: String,
        cancel: Arc<Cancel>,
        reply: Sender<Result<ResultSet, Message>>,
    },
    Stream {
        sql: String,
        cancel: Arc<Cancel>,
        to: Sender<Streamed>,
    },
}

/// The chunks a stream reads ahead of who takes them, and the most each has:
/// so many rows, or the one that passes this many bytes.
const CHUNKS: usize = 4;
const CHUNK_ROWS: usize = 1_000;
const CHUNK_BYTES: usize = 1024 * 1024;

/// Shared by everything sent between two `cancel` calls. The driver's handle
/// stops the request on the wire; it can't be asked, so the flag stops the
/// batches after it.
#[derive(Default)]
struct Cancel {
    handle: CancelHandle,
    requested: AtomicBool,
}

impl Cancel {
    fn cancel(&self) {
        self.requested.store(true, Ordering::Relaxed);
        self.handle.cancel();
    }

    fn requested(&self) -> bool {
        self.requested.load(Ordering::Relaxed)
    }
}

impl Driver {
    /// The first event is `Connected` or `Refused` (`Lost` if the TDS driver
    /// itself broke). The channel closes when the connection's thread ends.
    pub fn connect(connection: Connection, password: String) -> (Self, Receiver<Event>) {
        Self::start(move |cancel, commands, events| async move {
            match open(connection, password, &cancel).await {
                Ok((client, session)) => {
                    emit(&events, Event::Connected(session));
                    serve(client, commands, &events).await;
                }
                Err(problem) => emit(&events, Event::Refused(problem)),
            }
        })
    }

    /// Run `batches` in order, until `cancel`.
    pub fn run(&self, batches: Vec<Batch>, on_error: OnError) {
        self.send(batches, on_error, None);
    }

    /// As a person's script, with its plans. The estimated ones run nothing of
    /// it. The session ends as it was, or closed: never answering with plans. One
    /// that answers no rows is refused, and stays as it is.
    pub fn run_with_plans(&self, batches: Vec<Batch>, plans: Plans) {
        self.send(batches, OnError::Continue, Some(plans));
    }

    fn send(&self, batches: Vec<Batch>, on_error: OnError, plans: Option<Plans>) {
        let cancel = self.cancel_handle();
        // Fails only once the thread ended, which its events already told.
        let _ = self.commands.send(Command::Run {
            batches,
            on_error,
            plans,
            cancel,
        });
    }

    /// The first result of `sql`, for the app's own queries: none of it is an
    /// event. The channel closes empty if the connection dies first.
    pub fn query(&self, sql: String) -> Receiver<Result<ResultSet, Message>> {
        let (reply, answer) = async_channel::bounded(1);
        let cancel = self.cancel_handle();
        let _ = self.commands.send(Command::Query { sql, cancel, reply });
        answer
    }

    /// Every row of `sql`, a single query, however many they are: none is kept,
    /// and the server waits for whoever takes them. To leave it halfway,
    /// `cancel` and drop the channel: dropping it alone also stops what is sent
    /// before the next `cancel`.
    pub fn stream(&self, sql: String) -> Receiver<Streamed> {
        let (to, rows) = async_channel::bounded(CHUNKS);
        let cancel = self.cancel_handle();
        let _ = self.commands.send(Command::Stream { sql, cancel, to });
        rows
    }

    /// Stop everything sent so far that hasn't finished; what is sent later
    /// runs.
    pub fn cancel(&self) {
        std::mem::take(&mut *self.current()).cancel();
    }

    fn cancel_handle(&self) -> Arc<Cancel> {
        self.current().clone()
    }

    fn current(&self) -> std::sync::MutexGuard<'_, Arc<Cancel>> {
        self.cancel
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn start<F, W>(work: F) -> (Self, Receiver<Event>)
    where
        F: FnOnce(Arc<Cancel>, UnboundedReceiver<Command>, Sender<Event>) -> W + Send + 'static,
        W: Future<Output = ()>,
    {
        // Unbounded: a result is already capped, and a full channel would leave
        // the thread waiting for the window instead of for `cancel`.
        let (events, received) = async_channel::unbounded();
        let (commands, queue) = unbounded_channel();
        let cancel = Arc::<Cancel>::default();
        let driver = Self {
            commands,
            cancel: Mutex::new(cancel.clone()),
        };
        let refused = events.clone();
        let spawned = std::thread::Builder::new()
            .name("sql-server".into())
            .spawn(move || {
                contained(
                    &events,
                    || match tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    {
                        Ok(runtime) => runtime.block_on(work(cancel, queue, events.clone())),
                        Err(error) => emit(&events, Event::Refused(other(error.to_string()))),
                    },
                );
            });
        if let Err(error) = spawned {
            emit(&refused, Event::Refused(other(error.to_string())));
        }
        (driver, received)
    }
}

/// What a `Driver::recorded` was asked to do.
#[cfg(test)]
pub(super) struct Sent {
    commands: UnboundedReceiver<Command>,
    last: Option<Arc<Cancel>>,
    /// The last query's.
    asked: Option<Arc<Cancel>>,
    /// The next one, when it isn't what was asked for.
    waiting: Option<Command>,
    /// Of the last script.
    pub(super) plans: Option<Plans>,
}

#[cfg(test)]
impl Driver {
    /// A driver without a server: the test reads its commands and plays its
    /// events.
    pub(super) fn recorded() -> (Self, Sent) {
        let (commands, queue) = unbounded_channel();
        let driver = Self {
            commands,
            cancel: Mutex::default(),
        };
        let sent = Sent {
            commands: queue,
            last: None,
            asked: None,
            waiting: None,
            plans: None,
        };
        (driver, sent)
    }
}

#[cfg(test)]
pub(super) enum Asked {
    Run(Vec<Batch>, OnError),
    /// Answered through the sender.
    Query(String, Sender<Result<ResultSet, Message>>),
}

#[cfg(test)]
impl Sent {
    /// The next thing sent, if any.
    pub(super) fn next(&mut self) -> Option<Asked> {
        let next = self.waiting.take();
        Some(match next.or_else(|| self.commands.try_recv().ok())? {
            Command::Run {
                batches,
                on_error,
                plans,
                cancel,
            } => {
                self.last = Some(cancel);
                self.plans = plans;
                Asked::Run(batches, on_error)
            }
            Command::Query { sql, reply, cancel } => {
                self.asked = Some(cancel);
                Asked::Query(sql, reply)
            }
            Command::Stream { sql, .. } => panic!("a stream, taken by its own name: {sql}"),
        })
    }

    /// The next thing sent, if it is a stream: answered through the sender.
    pub(super) fn stream(&mut self) -> Option<(String, Sender<Streamed>)> {
        let next = self.waiting.take();
        match next.or_else(|| self.commands.try_recv().ok())? {
            Command::Stream { sql, cancel, to } => {
                self.last = Some(cancel);
                Some((sql, to))
            }
            other => {
                self.waiting = Some(other);
                None
            }
        }
    }

    /// The next script sent, if any.
    pub(super) fn run(&mut self) -> Option<Vec<Batch>> {
        match self.next()? {
            Asked::Run(batches, _) => Some(batches),
            Asked::Query(sql, _) => panic!("a query, not a script: {sql}"),
        }
    }

    /// Whether the last query was asked to stop.
    pub(super) fn query_cancelled(&self) -> bool {
        self.asked.as_ref().is_some_and(|cancel| cancel.requested())
    }

    /// Whether the last script, or stream, was asked to stop.
    pub(super) fn cancelled(&self) -> bool {
        self.last.as_ref().is_some_and(|cancel| cancel.requested())
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// A panic inside the driver ends the connection with an event: the window
/// must never wait for a thread that is gone.
fn contained(events: &Sender<Event>, work: impl FnOnce()) {
    if catch_unwind(AssertUnwindSafe(work)).is_err() {
        let detail = "The SQL Server driver stopped unexpectedly.";
        emit(events, Event::Lost(other(detail.into())));
    }
}

fn emit(events: &Sender<Event>, event: Event) {
    // Closed only when nobody listens any more.
    let _ = events.try_send(event);
}

fn other(detail: String) -> Problem {
    Problem {
        kind: ProblemKind::Other,
        detail,
    }
}

async fn open(
    connection: Connection,
    password: String,
    cancel: &Cancel,
) -> Result<(TdsClient, Session), Problem> {
    let mut context = ClientContext::with_data_source(&connection.server);
    context.application_name = "Osdy Code".into();
    context.database = connection.database;
    // The login's own language, as SSMS: the driver's default would change how
    // the server reads dates.
    context.language = String::new();
    context.connect_timeout = 15;
    context.login_timeout = Some(30);
    // Reconnecting in silence would lose an open transaction.
    context.connect_retry_count = 0;
    context.encryption_options.mode = match connection.encryption {
        Encryption::Optional => EncryptionSetting::PreferOff,
        Encryption::Mandatory => EncryptionSetting::On,
        Encryption::Strict => EncryptionSetting::Strict,
    };
    context.encryption_options.trust_server_certificate = connection.trust_certificate;
    match connection.auth {
        Auth::Sql { user } => {
            context.user_name = user;
            context.password = password;
        }
        Auth::Windows => context.tds_authentication_method = TdsAuthenticationMethod::SSPI,
    }
    let mut client = TdsConnectionProvider::new()
        .create_client(context, &connection.server, Some(&cancel.handle))
        .await
        .map_err(|error| problem(&error))?;
    let set = match first_result(&mut client, format!("{DEFAULTS} {SESSION}"), cancel).await {
        Ok(Ok(set)) => set,
        Ok(Err(message)) => return Err(other(message.text)),
        Err(problem) => return Err(problem),
    };
    let mut row = set.rows.into_iter().next().unwrap_or_default().into_iter();
    let mut next = || row.next().flatten().unwrap_or_default();
    let session = Session {
        version: next(),
        database: next(),
        id: next().parse().unwrap_or_default(),
        login: next(),
        encrypted: client.is_encrypted(),
    };
    Ok((client, session))
}

/// Run commands until the `Driver` is dropped or the connection dies.
async fn serve(
    mut client: TdsClient,
    mut commands: UnboundedReceiver<Command>,
    events: &Sender<Event>,
) {
    while let Some(command) = commands.recv().await {
        let lost = match command {
            Command::Run {
                batches,
                on_error,
                plans,
                cancel,
            } => run(&mut client, &batches, on_error, plans, &cancel, events).await,
            Command::Query { sql, cancel, reply } => {
                match first_result(&mut client, sql, &cancel).await {
                    Ok(answer) => {
                        let _ = reply.try_send(answer);
                        None
                    }
                    Err(problem) => Some(problem),
                }
            }
            Command::Stream { sql, cancel, to } => stream(&mut client, sql, &cancel, &to).await,
        };
        if let Some(problem) = lost {
            emit(events, Event::Lost(problem));
            return;
        }
    }
    let _ = client.close_connection().await;
}

/// What killed the connection, if something did.
async fn run(
    client: &mut TdsClient,
    batches: &[Batch],
    on_error: OnError,
    plans: Option<Plans>,
    cancel: &Cancel,
    events: &Sender<Event>,
) -> Option<Problem> {
    let mut ending = Ending::default();
    let estimated = plans == Some(Plans::Estimated);
    let home = client.database().to_owned();
    // Only what was turned on is turned off.
    let mut on = false;
    let asked = match plans.filter(|_| !cancel.requested()) {
        Some(plans) => match answers_rows(client, cancel).await {
            Ok(()) => {
                on = true;
                ask_for_plans(client, plans, cancel).await
            }
            refused => refused,
        },
        None => Ok(()),
    };
    let started = Instant::now();
    let mut times = batches
        .iter()
        .enumerate()
        .flat_map(|(at, batch)| {
            let count = if estimated { 1 } else { batch.count as usize };
            std::iter::repeat_n((at, batch), count)
        })
        .peekable();
    let mut kept = Kept::default();
    let mut first = true;
    let go = asked.is_ok();
    if let Err(why) = asked {
        ending.stop(why, events);
    }
    while let Some((at, batch)) = times.next().filter(|_| go) {
        let mut wrong = false;
        // A batch of the script may turn it off, and then it does nothing else:
        // the server takes that only alone.
        if estimated
            && !std::mem::take(&mut first)
            && !cancel.requested()
            && let Err(why) = own(client, SHOWPLAN_ON, cancel).await
        {
            ending.stop(why, events);
            break;
        }
        let end = if cancel.requested() {
            End::Cancelled
        } else {
            let database = client.database().to_owned();
            emit(events, Event::Batch { at, database });
            execute(client, &batch.sql, batch.line, cancel, None, &mut |event| {
                wrong |= matches!(&event, Event::Message(message) if message.error);
                match event {
                    Event::Result(set) if plans.is_some() && is_plan(&set) => {
                        kept.take(set, events);
                    }
                    Event::Result(_) | Event::Affected(_) if estimated => {}
                    event => emit(events, event),
                }
            })
            .await
        };
        ending.failed |= wrong;
        match end {
            End::Done if ending.failed && on_error == OnError::Stop => {}
            End::Done => {
                if !wrong || times.peek().is_none() || !changes_database(&batch.sql) {
                    continue;
                }
                let why = may_be_elsewhere(client.database(), batch.line);
                emit(events, Event::Message(why));
            }
            End::Cancelled => ending.cancelled = true,
            End::Lost(problem) => {
                ending.stop(NoPlans::Lost(problem), events);
                ending.cancelled = cancel.requested();
            }
        }
        break;
    }
    let elapsed = started.elapsed();
    let mut elsewhere = None;
    if on && ending.lost.is_none() {
        // The server goes to the database of a `USE` also when it only plans it.
        let home = estimated.then_some(home.as_str());
        match stop_plans(client, home).await {
            Ok(left) => elsewhere = left,
            Err(problem) => ending.stop(NoPlans::Lost(problem), events),
        }
    }
    if let Some(now) = &elsewhere {
        let text = t("The plan left this query on the database “{now}”, and it was on “{before}”.");
        let text = text.replace("{now}", now).replace("{before}", &home);
        ending.failed = true;
        emit(
            events,
            Event::Message(Message {
                line: None,
                ..own_error(text)
            }),
        );
    }
    let Ending {
        cancelled,
        failed,
        lost,
    } = ending;
    emit(
        events,
        Event::Finished(Finished {
            elapsed,
            cancelled,
            failed,
            lost: lost.is_some(),
            // The driver follows what the server says of its transactions. A
            // dead connection's was undone.
            open_transaction: lost.is_none() && client.has_active_transaction(),
            database: elsewhere.unwrap_or_else(|| client.database().to_owned()),
        }),
    );
    lost
}

/// Why a batch of the app's own about plans didn't do its part.
enum NoPlans {
    Refused(Message),
    Cancelled,
    Lost(Problem),
}

/// How a run is ending.
#[derive(Default)]
struct Ending {
    cancelled: bool,
    failed: bool,
    lost: Option<Problem>,
}

impl Ending {
    fn stop(&mut self, why: NoPlans, events: &Sender<Event>) {
        match why {
            NoPlans::Cancelled => self.cancelled = true,
            NoPlans::Refused(message) => {
                self.failed = true;
                emit(events, Event::NoPlans(message));
            }
            NoPlans::Lost(problem) => {
                self.failed = true;
                self.lost = Some(problem);
            }
        }
    }
}

/// Run one of the app's own batches: what it answers is nobody else's.
async fn own(
    client: &mut TdsClient,
    sql: &str,
    cancel: &Cancel,
) -> Result<Vec<ResultSet>, NoPlans> {
    let (mut sets, mut error) = (Vec::new(), None);
    let end = execute(client, sql, 0, cancel, None, &mut |event| match event {
        Event::Result(set) => sets.push(set),
        Event::Message(message) if message.error && error.is_none() => error = Some(message),
        _ => {}
    })
    .await;
    match (end, error) {
        (End::Lost(problem), _) => Err(NoPlans::Lost(problem)),
        (End::Cancelled, _) => Err(NoPlans::Cancelled),
        // Its line isn't the script's.
        (End::Done, Some(error)) => Err(NoPlans::Refused(Message {
            line: None,
            ..error
        })),
        (End::Done, None) => Ok(sets),
    }
}

/// Before anything is turned on: a session in `NOEXEC` or `PARSEONLY` would
/// take the switch and do nothing, and couldn't be seen to leave it.
async fn answers_rows(client: &mut TdsClient, cancel: &Cancel) -> Result<(), NoPlans> {
    let sets = own(client, PROBE, cancel).await?;
    if matches!(&sets[..], [set, ..] if !is_plan(set) && set.total == 1) {
        return Ok(());
    }
    let text = "This query's session doesn't answer with rows, as with SET NOEXEC, PARSEONLY or SHOWPLAN_XML ON, so its plan wasn't asked for. Nothing was sent, and the session stays as it was.";
    Err(NoPlans::Refused(Message {
        line: None,
        ..own_error(t(text).into())
    }))
}

/// From now on the session answers with plans. `Ok` for the estimated ones
/// means that it was seen: it gave the plan of a query instead of its row, so
/// it runs nothing of what comes next. The switch alone doesn't prove it.
async fn ask_for_plans(
    client: &mut TdsClient,
    plans: Plans,
    cancel: &Cancel,
) -> Result<(), NoPlans> {
    let on = match plans {
        Plans::Estimated => SHOWPLAN_ON,
        Plans::Actual => STATISTICS_ON,
    };
    own(client, on, cancel).await?;
    // Without the permission it is this that fails, before the script.
    let sets = own(client, PROBE, cancel).await?;
    let only_plans = !sets.is_empty() && sets.iter().all(is_plan);
    if plans == Plans::Actual || only_plans {
        return Ok(());
    }
    let text = "The server didn't answer with a plan, so nothing of the script was sent.";
    let error = own_error(t(text).into());
    Err(NoPlans::Refused(Message {
        line: None,
        ..error
    }))
}

/// The session answers with rows again; else it is closed: one that only plans
/// would seem to run what it doesn't. It goes back to `home`, if one is given:
/// the database it says it is on, when it is another.
async fn stop_plans(client: &mut TdsClient, home: Option<&str>) -> Result<Option<String>, Problem> {
    // Its own: what stops the script doesn't stop this.
    let cancel = Cancel::default();
    for off in [SHOWPLAN_OFF, STATISTICS_OFF] {
        if let Err(NoPlans::Lost(problem)) = own(client, off, &cancel).await {
            return Err(problem);
        }
    }
    let home = home.filter(|home| !home.is_empty());
    if let Some(home) = home.filter(|home| *home != client.database())
        && let Err(NoPlans::Lost(problem)) = own(client, &use_database(home), &cancel).await
    {
        return Err(problem);
    }
    match own(client, PROBE, &cancel).await {
        Ok(sets) if matches!(&sets[..], [set] if !is_plan(set) && set.total == 1) => {
            let now = sets[0].rows[0][0].clone();
            Ok(now.filter(|now| home.is_some_and(|home| home != now)))
        }
        Err(NoPlans::Lost(problem)) => Err(problem),
        _ => {
            let _ = client.close_connection().await;
            let text = "The app closed it: the server went on answering with plans, or with nothing, instead of with rows.";
            Err(other(t(text).into()))
        }
    }
}

/// By its text too: any result can have a column with that name.
fn is_plan(set: &ResultSet) -> bool {
    let xml = |value: &Option<String>| {
        let text = value.as_deref().unwrap_or_default();
        text.starts_with("<ShowPlanXML")
    };
    matches!(&set.columns[..], [name] if name == SHOWPLAN)
        && !set.rows.is_empty()
        && set.rows.iter().flatten().all(xml)
}

/// How much of the plans of a run was given.
#[derive(Default)]
struct Kept {
    plans: usize,
    bytes: usize,
    cut: bool,
}

impl Kept {
    fn take(&mut self, set: ResultSet, events: &Sender<Event>) {
        for text in set.rows.into_iter().flatten().flatten() {
            let bytes = self.bytes + text.len();
            if self.cut || self.plans == MAX_PLANS || bytes > MAX_BYTES {
                if !std::mem::replace(&mut self.cut, true) {
                    emit(events, Event::PlansCut);
                }
                return;
            }
            (self.plans, self.bytes) = (self.plans + 1, bytes);
            emit(events, Event::Plan(text));
        }
    }
}

/// Why the rest of a script doesn't run after the batch at `line`, which goes
/// to another database, failed.
fn may_be_elsewhere(now: &str, line: usize) -> Message {
    let text = t(
        "The rest of the script didn't run: the batch with its USE failed, and what follows could be for another database than “{database}”, the one in use now.",
    );
    Message {
        line: Some(line),
        ..own_error(text.replace("{database}", now))
    }
}

/// `Err` only when the connection died.
async fn first_result(
    client: &mut TdsClient,
    sql: String,
    cancel: &Cancel,
) -> Result<Result<ResultSet, Message>, Problem> {
    let (mut first, mut error) = (None, None);
    let end = execute(client, &sql, 0, cancel, None, &mut |event| match event {
        Event::Result(set) if first.is_none() => first = Some(set),
        Event::Message(message) if message.error && error.is_none() => error = Some(message),
        _ => {}
    })
    .await;
    Ok(match end {
        End::Lost(problem) => return Err(problem),
        End::Cancelled => Err(own_error("Cancelled".into())),
        End::Done => error.map_or(Ok(first.unwrap_or_default()), Err),
    })
}

/// What killed the connection, if something did.
async fn stream(
    client: &mut TdsClient,
    sql: String,
    cancel: &Cancel,
    to: &Sender<Streamed>,
) -> Option<Problem> {
    let mut pass = Pass {
        to,
        cancel,
        total: 0,
    };
    let mut error = None;
    let end = execute(client, &sql, 0, cancel, Some(&mut pass), &mut |event| {
        if let Event::Message(message) = event
            && message.error
            && error.is_none()
        {
            error = Some(message);
        }
    })
    .await;
    let mut lost = None;
    let end = match (end, error) {
        (End::Lost(problem), _) => {
            lost = Some(problem.clone());
            StreamEnd::Lost(problem)
        }
        (End::Cancelled, _) => StreamEnd::Cancelled,
        (End::Done, _) if cancel.requested() => StreamEnd::Cancelled,
        (End::Done, Some(error)) => StreamEnd::Failed(error),
        (End::Done, None) => StreamEnd::Whole(pass.total),
    };
    // Fails only when nobody takes it.
    let _ = to.send(Streamed::End(end)).await;
    lost
}

/// Where a stream's rows go.
struct Pass<'a> {
    to: &'a Sender<Streamed>,
    cancel: &'a Cancel,
    /// The rows given.
    total: u64,
}

impl Pass<'_> {
    async fn give(&mut self, rows: &mut Vec<Vec<Option<String>>>) {
        let count = rows.len() as u64;
        if count == 0 || self.cancel.requested() {
            rows.clear();
        } else if (self.to.send(Streamed::Rows(std::mem::take(rows))).await).is_ok() {
            self.total += count;
        } else {
            self.cancel.cancel();
        }
    }

    /// The current result's rows, as they come; the error that cut it.
    async fn rows(&mut self, client: &mut TdsClient) -> Option<Error> {
        let (mut chunk, mut bytes) = (Vec::new(), 0);
        loop {
            let row = match client.next_row().await {
                // The rest is read up to where the server stops.
                Ok(Some(_)) if self.cancel.requested() => continue,
                Ok(Some(row)) => row,
                end => {
                    self.give(&mut chunk).await;
                    return end.err();
                }
            };
            let row: Vec<_> = row.into_iter().map(values::text).collect();
            bytes += row.iter().flatten().map(String::len).sum::<usize>();
            chunk.push(row);
            if chunk.len() == CHUNK_ROWS || bytes > CHUNK_BYTES {
                self.give(&mut chunk).await;
                bytes = 0;
            }
        }
    }
}

enum End {
    Done,
    Cancelled,
    Lost(Problem),
}

/// Send one batch and hand over everything it answers; its rows, through
/// `pass` if there is one.
async fn execute(
    client: &mut TdsClient,
    sql: &str,
    line: usize,
    cancel: &Cancel,
    mut pass: Option<&mut Pass<'_>>,
    out: &mut impl FnMut(Event),
) -> End {
    #[cfg(test)]
    tests::seen(sql, cancel);
    let options = ExecuteOptions::new()
        .cancel(&cancel.handle)
        .on_error(BatchErrorMode::Continue);
    let mut step = client.execute(sql.to_owned(), options).await;
    loop {
        let (event, error) = match step {
            Ok(StatementResult::Rows) => match &mut pass {
                Some(pass) => (None, pass.rows(client).await),
                None => {
                    let (set, cut) = rows(client).await;
                    #[cfg(test)]
                    let set = tests::answered(sql, set);
                    (Some(Event::Result(set)), cut)
                }
            },
            Ok(StatementResult::NoRows { rows_affected }) => {
                (rows_affected.map(Event::Affected), None)
            }
            Ok(StatementResult::End) => (None, None),
            Err(error) => (None, Some(error)),
        };
        // "Changed database context" and "Changed language setting" are for
        // clients, as SSMS takes them.
        let said = client.take_info_messages();
        if said.iter().any(|info| info.number == 5701) {
            out(Event::Database(client.database().to_owned()));
        }
        let said = said.into_iter();
        let said = said.filter(|info| !matches!(info.number, 5701 | 5703));
        let said = said.map(|info| (info, false));
        let Some(error) = error else {
            for (info, error) in said {
                out(Event::Message(message(info, error, line)));
            }
            event.into_iter().for_each(&mut *out);
            if !client.has_open_batch() {
                return End::Done;
            }
            step = client.advance().await;
            continue;
        };
        // What a result had before it was cut, then why.
        event.into_iter().for_each(&mut *out);
        let mut said: Vec<_> = said.collect();
        let dead = client.is_connection_dead().then(|| problem(&error));
        let cancelled = matches!(error, Error::OperationCancelledError(_));
        match error {
            Error::SqlServerError { diagnostics } => {
                said.extend(diagnostics.errors.into_iter().map(|e| (as_info(e), true)));
            }
            error if dead.is_none() && !cancelled => {
                let info = SqlInfoMessage {
                    diagnostic_ordinal: u64::MAX,
                    message: error.to_string(),
                    ..Default::default()
                };
                said.push((info, true));
            }
            _ => {}
        }
        said.sort_by_key(|(info, _)| info.diagnostic_ordinal);
        for (info, error) in said {
            out(Event::Message(message(info, error, line)));
        }
        if let Some(problem) = dead {
            return End::Lost(problem);
        }
        if cancelled {
            return End::Cancelled;
        }
        // Still open: the statements after the failed one.
        if !client.has_open_batch() {
            return End::Done;
        }
        step = client.advance().await;
    }
}

/// The rows of the current result, and the error that cut it.
async fn rows(client: &mut TdsClient) -> (ResultSet, Option<Error>) {
    let metadata = client.get_metadata();
    let names = metadata.iter().map(|column| column.column_name.clone());
    let mut set = ResultSet::new(names.collect());
    set.numbers = (metadata.iter())
        .map(|column| is_number(column.data_type))
        .collect();
    loop {
        match client.next_row().await {
            Ok(Some(row)) if set.has_room() => {
                set.push(row.into_iter().map(values::text).collect());
            }
            Ok(Some(_)) => set.skip(),
            Ok(None) => return (set, None),
            Err(error) => return (set, Some(error)),
        }
    }
}

/// Whether its values add up; a `bit` doesn't.
fn is_number(kind: TdsDataType) -> bool {
    use TdsDataType::*;
    matches!(
        kind,
        Int1 | Int2
            | Int4
            | Int8
            | IntN
            | Decimal
            | DecimalN
            | Numeric
            | NumericN
            | Flt4
            | Flt8
            | FltN
            | Money
            | Money4
            | MoneyN
    )
}

/// The server sends both with the same fields.
fn as_info(error: SqlErrorInfo) -> SqlInfoMessage {
    SqlInfoMessage {
        diagnostic_ordinal: error.diagnostic_ordinal,
        message: error.message,
        state: error.state,
        class: error.class,
        number: error.number,
        proc_name: error.proc_name,
        line_number: error.line_number,
        ..Default::default()
    }
}

/// `first` is the script's line its batch starts at.
fn message(from: SqlInfoMessage, error: bool, first: usize) -> Message {
    let procedure = from.proc_name.filter(|name| !name.is_empty());
    let line = from
        .line_number
        .and_then(|line| usize::try_from(line).ok()?.checked_sub(1))
        .filter(|_| procedure.is_none())
        .map(|line| first + line);
    Message {
        text: from.message,
        number: from.number,
        severity: from.class,
        state: from.state,
        procedure,
        line,
        error,
    }
}

/// An error that isn't the server's.
fn own_error(text: String) -> Message {
    message(
        SqlInfoMessage {
            message: text,
            ..Default::default()
        },
        true,
        0,
    )
}

fn problem(error: &Error) -> Problem {
    use std::io::ErrorKind::TimedOut;
    let kind = match error {
        // The 184xx family is the login's; 4060 and 4064, its database's.
        Error::SqlServerError { diagnostics } => {
            let text = diagnostics.errors.iter().map(|e| e.message.as_str());
            let login = |e: &SqlErrorInfo| matches!(e.number, 18400..=18499 | 4060 | 4064);
            return Problem {
                kind: if diagnostics.errors.iter().any(login) {
                    ProblemKind::Login
                } else {
                    ProblemKind::Other
                },
                detail: text.collect::<Vec<_>>().join("\n"),
            };
        }
        Error::TlsError(_)
        | Error::TlsHandshakeError { .. }
        | Error::CertificateExpired
        | Error::CertificateMismatch
        | Error::NoServerCertificate => ProblemKind::Certificate,
        Error::Security(_) => ProblemKind::Kerberos,
        Error::TimeoutError(_) => ProblemKind::Timeout,
        Error::Io(error) if error.kind() == TimedOut => ProblemKind::Timeout,
        Error::UsageError(text) if text.starts_with("Too many Done tokens") => {
            ProblemKind::SilentLoop
        }
        Error::Io(_) | Error::ConnectionError(_) | Error::ConnectionClosed(_) => {
            ProblemKind::Unreachable
        }
        _ => ProblemKind::Other,
    };
    Problem {
        kind,
        detail: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::panic::resume_unwind;

    use gentle_core::i18n::Language;
    use gentle_core::sql::activity::{self, Blocker, Cut, Refused};
    use gentle_core::sql::anonymize::run;
    use gentle_core::sql::batches::split;
    use gentle_core::sql::functions;
    use gentle_core::sql::plan::Plan;
    use gentle_core::sql::properties::{
        self, File, FileKind, Issue, Part, facts_query, parse_facts, parse_space, space_query,
    };
    use gentle_core::sql::schema;
    use gentle_core::sql::scripts::shrink::{
        self, FileShrink, MB, Shrink, To, least, logs_query, needs_query, oldest_query, parse_logs,
        parse_needs, parse_oldest,
    };
    use gentle_core::sql::scripts::{
        self, Attach, AttachTrouble, Detach, DiskTrouble, Restore, SetState, attach_trouble,
        attached_files_query, database_files_query, file_exists_query, folder_query, folder_way,
        instance_query, parse_attached_files, parse_database_files, parse_file_exists,
        parse_folder, parse_instance, parse_primary_files, parse_primary_name, primary_files_query,
        primary_name_query, same_path,
    };
    use gentle_core::sql::{ident, literal};
    use mssql_tds::error::TimeoutErrorType;
    use mssql_tds::security::SecurityError;
    use mssql_tds::test_client_support::{
        ScriptedToken, col_metadata, done_more, done_more_select_with_count, done_more_with_count,
        done_no_more, done_select_no_more, env_change_begin_transaction,
        env_change_commit_transaction, env_change_rollback_transaction, info, int_columns,
        sql_error, tds_client_from_tokens_with_int_rowsets,
    };

    use super::*;

    fn batch(sql: &str, line: usize, count: u32) -> Batch {
        Batch {
            sql: sql.into(),
            line,
            count,
        }
    }

    /// A connection whose server answers `tokens`, with `rows` for each
    /// result in them. Past the last token the connection drops.
    fn server(tokens: Vec<ScriptedToken>, rows: Vec<Vec<Vec<i32>>>) -> (Driver, Receiver<Event>) {
        let client = tds_client_from_tokens_with_int_rowsets(tokens, rows);
        Driver::start(move |_, commands, events| async move {
            serve(client, commands, &events).await;
        })
    }

    type Watch = Box<dyn FnMut(&str, &Cancel)>;

    thread_local! {
        /// Hears what the connection of this thread sends.
        static WATCH: std::cell::RefCell<Option<Watch>> = const { std::cell::RefCell::new(None) };
    }

    pub(super) fn seen(sql: &str, cancel: &Cancel) {
        WATCH.with_borrow_mut(|watch| {
            if let Some(watch) = watch {
                watch(sql, cancel);
            }
        });
    }

    /// [`server`], and every batch it is sent. The one that `stops` is
    /// cancelled as it goes.
    fn watched(
        tokens: Vec<ScriptedToken>,
        rows: Vec<Vec<Vec<i32>>>,
        stops: &'static str,
    ) -> (Driver, Receiver<Event>, Receiver<String>) {
        let client = tds_client_from_tokens_with_int_rowsets(tokens, rows);
        let (heard, sent) = async_channel::unbounded();
        let (driver, events) = Driver::start(move |_, commands, events| async move {
            WATCH.set(Some(Box::new(move |sql, cancel| {
                heard.try_send(sql.to_owned()).unwrap();
                if sql == stops {
                    cancel.cancel();
                }
            })));
            serve(client, commands, &events).await;
        });
        (driver, events, sent)
    }

    fn all_of<T>(channel: &Receiver<T>) -> Vec<T> {
        std::iter::from_fn(|| channel.try_recv().ok()).collect()
    }

    /// The scripted server only has numbers: under a plan's column, any but 0
    /// is the XML of one, and the probe's 1 is the database it starts on.
    pub(super) fn answered(sql: &str, mut set: ResultSet) -> ResultSet {
        let planned = set.columns == [SHOWPLAN];
        for value in set.rows.iter_mut().flatten().flatten() {
            // A real server's is left as it is.
            if planned && value != "0" && value.parse::<u32>().is_ok() {
                *value = xml(value);
            } else if sql == PROBE && value == "1" {
                *value = "master".into();
            }
        }
        set
    }

    fn xml(number: &str) -> String {
        format!("<ShowPlanXML n=\"{number}\"/>")
    }

    /// The connection answers with rows: what is asked before anything else.
    fn rows_first(tokens: Vec<ScriptedToken>) -> Vec<ScriptedToken> {
        let mut all = vec![col_metadata(int_columns(1)), done_select_no_more()];
        all.extend(tokens);
        all
    }

    fn plan_columns() -> ScriptedToken {
        let mut columns = int_columns(1);
        columns[0].column_name = SHOWPLAN.into();
        col_metadata(columns)
    }

    /// What comes after a run's end: its connection's, unless it goes on.
    fn after(events: &Receiver<Event>) -> Option<Event> {
        std::thread::sleep(Duration::from_millis(50));
        events.try_recv().ok()
    }

    const OFF: [&str; 2] = [SHOWPLAN_OFF, STATISTICS_OFF];

    #[test]
    fn an_estimated_plan_sends_the_script_only_to_a_session_that_was_seen_planning() {
        let planned = || [plan_columns(), done_select_no_more()];
        let mut tokens = vec![done_no_more()];
        tokens.extend(planned());
        // The script's first batch has two results: nothing else is a plan.
        tokens.extend([
            plan_columns(),
            done_more_select_with_count(1),
            col_metadata(int_columns(1)),
            done_more_select_with_count(1),
            done_more_with_count(5),
            done_no_more(),
        ]);
        // The switch again, and the next one.
        tokens.push(done_no_more());
        tokens.extend(planned());
        tokens.extend([done_no_more(), done_no_more()]);
        tokens.extend([col_metadata(int_columns(1)), done_select_no_more()]);
        let rows = [1, 1, 7, 8, 9, 1].map(|value| vec![vec![value]]).to_vec();
        let (driver, events, sent) = watched(rows_first(tokens), rows, "");
        // A repeated batch has one plan.
        let script = vec![batch("SET SHOWPLAN_XML OFF", 0, 1), batch("DELETE a", 2, 9)];
        driver.run_with_plans(script, Plans::Estimated);
        let (seen, finished) = until_finished(&events);
        assert_eq!(seen, ["7", "9"].map(|plan| Event::Plan(xml(plan))));
        assert!(!finished.failed && !finished.cancelled && !finished.lost);
        let [off, statistics] = OFF;
        assert_eq!(
            all_of(&sent),
            [
                PROBE,
                SHOWPLAN_ON,
                PROBE,
                "SET SHOWPLAN_XML OFF",
                SHOWPLAN_ON,
                "DELETE a",
                off,
                statistics,
                PROBE
            ]
        );
    }

    #[test]
    fn nothing_of_the_script_is_sent_without_the_plans() {
        let denied = "SHOWPLAN permission denied in database 'ventas'.";
        let clean = || {
            [
                done_no_more(),
                done_no_more(),
                col_metadata(int_columns(1)),
                done_select_no_more(),
            ]
        };
        let refused = |on: &str, answer: Vec<ScriptedToken>, rows: Vec<i32>, plans| {
            let tokens = rows_first(answer.into_iter().chain(clean()).collect());
            let rows = [1].into_iter().chain(rows);
            let rows = rows.map(|value| vec![vec![value]]).collect();
            let (driver, events, sent) = watched(tokens, rows, "");
            driver.run_with_plans(vec![batch("DELETE a", 0, 1)], plans);
            let (seen, finished) = until_finished(&events);
            assert!(finished.failed && !finished.lost);
            let sent = all_of(&sent);
            assert!(!sent.contains(&"DELETE a".to_owned()), "{sent:?}");
            assert!(sent[1] == on && sent.ends_with(&[OFF[0], OFF[1], PROBE].map(String::from)));
            let [Event::NoPlans(why)] = &seen[..] else {
                panic!("{seen:?}");
            };
            assert_eq!(why.line, None);
            why.number
        };
        let (estimated, actual) = (Plans::Estimated, Plans::Actual);
        // The switch, or what comes after it.
        let error = || vec![sql_error(262, 14, denied), done_no_more()];
        assert_eq!(refused(SHOWPLAN_ON, error(), vec![1], estimated), 262);
        let later = || {
            [vec![done_no_more()], error()]
                .into_iter()
                .flatten()
                .collect()
        };
        assert_eq!(refused(SHOWPLAN_ON, later(), vec![1], estimated), 262);
        assert_eq!(refused(STATISTICS_ON, later(), vec![1], actual), 262);
        // It takes the switch and goes on with rows, or with nothing.
        let rows = vec![
            done_no_more(),
            col_metadata(int_columns(1)),
            done_select_no_more(),
        ];
        assert_eq!(refused(SHOWPLAN_ON, rows, vec![1, 1], estimated), 0);
        let nothing = vec![done_no_more(), done_no_more()];
        assert_eq!(refused(SHOWPLAN_ON, nothing, vec![1], estimated), 0);
    }

    #[test]
    fn a_session_that_answers_no_rows_is_refused_and_stays_as_it_was() {
        // In `NOEXEC` or `PARSEONLY`, and with `SHOWPLAN_XML` its own.
        for planning in [false, true] {
            for plans in [Plans::Estimated, Plans::Actual] {
                let mut tokens = vec![env_change_begin_transaction(7), done_no_more()];
                let mut rows = Vec::new();
                if planning {
                    tokens.extend([plan_columns(), done_select_no_more()]);
                    rows.push(vec![vec![1]]);
                } else {
                    tokens.push(done_no_more());
                }
                // Anything else that was sent would take this.
                tokens.push(done_no_more());
                let (driver, events, sent) = watched(tokens, rows, "");
                driver.run(vec![batch("BEGIN TRAN", 0, 1)], OnError::Continue);
                assert!(until_finished(&events).1.open_transaction);
                driver.run_with_plans(vec![batch("DELETE a", 0, 1)], plans);
                let (seen, finished) = until_finished(&events);
                assert!(matches!(&seen[..], [Event::NoPlans(why)] if why.text.contains("NOEXEC")));
                assert!(finished.failed && !finished.lost && finished.open_transaction);
                driver.run(vec![batch("SET NOEXEC OFF", 0, 1)], OnError::Continue);
                assert!(!until_finished(&events).1.failed);
                assert_eq!(all_of(&sent), ["BEGIN TRAN", PROBE, "SET NOEXEC OFF"]);
            }
        }
    }

    #[test]
    fn an_estimate_that_leaves_the_session_elsewhere_says_so() {
        let mut tokens = vec![done_no_more(), plan_columns(), done_select_no_more()];
        tokens.extend([plan_columns(), done_select_no_more()]);
        tokens.extend([done_no_more(), done_no_more()]);
        tokens.extend([col_metadata(int_columns(1)), done_select_no_more()]);
        let rows = [1, 1, 7, 42].map(|value| vec![vec![value]]).to_vec();
        let (driver, events, _sent) = watched(rows_first(tokens), rows, "");
        driver.run_with_plans(vec![batch("a", 0, 1)], Plans::Estimated);
        let (seen, finished) = until_finished(&events);
        let [Event::Plan(_), Event::Message(why)] = &seen[..] else {
            panic!("{seen:?}");
        };
        assert!(why.error && why.text.contains("“42”") && why.text.contains("“master”"));
        assert!(finished.failed && !finished.lost);
        assert_eq!(finished.database, "42");
        assert_eq!(after(&events), None);
    }

    #[test]
    fn a_result_is_a_plan_by_its_text_and_not_by_its_name() {
        let mut tokens = vec![done_no_more(), plan_columns(), done_select_no_more()];
        tokens.extend([plan_columns(), done_select_no_more()]);
        tokens.extend([done_no_more(), done_no_more()]);
        tokens.extend([col_metadata(int_columns(1)), done_select_no_more()]);
        let rows = [1, 1, 0, 1].map(|value| vec![vec![value]]).to_vec();
        let (driver, events, _sent) = watched(rows_first(tokens), rows, "");
        driver.run_with_plans(vec![batch("a", 0, 1)], Plans::Actual);
        let (seen, _) = until_finished(&events);
        let [Event::Result(set)] = &seen[..] else {
            panic!("{seen:?}");
        };
        assert_eq!(set.rows, [[Some("0".to_owned())]]);
    }

    #[test]
    fn plans_are_turned_off_after_an_error_a_stop_and_never_left_on() {
        let ready = || vec![done_no_more(), plan_columns(), done_select_no_more()];
        let run = |script: Vec<ScriptedToken>, rows: Vec<i32>, stops| {
            let tokens = rows_first(ready().into_iter().chain(script).collect());
            let rows = [1].into_iter().chain(rows);
            let rows = rows.map(|value| vec![vec![value]]).collect();
            let (driver, events, sent) = watched(tokens, rows, stops);
            let batches = vec![batch("a", 3, 1), batch("b", 5, 1)];
            driver.run_with_plans(batches, Plans::Estimated);
            let (seen, finished) = until_finished(&events);
            (seen, finished, all_of(&sent), after(&events))
        };
        let off = || [done_no_more(), done_no_more()];
        let row = || [col_metadata(int_columns(1)), done_select_no_more()];
        let ends = [OFF[0], OFF[1], PROBE].map(String::from);

        // With an error, the next batch is planned too, as in any script.
        let mut tokens = vec![
            sql_error(208, 16, "Invalid object name 'a'."),
            done_no_more(),
        ];
        tokens.extend([done_no_more(), done_no_more()]);
        tokens.extend(off().into_iter().chain(row()));
        let (seen, finished, sent, lost) = run(tokens, vec![1, 1], "");
        assert_eq!(seen, [said("Invalid object name 'a'.", 208, 16, 3, true)]);
        assert!(finished.failed && sent.contains(&"b".into()) && sent.ends_with(&ends));
        assert_eq!(lost, None);

        // Stopped halfway.
        let tokens = off().into_iter().chain(row());
        let (_, finished, sent, lost) = run(tokens.collect(), vec![1, 1], "a");
        assert!(finished.cancelled && !sent.contains(&"b".into()) && sent.ends_with(&ends));
        assert_eq!(lost, None);

        // It can't be known to be off: the connection doesn't go on.
        let stuck = [done_no_more(), done_no_more(), done_no_more()]
            .into_iter()
            .chain(off())
            .chain([plan_columns(), done_select_no_more()]);
        let (_, finished, sent, lost) = run(stuck.collect(), vec![1, 1], "");
        assert!(finished.failed && finished.lost && sent.ends_with(&ends));
        assert!(matches!(lost, Some(Event::Lost(problem)) if problem.detail.contains("plans")));

        // And one that dies took it along.
        let (_, finished, sent, lost) = run(vec![], vec![1], "");
        assert!(finished.lost && sent.last().unwrap() == "a");
        assert!(matches!(lost, Some(Event::Lost(_))));
    }

    #[test]
    fn an_actual_plan_leaves_the_results_the_counts_and_the_lines_as_a_plain_run() {
        let answers = || {
            vec![
                col_metadata(int_columns(1)),
                done_more_select_with_count(1),
                done_more_with_count(3),
                sql_error(208, 16, "Invalid object name 'a'."),
                done_no_more(),
            ]
        };
        let (driver, events) = server(answers(), vec![vec![vec![4]]]);
        driver.run(vec![batch("a", 6, 1)], OnError::Continue);
        let plain = until_finished(&events);

        let mut tokens = vec![
            done_no_more(),
            col_metadata(int_columns(1)),
            done_more_select_with_count(1),
            plan_columns(),
            done_select_no_more(),
        ];
        let mut script = answers();
        // After each statement's own.
        script.splice(3..3, [plan_columns(), done_more_select_with_count(1)]);
        script.splice(2..2, [plan_columns(), done_more_select_with_count(1)]);
        tokens.extend(script);
        tokens.extend([done_no_more(), done_no_more()]);
        tokens.extend([col_metadata(int_columns(1)), done_select_no_more()]);
        let rows = [1, 1, 1, 4, 20, 21, 1].map(|value| vec![vec![value]]);
        let (driver, events, sent) = watched(rows_first(tokens), rows.to_vec(), "");
        driver.run_with_plans(vec![batch("a", 6, 1)], Plans::Actual);
        let (mut seen, finished) = until_finished(&events);
        let plans: Vec<_> = seen
            .extract_if(.., |event| matches!(event, Event::Plan(_)))
            .collect();
        assert_eq!(plans, ["20", "21"].map(|plan| Event::Plan(xml(plan))));
        assert_eq!(seen, plain.0);
        assert_eq!(finished.failed, plain.1.failed);
        let [off, statistics] = OFF;
        assert_eq!(
            all_of(&sent),
            [PROBE, STATISTICS_ON, PROBE, "a", off, statistics, PROBE]
        );
    }

    #[test]
    fn a_loops_plans_are_kept_up_to_a_limit() {
        let mut tokens = vec![done_no_more(), plan_columns(), done_select_no_more()];
        tokens.extend([plan_columns(), done_select_no_more()]);
        tokens.extend([done_no_more(), done_no_more()]);
        tokens.extend([col_metadata(int_columns(1)), done_select_no_more()]);
        let many = vec![vec![1]; MAX_PLANS + 3];
        let rows = vec![vec![vec![1]], vec![vec![1]], many, vec![vec![1]]];
        let (driver, events, _sent) = watched(rows_first(tokens), rows, "");
        driver.run_with_plans(vec![batch("a", 0, 1)], Plans::Actual);
        let (seen, _) = until_finished(&events);
        assert_eq!(seen.len(), MAX_PLANS + 1);
        assert_eq!(seen.last(), Some(&Event::PlansCut));
    }

    /// The events up to the end of one run, that end included.
    #[test]
    fn a_use_is_told_before_the_batch_ends() {
        let (driver, events) = server(
            vec![
                info(5701, 0, "Changed database context to 'a'."),
                done_more(),
                info(0, 0, "after"),
                done_no_more(),
            ],
            vec![],
        );
        driver.run(vec![batch("USE a", 0, 1)], OnError::Continue);
        let next = || events.recv_blocking().unwrap();
        assert!(matches!(next(), Event::Batch { .. }));
        assert_eq!(next(), Event::Database("master".into()));
        assert_eq!(next(), said("after", 0, 0, 0, false));
    }

    fn until_finished(events: &Receiver<Event>) -> (Vec<Event>, Finished) {
        let mut seen = Vec::new();
        loop {
            match events.recv_blocking().expect("the run never finished") {
                Event::Finished(finished) => return (seen, finished),
                Event::Batch { .. } | Event::Database(_) => {}
                event => seen.push(event),
            }
        }
    }

    fn said(text: &str, number: u32, severity: i32, line: usize, error: bool) -> Event {
        Event::Message(Message {
            text: text.into(),
            number,
            severity,
            state: 1,
            procedure: None,
            line: Some(line),
            error,
        })
    }

    fn set(rows: &[i32]) -> ResultSet {
        let mut set = ResultSet::new(vec!["c1".into()]);
        set.numbers = vec![true];
        for row in rows {
            set.push(vec![Some(row.to_string())]);
        }
        set
    }

    #[test]
    fn messages_results_and_counts_arrive_in_order() {
        let (driver, events) = server(
            vec![
                info(0, 0, "before"),
                done_more(),
                col_metadata(int_columns(1)),
                info(8153, 10, "a warning"),
                done_more_select_with_count(2),
                done_more_with_count(3),
                info(0, 0, "after"),
                done_no_more(),
            ],
            vec![vec![vec![1], vec![2]]],
        );
        driver.run(vec![batch("...", 4, 1)], OnError::Continue);
        let (seen, finished) = until_finished(&events);
        assert_eq!(
            seen,
            [
                said("before", 0, 0, 4, false),
                said("a warning", 8153, 10, 4, false),
                Event::Result(set(&[1, 2])),
                Event::Affected(3),
                said("after", 0, 0, 4, false),
            ]
        );
        assert!(!finished.failed && !finished.cancelled);
    }

    #[test]
    fn after_an_error_the_rest_of_the_batch_and_the_next_ones_run() {
        let (driver, events) = server(
            vec![
                col_metadata(int_columns(1)),
                sql_error(8134, 16, "Divide by zero error encountered."),
                done_more_select_with_count(1),
                done_more_with_count(1),
                sql_error(208, 16, "Invalid object name 'a'."),
                sql_error(3621, 16, "The statement has been terminated."),
                done_no_more(),
                // The second batch, twice.
                done_more_with_count(2),
                done_no_more(),
                done_more_with_count(2),
                done_no_more(),
            ],
            vec![vec![vec![7]]],
        );
        driver.run(vec![batch("a", 0, 1), batch("b", 10, 2)], OnError::Continue);
        let (seen, finished) = until_finished(&events);
        assert_eq!(
            seen,
            [
                // The rows it had when it failed.
                Event::Result(set(&[7])),
                said("Divide by zero error encountered.", 8134, 16, 0, true),
                Event::Affected(1),
                said("Invalid object name 'a'.", 208, 16, 0, true),
                said("The statement has been terminated.", 3621, 16, 0, true),
                Event::Affected(2),
                Event::Affected(2),
            ]
        );
        assert!(finished.failed && !finished.cancelled);
    }

    #[test]
    fn a_forms_script_stops_at_the_first_batch_that_fails() {
        let (driver, events) = server(
            vec![
                info(5701, 10, "Changed database context to 'a'."),
                done_no_more(),
                sql_error(911, 16, "Database 'b' does not exist."),
                done_no_more(),
                done_more_with_count(1),
                done_no_more(),
            ],
            vec![],
        );
        let batches = vec![batch("a", 0, 1), batch("b", 2, 1), batch("c", 4, 1)];
        driver.run(batches, OnError::Stop);
        let (seen, finished) = until_finished(&events);
        let error = said("Database 'b' does not exist.", 911, 16, 2, true);
        assert_eq!(seen, [error]);
        assert!(finished.failed && !finished.cancelled);
        driver.run(vec![batch("d", 0, 1)], OnError::Stop);
        assert_eq!(until_finished(&events).0, [Event::Affected(1)]);
    }

    #[test]
    fn after_a_batch_with_use_fails_a_persons_script_does_not_go_on() {
        let tokens = || {
            vec![
                sql_error(102, 16, "Incorrect syntax."),
                done_no_more(),
                done_more_with_count(1),
                done_no_more(),
            ]
        };
        let error = |line| said("Incorrect syntax.", 102, 16, line, true);
        for sql in ["USE [b]", "USE 'x'", "USE [", "USE [é", "USE b\nSELECT 1/0"] {
            let (driver, events) = server(tokens(), vec![]);
            let script = [batch(sql, 2, 1), batch("DROP TABLE c", 4, 1)];
            driver.run(script.to_vec(), OnError::Continue);
            let (seen, finished) = until_finished(&events);
            let [first, Event::Message(why)] = seen.as_slice() else {
                panic!("{sql}: {seen:?}");
            };
            assert!(*first == error(2) && why.error && why.line == Some(2));
            assert!(why.text.contains("USE"), "{}", why.text);
            assert!(finished.failed && !finished.cancelled);
            // What is sent next runs.
            driver.run(vec![batch("d", 0, 1)], OnError::Continue);
            assert_eq!(until_finished(&events).0, [Event::Affected(1)]);
        }
        // Nothing was left to run, so there is nothing else to say.
        let (driver, events) = server(tokens(), vec![]);
        driver.run(vec![batch("USE [b]", 2, 1)], OnError::Continue);
        assert_eq!(until_finished(&events).0, [error(2)]);
        // Without a `USE`, it goes on.
        let (driver, events) = server(tokens(), vec![]);
        driver.run(vec![batch("a", 0, 1), batch("b", 1, 1)], OnError::Continue);
        assert_eq!(until_finished(&events).0, [error(0), Event::Affected(1)]);
    }

    #[test]
    fn a_loop_too_quiet_for_the_driver_says_so() {
        let (driver, events) = server((0..10_002).map(|_| done_more()).collect(), vec![]);
        driver.run(vec![batch("a", 0, 1)], OnError::Continue);
        assert!(until_finished(&events).1.failed);
        let Ok(Event::Lost(problem)) = events.recv_blocking() else {
            panic!("the connection's end was not told");
        };
        assert_eq!(problem.kind, ProblemKind::SilentLoop);
    }

    #[test]
    fn a_dead_connection_ends_the_run_and_the_thread() {
        let (driver, events) = server(vec![done_more_with_count(1)], vec![]);
        driver.run(vec![batch("a", 0, 1), batch("b", 1, 1)], OnError::Continue);
        let (seen, finished) = until_finished(&events);
        assert_eq!(seen, [Event::Affected(1)]);
        assert!(finished.failed && !finished.cancelled && finished.lost);
        let Ok(Event::Lost(problem)) = events.recv_blocking() else {
            panic!("the connection's end was not told");
        };
        assert_eq!(problem.kind, ProblemKind::Unreachable);
        assert!(events.recv_blocking().is_err());
        assert!(driver.query("SELECT 1".into()).recv_blocking().is_err());
    }

    #[test]
    fn a_run_tells_whether_it_leaves_a_transaction_open() {
        let (driver, events) = server(
            vec![
                env_change_begin_transaction(7),
                done_no_more(),
                // The error doesn't end it.
                sql_error(208, 16, "Invalid object name 'a'."),
                done_no_more(),
                env_change_commit_transaction(),
                done_no_more(),
                env_change_begin_transaction(8),
                done_more(),
                env_change_rollback_transaction(),
                done_no_more(),
                env_change_begin_transaction(9),
                done_no_more(),
            ],
            vec![],
        );
        // The last one finds the connection dead: the server undid it.
        for open in [true, true, false, false, true, false] {
            driver.run(vec![batch("a", 0, 1)], OnError::Continue);
            let finished = until_finished(&events).1;
            assert_eq!(finished.open_transaction, open);
            assert!(!finished.lost || !open);
        }
    }

    #[test]
    fn each_batch_says_its_place_before_its_answers() {
        let tokens = vec![
            done_more_with_count(1),
            done_no_more(),
            done_more_with_count(2),
            done_no_more(),
            done_more_with_count(3),
            done_no_more(),
        ];
        let (driver, events) = server(tokens, vec![]);
        driver.run(vec![batch("a", 0, 1), batch("b", 2, 2)], OnError::Continue);
        let mut seen = Vec::new();
        loop {
            match events.recv_blocking().unwrap() {
                Event::Batch { at, .. } => seen.push(at),
                Event::Affected(rows) => seen.push(rows as usize * 10),
                Event::Finished(_) => break,
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(seen, [0, 10, 1, 20, 1, 30]);
    }

    #[test]
    fn cancel_stops_what_was_sent_but_not_a_later_run() {
        let client = tds_client_from_tokens_with_int_rowsets(
            vec![
                done_more_with_count(5),
                done_no_more(),
                done_more_with_count(6),
                done_no_more(),
            ],
            vec![],
        );
        let (release, held) = async_channel::bounded::<()>(1);
        let (driver, events) = Driver::start(move |_, commands, events| async move {
            let _ = held.recv().await;
            serve(client, commands, &events).await;
        });
        driver.run(vec![batch("a", 0, 3), batch("b", 1, 1)], OnError::Continue);
        let answer = driver.query("...".into());
        driver.cancel();
        driver.run(vec![batch("c", 0, 1)], OnError::Continue);
        release.send_blocking(()).unwrap();

        let (seen, finished) = until_finished(&events);
        assert!(seen.is_empty() && finished.cancelled && !finished.failed);
        assert_eq!(
            answer.recv_blocking().unwrap().unwrap_err().text,
            "Cancelled"
        );
        let (seen, finished) = until_finished(&events);
        assert_eq!(seen, [Event::Affected(5)]);
        assert!(!finished.cancelled);

        // Idle: nothing to cancel.
        driver.cancel();
        driver.run(vec![batch("d", 0, 1)], OnError::Continue);
        let (seen, finished) = until_finished(&events);
        assert_eq!(seen, [Event::Affected(6)]);
        assert!(!finished.cancelled);
    }

    #[test]
    fn rows_past_the_limit_are_counted_and_the_batch_goes_on() {
        let rows = gentle_core::sql::results::MAX_ROWS;
        let (driver, events) = server(
            vec![
                col_metadata(int_columns(1)),
                done_more_select_with_count(0),
                done_more_with_count(1),
                done_no_more(),
            ],
            vec![vec![vec![0]; rows + 2]],
        );
        driver.run(vec![batch("a", 0, 1)], OnError::Continue);
        let (seen, _) = until_finished(&events);
        let [Event::Result(set), Event::Affected(1)] = seen.as_slice() else {
            panic!("the statement after the result was lost");
        };
        assert_eq!((set.rows.len(), set.total), (rows, rows + 2));
    }

    /// The rows of a stream and how it ended.
    fn streamed(rows: &Receiver<Streamed>) -> (Vec<String>, Option<StreamEnd>) {
        let mut seen = Vec::new();
        loop {
            match rows.recv_blocking() {
                Ok(Streamed::Rows(rows)) => {
                    assert!(!rows.is_empty() && rows.len() <= CHUNK_ROWS);
                    seen.extend(rows.into_iter().map(|mut row| row.remove(0).unwrap()));
                }
                Ok(Streamed::End(end)) => return (seen, Some(end)),
                Err(_) => return (seen, None),
            }
        }
    }

    #[test]
    fn a_stream_gives_every_row_past_what_a_result_keeps() {
        let many = gentle_core::sql::results::MAX_ROWS + 2;
        let rows = (0..many as i32).map(|row| vec![row]).collect();
        let (driver, events) = server(
            vec![
                col_metadata(int_columns(1)),
                done_select_no_more(),
                col_metadata(int_columns(1)),
                done_select_no_more(),
            ],
            vec![rows, vec![vec![7]]],
        );
        let rows = driver.stream("...".into());
        // It waits for whoever takes them, and doesn't read on.
        std::thread::sleep(Duration::from_millis(50));
        assert!(rows.len() <= CHUNKS);
        let (seen, end) = streamed(&rows);
        assert_eq!(end, Some(StreamEnd::Whole(many as u64)));
        assert!(
            (seen.iter().enumerate()).all(|(at, row)| *row == at.to_string()) && seen.len() == many
        );
        // The connection goes on.
        let next = driver.query("...".into()).recv_blocking().unwrap();
        assert_eq!(next, Ok(set(&[7])));
        assert!(events.is_empty());
    }

    #[test]
    fn a_stream_cut_by_an_error_or_a_loss_says_that_it_is_not_whole() {
        let (driver, events) = server(
            vec![
                col_metadata(int_columns(1)),
                sql_error(3961, 16, "Snapshot isolation transaction failed."),
                done_no_more(),
                sql_error(208, 16, "Invalid object name 'a'."),
                done_no_more(),
                col_metadata(int_columns(1)),
            ],
            vec![vec![vec![1]], vec![vec![2]]],
        );
        let (seen, end) = streamed(&driver.stream("...".into()));
        assert_eq!(seen, ["1"]);
        assert!(matches!(end, Some(StreamEnd::Failed(message)) if message.number == 3961));
        let (seen, end) = streamed(&driver.stream("...".into()));
        assert!(seen.is_empty());
        assert!(matches!(end, Some(StreamEnd::Failed(message)) if message.number == 208));
        let (seen, end) = streamed(&driver.stream("...".into()));
        assert_eq!(seen, ["2"]);
        assert!(matches!(end, Some(StreamEnd::Lost(_))), "{end:?}");
        assert!(matches!(events.recv_blocking(), Ok(Event::Lost(_))));
    }

    #[test]
    fn a_stream_stops_when_cancelled_or_when_nobody_takes_it() {
        let many = CHUNK_ROWS * (CHUNKS + 20);
        for dropped in [false, true] {
            let (driver, events) = server(
                vec![col_metadata(int_columns(1)), done_select_no_more()],
                vec![vec![vec![0]; many]],
            );
            let rows = driver.stream("...".into());
            let Ok(Streamed::Rows(_)) = rows.recv_blocking() else {
                panic!("no rows");
            };
            if dropped {
                drop(rows);
            } else {
                driver.cancel();
                let (seen, end) = streamed(&rows);
                assert!(seen.len() < many - CHUNK_ROWS);
                assert_eq!(end, Some(StreamEnd::Cancelled));
            }
            // The thread isn't left waiting: it ends with its driver.
            drop(driver);
            while events.recv_blocking().is_ok() {}
        }
    }

    #[test]
    fn a_query_answers_its_first_result_or_its_error() {
        let (driver, events) = server(
            vec![
                col_metadata(int_columns(1)),
                done_more_select_with_count(1),
                col_metadata(int_columns(1)),
                done_select_no_more(),
                sql_error(208, 16, "Invalid object name 'a'."),
                done_no_more(),
                done_no_more(),
            ],
            vec![vec![vec![1]], vec![vec![2]]],
        );
        let ask = || driver.query("...".into()).recv_blocking().unwrap();
        assert_eq!(ask(), Ok(set(&[1])));
        assert_eq!(ask().unwrap_err().number, 208);
        assert_eq!(ask(), Ok(ResultSet::default()));
        assert!(events.is_empty());
    }

    #[test]
    fn a_line_is_the_scripts_unless_it_is_a_procedures() {
        let at = |procedure: &str, line| {
            let from = SqlInfoMessage {
                proc_name: Some(procedure.into()),
                line_number: Some(line),
                ..Default::default()
            };
            let message = message(from, true, 10);
            (message.procedure, message.line)
        };
        assert_eq!(at("", 1), (None, Some(10)));
        assert_eq!(at("", 3), (None, Some(12)));
        assert_eq!(at("", 0), (None, None));
        assert_eq!(at("dbo.p", 3), (Some("dbo.p".into()), None));
    }

    #[test]
    fn problems_are_told_apart() {
        let server = |number, text: &str| {
            Error::from_sql_error(SqlErrorInfo {
                number,
                message: text.into(),
                ..Default::default()
            })
        };
        let io = |kind| Error::Io(std::io::Error::from(kind));
        for (error, kind) in [
            (
                server(18456, "Login failed for user 'x'."),
                ProblemKind::Login,
            ),
            (
                server(4060, "Cannot open database \"x\"."),
                ProblemKind::Login,
            ),
            (
                server(40613, "Not currently available."),
                ProblemKind::Other,
            ),
            (Error::CertificateExpired, ProblemKind::Certificate),
            (
                Error::TlsHandshakeError {
                    source: "self-signed".into(),
                    expected_host: "db".into(),
                },
                ProblemKind::Certificate,
            ),
            (
                io(std::io::ErrorKind::ConnectionRefused),
                ProblemKind::Unreachable,
            ),
            (io(std::io::ErrorKind::TimedOut), ProblemKind::Timeout),
            (
                Error::TimeoutError(TimeoutErrorType::String("slow".into())),
                ProblemKind::Timeout,
            ),
            (
                Error::ConnectionError("no such instance".into()),
                ProblemKind::Unreachable,
            ),
            (
                Error::Security(SecurityError::NoCredentials),
                ProblemKind::Kerberos,
            ),
            (Error::ProtocolError("odd".into()), ProblemKind::Other),
            (Error::UsageError("odd".into()), ProblemKind::Other),
        ] {
            assert_eq!(problem(&error).kind, kind, "{error}");
        }
        assert_eq!(
            problem(&server(18456, "Login failed for user 'x'.")).detail,
            "Login failed for user 'x'."
        );
    }

    fn unanswered(server: String) -> (Driver, Receiver<Event>) {
        let connection = Connection {
            id: "1".into(),
            name: String::new(),
            server,
            auth: Auth::Sql { user: "sa".into() },
            database: String::new(),
            encryption: Encryption::Mandatory,
            trust_certificate: false,
            production: false,
            environment: None,
            color: None,
            memory_project: None,
        };
        Driver::connect(connection, "s3cret-word".into())
    }

    #[test]
    fn a_closed_port_is_refused_without_naming_the_password() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let (_driver, events) = unanswered(format!("127.0.0.1,{port}"));
        let event = events.recv_blocking().unwrap();
        assert!(!format!("{event:?}").contains("s3cret-word"));
        assert!(
            matches!(&event, Event::Refused(problem) if problem.kind == ProblemKind::Unreachable),
            "{event:?}"
        );
        assert!(events.recv_blocking().is_err());
    }

    #[test]
    fn dropping_the_driver_stops_connecting() {
        // Accepts and never answers.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (driver, events) = unanswered(format!("127.0.0.1,{port}"));
        let _client = listener.accept().unwrap();
        let started = Instant::now();
        drop(driver);
        assert!(matches!(events.recv_blocking(), Ok(Event::Refused(_))));
        assert!(events.recv_blocking().is_err());
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_panic_in_the_driver_is_told_and_closes_the_channel() {
        let (_driver, events) = Driver::start(|_, _, _| async { panic!("bad encoding") });
        assert!(matches!(events.recv_blocking(), Ok(Event::Lost(_))));
        assert!(events.recv_blocking().is_err());
    }

    fn var(name: &str) -> String {
        std::env::var(name).expect(name)
    }

    /// A connection to the environment's server, on `database`.
    fn real(database: &str) -> (Driver, Receiver<Event>, Session) {
        let connection = Connection {
            id: "1".into(),
            name: String::new(),
            server: var("OSDY_SQL_SERVER"),
            auth: Auth::Sql {
                user: var("OSDY_SQL_USER"),
            },
            database: database.into(),
            encryption: Encryption::Mandatory,
            trust_certificate: true,
            production: false,
            environment: None,
            color: None,
            memory_project: None,
        };
        let (driver, events) = Driver::connect(connection, var("OSDY_SQL_PASSWORD"));
        let Event::Connected(session) = events.recv_blocking().unwrap() else {
            panic!("could not connect");
        };
        (driver, events, session)
    }

    /// Everything the scripted server can't show. It only touches `tempdb`:
    /// `OSDY_SQL_SERVER=… OSDY_SQL_USER=… OSDY_SQL_PASSWORD=… cargo test -p
    /// gentle-shell-gpui real_server -- --ignored`.
    #[test]
    #[ignore = "needs a SQL Server"]
    fn real_server() {
        let (driver, events, session) = real("tempdb");
        assert_eq!(session.database, "tempdb");
        assert!(
            session.encrypted
                && session.id > 0
                && !session.version.is_empty()
                && !session.login.is_empty()
        );

        let run = |script: &str| {
            driver.run(split(script), OnError::Continue);
            until_finished(&events)
        };
        let results = |seen: &[Event]| -> Vec<ResultSet> {
            let sets = seen.iter().filter_map(|event| match event {
                Event::Result(set) => Some(set.clone()),
                _ => None,
            });
            sets.collect()
        };

        let (seen, finished) = run("PRINT 'hello'\nSELECT 1 AS a; SELECT 2 AS b, NULL AS c");
        assert!(!finished.failed);
        assert!(matches!(&seen[0], Event::Message(m) if m.text == "hello" && !m.error));
        let sets = results(&seen);
        assert_eq!(sets.len(), 2);
        assert_eq!(sets[1].columns, ["b", "c"]);
        assert_eq!(sets[1].rows, [[Some("2".to_owned()), None]]);

        let (seen, finished) = run("CREATE TABLE #t (i int PRIMARY KEY)\n\
             INSERT #t VALUES (1), (2)\nGO\n\n\
             INSERT #t VALUES (1)\nSELECT COUNT(*) FROM #t\nGO\nSELECT 3");
        assert!(finished.failed);
        assert!(seen.contains(&Event::Affected(2)));
        let error = seen.iter().find_map(|event| match event {
            Event::Message(message) if message.error => Some(message),
            _ => None,
        });
        assert_eq!(error.map(|e| (e.number, e.line)), Some((2627, Some(4))));
        assert_eq!(results(&seen).len(), 2);

        let started = Instant::now();
        driver.run(
            split("WAITFOR DELAY '00:01:00'\nGO\nSELECT 1"),
            OnError::Continue,
        );
        std::thread::sleep(Duration::from_secs(1));
        driver.cancel();
        let (seen, finished) = until_finished(&events);
        assert!(finished.cancelled && results(&seen).is_empty());
        assert!(started.elapsed() < Duration::from_secs(20));
        // The same connection: its temporary table is still there.
        let set = driver.query("SELECT COUNT(*) FROM #t".into());
        assert_eq!(
            set.recv_blocking().unwrap().unwrap().rows,
            [[Some("2".to_owned())]]
        );

        for (sql, expected) in [
            ("CAST(1 AS bit)", "1"),
            ("CAST(255 AS tinyint)", "255"),
            ("CAST(-5 AS smallint)", "-5"),
            ("CAST(-5 AS int)", "-5"),
            ("CAST(9223372036854775807 AS bigint)", "9223372036854775807"),
            ("CAST(0.1 AS real)", "0.1"),
            ("CAST(1E300 AS float)", "1E+300"),
            ("CAST(-12.50 AS decimal(10, 2))", "-12.50"),
            ("CAST(-0.5 AS money)", "-0.5000"),
            (
                "CAST(922337203685477.5807 AS money)",
                "922337203685477.5807",
            ),
            ("CAST(12.3 AS smallmoney)", "12.3000"),
            ("CAST('2024-01-31' AS date)", "2024-01-31"),
            ("CAST('10:20:30.12' AS time(3))", "10:20:30.120"),
            (
                "CAST('2024-01-31T10:20:30.123' AS datetime)",
                "2024-01-31 10:20:30.123",
            ),
            (
                "CAST('2024-01-31T10:20:00' AS smalldatetime)",
                "2024-01-31 10:20:00",
            ),
            (
                "CAST('2024-01-31T10:20:30.5' AS datetime2(1))",
                "2024-01-31 10:20:30.5",
            ),
            (
                "CAST('2024-02-01T01:30:00+02:00' AS datetimeoffset(0))",
                "2024-02-01 01:30:00 +02:00",
            ),
            (
                "CAST('6F9619FF-8B86-D011-B42D-00C04FC964FF' AS uniqueidentifier)",
                "6F9619FF-8B86-D011-B42D-00C04FC964FF",
            ),
            ("0x00AB1F", "0x00AB1F"),
            ("CAST('abc' AS varchar(10))", "abc"),
            ("REPLICATE(CAST(N'ñ' AS nvarchar(max)), 3)", "ñññ"),
            ("CAST('<a>1</a>' AS xml)", "<a>1</a>"),
            ("CAST(CAST(7 AS int) AS sql_variant)", "7"),
        ] {
            let answer = driver.query(format!("SELECT {sql}")).recv_blocking();
            let set = answer.unwrap().unwrap_or_else(|e| panic!("{sql}: {e:?}"));
            assert_eq!(set.rows[0][0].as_deref(), Some(expected), "{sql}");
        }

        // The driver gives up past 10,000 statements that answer nothing
        // (`ProblemKind::SilentLoop`): told, and the connection ends.
        let (_, finished) = run("SET NOCOUNT ON\nDECLARE @i int = 0\n\
             WHILE @i < 20000 SET @i += 1");
        assert!(finished.failed && finished.lost);
        let Ok(Event::Lost(problem)) = events.recv_blocking() else {
            panic!("it says why it closed");
        };
        assert_eq!(problem.kind, ProblemKind::SilentLoop);
    }

    /// Execution plans, which the scripted server can't make. It only touches
    /// `tempdb`, where its own two tables are dropped at the end:
    /// `OSDY_SQL_SERVER=… OSDY_SQL_USER=… OSDY_SQL_PASSWORD=… cargo test -p
    /// gentle-shell-gpui real_plan -- --ignored`.
    #[test]
    #[ignore = "needs a SQL Server"]
    fn real_plan() {
        let (driver, events, _) = real("tempdb");
        let plan = |script: &str, plans| {
            driver.run_with_plans(split(script), plans);
            let (seen, finished) = until_finished(&events);
            let documents = seen.iter().filter_map(|event| match event {
                Event::Plan(text) => Some(text.as_str()),
                _ => None,
            });
            let documents: Vec<_> = documents.collect();
            let plan = Plan::parse(&documents).unwrap();
            (plan, seen, finished)
        };
        let run = |script: &str| {
            driver.run(split(script), OnError::Continue);
            until_finished(&events)
        };
        let rows = || ask(&driver, "SELECT COUNT(*), SUM(n) FROM #osdy_plan".into());
        // A session that plans gives a plan, and one that measures gives two.
        let is_clean = || {
            let (seen, finished) = run("SELECT COUNT(*) FROM #osdy_plan");
            assert!(!finished.failed && !finished.lost);
            let sets = seen.iter().filter(|e| matches!(e, Event::Result(_)));
            assert_eq!(sets.count(), 1, "{seen:?}");
        };
        let (seen, finished) = run("CREATE TABLE #osdy_plan (id int PRIMARY KEY, n int);
INSERT #osdy_plan SELECT TOP (1000) ROW_NUMBER() OVER (ORDER BY (SELECT 1)), 1 FROM sys.all_columns;");
        assert!(!finished.failed, "{:?}", errors(&seen));
        let before = rows();
        assert_eq!(before, [["1000", "1000"]]);

        // Every way out of it that a script has, and one it could take for it.
        let changes = "UPDATE #osdy_plan SET n = 2 WHERE n = 1;
GO
SET SHOWPLAN_XML OFF
GO
DELETE #osdy_plan;
GO 3
USE master
GO
EXEC ('SET SHOWPLAN_XML OFF');
EXEC ('TRUNCATE TABLE #osdy_plan');
GO
SELECT * INTO ##osdy_plan_made FROM #osdy_plan;";
        let (estimated, seen, finished) = plan(changes, Plans::Estimated);
        assert!(!finished.failed, "{:?}", errors(&seen));
        assert_eq!(finished.database, "tempdb");
        assert!(!estimated.actual() && estimated.statements.len() >= 3);
        assert!(estimated.statements[0].title().starts_with("UPDATE"));
        assert_eq!(rows(), before, "it ran");
        let made = ask(
            &driver,
            "SELECT OBJECT_ID(N'tempdb..##osdy_plan_made')".into(),
        );
        assert_eq!(made, [[""]], "it ran");
        is_clean();

        // A session that would take the switch and do nothing with it: the
        // first batch would wake it up and run. It is refused, and goes on with
        // its transaction.
        for asleep in ["NOEXEC", "PARSEONLY"] {
            assert!(run("BEGIN TRAN").1.open_transaction);
            run(&format!("SET {asleep} ON"));
            let waking = format!("SET {asleep} OFF; DELETE #osdy_plan;");
            driver.run_with_plans(split(&waking), Plans::Estimated);
            let (seen, finished) = until_finished(&events);
            assert!(
                matches!(&seen[..], [Event::NoPlans(_)]),
                "{asleep}: {seen:?}"
            );
            assert!(finished.failed && !finished.lost && finished.open_transaction);
            run(&format!("SET {asleep} OFF"));
            assert_eq!(rows(), before, "{asleep}: it ran");
            assert!(!run("ROLLBACK").1.open_transaction);
        }
        // What is called as a plan is, and isn't one.
        let named = format!("SELECT 'one' AS [{SHOWPLAN}]");
        driver.run_with_plans(split(&named), Plans::Actual);
        let (seen, _) = until_finished(&events);
        let sets = seen.iter().filter(|e| matches!(e, Event::Result(_)));
        assert_eq!(sets.count(), 1, "{seen:?}");
        // What the app asks opens no transaction.
        run("SET IMPLICIT_TRANSACTIONS ON");
        let script = "PRINT 'one';
SELECT n, COUNT(*) AS many FROM #osdy_plan GROUP BY n;
UPDATE #osdy_plan SET n = 3 WHERE id <= 10;";
        driver.run_with_plans(split("SELECT 1 AS one"), Plans::Estimated);
        assert!(!until_finished(&events).1.open_transaction);
        run("SET IMPLICIT_TRANSACTIONS OFF");
        driver.run_with_plans(split(script), Plans::Actual);
        let (mut seen, finished) = until_finished(&events);
        assert!(!finished.failed, "{:?}", errors(&seen));
        let documents = seen.extract_if(.., |event| matches!(event, Event::Plan(_)));
        let documents: Vec<_> = documents
            .filter_map(|event| match event {
                Event::Plan(text) => Some(text),
                _ => None,
            })
            .collect();
        let actual = Plan::parse(&documents).unwrap();
        assert!(actual.actual() && actual.statements.len() == 2);
        assert_eq!(actual.lines(script)[0], Some(2..=2));
        assert!(!actual.statements[1].operators.is_empty());
        run("UPDATE #osdy_plan SET n = 1");
        // The same as without the plans.
        assert_eq!(seen, run(script).0);

        // Stopped halfway, it is a session like any other.
        driver.run_with_plans(split("WAITFOR DELAY '00:01:00'"), Plans::Actual);
        std::thread::sleep(Duration::from_secs(1));
        driver.cancel();
        assert!(until_finished(&events).1.cancelled);
        let (seen, finished) = run("SELECT COUNT(*) FROM #osdy_plan; DROP TABLE #osdy_plan;");
        let sets = seen.iter().filter(|e| matches!(e, Event::Result(_)));
        assert!(!finished.failed && sets.count() == 1);
    }

    /// A database on a real server that may be detached, and how to have it
    /// back.
    struct Disposable {
        name: String,
        snapshot: String,
        /// `CREATE DATABASE … FOR ATTACH`, with the files it had.
        attach: String,
        /// `CREATE DATABASE … AS SNAPSHOT OF`.
        take_snapshot: String,
    }

    impl Disposable {
        /// Refuses one that isn't as this test leaves it, or has a snapshot.
        fn read(name: String) -> Self {
            let (driver, _events, _) = real("master");
            let text = literal(&name);
            let files = ask(
                &driver,
                format!(
                    "SELECT f.physical_name, f.name, f.type_desc FROM sys.master_files AS f
WHERE f.database_id = DB_ID({text}) ORDER BY f.file_id;"
                ),
            );
            assert!(!files.is_empty(), "its files can't be seen");
            let snapshot = format!("{name}_osdy_snapshot");
            let snapshots = ask(
                &driver,
                format!(
                    "SELECT name FROM sys.databases
WHERE source_database_id = DB_ID({text}) OR name = {};",
                    literal(&snapshot)
                ),
            );
            assert!(snapshots.is_empty(), "it already has a snapshot");
            assert_eq!(state(&driver, &name), OPEN, "it isn't open to everyone");
            let (mut all, mut data) = (Vec::new(), Vec::new());
            for file in &files {
                let [path, logical, kind] = &file[..] else {
                    panic!("three columns");
                };
                all.push(format!("(FILENAME = {})", literal(path)));
                if kind == "ROWS" {
                    let sparse = literal(&format!("{path}.osdy_snapshot"));
                    data.push(format!("(NAME = {}, FILENAME = {sparse})", ident(logical)));
                }
            }
            let of = ident(&name);
            Self {
                attach: format!("CREATE DATABASE {of} ON {} FOR ATTACH;", all.join(", ")),
                take_snapshot: format!(
                    "CREATE DATABASE {} ON {} AS SNAPSHOT OF {of};",
                    ident(&snapshot),
                    data.join(", ")
                ),
                snapshot,
                name,
            }
        }

        /// Do `steps` with it, and have it back however they end.
        fn lend(&self, steps: impl FnOnce()) {
            // Needed if this process is killed.
            eprintln!("{}", self.attach);
            let steps = catch_unwind(AssertUnwindSafe(steps));
            let left = catch_unwind(AssertUnwindSafe(|| self.give_back()));
            if let Err(failed) = steps {
                if !matches!(&left, Ok(state) if *state == OPEN) {
                    eprintln!("and it wasn't left as it was: {left:?}");
                }
                resume_unwind(failed);
            }
            assert_eq!(left.unwrap(), OPEN, "it wasn't left as it was");
        }

        /// Whatever happened: attached, without the snapshot, online and open
        /// to everyone. On a connection of its own.
        fn give_back(&self) -> [String; 2] {
            let (driver, events, _) = real("master");
            let (name, text) = (ident(&self.name), literal(&self.name));
            let script = format!(
                "IF DB_ID({text}) IS NULL
    {}
GO
IF DB_ID({}) IS NOT NULL
    DROP DATABASE {};
GO
IF EXISTS (SELECT 1 FROM sys.databases WHERE name = {text} AND state_desc = N'OFFLINE')
    ALTER DATABASE {name} SET ONLINE;
GO
IF EXISTS (SELECT 1 FROM sys.databases WHERE name = {text} AND user_access_desc <> N'MULTI_USER')
    ALTER DATABASE {name} SET MULTI_USER;",
                self.attach,
                literal(&self.snapshot),
                ident(&self.snapshot)
            );
            driver.run(split(&script), OnError::Continue);
            let (seen, _) = until_finished(&events);
            assert!(errors(&seen).is_empty(), "{:?}", errors(&seen));
            assert!(state(&driver, &self.snapshot)[0].is_empty());
            state(&driver, &self.name)
        }
    }

    const OPEN: [&str; 2] = ["ONLINE", "MULTI_USER"];

    fn ask(driver: &Driver, sql: String) -> Vec<Vec<String>> {
        let set = driver.query(sql).recv_blocking().unwrap().unwrap();
        let rows = set.rows.into_iter();
        rows.map(|row| row.into_iter().map(Option::unwrap_or_default).collect())
            .collect()
    }

    /// Its state and who may enter; both empty if it isn't there.
    fn state(driver: &Driver, name: &str) -> [String; 2] {
        let sql = format!(
            "SELECT state_desc, user_access_desc FROM sys.databases WHERE name = {};",
            literal(name)
        );
        let row = ask(driver, sql).pop().unwrap_or_default();
        row.try_into().unwrap_or_default()
    }

    fn errors(seen: &[Event]) -> Vec<(u32, &str)> {
        let errors = seen.iter().filter_map(|event| match event {
            Event::Message(message) if message.error => {
                Some((message.number, message.text.as_str()))
            }
            _ => None,
        });
        errors.collect()
    }

    /// The scripts of Detach. It detaches and attaches again the database named
    /// by `OSDY_SQL_DISPOSABLE`, and cuts off whoever is in it; its owner is
    /// then this login. Without that variable it refuses to run:
    /// `OSDY_SQL_SERVER=… OSDY_SQL_USER=… OSDY_SQL_PASSWORD=…
    /// OSDY_SQL_DISPOSABLE=… cargo test -p gentle-shell-gpui real_detach --
    /// --ignored --nocapture`, which shows how to attach it by hand.
    #[test]
    #[ignore = "needs a SQL Server with a database to detach"]
    fn real_detach() {
        let name = var("OSDY_SQL_DISPOSABLE");
        let detach = |offline, close_connections| {
            let detach = Detach {
                database: name.clone(),
                offline,
                close_connections,
                delete: None,
            };
            // Refuses a system database, before anything is sent.
            detach.script().unwrap()
        };
        let (free, closing, offline) = (
            detach(false, false),
            detach(false, true),
            detach(true, false),
        );
        let disposable = Disposable::read(name.clone());
        disposable.lend(|| {
            let (driver, events, _) = real("master");
            // As the forms run them.
            let run = |script: &str| {
                driver.run(split(script), OnError::Stop);
                until_finished(&events)
            };
            let done = |step: &str, script: &str| {
                let (seen, finished) = run(script);
                assert!(!finished.failed, "{step}: {:?}", errors(&seen));
            };
            let detached = |step: &str, script: &str| {
                done(step, script);
                assert_eq!(state(&driver, &name), ["", ""], "{step}");
                done("attaching it back", &disposable.attach);
                assert_eq!(state(&driver, &name), OPEN, "{step}");
            };

            detached("free", &free);

            let in_use = real(&name);
            assert_eq!(in_use.2.database, name);
            detached("in use, closing", &closing);
            drop(in_use);

            done("taking the snapshot", &disposable.take_snapshot);
            let (seen, finished) = run(&closing);
            assert!(finished.failed, "it was detached with a snapshot");
            let told = errors(&seen);
            assert!(told.iter().any(|(number, _)| *number == 3709), "{told:?}");
            assert_eq!(state(&driver, &name), OPEN, "after failing");
            let drop_snapshot = format!("DROP DATABASE {};", ident(&disposable.snapshot));
            done("dropping the snapshot", &drop_snapshot);

            let take_offline = SetState {
                database: name.clone(),
                offline: true,
                close_connections: true,
            };
            done("taking it offline", &take_offline.script().unwrap());
            assert_eq!(state(&driver, &name)[0], "OFFLINE");
            detached("offline", &offline);
        });
    }

    /// It makes a database of its own, `osdy_e_delete`, and deletes it with its
    /// files: `… cargo test -p gentle-shell-gpui real_delete -- --ignored`.
    #[test]
    #[ignore = "needs a SQL Server to make a database in"]
    fn real_delete() {
        const NAME: &str = "osdy_e_delete";
        let (driver, events, _) = real("master");
        let run = |script: &str| {
            driver.run(split(script), OnError::Stop);
            let (seen, finished) = until_finished(&events);
            let told = errors(&seen).into_iter();
            let told = told.map(|(number, text)| (number, text.to_owned()));
            (finished.failed, told.collect::<Vec<_>>())
        };
        // Fails if there is one already, which isn't this test's.
        let made = run(&format!("CREATE DATABASE {NAME};"));
        assert!(!made.0, "{made:?}");
        let files = ask(
            &driver,
            format!(
                "SELECT physical_name FROM sys.master_files WHERE database_id = DB_ID(N'{NAME}');"
            ),
        );
        assert_eq!(files.len(), 2);
        let seen = driver.query(scripts::seen_query(NAME)).recv_blocking();
        let seen = scripts::parse_seen(&seen.unwrap().unwrap()).unwrap();
        let of = |seen: &scripts::Seen, close_connections| {
            let delete = Detach {
                database: NAME.into(),
                offline: false,
                close_connections,
                delete: Some(seen.clone()),
            };
            delete.script().unwrap()
        };
        let delete = |close_connections| of(&seen, close_connections);
        let on_disk = || {
            let there = files.iter().map(|file| {
                let path = literal(&file[0]);
                let sql = format!(
                    "DECLARE @there int; EXEC master.dbo.xp_fileexist {path}, @there OUTPUT; SELECT @there;"
                );
                ask(&driver, sql)[0][0] == "1"
            });
            there.collect::<Vec<_>>()
        };
        let checked = catch_unwind(AssertUnwindSafe(|| {
            assert_eq!(on_disk(), [true, true]);

            // Another one that took its name isn't it.
            for other in [
                scripts::Seen {
                    id: seen.id + 1,
                    ..seen.clone()
                },
                scripts::Seen {
                    created: "2001-01-01T00:00:00".into(),
                    ..seen.clone()
                },
            ] {
                let (failed, told) = run(&of(&other, true));
                assert!(
                    failed && told.iter().any(|(number, _)| *number == 50000),
                    "{told:?}"
                );
                assert_eq!(state(&driver, NAME), OPEN);
            }

            let in_use = real(NAME);
            let (failed, told) = run(&delete(false));
            assert!(
                failed && told.iter().any(|(number, _)| *number == 3702),
                "{told:?}"
            );
            assert_eq!(state(&driver, NAME), OPEN);

            let take_offline = SetState {
                database: NAME.into(),
                offline: true,
                close_connections: true,
            };
            assert!(!run(&take_offline.script().unwrap()).0);
            let (failed, told) = run(&delete(true));
            assert!(
                failed && told.iter().any(|(number, _)| *number == 50000),
                "{told:?}"
            );
            assert_eq!(state(&driver, NAME)[0], "OFFLINE");
            assert_eq!(on_disk(), [true, true]);
            assert!(!run(&format!("ALTER DATABASE {NAME} SET ONLINE;")).0);
            drop(in_use);

            let _in_use = real(NAME);
            let (failed, told) = run(&delete(true));
            assert!(!failed, "{told:?}");
            assert_eq!(state(&driver, NAME), ["", ""]);
            assert_eq!(on_disk(), [false, false], "its files");
        }));
        if let Err(failed) = checked {
            run(&format!(
                "IF DATABASEPROPERTYEX(N'{NAME}', N'Status') = N'OFFLINE' ALTER DATABASE {NAME} SET ONLINE;
IF DB_ID(N'{NAME}') IS NOT NULL ALTER DATABASE {NAME} SET SINGLE_USER WITH ROLLBACK IMMEDIATE;
IF DB_ID(N'{NAME}') IS NOT NULL DROP DATABASE {NAME};"
            ));
            resume_unwind(failed);
        }
    }

    /// How the files of a database were, and its recovery model.
    struct Measures {
        name: String,
        recovery: String,
        /// Its logical name, whether it is a log, and its 8 KB pages.
        files: Vec<(String, bool, u64)>,
    }

    /// The table that makes the files of a database grow.
    const FILLER: &str = "dbo.osdy_shrink_test";

    impl Measures {
        fn read(driver: &Driver, name: &str) -> Self {
            let text = literal(name);
            let recovery = format!(
                "SELECT recovery_model_desc FROM sys.databases WHERE database_id = DB_ID({text});"
            );
            let files = format!(
                "SELECT name, type, size FROM {}.sys.database_files WHERE type IN (0, 1) ORDER BY file_id;",
                ident(name)
            );
            let files = ask(driver, files).into_iter().map(|row| {
                let size = row[2].parse().unwrap();
                (row[0].clone(), row[1] == "1", size)
            });
            Self {
                files: files.collect(),
                recovery: ask(driver, recovery)[0][0].clone(),
                name: name.to_owned(),
            }
        }

        /// Whatever happened: without the table, and with the sizes and the
        /// recovery model it had. On a connection of its own.
        fn give_back(&self) {
            let (driver, events, _) = real("master");
            let run = |script: String| {
                driver.run(split(&script), OnError::Stop);
                let (seen, finished) = until_finished(&events);
                assert!(!finished.failed, "{script}: {:?}", errors(&seen));
            };
            let of = ident(&self.name);
            run(format!(
                "USE {of}
GO
IF OBJECT_ID({}) IS NOT NULL
    DROP TABLE {FILLER};
ALTER DATABASE {of} SET RECOVERY SIMPLE;",
                literal(FILLER)
            ));
            // Its pages are let go a moment after the table, and a log in
            // more than one try.
            for _ in 0..10 {
                let now = Self::read(&driver, &self.name);
                let larger = now.files.iter().zip(&self.files);
                let larger: Vec<_> = larger.filter(|(now, was)| now.2 > was.2).collect();
                if larger.is_empty() {
                    break;
                }
                for (_, (name, is_log, pages)) in larger {
                    // A log is only cut between its parts: less, and then grown.
                    let to = if *is_log { 1 } else { pages / 128 };
                    let name = literal(name);
                    run(format!(
                        "USE {of}\nGO\nCHECKPOINT;\nDBCC SHRINKFILE ({name}, {to});"
                    ));
                }
                std::thread::sleep(Duration::from_secs(1));
            }
            let now = Self::read(&driver, &self.name);
            for (now, (name, _, pages)) in now.files.iter().zip(&self.files) {
                if now.2 < *pages {
                    let (name, size) = (ident(name), pages * 8);
                    run(format!(
                        "ALTER DATABASE {of} MODIFY FILE (NAME = {name}, SIZE = {size} KB);"
                    ));
                }
            }
            run(format!(
                "ALTER DATABASE {of} SET RECOVERY {};",
                self.recovery
            ));
            let now = Self::read(&driver, &self.name);
            assert_eq!(
                (now.files, now.recovery),
                (self.files.clone(), self.recovery.clone())
            );
        }
    }

    /// The scripts of Shrink, and what its forms ask. It makes the files of the
    /// database named by `OSDY_SQL_DISPOSABLE` grow some 90 MB each with a table
    /// of its own, shrinks them, and leaves them with the sizes and the recovery
    /// model they had; under `FULL`, the chain of its log's backups ends. It
    /// needs the same as `real_detach`: `… cargo test -p gentle-shell-gpui
    /// real_shrink -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs a SQL Server with a database to shrink"]
    fn real_shrink() {
        let name = var("OSDY_SQL_DISPOSABLE");
        let to_simple = Shrink {
            database: name.clone(),
            to_simple: true,
            ..Shrink::default()
        };
        // Refuses a system database, before anything is sent.
        let to_simple = to_simple.script().unwrap();
        let disposable = Disposable::read(name.clone());
        disposable.lend(|| {
            let (driver, events, _) = real("master");
            let was = Measures::read(&driver, &name);
            // Needed if this process is killed.
            eprintln!("it was {} with {:?} (8 KB pages)", was.recovery, was.files);
            let steps = catch_unwind(AssertUnwindSafe(|| {
                shrink_steps(&driver, &events, &name, &to_simple);
            }));
            drop(driver);
            let left = catch_unwind(AssertUnwindSafe(|| was.give_back()));
            if let Err(failed) = steps {
                if left.is_err() {
                    eprintln!("and its sizes weren't left as they were");
                }
                resume_unwind(failed);
            }
            if let Err(failed) = left {
                resume_unwind(failed);
            }
        });
    }

    fn shrink_steps(driver: &Driver, events: &Receiver<Event>, name: &str, to_simple: &str) {
        let query = |sql: String| driver.query(sql).recv_blocking().unwrap().unwrap();
        let run = |script: &str| {
            driver.run(split(script), OnError::Stop);
            let (seen, finished) = until_finished(events);
            assert!(!finished.failed, "{script}: {:?}", errors(&seen));
        };
        let files = |kind: FileKind| -> Vec<File> {
            let Part::Known(space) = parse_space(&query(space_query(name))) else {
                panic!("its sizes can't be read");
            };
            let files = space.files.into_iter();
            files.filter(|file| file.kind == kind).collect()
        };
        let size = |files: &[File]| files.iter().map(|file| file.size).sum::<u64>();
        let shrunk = |files: &[File], to: &dyn Fn(u64) -> To| Shrink {
            database: name.to_owned(),
            is_simple: true,
            files: (files.iter())
                .map(|file| FileShrink {
                    name: file.name.clone(),
                    used: file.used.unwrap(),
                    to: to(file.used.unwrap()),
                })
                .collect(),
            ..Shrink::default()
        };

        let needs = parse_needs(&query(needs_query(name))).unwrap();
        assert_eq!(needs.tied(), None, "{needs:?}");
        parse_oldest(&query(oldest_query(name)));

        let of = ident(name);
        let exists = format!("SELECT OBJECT_ID({});", literal(&format!("{of}.{FILLER}")));
        assert_eq!(ask(driver, exists), [[""]], "the table is someone's");
        run(&format!(
            "USE {of}
GO
CREATE TABLE {FILLER} (filler char(8000) NOT NULL);
GO
INSERT {FILLER} (filler)
SELECT TOP (10000) 'x' FROM sys.all_columns AS a CROSS JOIN sys.all_columns AS b;
GO
DROP TABLE {FILLER};
GO
USE [master]"
        ));
        let grown = files(FileKind::Log);
        assert!(size(&grown) > 60 * MB, "the log didn't grow: {grown:?}");

        run(to_simple);
        let facts = parse_facts(&query(facts_query(name))).unwrap();
        assert_eq!(facts.recovery, gentle_core::sql::scripts::Recovery::Simple);

        // The server's list, as read at once and database by database.
        let whole = logs_query();
        let each = whole.replace("THEN 1 ELSE 0 END;", "THEN 0 ELSE 0 END;");
        assert_ne!(whole, each);
        for (sql, complete) in [(whole, true), (each, false)] {
            let logs = parse_logs(&query(format!("USE [master];\n{sql}")));
            let own = logs.found.iter().find(|log| log.database == name).unwrap();
            let about = own.size.abs_diff(size(&grown));
            assert!(about < MB, "{own:?} {grown:?}");
            assert!(own.used < own.size && own.recovery == "SIMPLE", "{own:?}");
            let file = (grown.len() == 1).then(|| grown[0].name.clone());
            assert_eq!(own.file, file);
            assert!(!complete || logs.complete, "it needs VIEW SERVER STATE");
        }

        let asked = shrunk(&files(FileKind::Log), &|used| To::Size(least(used)));
        // Only whole parts go, and the one in use may be the last: what it has
        // to do is give some back, not get to the size.
        for _ in 0..5 {
            run(&shrink::script(std::slice::from_ref(&asked)).unwrap());
            if size(&files(FileKind::Log)) < size(&grown) {
                break;
            }
        }
        let after = files(FileKind::Log);
        eprintln!("log: {} → {} bytes", size(&grown), size(&after));
        assert!(size(&after) < size(&grown), "{after:?}");

        let before = files(FileKind::Data);
        let tail = shrunk(&before, &|_| To::Tail).script().unwrap();
        // The table's pages are let go a moment after it.
        for _ in 0..10 {
            run(&tail);
            if size(&files(FileKind::Data)) < size(&before) {
                break;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        let after = files(FileKind::Data);
        eprintln!("data: {} → {} bytes", size(&before), size(&after));
        assert!(size(&after) < size(&before), "{after:?}");

        let moved = Shrink {
            rebuild: true,
            ..shrunk(&after, &|used| To::Size(least(used)))
        };
        run(&moved.script().unwrap());
    }

    /// A restore that isn't to replace refuses a name that is taken before it
    /// looks at its file, which doesn't exist: nothing changes. `… cargo test -p
    /// gentle-shell-gpui real_restore -- --ignored`, as `real_detach`.
    #[test]
    #[ignore = "needs a SQL Server with a database to restore over"]
    fn real_restore_refuses_a_taken_name() {
        let restore = Restore {
            target: var("OSDY_SQL_DISPOSABLE"),
            path: "osdy-there-is-no-such-backup.bak".into(),
            position: 1,
            ..Restore::default()
        };
        let (driver, events, _) = real("master");
        driver.run(split(&restore.script().unwrap()), OnError::Stop);
        let (seen, finished) = until_finished(&events);
        let numbers: Vec<_> = errors(&seen).iter().map(|(number, _)| *number).collect();
        assert!(finished.failed);
        assert_eq!(numbers, [50000], "{:?}", errors(&seen));
    }

    /// What the form to attach asks and runs, on the same database as
    /// `real_detach` and under its same conditions: `… cargo test -p
    /// gentle-shell-gpui real_attach -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs a SQL Server with a database to detach"]
    fn real_attach() {
        let name = var("OSDY_SQL_DISPOSABLE");
        let detach = Detach {
            database: name.clone(),
            offline: false,
            close_connections: true,
            delete: None,
        };
        // Refuses a system database, before anything is sent.
        let detach = detach.script().unwrap();
        let disposable = Disposable::read(name.clone());
        disposable.lend(|| {
            let (driver, events, _) = real("master");
            let query = |sql: String| driver.query(sql).recv_blocking().unwrap();
            let files = || parse_database_files(&query(database_files_query(&name)).unwrap());
            let run = |script: &str| {
                driver.run(split(script), OnError::Stop);
                until_finished(&events)
            };
            let why = |errors: &[(u32, &str)]| {
                let mut errors = errors.iter();
                errors.find_map(|(number, text)| attach_trouble(*number, text))
            };
            let before = files();
            let primary = before[0].path.clone();
            let paths: Vec<_> = before.iter().map(|file| file.path.clone()).collect();
            let attach = Attach {
                name: name.clone(),
                files: paths.clone(),
                rebuild_log: false,
            };
            let attach = attach.script().unwrap();

            // While it is there.
            let owned = parse_attached_files(&query(attached_files_query()).unwrap());
            assert!(owned.contains(&(name.clone(), primary.clone())));
            let busy = query(primary_files_query(&primary)).unwrap_err();
            let busy = why(&[(busy.number, &busy.text)]);
            assert_eq!(busy, Some(AttachTrouble::InUse));
            let (seen, finished) = run(&attach);
            assert!(finished.failed);
            let told = errors(&seen);
            assert_eq!(why(&told), Some(AttachTrouble::Taken), "{told:?}");

            let (seen, finished) = run(&detach);
            assert!(!finished.failed, "detaching: {:?}", errors(&seen));
            assert_eq!(state(&driver, &name), ["", ""]);

            let found = parse_primary_files(&query(primary_files_query(&primary)).unwrap());
            assert_eq!(found, before);
            let named = parse_primary_name(&query(primary_name_query(&primary)).unwrap());
            assert_eq!((named.name, named.upgrade), (name.clone(), None));
            let exists = |path: &str| parse_file_exists(&query(file_exists_query(path)).unwrap());
            let sysadmin = parse_instance(&query(instance_query()).unwrap()).sysadmin;
            for path in &paths {
                assert!(!sysadmin || exists(path) == Some(true), "{path}");
            }
            let missing = exists(&format!("{primary}.osdy"));
            assert_eq!(missing, sysadmin.then_some(false));
            let way = folder_way(&primary);
            let folder = &way[way.len() - 2].1;
            let listed = parse_folder(folder, &query(folder_query(folder)).unwrap());
            let is_listed = listed.iter().any(|entry| same_path(&entry.path, &primary));
            assert!(is_listed || !sysadmin, "{listed:?}");

            let (seen, finished) = run(&attach);
            assert!(!finished.failed, "attaching: {:?}", errors(&seen));
            assert_eq!(state(&driver, &name), OPEN);
            assert_eq!(files(), before);
        });
    }

    /// A small table that two connections fight for, gone with it.
    struct Fought {
        database: String,
    }

    impl Fought {
        const NAME: &str = "osdy_activity";

        fn run(&self, script: &str) {
            let (driver, events, _) = real(&self.database);
            driver.run(split(script), OnError::Stop);
            let (seen, finished) = until_finished(&events);
            assert!(!finished.failed, "{:?}", errors(&seen));
        }

        /// Fails if there is one already, which isn't this test's.
        fn make(database: &str) -> Self {
            let this = Self {
                database: database.to_owned(),
            };
            let name = Self::NAME;
            let fields = "(id int PRIMARY KEY, n int)";
            let script =
                format!("CREATE TABLE dbo.{name} {fields};\nGO\nINSERT dbo.{name} VALUES (1, 1);");
            let made = std::mem::ManuallyDrop::new(this);
            made.run(&script);
            std::mem::ManuallyDrop::into_inner(made)
        }
    }

    impl Drop for Fought {
        fn drop(&mut self) {
            let drop = format!("DROP TABLE dbo.{};", Self::NAME);
            let dropped = catch_unwind(AssertUnwindSafe(|| self.run(&drop)));
            if dropped.is_err() {
                eprintln!("and its table is still there: {drop}");
            }
        }
    }

    /// What a database's page and the server's activity ask, on the database
    /// named by `OSDY_SQL_DISPOSABLE` and under the conditions of
    /// `real_detach`. Two connections of its own block each other in a table it
    /// makes there, and the script of the app cuts one of them and nobody else;
    /// then the database is offline for a moment. Its login has to see
    /// everyone's sessions: `… cargo test -p gentle-shell-gpui real_pages --
    /// --ignored --nocapture`.
    #[test]
    #[ignore = "needs a SQL Server with a database to take offline"]
    fn real_pages() {
        let name = var("OSDY_SQL_DISPOSABLE");
        let set_state = |offline| {
            let state = SetState {
                database: name.clone(),
                offline,
                close_connections: offline,
            };
            // Refuses a system database, before anything is sent.
            state.script().unwrap()
        };
        let (take_offline, bring_online) = (set_state(true), set_state(false));
        let disposable = Disposable::read(name.clone());
        disposable.lend(|| {
            let (driver, events, _) = real("master");
            let query = |sql: String| driver.query(sql).recv_blocking().unwrap().unwrap();
            let facts = || {
                let facts = properties::parse_facts(&query(properties::facts_query(&name)));
                facts.expect("its facts")
            };
            let space = || match properties::parse_space(&query(properties::space_query(&name))) {
                Part::Known(space) => space,
                other => panic!("{other:?}"),
            };
            let tables = || properties::parse_tables(&query(properties::tables_query(&name)));
            let backups = || properties::parse_backups(&query(properties::backups_query(&name)));

            let about = facts();
            assert_eq!((about.name.as_str(), about.open), (name.as_str(), true));
            assert_eq!(about.state, properties::State::Online);
            let files = space().files;
            assert!(files.iter().any(|file| file.kind == FileKind::Log));
            assert!(files.iter().all(|file| file.used.is_some()));
            assert!(!matches!(backups(), Part::Unknown | Part::Closed));
            let Part::Known(found) = tables() else {
                panic!("its tables");
            };
            let named: u64 = found.largest.iter().map(|table| table.total).sum();
            assert_eq!(named + found.other_tables() + found.system(), found.used);

            fight(&name, &query);

            let run = |script: &str| {
                driver.run(split(script), OnError::Stop);
                let (seen, finished) = until_finished(&events);
                assert!(!finished.failed, "{:?}", errors(&seen));
            };
            run(&take_offline);
            let about = facts();
            assert_eq!(about.state, properties::State::Offline);
            assert!(!about.open);
            let (files, copies) = (space(), backups());
            assert!(files.files.iter().all(|file| file.used.is_none()));
            assert!(!matches!(copies, Part::Unknown | Part::Closed));
            assert_eq!(tables(), Part::Closed);
            let issues = properties::issues(&about, &Part::Known(files), &copies);
            assert_eq!(issues, [Issue::NotOnline(properties::State::Offline)]);
            run(&bring_online);
            assert_eq!(facts().state, properties::State::Online);
        });
    }

    /// What the forms for backups ask to look through the server's folders. It
    /// only reads, nothing in any database: `OSDY_SQL_SERVER=… OSDY_SQL_USER=…
    /// OSDY_SQL_PASSWORD=… cargo test -p gentle-shell-gpui real_folders --
    /// --ignored --nocapture`, as a `sysadmin`. A server with or without its
    /// folder for backups is as good.
    #[test]
    #[ignore = "needs a SQL Server"]
    fn real_folders() {
        let (driver, _events, _) = real("master");
        let ask = |sql: String| driver.query(sql).recv_blocking().unwrap();
        let query = |sql: String| ask(sql).unwrap_or_else(|why| panic!("{why:?}"));
        let list = |folder: &str| {
            let rows = query(run::backup_files_query(folder));
            scripts::parse_folder(folder, &rows)
        };
        let is_there = |path: &str| {
            let rows = query(scripts::file_exists_query(path));
            scripts::parse_file_exists(&rows)
        };
        let trouble = |path: &str| {
            let why = ask(scripts::backup_sets_query(path)).expect_err(path);
            eprintln!("{}: {}", why.number, why.text);
            scripts::disk_trouble(why.number, &why.text)
        };

        assert!(scripts::parse_instance(&query(scripts::instance_query())).sysadmin);
        let account = query(scripts::service_account_query());
        let account = scripts::parse_service_account(&account).expect("its account");
        eprintln!("it runs as {account}");

        let drives = list("");
        eprintln!("its drives: {drives:?}");
        let whole = |path: &str| path.ends_with(['\\', '/']);
        assert!(!drives.is_empty() && drives.iter().all(|drive| whole(&drive.path)));
        assert_eq!(is_there(&drives[0].path), Some(true));
        // The ones before SQL Server 2017 say, which are still there.
        let older = query("EXEC master.dbo.xp_fixeddrives;".into());
        for drive in scripts::parse_folder("", &older) {
            assert!(drives.contains(&drive), "{drive:?}");
        }

        let paths = scripts::parse_default_paths(&query(scripts::default_paths_query()));
        let there = is_there(&paths.backup);
        let found = list(&paths.backup);
        eprintln!("{}: there {there:?}, {found:?}", paths.backup);
        assert!(there == Some(true) || there == Some(false) && found.is_empty());

        let nowhere = scripts::in_folder(&drives[0].path, "osdy no existe");
        assert_eq!((list(&nowhere), is_there(&nowhere)), (vec![], Some(false)));
        let file = scripts::in_folder(&nowhere, "x.bak");
        assert_eq!(trouble(&file), Some(DiskTrouble::NotFound));
        if !drives[0].path.starts_with('/') {
            let share = "\\\\localhost\\osdy no existe";
            assert_eq!((list(share), is_there(share)), (vec![], Some(false)));
            let why = trouble(&scripts::in_folder(share, "x.bak"));
            assert_eq!(why, Some(DiskTrouble::Network));
        }
    }

    /// What is read of a database's functions, and a call as the panel writes it,
    /// in the one named by `OSDY_SQL_DISPOSABLE`: it makes two there, `dbo.[osdy
    /// cuota]` and `dbo.osdy_filas`, and drops them. Its login has to be able to:
    /// `… cargo test -p gentle-shell-gpui real_functions -- --ignored`.
    #[test]
    #[ignore = "needs a SQL Server with a database to make functions in"]
    fn real_functions() {
        let name = var("OSDY_SQL_DISPOSABLE");
        let run = |script: &str| {
            let (driver, events, _) = real(&name);
            driver.run(split(script), OnError::Stop);
            let (seen, finished) = until_finished(&events);
            assert!(!finished.failed, "{:?}", errors(&seen));
        };
        // Fails if there are some already, which aren't this test's.
        run(
            "CREATE FUNCTION dbo.[osdy cuota] (@Monto decimal(18,2), @Plazo int = 12)
RETURNS decimal(18,2) AS BEGIN RETURN @Monto / @Plazo END;
GO
CREATE FUNCTION dbo.osdy_filas (@Hasta int) RETURNS TABLE AS
RETURN SELECT 1 AS Numero, CONVERT(nvarchar(20), N'a') AS [El texto];
GO
EXEC sys.sp_addextendedproperty N'MS_Description', N'La cuota de un mes',
  N'SCHEMA', N'dbo', N'FUNCTION', N'osdy cuota';",
        );
        let checked = catch_unwind(AssertUnwindSafe(|| {
            let (driver, _events, _) = real(&name);
            let sql = schema::objects_query(&name);
            let objects = driver.query(sql).recv_blocking().unwrap().unwrap();
            assert!(!objects.truncated());
            let mut found = schema::functions(&objects);
            found.retain(|function| function.name.starts_with("osdy"));
            let list = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
                let pairs = pairs.iter();
                pairs.map(|(a, b)| (a.to_string(), b.to_string())).collect()
            };
            let [quota, rows] = &found[..] else {
                panic!("{found:?}");
            };
            assert_eq!((quota.table, rows.table), (false, true));
            let taken = [("@Monto", "decimal(18,2)"), ("@Plazo", "int")];
            assert_eq!(quota.parameters, list(&taken));
            assert_eq!(quota.returns, list(&[("", "decimal(18,2)")]));
            assert_eq!(quota.description, "La cuota de un mes");
            assert_eq!(rows.parameters, list(&[("@Hasta", "int")]));
            let given = [("Numero", "int"), ("El texto", "nvarchar(20)")];
            assert_eq!(rows.returns, list(&given));
            assert_eq!(rows.description, "");

            let cards = functions::cards(&found, Language::Spanish);
            let call = |at: usize, values: &[&str]| {
                let written = cards[cards.len() - 2 + at].write(None, None);
                let mut text = written.text;
                for (gap, value) in written.gaps.iter().zip(values).rev() {
                    text.replace_range(gap.range.clone(), value);
                }
                text
            };
            let quota = format!("SELECT {};", call(0, &["1200", "DEFAULT"]));
            assert_eq!(ask(&driver, quota), [["100.00"]]);
            let rows = format!("SELECT Numero FROM {};", call(1, &["1"]));
            assert_eq!(ask(&driver, rows), [["1"]]);
        }));
        run("DROP FUNCTION dbo.[osdy cuota], dbo.osdy_filas;");
        if let Err(failed) = checked {
            resume_unwind(failed);
        }
    }

    /// Someone blocks someone in `database`, and is cut off. `query` is the
    /// page's connection.
    fn fight(database: &str, query: &dyn Fn(String) -> ResultSet) {
        let _table = Fought::make(database);
        let (holder, holder_events, holds) = real(database);
        let (waiter, waiter_events, waits) = real(database);
        let (other, _other_events, _) = real(database);
        let table = Fought::NAME;
        let update = |to: u32| format!("UPDATE dbo.{table} SET n = {to} WHERE id = 1;");
        holder.run(split(&format!("BEGIN TRAN;\n{}", update(2))), OnError::Stop);
        let (seen, held) = until_finished(&holder_events);
        assert!(held.open_transaction, "{:?}", errors(&seen));
        waiter.run(split(&update(3)), OnError::Stop);

        // For what the server takes to tell it or to do it.
        let until = |done: &mut dyn FnMut() -> bool| {
            let started = Instant::now();
            while !done() {
                assert!(started.elapsed() < Duration::from_secs(30), "it took long");
                std::thread::sleep(Duration::from_millis(250));
            }
        };
        let mut found = activity::Activity::default();
        until(&mut || {
            let answer = query(activity::activity_query());
            found = activity::parse_activity(&answer).expect("the activity");
            assert!(found.complete, "this login doesn't see everyone's");
            let blocker = found.session(waits.id).and_then(|one| one.blocker());
            blocker == Some(Blocker::Session(holds.id))
        });
        let chains = found.chains();
        let chain = chains
            .iter()
            .find(|chain| chain.head == Blocker::Session(holds.id))
            .expect("its chain");
        assert!(chain.present && !chain.cycle);
        let behind: Vec<_> = chain.lines.iter().map(|line| line.session).collect();
        assert_eq!(behind, [waits.id]);
        let is_named = |resources: &[activity::Resource]| {
            let sql = activity::objects_query(resources).expect("something to name");
            let names = activity::parse_objects(&query(sql));
            names.values().any(|object| object.name == table)
        };
        assert!(is_named(&found.resources()));
        let held = activity::parse_held(&query(activity::held_query(holds.id)));
        assert!(is_named(&held), "{held:?}");

        // It is this app's, and so never cut; as if it weren't:
        let session = found.session(holds.id).unwrap().clone();
        assert_eq!(session.kill_script(), Err(Refused::OfThisApp));
        let session = activity::Session {
            own: false,
            ..session
        };
        let cut = || activity::parse_cut(&query(session.cut_query().unwrap()));
        let earlier = activity::Session {
            login_time: "2001-01-01T00:00:00.000".into(),
            ..session.clone()
        };
        query(earlier.kill_script().unwrap());
        assert_eq!(cut(), Cut::StillThere, "another with its number was cut");
        query(session.kill_script().unwrap());
        until(&mut || cut() == Cut::Gone);

        // Only that one: the other two go on, and what it did was undone.
        let (seen, finished) = until_finished(&waiter_events);
        assert!(!finished.failed, "{:?}", errors(&seen));
        let value = format!("SELECT n FROM dbo.{table};");
        assert_eq!(ask(&other, value), [["3"]]);
    }
}
