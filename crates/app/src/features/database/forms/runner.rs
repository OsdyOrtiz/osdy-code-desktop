//! What every form shares: its own connection to the view's server, the script
//! its fields write, running it and what the server says.

use std::rc::Rc;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use gentle_core::sql::batches::{Batch, split};
use gentle_core::sql::guard;
use gentle_core::sql::library::Outcome;
use gentle_core::sql::results::ResultSet;
use gentle_core::sql::rows::WRITTEN;
use gentle_core::sql::scripts::{Missing, Secret, parse_progress, progress_query};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Editor, EditorState, RopeExt as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::driver::{
    Driver, Event, Finished, Message as DriverMessage, OnError, Problem, Session,
};
use super::super::edits::check_database;
use super::super::environment;
use super::super::library::{done, outcome};
use super::super::results::{Entry, affected, heading};
use super::super::tabs::level_gutter;
use super::super::view::{DatabaseView, Origin, connecting_line, warn};
use super::fields::line;
use crate::shared::i18n::t;
use crate::shared::sql_colors;
use crate::shared::ui;

/// How tall what the server says can be before it scrolls.
const ANSWERS: Rems = rems(120. / 16.);
/// The least height of the script, and that of its lines in px at 100 %.
const SCRIPT: Rems = rems(150. / 16.);
const LINE: f32 = 18.;
/// About what `render_closed` takes.
const CLOSED: Rems = rems(130. / 16.);
/// The most `Page::told` takes before it scrolls.
const TOLD: Rems = rems(190. / 16.);

/// One form: its fields and the script they write.
pub(super) trait Page: Sized + 'static {
    /// Whether the server says how far its script is.
    const MEASURED: bool = false;
    /// It changes a table, its rows or its design, and who opened it reads
    /// again what it changed. Its script ends with `rows::WRITTEN`, the only
    /// proof that it did, and always is run with care.
    const SAYS_WRITTEN: bool = false;
    /// `after_cancel` also runs when the script failed by itself.
    const REOPENS_FAILED: bool = false;
    /// The most of the dialog's room that its script takes: the fields are
    /// before it.
    const SCRIPT_SHARE: f32 = 0.5;
    /// Whether the script has its place before there is one.
    const SHOWS_NO_SCRIPT: bool = true;

    fn title(&self) -> String;

    /// The database the script changes; `None`: the connection's.
    fn database(&self, _: &App) -> Option<String> {
        None
    }

    /// Ask the server for what the fields offer, once connected.
    fn load(_: &mut Runner<Self>, _: &mut Window, _: &mut Context<Runner<Self>>) {}

    /// Bring what is suggested up to date with what was typed or read.
    fn settle(&mut self, _: &mut Window, _: &mut Context<Runner<Self>>) {}

    /// The script, or what it still needs, in words: none if the form itself
    /// says it.
    fn script(&self, secret: Secret, cx: &App) -> Result<String, String>;

    /// The script to show while `script` still needs something.
    fn draft(&self) -> String {
        String::new()
    }

    /// What to run after stopping the script.
    fn after_cancel(&self, _: &App) -> Option<String> {
        None
    }

    /// What to say, before its text, if `after_cancel` couldn't run.
    fn still_closed(&self) -> String {
        t("The database may still accept only one connection. Run this on the server to open it to everyone again:").into()
    }

    /// What stopping the script may leave behind.
    fn if_stopped(&self, _: &App) -> String {
        t("What it already did outside a transaction stays.").into()
    }

    /// The database its connection has to be on.
    fn opens_in(&self) -> Option<&str> {
        None
    }

    /// Who to tell how a run ended, with the dialog or without it.
    fn ended(&self) -> Option<Ended> {
        None
    }

    /// The script ran without errors.
    fn done(_: &mut Runner<Self>, _: &mut Window, _: &mut Context<Runner<Self>>) {}

    /// The script ended, however it did: stopped, failed or with its connection
    /// lost, it may have done a part.
    fn ran(_: &mut Runner<Self>, _: &mut Window, _: &mut Context<Runner<Self>>) {}

    fn fields(runner: &Runner<Self>, cx: &mut Context<Runner<Self>>) -> Div;

    /// What to say of the last run, over the server's own words.
    fn told(_: &Runner<Self>, _: &mut Context<Runner<Self>>) -> Option<Div> {
        None
    }
}

pub(super) type Ended = Rc<dyn Fn(Outcome, Duration, &mut Window, &mut App)>;

/// What opens a database to everyone again, and what to say if it can't run.
#[derive(Clone)]
pub(super) struct Reopen {
    sql: String,
    warning: String,
}

/// Taken when the script was sent: the fields may change while it runs.
struct Run {
    started: Instant,
    stopping: bool,
    after_cancel: Option<Reopen>,
    if_stopped: String,
    ended: Option<Ended>,
    /// From 0 to 100, when the server says.
    percent: Option<f32>,
    /// Tells the view that something runs; `None` if the view is gone.
    at_work: Option<Rc<()>>,
    /// Asks for `percent`, on a connection that closes with it.
    _progress: Option<Task<()>>,
}

pub(super) struct Runner<F: Page> {
    view: WeakEntity<DatabaseView>,
    /// The server the form was opened on.
    origin: Origin,
    /// `None` once the connection was refused or lost.
    driver: Option<Driver>,
    /// `None` until connected.
    session: Option<Session>,
    events: Receiver<Event>,
    /// Why there is no connection.
    gone: Option<(&'static str, String)>,
    /// Why something the fields need couldn't be read.
    pub(super) unread: Option<String>,
    pub(super) form: F,
    /// Always with the passwords masked.
    pub(super) preview: Entity<EditorState>,
    /// Why there is no script to run.
    pub(super) missing: Option<String>,
    danger: bool,
    run: Option<Run>,
    said: Vec<Entry>,
    /// The script said that everything was written.
    written: bool,
    finished: Option<Finished>,
    /// What the last script may have left behind, stopped or failed.
    left: Option<String>,
    /// What would open to everyone a database that may still be closed.
    pub(super) closed: Option<Reopen>,
    run_focus: FocusHandle,
    close_focus: FocusHandle,
    _work: Task<()>,
}

/// Open the form in a dialog, which owns it: closing the dialog closes the
/// form's connection.
pub(super) fn open<F: Page>(
    view: &DatabaseView,
    form: impl FnOnce(&mut Window, &mut Context<Runner<F>>) -> F,
    window: &mut Window,
    cx: &mut Context<DatabaseView>,
) -> Option<WeakEntity<Runner<F>>> {
    let Some(origin) = view.origin() else {
        let note = Notification::info(t("Connect to a server to run the script."));
        window.push_notification(note, cx);
        return None;
    };
    Some(open_on(origin, form, window, cx))
}

/// The same, on another connection to the view's server.
pub(super) fn open_on<F: Page>(
    origin: Origin,
    form: impl FnOnce(&mut Window, &mut Context<Runner<F>>) -> F,
    window: &mut Window,
    cx: &mut Context<DatabaseView>,
) -> WeakEntity<Runner<F>> {
    let (driver, events) = origin.dial();
    let pane = cx.weak_entity();
    let runner = cx.new(|cx| {
        let form = form(window, cx);
        let preview = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .line_number(true)
                .soft_wrap(false)
                .language("sql");
            sql_colors::follow(&mut state, cx);
            state
        });
        let mut runner = Runner {
            view: pane,
            origin,
            driver: Some(driver),
            session: None,
            _work: follow(events.clone(), window, cx),
            events,
            gone: None,
            unread: None,
            form,
            preview,
            missing: None,
            danger: false,
            run: None,
            said: Vec::new(),
            written: false,
            finished: None,
            left: None,
            closed: None,
            run_focus: cx.focus_handle(),
            close_focus: cx.focus_handle(),
        };
        runner.changed(window, cx);
        runner
    });
    let weak = runner.downgrade();
    let close = runner.read(cx).close_focus.clone();
    window.open_dialog(cx, move |dialog, window, cx| {
        let this = runner.read(cx);
        let title = h_flex()
            .gap_2()
            .pr_6()
            .child(div().min_w_0().truncate().child(this.form.title()))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .font_weight(FontWeight::NORMAL)
                    .text_color(ui::muted())
                    .child(this.origin.connection.server.clone()),
            )
            .children(environment::chip(
                &this.origin.connection,
                "database-form-environment",
            ));
        let (by_key, closing) = (runner.clone(), runner.clone());
        dialog
            .title(title)
            .width(rems(640. / 16.).to_pixels(window.rem_size()))
            // Solid: the grid behind it would show through the fields.
            .bg(ui::popover_bg())
            // A stray click would lose what was typed.
            .overlay_closable(false)
            .child(runner.clone())
            // Enter anywhere in the dialog: it only runs from the button.
            .on_ok(move |_, window, cx| {
                by_key.update(cx, |this, cx| {
                    if this.run_focus.is_focused(window) {
                        this.ask_to_run(window, cx);
                    }
                    this.close_focus.is_focused(window) && this.may_close(window, cx)
                })
            })
            .on_cancel(move |_, window, cx| {
                closing.update(cx, |this, cx| this.may_close(window, cx))
            })
    });
    if F::SAYS_WRITTEN {
        window.focus(&close, cx);
    }
    weak
}

/// Whether nothing went wrong and yet the script didn't say that it wrote.
fn is_wordless<F: Page>(written: bool, finished: &Finished) -> bool {
    F::SAYS_WRITTEN && !written && !finished.failed && !finished.cancelled
}

/// How a run ended, `finished` or with its connection lost. Once written, no
/// error undoes it.
fn how<F: Page>(written: bool, finished: Option<&Finished>, said: &[Entry]) -> Outcome {
    match finished {
        _ if written => done(said, None),
        Some(finished) if is_wordless::<F>(written, finished) => Outcome::Lost,
        Some(finished) => outcome(finished, said, None),
        None => Outcome::Lost,
    }
}

fn is_proof<F: Page>(message: &DriverMessage) -> bool {
    F::SAYS_WRITTEN && !message.error && message.text == WRITTEN
}

fn follow<F: Page>(
    events: Receiver<Event>,
    window: &mut Window,
    cx: &mut Context<Runner<F>>,
) -> Task<()> {
    cx.spawn_in(window, async move |this, cx| {
        while let Ok(event) = events.recv().await {
            let alive = this.update_in(cx, |this, window, cx| this.on_event(event, window, cx));
            if alive.is_err() {
                break;
            }
        }
    })
}

/// Whether `after_cancel` is due.
fn leaves_closed<F: Page>(finished: &Finished) -> bool {
    finished.cancelled || F::REOPENS_FAILED && finished.failed
}

/// What a stopped script left to do: `answer` is the server's, on the script's
/// own connection. If that one is gone, `sql` runs once on another. Whether it
/// ran.
async fn left_done(
    answer: Option<Receiver<Result<ResultSet, DriverMessage>>>,
    origin: &Origin,
    sql: String,
) -> bool {
    if let Some(answer) = answer
        && let Ok(answer) = answer.recv().await
    {
        return answer.is_ok();
    }
    let (driver, _) = origin.dial_master();
    // Closed without an answer if it can't connect.
    matches!(driver.query(sql).recv().await, Ok(Ok(_)))
}

/// The same as `render_closed` without its dialog, in the window the screen is
/// in by now.
fn warn_closed(view: &WeakEntity<DatabaseView>, closed: &Reopen, cx: &mut AsyncWindowContext) {
    let text = format!("{}\n{}", closed.warning, closed.sql);
    let told = view.update_in(cx, |_, window, cx| warn(text.clone(), window, cx));
    if told.is_err() {
        let _ = cx.update(|window, cx| warn(text, window, cx));
    }
}

impl<F: Page> Runner<F> {
    pub(super) fn origin(&self) -> &Origin {
        &self.origin
    }

    /// Close the form and go on in the view that opened it.
    pub(super) fn leave_for(
        &self,
        go: impl FnOnce(&mut DatabaseView, &mut Window, &mut Context<DatabaseView>) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let view = self.view.clone();
        // Not while the dialog is being updated.
        window.defer(cx, move |window, cx| {
            window.close_dialog(cx);
            let _ = view.update(cx, |view, cx| go(view, window, cx));
        });
    }

    /// Go on in the view that opened the form, once what it does now ends.
    pub(super) fn in_view(
        &self,
        go: impl FnOnce(&mut DatabaseView, &mut Window, &mut Context<DatabaseView>) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let view = self.view.clone();
        window.defer(cx, move |window, cx| {
            let _ = view.update(cx, |view, cx| go(view, window, cx));
        });
    }

    /// What the last run failed with.
    pub(super) fn errors(&self) -> impl Iterator<Item = &DriverMessage> {
        self.said.iter().filter_map(|said| match said {
            Entry::Said(message) if message.error => Some(message),
            _ => None,
        })
    }

    /// The server's version and edition, once connected.
    pub(super) fn version(&self) -> Option<&str> {
        self.session
            .as_ref()
            .map(|session| session.version.as_str())
    }

    /// The app's own connections, but this one.
    pub(super) fn own_sessions(&self, cx: &App) -> Vec<(i32, String)> {
        let view = self.view.upgrade();
        view.map_or_else(Vec::new, |view| view.read(cx).own_sessions())
    }

    /// Whether the server had nothing to say but counts.
    pub(super) fn said_nothing(&self) -> bool {
        !self.said.iter().any(|said| matches!(said, Entry::Said(_)))
    }

    /// The last run ended by itself and without errors.
    pub(super) fn went_well(&self) -> bool {
        let finished = self.finished.as_ref();
        finished.is_some_and(|finished| !finished.failed && !finished.cancelled)
    }

    /// Its connection was refused or lost: nothing more can be asked.
    pub(super) fn is_gone(&self) -> bool {
        self.gone.is_some()
    }

    pub(super) fn is_running(&self) -> bool {
        self.run.is_some()
    }

    pub(super) fn can_run(&self) -> bool {
        self.driver.is_some()
            && self.session.is_some()
            && self.run.is_none()
            && self.missing.is_none()
    }

    /// Write the script again. To call after any change to the form.
    pub(super) fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form.settle(window, cx);
        let (text, missing) = match self.form.script(Secret::Masked, cx) {
            Ok(script) => (script, None),
            Err(missing) => (self.form.draft(), Some(missing)),
        };
        self.missing = missing;
        self.danger = F::SAYS_WRITTEN || !guard::findings(&text).is_empty();
        self.preview.update(cx, |preview, cx| {
            if preview.value() != text {
                preview.replace_all(text, window, cx);
            }
        });
        cx.notify();
    }

    /// What `sql` answers, for the fields, given to `then`.
    pub(super) fn ask(
        &mut self,
        sql: String,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, ResultSet, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.ask_either(sql, window, cx, |this, answer, window, cx| match answer {
            Ok(set) => then(this, set, window, cx),
            Err(message) => this.unread = Some(message.text),
        });
    }

    /// The same, for a question that the server may well refuse.
    pub(super) fn ask_either(
        &mut self,
        sql: String,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Result<ResultSet, DriverMessage>, &mut Window, &mut Context<Self>)
        + 'static,
    ) {
        let Some(driver) = &self.driver else {
            return;
        };
        let answer = driver.query(sql);
        cx.spawn_in(window, async move |this, cx| {
            // Closed without an answer: the connection's own event says why.
            let Ok(answer) = answer.recv().await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                then(this, answer, window, cx);
                this.changed(window, cx);
            });
        })
        .detach();
    }

    fn on_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Connected(session) => {
                if let Some(expected) = self.form.opens_in()
                    && let Err(why) = check_database(&session.database, expected)
                {
                    self.driver = None;
                    self.gone = Some(("The script can't run here.", why));
                    return cx.notify();
                }
                self.session = Some(session);
                F::load(self, window, cx);
                self.changed(window, cx);
            }
            Event::Refused(problem) => self.disconnected("The connection failed.", problem),
            Event::Lost(problem) => {
                let ran = self.run.is_some();
                if let Some(run) = self.run.take() {
                    if let Some(ended) = &run.ended {
                        let how = how::<F>(self.written, None, &self.said);
                        ended(how, run.started.elapsed(), window, cx);
                    }
                    self.left = Some(run.if_stopped);
                    self.reopen(None, run.after_cancel, run.at_work, window, cx);
                }
                let text = if F::SAYS_WRITTEN && ran {
                    "The connection was lost before the server said whether it was written."
                } else {
                    "The connection was lost. Changes made outside a transaction stay; an open transaction was undone."
                };
                self.disconnected(text, problem);
                if ran {
                    F::ran(self, window, cx);
                }
            }
            // No form's script returns rows.
            Event::Result(_) | Event::Batch { .. } | Event::Database(_) => {}
            Event::Affected(rows) => self.said.push(Entry::Affected(rows)),
            Event::Message(message) if is_proof::<F>(&message) => self.written = true,
            Event::Message(message) => self.said.push(Entry::Said(message)),
            Event::Finished(finished) => self.finished(finished, window, cx),
            // A form asks for none.
            Event::Plan(_) | Event::PlansCut | Event::NoPlans(_) => {}
        }
        cx.notify();
    }

    fn disconnected(&mut self, text: &'static str, problem: Problem) {
        self.driver = None;
        self.gone = Some((text, problem.detail));
    }

    /// Run the script's `after_cancel`, on its connection or, without it, on
    /// another.
    fn reopen(
        &self,
        driver: Option<&Driver>,
        after_cancel: Option<Reopen>,
        at_work: Option<Rc<()>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (view, origin) = (self.view.clone(), self.origin.clone());
        let answer = after_cancel
            .as_ref()
            .and_then(|reopen| Some(driver?.query(reopen.sql.clone())));
        cx.spawn_in(window, async move |this, cx| {
            if let Some(reopen) = after_cancel {
                let open = left_done(answer, &origin, reopen.sql.clone()).await;
                let told = this.update(cx, |this, cx| {
                    if !open {
                        this.closed = Some(reopen.clone());
                    } else if (this.closed.as_ref()).is_some_and(|left| left.sql == reopen.sql) {
                        // What an earlier run left closed is that same one.
                        this.closed = None;
                    }
                    cx.notify();
                });
                // The dialog was closed meanwhile.
                if told.is_err() && !open {
                    warn_closed(&view, &reopen, cx);
                }
            }
            // Until here, so that quitting still asks.
            drop(at_work);
            if !F::SAYS_WRITTEN {
                let _ = view.update(cx, |view, cx| view.explorer_changed(cx));
            }
        })
        .detach();
    }

    fn finished(&mut self, finished: Finished, window: &mut Window, cx: &mut Context<Self>) {
        if finished.lost {
            // The script ends with `Lost`, which comes next.
            self.finished = Some(finished);
            return;
        }
        let Some(run) = self.run.take() else {
            return;
        };
        let clean = !finished.cancelled && !finished.failed;
        let done = self.written || clean && !is_wordless::<F>(self.written, &finished);
        if let Some(ended) = &run.ended {
            let how = how::<F>(self.written, Some(&finished), &self.said);
            ended(how, finished.elapsed, window, cx);
        }
        let reopens = leaves_closed::<F>(&finished);
        if reopens {
            self.reopen(
                self.driver.as_ref(),
                run.after_cancel,
                run.at_work,
                window,
                cx,
            );
        }
        self.finished = Some(finished);
        if done {
            F::done(self, window, cx);
        } else {
            self.left = Some(run.if_stopped);
        }
        F::ran(self, window, cx);
        // Failed or stopped, it may have done a part. `reopen` tells it itself.
        if !F::SAYS_WRITTEN && !reopens {
            let _ = (self.view).update(cx, |view, cx| view.explorer_changed(cx));
        }
        self.changed(window, cx);
    }

    /// Run the script; on a production connection, once confirmed.
    fn ask_to_run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (true, Some(session)) = (self.can_run(), &self.session) else {
            return;
        };
        let Ok(script) = self.form.script(Secret::Shown, cx) else {
            return;
        };
        let batches = split(&script);
        if !self.origin.connection.production {
            return self.send(batches, window, cx);
        }
        let database = self.form.database(cx);
        let lines = vec![
            t("Server {server}, database {database}.")
                .replace("{server}", &self.origin.connection.server)
                .replace("{database}", database.as_ref().unwrap_or(&session.database)),
            t("This connection is marked as production, and the script doesn't only read.").into(),
        ];
        let this = cx.weak_entity();
        confirm(
            t("Run this script?"),
            lines,
            t("Run anyway"),
            move |window, cx| {
                let batches = batches.clone();
                let _ = this.update(cx, |this, cx| this.send(batches, window, cx));
            },
            window,
            cx,
        );
    }

    fn send(&mut self, batches: Vec<Batch>, window: &mut Window, cx: &mut Context<Self>) {
        let (None, Some(driver)) = (&self.run, &self.driver) else {
            return;
        };
        driver.run(batches, OnError::Stop);
        self.run = Some(Run {
            started: Instant::now(),
            stopping: false,
            after_cancel: self.form.after_cancel(cx).map(|sql| Reopen {
                sql,
                warning: self.form.still_closed(),
            }),
            if_stopped: self.form.if_stopped(cx),
            ended: self.form.ended(),
            percent: None,
            at_work: (self.view.upgrade()).map(|view| view.read(cx).forms_at_work.clone()),
            _progress: F::MEASURED.then(|| self.measure(window, cx)).flatten(),
        });
        self.said.clear();
        self.written = false;
        self.finished = None;
        self.left = None;
        cx.notify();
    }

    /// Ask how far the script is, once a second: the server only says it to
    /// another connection. Whoever can't see it gets just the elapsed time.
    fn measure(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Task<()>> {
        let session = self.session.as_ref()?.id;
        let (driver, _) = self.origin.dial();
        Some(cx.spawn_in(window, async move |this, cx| {
            while let Ok(Ok(answer)) = driver.query(progress_query(session)).recv().await {
                let alive = this.update(cx, |this, cx| {
                    if let Some(run) = &mut this.run {
                        run.percent = parse_progress(&answer);
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
                let second = Duration::from_secs(1);
                cx.background_executor().timer(second).await;
            }
        }))
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if let (Some(driver), Some(run)) = (&self.driver, &mut self.run) {
            driver.cancel();
            run.stopping = true;
            cx.notify();
        }
    }

    /// Whether the dialog can close now. While the script runs it asks.
    fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(run) = &self.run else {
            return true;
        };
        let this = cx.weak_entity();
        confirm(
            t("Stop the script and close?"),
            vec![run.if_stopped.clone()],
            t("Stop and close"),
            move |window, cx| {
                let _ = this.update(cx, |this, cx| this.abandon(window, cx));
                window.close_dialog(cx);
            },
            window,
            cx,
        );
        false
    }

    /// Stop the script and, without the dialog, wait for its end: what has to
    /// run after stopping it still does.
    fn abandon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(run), Some(driver)) = (self.run.take(), self.driver.take()) else {
            return;
        };
        driver.cancel();
        self._work = Task::ready(());
        let (events, view) = (self.events.clone(), self.view.clone());
        let origin = self.origin.clone();
        let Run {
            started,
            after_cancel,
            ended,
            at_work,
            ..
        } = run;
        let (mut written, mut said) = (self.written, std::mem::take(&mut self.said));
        cx.spawn_in(window, async move |_, cx| {
            let mut answer = None;
            let mut left = after_cancel;
            let mut end = None;
            while let Ok(event) = events.recv().await {
                match event {
                    Event::Finished(finished) if !finished.lost => {
                        left = left.filter(|_| leaves_closed::<F>(&finished));
                        answer = left.clone().map(|reopen| driver.query(reopen.sql));
                        end = Some(finished);
                        break;
                    }
                    Event::Lost(_) => break,
                    Event::Message(message) if is_proof::<F>(&message) => written = true,
                    Event::Message(message) => said.push(Entry::Said(message)),
                    Event::Affected(rows) => said.push(Entry::Affected(rows)),
                    _ => {}
                }
            }
            if let Some(ended) = ended {
                let how = how::<F>(written, end.as_ref(), &said);
                let _ = cx.update(|window, cx| ended(how, started.elapsed(), window, cx));
            }
            if let Some(reopen) = left
                && !left_done(answer, &origin, reopen.sql.clone()).await
            {
                warn_closed(&view, &reopen, cx);
            }
            // Until here, so that quitting still asks.
            drop(at_work);
            if !F::SAYS_WRITTEN {
                let _ = view.update(cx, |view, cx| view.explorer_changed(cx));
            }
        })
        .detach();
    }

    /// The script with its passwords masked goes to the shown query.
    fn send_to_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(script) = self.form.script(Secret::Masked, cx) else {
            return;
        };
        let masked = self.form.script(Secret::Shown, cx).as_ref() != Ok(&script);
        window.close_dialog(cx);
        let _ = self.view.update(cx, |view, cx| {
            view.insert_script(script, window, cx);
        });
        if masked {
            let note = t(
                "The password isn't in the script: type it in place of the asterisks before running it.",
            );
            window.push_notification(Notification::info(note), cx);
        }
    }

    fn render_answers(&self) -> Option<Div> {
        if self.said.is_empty() && self.left.is_none() {
            return None;
        }
        let answers = v_flex()
            .gap_1()
            .children(self.said.iter().map(|entry| match entry {
                Entry::Affected(rows) => line(affected(*rows), ui::muted()),
                Entry::Said(message) => {
                    let tone = if message.error {
                        ui::danger()
                    } else {
                        ui::fg()
                    };
                    v_flex()
                        .text_xs()
                        .text_color(tone)
                        .children(heading(message).filter(|_| message.error))
                        .child(message.text.clone())
                }
            }))
            .children(self.left.clone().map(|text| {
                line(text, ui::warning()).debug_selector(|| "database-form-left".into())
            }));
        Some(answers)
    }

    /// The statement that lets everyone back into the database, to run by hand.
    fn render_closed(&self) -> Option<Div> {
        let Reopen { sql, warning } = self.closed.clone()?;
        let copied = sql.clone();
        let copy = Button::new("database-form-copy-reopen")
            .debug_selector(|| "database-form-copy-reopen".into())
            .outline()
            .xsmall()
            .label(t("Copy"))
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
            });
        Some(
            v_flex()
                .debug_selector(|| "database-form-closed".into())
                .gap_1()
                .child(line(warning, ui::warning()))
                .child(ui::well_box().px_3().py_2().child(sql))
                .child(h_flex().child(copy)),
        )
    }

    /// Running, or how the last run ended.
    fn render_status(&self) -> Option<Div> {
        let row = h_flex().gap_2().text_xs();
        if let Some(run) = &self.run {
            let text = if run.stopping {
                "Stopping…"
            } else {
                "Running…"
            };
            let seconds = run.started.elapsed().as_secs() * 1000;
            let percent = run.percent;
            return Some(
                v_flex()
                    .gap_1()
                    .children(percent.map(|percent| {
                        div()
                            .debug_selector(|| "database-form-progress".into())
                            .child(
                                Progress::new("database-form-progress")
                                    .small()
                                    .value(percent),
                            )
                    }))
                    .child(
                        row.text_color(ui::muted())
                            .child(Spinner::new().xsmall())
                            .child(t(text))
                            .children(percent.map(|percent| format!("{percent:.0} %")))
                            .child(ui::format_duration(seconds))
                            .child(ui::each_second()),
                    ),
            );
        }
        let finished = self.finished.as_ref()?;
        let (icon, tone, text) = if finished.cancelled {
            (IconName::Ban, ui::warning(), "Cancelled")
        } else if finished.failed {
            (IconName::CircleAlert, ui::danger(), "Finished with errors")
        } else {
            (
                IconName::CircleCheck,
                ui::success(),
                "Done: the server ran the script.",
            )
        };
        Some(
            row.text_color(tone)
                .child(Icon::new(icon).xsmall())
                .child(t(text))
                .child(ui::format_duration(finished.elapsed.as_millis() as u64)),
        )
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> Div {
        let stopping = self.run.as_ref().is_some_and(|run| run.stopping);
        let run = Button::new("database-form-run")
            .debug_selector(|| "database-form-run".into())
            .track_focus(&self.run_focus)
            .small()
            .icon(Icon::new(IconName::Play))
            .label(t("Run"))
            .disabled(!self.can_run())
            .on_click(cx.listener(|this, _, window, cx| this.ask_to_run(window, cx)));
        h_flex()
            .gap_2()
            .child(
                Button::new("database-form-close")
                    .debug_selector(|| "database-form-close".into())
                    .track_focus(&self.close_focus)
                    .ghost()
                    .small()
                    .label(t("Close"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.may_close(window, cx) {
                            window.close_dialog(cx);
                        }
                    })),
            )
            .child(
                Button::new("database-form-to-editor")
                    .debug_selector(|| "database-form-to-editor".into())
                    .ghost()
                    .small()
                    .label(t("Open in the editor"))
                    .disabled(self.missing.is_some() || self.run.is_some())
                    .on_click(cx.listener(|this, _, window, cx| this.send_to_editor(window, cx))),
            )
            .child(div().flex_1())
            .when(self.run.is_some(), |row| {
                row.child(
                    Button::new("database-form-stop")
                        .debug_selector(|| "database-form-stop".into())
                        .danger()
                        .outline()
                        .small()
                        .icon(Icon::new(IconName::Square))
                        .label(t("Stop"))
                        .disabled(stopping)
                        .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                )
            })
            .child(if self.danger {
                run.danger()
            } else {
                run.primary()
            })
    }
}

impl<F: Page> Render for Runner<F> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let running = self.is_running();
        // What the window leaves after the dialog's title, footer and margins.
        let rem = window.rem_size();
        let room = window.viewport_size().height * 0.9 - rems(190. / 16.).to_pixels(rem);
        let answers = self.render_answers();
        let room = match answers {
            Some(_) => room - ANSWERS.to_pixels(rem),
            None => room,
        };
        let closed = self.render_closed();
        let room = match closed {
            Some(_) => room - CLOSED.to_pixels(rem),
            None => room,
        };
        let told = F::told(self, cx);
        let room = match told {
            Some(_) => room - TOLD.to_pixels(rem),
            None => room,
        }
        .max(px(160.));
        // Whole, if its part of the room is enough.
        let lines = self.preview.read(cx).text().lines_len() as f32;
        let whole = ui::code_rems(LINE).to_pixels(rem) * lines + rems(1.).to_pixels(rem);
        let most = room * F::SCRIPT_SHARE;
        let least = SCRIPT.to_pixels(rem).min(most);
        let script = whole.clamp(least, most);
        let connecting = self.session.is_none() && self.gone.is_none();
        let gone = self.gone.as_ref().map(|(text, detail)| {
            v_flex()
                .debug_selector(|| "database-form-gone".into())
                .gap_2()
                .child(div().text_sm().text_color(ui::danger()).child(t(text)))
                .child(
                    ui::well_box()
                        .px_3()
                        .py_2()
                        .text_color(ui::muted())
                        .child(detail.clone()),
                )
        });
        let unread = self.unread.as_ref().map(|error| {
            let text = t("The server didn't give what this form needs: {error}");
            line(text.replace("{error}", error), ui::danger())
        });
        let fields = F::fields(self, cx).when(running, |fields| {
            // What runs was already sent.
            fields
                .relative()
                .opacity(0.6)
                .child(div().absolute().inset_0().occlude())
        });
        let missing = self.missing.clone().filter(|text| !text.is_empty());
        let shows = F::SHOWS_NO_SCRIPT || !self.preview.read(cx).value().is_empty();
        v_flex()
            .w_full()
            .gap_3()
            .child(
                v_flex()
                    .id("database-form")
                    .max_h(room)
                    .overflow_y_scroll()
                    .gap_3()
                    .children(connecting.then(|| connecting_line(&self.origin.connection.server)))
                    .children(gone)
                    .children(unread)
                    .child(fields)
                    .children(shows.then(|| {
                        v_flex()
                            .flex_none()
                            .gap_1()
                            .child(line(t("The script that will run"), ui::muted()))
                            .child(
                                ui::well_box()
                                    .debug_selector(|| "database-form-script".into())
                                    .relative()
                                    .h(script)
                                    .overflow_hidden()
                                    .child(
                                        Editor::new(&self.preview)
                                            .readonly(true)
                                            .appearance(false)
                                            .font_family(ui::mono())
                                            .text_size(ui::code_rems(12.))
                                            .size_full(),
                                    )
                                    .child(level_gutter(
                                        self.preview.clone(),
                                        ui::popover_bg().blend(ui::well()),
                                    )),
                            )
                    })),
            )
            .children(told.map(|told| {
                div()
                    .id("database-form-told")
                    .flex_none()
                    .max_h(TOLD)
                    .overflow_y_scroll()
                    .child(told)
            }))
            .children(answers.map(|answers| {
                div()
                    .id("database-form-answers")
                    .max_h(ANSWERS)
                    .overflow_y_scroll()
                    .child(answers)
            }))
            .children(closed)
            .children(self.render_status())
            .children(missing.map(|text| line(text, ui::warning())))
            .child(self.render_footer(cx))
    }
}

/// What a script can't be written without, in words.
pub(super) fn explain(missing: Missing) -> String {
    t(match missing {
        Missing::Name => "Type the name.",
        Missing::Database => "Choose the database.",
        Missing::Online => "Bring the database online first.",
        Missing::Schema => "Choose the schema.",
        Missing::Path => "Type the file's path on the server.",
        Missing::Position => "Choose which of the file's backups to restore.",
        Missing::Password => "Type the password.",
        Missing::Collation => "A collation only has letters, digits and underscores.",
        Missing::Login => "Choose the login.",
        Missing::Principal => "Choose who the permissions are for.",
        Missing::Permission => "Change at least one permission.",
        Missing::File => "There is no file to shrink.",
        Missing::Size => "That size is less than what the file has in use and some room.",
    })
    .into()
}

/// A question whose Enter and Esc cancel: only the danger button says yes.
pub(in super::super) fn confirm(
    title: &'static str,
    lines: Vec<String>,
    yes: &'static str,
    then: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let (cancel, accept) = (cx.focus_handle(), cx.focus_handle());
    let default = cancel.clone();
    let then = Rc::new(then);
    window.open_alert_dialog(cx, move |alert, _, _| {
        let (then, by_key, focused) = (then.clone(), then.clone(), accept.clone());
        alert
            .title(title)
            // Solid: the script behind it would show through the text.
            .bg(ui::popover_bg())
            .child(
                v_flex()
                    .gap_1()
                    .text_sm()
                    .text_color(ui::warning())
                    .children(lines.iter().cloned()),
            )
            .footer(
                h_flex()
                    .w_full()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("database-form-no")
                            .debug_selector(|| "database-form-no".into())
                            .track_focus(&cancel)
                            .label(t("Cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("database-form-yes")
                            .debug_selector(|| "database-form-yes".into())
                            .track_focus(&accept)
                            .danger()
                            .label(yes)
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                then(window, cx);
                            }),
                    ),
            )
            .on_ok(move |_, window, cx| {
                if focused.is_focused(window) {
                    window.close_dialog(cx);
                    by_key(window, cx);
                    return false;
                }
                true
            })
    });
    window.focus(&default, cx);
}
