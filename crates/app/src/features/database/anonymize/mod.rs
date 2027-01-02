//! “Anonymize a copy…” (ADR-0013): a page beside the queries that makes a copy
//! of a database with its personal data changed. `gentle_core::sql::anonymize`
//! says what to do and in what order ([`Step`]); `work` does it on a connection
//! of its own, `records` writes what has to be known if the app dies, and here
//! is what goes between both and the person.
//!
//! Its five steps are `source`, `columns` (whose decisions are `choices`, and
//! the ones of another time `kept`),
//! `review`, `progress` and `done`; `remains` is what a cut run left, now or
//! another day, and the questions before leaving it.
//!
//! The samples are real data. They are in the [`Run`], which goes with the page
//! or when it ends, and nothing here copies one anywhere else: not to a file, a
//! log, a query, the history or the assistant.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use async_channel::{Receiver, Sender};
use gentle_core::sql::anonymize::run::{Cut, End, Is, Left, Record, Step, Wait, What, Why};
use gentle_core::sql::anonymize::script::{Answer, Phase, Refusal};
use gentle_core::sql::scripts::{parse_progress, progress_query};
use gpui_kit::component::input::InputState;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::view::{DatabaseView, Origin};
use crate::shared::ui;

mod choices;
mod columns;
mod done;
mod kept;
mod parts;
mod progress;
#[cfg(test)]
mod real;
mod records;
mod remains;
mod review;
mod source;
#[cfg(test)]
mod tests;
mod words;
mod work;

use columns::Columns;
use done::Finished;
use progress::Filling;
pub(in crate::features) use remains::ask_to_quit;
use review::Reviewed;
use source::Source;
use work::{Did, Engine, Hands};

/// The steps, as they are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    Source,
    Columns,
    Review,
    Progress,
    Done,
}

/// What a page does once its run stops.
struct Ending {
    /// Drop what is proved to be of the run first.
    clean: bool,
    /// It was asked for.
    cleaned: bool,
    close: bool,
    /// Whether what was asked for was done.
    tell: Sender<bool>,
}

/// How a run that made no copy ended.
struct Over {
    left: Left,
    known: Known,
    /// What it had made, and whether each has real data.
    databases: Vec<(String, bool)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Known {
    /// Nothing of the run is there.
    Gone,
    /// It couldn't be looked at: its record stays.
    Unknown,
    /// The connection goes to another server now.
    OtherServer,
}

pub(super) struct Anonymizer {
    /// Tells it from the other pages.
    id: usize,
    view: WeakEntity<DatabaseView>,
    origin: Origin,
    /// The app's own folder.
    data: Option<PathBuf>,
    focus: FocusHandle,
    hands: Rc<Hands>,
    engine: Option<Engine>,
    place: Place,
    source: Source,
    columns: Option<Columns>,
    review: Option<Reviewed>,
    filling: Filling,
    finished: Option<Finished>,
    /// What a cut run has on the server.
    left: Option<Left>,
    over: Option<Over>,
    /// What the server said of the last thing that failed: it may quote a
    /// value, and it is only drawn.
    said: Option<String>,
    /// As it was written last.
    record: Option<Record>,
    held: Option<records::Held>,
    /// It is looking at what it left, or cleaning it: it can't be stopped.
    cutting: bool,
    stopping: bool,
    /// The person said to leave it all there.
    leaving: bool,
    /// Its record was taken out.
    forgotten: bool,
    /// For a run that was left behind, until there is something to say of it:
    /// then it is told, and its tab shown.
    quiet: Option<Sender<()>>,
    ending: Option<Ending>,
    busy: bool,
    /// A name to write to drop what has no proof.
    written: Entity<InputState>,
    /// As last drawn, in px at 100 %.
    width: f32,
    _work: Task<()>,
    /// Asks how far the restore is, on a connection that closes with it.
    _measure: Option<Task<()>>,
    _typed: Vec<Subscription>,
}

impl Anonymizer {
    fn new(
        id: usize,
        view: WeakEntity<DatabaseView>,
        origin: Origin,
        data: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let dial = {
            let origin = origin.clone();
            Rc::new(move || origin.dial_master())
        };
        let (source, mut typed) = Source::new(window, cx);
        let written = cx.new(|cx| InputState::new(window, cx));
        typed.push(cx.observe(&written, |_, _, cx| cx.notify()));
        Self {
            id,
            view,
            origin,
            data,
            focus: cx.focus_handle(),
            hands: Rc::new(Hands::new(dial)),
            engine: None,
            place: Place::Source,
            source,
            columns: None,
            review: None,
            filling: Filling::default(),
            finished: None,
            left: None,
            over: None,
            said: None,
            record: None,
            held: None,
            cutting: false,
            stopping: false,
            leaving: false,
            forgotten: false,
            quiet: None,
            ending: None,
            busy: false,
            written,
            width: 1000.,
            _work: Task::ready(()),
            _measure: None,
            _typed: typed,
        }
    }

    /// Goes on until the person, or the end.
    fn go(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if std::mem::replace(&mut self.busy, true) {
            return;
        }
        self._work = cx.spawn(async move |this, cx| {
            loop {
                let Ok(Some(step)) = this.update(cx, |this, cx| this.next(cx)) else {
                    return;
                };
                let did = match &step {
                    Step::Save(record) => {
                        let Ok(data) = this.read_with(cx, |this, _| this.data.clone()) else {
                            return;
                        };
                        let record = record.clone();
                        let saved = cx.background_spawn(async move {
                            data.is_some_and(|data| records::save(&data, &record).is_ok())
                        });
                        match saved.await {
                            true => Did::Done,
                            false => Did::Cut(Cut::Local, None),
                        }
                    }
                    Step::Forget(run) => {
                        let Ok(data) = this.read_with(cx, |this, _| this.data.clone()) else {
                            return;
                        };
                        let run = run.clone();
                        let gone = cx.background_spawn(async move {
                            data.is_some_and(|data| records::forget(&data, &run).is_ok())
                        });
                        match gone.await {
                            true => Did::Done,
                            false => Did::Cut(Cut::Local, None),
                        }
                    }
                    step => {
                        let Ok(hands) = this.read_with(cx, |this, _| this.hands.clone()) else {
                            return;
                        };
                        hands.act(step).await
                    }
                };
                if this
                    .update(cx, |this, cx| this.take(&step, &did, cx))
                    .is_err()
                {
                    return;
                }
            }
        });
    }

    /// The next thing to do, or `None` when it is for the person to say.
    fn next(&mut self, cx: &mut Context<Self>) -> Option<Step> {
        cx.notify();
        loop {
            let Some(engine) = &mut self.engine else {
                self.busy = false;
                return None;
            };
            let on = match engine.step() {
                Step::Wait(wait) => {
                    if self.hands.is_stopped() && !self.cutting {
                        self.cutting = true;
                        engine.fail(Cut::Stopped);
                        continue;
                    }
                    self.stopping = false;
                    self.arrived(wait, cx)
                }
                Step::End(end) => {
                    self.ended(end, cx);
                    false
                }
                step => {
                    self.about_to(&step, cx);
                    return Some(step);
                }
            };
            if !on {
                self.busy = false;
                return None;
            }
        }
    }

    fn about_to(&mut self, step: &Step, cx: &mut Context<Self>) {
        match step {
            Step::Save(record) => {
                if self.held.is_none() {
                    self.held = records::Held::new(&record.run);
                }
                self.record = Some(record.clone());
            }
            Step::Run(batch) => {
                let restores = batch.phase == Phase::Restore
                    && batch.answer == Answer::Identity
                    && !self.source.live;
                self._measure = restores.then(|| self.measure(cx));
                self.filling.starts(batch);
            }
            _ => {}
        }
    }

    /// Ask how far the restore is, once a second: the server only says it to
    /// another connection. Who can't see it isn't told.
    fn measure(&self, cx: &mut Context<Self>) -> Task<()> {
        let (hands, origin) = (self.hands.clone(), self.origin.clone());
        cx.spawn(async move |this, cx| {
            let Some(session) = hands.session() else {
                return;
            };
            let (driver, _events) = origin.dial_master();
            while let Ok(Ok(answer)) = driver.query(progress_query(session)).recv().await {
                let percent = parse_progress(&answer);
                let told = this.update(cx, |this, cx| {
                    this.source.percent = percent;
                    cx.notify();
                });
                if told.is_err() {
                    return;
                }
                let second = Duration::from_secs(1);
                cx.background_executor().timer(second).await;
            }
        })
    }

    /// What came of a step goes to the run.
    fn take(&mut self, step: &Step, did: &Did, cx: &mut Context<Self>) {
        self._measure = None;
        self.source.percent = None;
        let Some(engine) = &mut self.engine else {
            return;
        };
        engine.take(did);
        let cut = match engine.step() {
            Step::Run(batch) => batch.phase == Phase::Ask && self.record.is_some(),
            Step::Connect | Step::Wait(Wait::Left(_)) => true,
            _ => false,
        };
        match did {
            Did::Cut(_, words) => {
                if cut || self.record.is_none() {
                    self.said.clone_from(words);
                }
                self.stopping = false;
            }
            Did::Rows(_, took) => self.filling.did(step, *took),
            Did::Done => self.forgotten |= matches!(step, Step::Forget(_)),
        }
        self.cutting |= cut;
        if self.cutting {
            // It is stopped already, and looking at what is there isn't.
            self.hands.is_stopped();
        }
        let makes = match step {
            Step::Run(batch) => match batch.phase {
                Phase::Restore | Phase::Create => batch.answer == Answer::Identity,
                Phase::Drop => true,
                _ => false,
            },
            _ => false,
        };
        if makes {
            self.explorer_changed(cx);
        }
    }

    fn explorer_changed(&self, cx: &mut Context<Self>) {
        let _ = self.view.update(cx, |view, cx| view.explorer_changed(cx));
    }

    /// It waits for the person. Whether it was already said what to do.
    fn arrived(&mut self, wait: Wait, cx: &mut Context<Self>) -> bool {
        if !matches!(wait, Wait::Left(_)) {
            (self.cutting, self.left) = (false, None);
        }
        match wait {
            Wait::Backup(all) => {
                self.source.backups = all;
                let chosen = self.source.chosen();
                let run = self.engine.as_mut().and_then(Engine::run_mut);
                match (chosen, run) {
                    (Some(position), Some(run)) => {
                        run.choose(position);
                        true
                    }
                    _ => false,
                }
            }
            Wait::Start(start) => {
                // One alone isn't asked about.
                if let Some(run) = self.engine.as_ref().and_then(Engine::run) {
                    self.source.backups = run.backups().to_vec();
                }
                self.source.started(start);
                false
            }
            Wait::Decide(found) => {
                self.place = Place::Columns;
                self.review = None;
                let Some(run) = self.engine.as_ref().and_then(Engine::run) else {
                    return false;
                };
                match &mut self.columns {
                    Some(columns) => {
                        let stops = found.into_iter();
                        let stops = stops.filter(|(problem, _)| problem.trouble.stops());
                        columns.ask_again(run, &stops.collect::<Vec<_>>());
                    }
                    None => self.columns = Some(Columns::new(run, self.read_kept(), cx)),
                }
                false
            }
            Wait::Review(review) => {
                self.place = Place::Review;
                if let Some(run) = self.engine.as_ref().and_then(Engine::run) {
                    if let Some(columns) = &mut self.columns {
                        columns.choices.looked_for(run, &review.found);
                    }
                    self.review = Some(Reviewed::new(run, review));
                }
                false
            }
            Wait::Left(left) => self.arrived_left(left, cx),
        }
    }

    fn arrived_left(&mut self, left: Left, cx: &mut Context<Self>) -> bool {
        self.explorer_changed(cx);
        self.cutting = true;
        self.speak();
        let ours = left.remains.iter().any(|one| one.is == Is::Ours);
        self.left = Some(left);
        let Some(mut ending) = self.ending.take() else {
            return false;
        };
        let Some(engine) = &mut self.engine else {
            return false;
        };
        match ending.clean {
            true if ours && !ending.cleaned => {
                ending.cleaned = true;
                engine.clean();
            }
            // It is told here, and nobody is to close anything.
            true => {
                let _ = ending.tell.try_send(false);
                return false;
            }
            false => {
                self.leaving = true;
                engine.leave();
            }
        }
        self.ending = Some(ending);
        true
    }

    /// There is something to say of a run that was left behind.
    fn speak(&mut self) {
        if let Some(quiet) = self.quiet.take() {
            let _ = quiet.try_send(());
        }
    }

    fn ended(&mut self, end: End, cx: &mut Context<Self>) {
        let databases = self.databases();
        // With it go the samples.
        self.engine = None;
        self.columns = None;
        self.review = None;
        self.left = None;
        self.held = None;
        self.cutting = false;
        let record = self.record.take();
        let ending = self.ending.take();
        let mut close = ending.as_ref().is_some_and(|ending| ending.close);
        let mut well = true;
        let known = match &end {
            End::OtherServer => Known::OtherServer,
            _ if self.forgotten => Known::Gone,
            _ => Known::Unknown,
        };
        match end {
            End::Done(report) => {
                self.said = None;
                self.place = Place::Done;
                let took = self.filling.took();
                self.finished = Some(Finished::new(*report, took));
                close = false;
            }
            End::Rejected(why) => self.source.reject = Some(why),
            End::Stopped(left) if record.is_none() && self.quiet.is_none() => {
                self.source.failed = left.why;
            }
            End::Stopped(_) if self.leaving => close = true,
            _ if self.quiet.is_some() && known != Known::Unknown => close = true,
            end => {
                well = known == Known::Gone;
                close &= well;
                let left = match end {
                    End::Stopped(left) => left,
                    _ => Left::default(),
                };
                self.over = Some(Over {
                    left,
                    known,
                    databases,
                });
                self.speak();
            }
        }
        if self.quiet.is_none() {
            self.explorer_changed(cx);
        }
        if let Some(ending) = ending {
            let _ = ending.tell.try_send(well);
        }
        if close {
            self.close(cx);
        }
        cx.notify();
    }

    /// Its tab goes, and with it all that it has.
    fn close(&mut self, cx: &mut Context<Self>) {
        let (id, view) = (self.id, self.view.clone());
        cx.defer(move |cx| {
            let _ = view.update(cx, |view, cx| view.drop_anonymizer(id, cx));
        });
    }

    // What the person says.

    /// From the temporary copy, the columns or the review.
    fn go_on(&mut self, cx: &mut Context<Self>) {
        let Some(run) = self.engine.as_mut().and_then(Engine::run_mut) else {
            return;
        };
        if self.busy {
            return;
        }
        let to = match run.step() {
            Step::Wait(Wait::Start(_)) if self.source.may_start(&self.origin.connection) => {
                Place::Source
            }
            Step::Wait(Wait::Decide(_)) => {
                let Some(columns) = self.columns.as_mut().filter(|all| all.is_whole(run)) else {
                    return;
                };
                columns.tell(run);
                Place::Review
            }
            Step::Wait(Wait::Review(_)) if self.review.as_ref().is_some_and(Reviewed::is_seen) => {
                self.filling = Filling::new(run);
                Place::Progress
            }
            _ => return,
        };
        self.said = None;
        let went = match self.review.as_ref().filter(|_| to == Place::Progress) {
            Some(reviewed) => run.begin(&reviewed.marked()),
            None => run.go_on(),
        };
        match went {
            Ok(()) => {
                self.place = to;
                self.go(cx);
            }
            Err(refused) => {
                // The page doesn't let this happen.
                self.said = Some(words::refusal(refused.first().unwrap_or(&Refusal::NotOurs)));
                cx.notify();
            }
        }
    }

    /// From the review to the columns, with these to be decided again.
    fn back(&mut self, again: Option<usize>, cx: &mut Context<Self>) {
        let Some(run) = self.engine.as_mut().and_then(Engine::run_mut) else {
            return;
        };
        if self.busy || !matches!(run.step(), Step::Wait(Wait::Review(_))) {
            return;
        }
        run.back();
        self.place = Place::Columns;
        let again = again.and_then(|group| self.review.as_ref()?.found(group));
        if let (Some(columns), Some(found)) = (&mut self.columns, again) {
            columns.ask_again(run, &found);
        }
        self.review = None;
        cx.notify();
    }

    /// What isn't copied, among the columns.
    fn show_left_out(&mut self, cx: &mut Context<Self>) {
        let run = self.engine.as_ref().and_then(Engine::run);
        if let (Some(columns), Some(run)) = (&mut self.columns, run) {
            columns.show(run, choices::Tab::Left);
        }
        cx.notify();
    }

    fn include(&mut self, name: &str, yes: bool, cx: &mut Context<Self>) {
        let Some(run) = self.engine.as_mut().and_then(Engine::run_mut) else {
            return;
        };
        run.include(name, yes);
        if let Some(columns) = &mut self.columns {
            columns.included(run, name, yes);
        }
        cx.notify();
    }

    fn retry(&mut self, cx: &mut Context<Self>) {
        let Some(left) = self.left.as_ref().filter(|_| !self.busy) else {
            return;
        };
        let (retry, opens) = (left.retry, left.opens);
        match &mut self.engine {
            Some(Engine::Run(run)) if retry => {
                run.retry();
                if self.place == Place::Progress {
                    self.filling = Filling::new(run);
                }
                self.cutting = false;
            }
            Some(Engine::Cleanup(cleanup)) if opens => {
                cleanup.open();
            }
            _ => return,
        }
        (self.left, self.said) = (None, None);
        self.go(cx);
    }

    /// Leaves it all there, with its record, and closes.
    fn leave(&mut self, cx: &mut Context<Self>) {
        if let Some(engine) = self.engine.as_mut().filter(|_| !self.busy) {
            engine.leave();
            self.leaving = true;
            self.go(cx);
        }
    }

    /// Drops what is proved to be of the run.
    fn clean(&mut self, cx: &mut Context<Self>) {
        if let Some(engine) = self.engine.as_mut().filter(|_| !self.busy) {
            engine.clean();
            (self.left, self.said) = (None, None);
            self.go(cx);
        }
    }

    /// Drops one without proof, once its name is written.
    fn drop_named(&mut self, cx: &mut Context<Self>) {
        let written = self.written.read(cx).value().to_string();
        if let Some(engine) = self.engine.as_mut().filter(|_| !self.busy)
            && engine.drop_named(&written)
        {
            (self.left, self.said) = (None, None);
            self.go(cx);
        }
    }

    /// Stops what runs; then it looks at what there is, and waits.
    fn stop(&mut self, cx: &mut Context<Self>) {
        if self.cutting || self.stopping {
            return;
        }
        self.stopping = self.busy;
        self.hands.stop();
        // Nothing runs: it takes it now.
        self.go(cx);
    }

    /// Stops, drops what it made if `clean` says so, and maybe closes its tab.
    /// Gives whether that is how it ended.
    fn end(&mut self, clean: bool, close: bool, cx: &mut Context<Self>) -> Receiver<bool> {
        let (tell, told) = async_channel::bounded(1);
        if !self.leaves_something() {
            // Dropping it stops what it was asking.
            self.engine = None;
            self.columns = None;
            if close {
                self.close(cx);
            }
            let _ = tell.try_send(true);
            return told;
        }
        self.ending = Some(Ending {
            clean,
            cleaned: false,
            close,
            tell,
        });
        if self.cutting {
            // When it gets there, or now.
            self.go(cx);
        } else {
            self.stop(cx);
        }
        told
    }

    /// Whether closing it would leave something on the server.
    pub(super) fn leaves_something(&self) -> bool {
        let engine = self.engine.as_ref().filter(|_| self.quiet.is_none());
        engine.is_some_and(Engine::leaves_something)
    }

    /// Whether the server is doing something for it.
    pub(super) fn is_running(&self) -> bool {
        self.busy && self.record.is_some()
    }

    /// Its databases that are there or may be, and whether each has real data.
    fn databases(&self) -> Vec<(String, bool)> {
        let Some(record) = &self.record else {
            return Vec::new();
        };
        let photo = record.photo.iter().map(|one| (one.name.clone(), true));
        let new = record.new.iter().map(|one| (one.name.clone(), false));
        let all = photo.chain([(record.copy.name.clone(), true)]).chain(new);
        match &self.left {
            Some(left) => {
                let real = |what| matches!(what, What::Photo | What::Copy);
                let ours = left.remains.iter().filter(|one| one.is != Is::Foreign);
                ours.map(|one| (one.name.clone(), real(one.what))).collect()
            }
            None => all.collect(),
        }
    }

    /// It has nothing on the server, and nothing to tell.
    fn is_idle(&self) -> bool {
        self.place == Place::Source
            && self.record.is_none()
            && self.over.is_none()
            && self.quiet.is_none()
    }

    fn shows_columns(&self) -> bool {
        self.place == Place::Columns && self.left.is_none() && self.over.is_none()
    }

    fn is_narrow(&self) -> bool {
        self.width < 860.
    }

    /// Why the last thing it did was cut.
    fn why(&self) -> Option<&Why> {
        let over = self.over.as_ref().map(|over| &over.left);
        self.left.as_ref().or(over)?.why.as_ref()
    }

    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.source.sync(window, cx) {
            self.source_changed(cx);
        }
        if let Some(columns) = &mut self.columns
            && let Some(Engine::Run(run)) = &mut self.engine
        {
            columns.sync(run, window, cx);
        }
    }
}

impl Render for Anonymizer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync(window, cx);
        let (before, this) = (self.width, cx.weak_entity());
        let measure = canvas(
            move |bounds, window, cx| {
                let now = bounds.size.width / window.rem_size() * 16.;
                if (now - before).abs() > 0.5 {
                    window.defer(cx, move |_, cx| {
                        let _ = this.update(cx, |this, cx| {
                            this.width = now;
                            cx.notify();
                        });
                    });
                }
            },
            |_, (), _, _| {},
        );
        let body = if self.left.is_some() || self.over.is_some() {
            self.render_remains(cx)
        } else {
            match self.place {
                Place::Source => self.render_source(cx),
                Place::Columns => self.render_columns(window, cx),
                Place::Review if self.review.is_some() => self.render_review(cx),
                Place::Review | Place::Progress => self.render_progress(cx),
                Place::Done => self.render_done(cx),
            }
        };
        v_flex()
            .debug_selector(|| "database-anonymize-page".into())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::columns_key))
            .size_full()
            .min_h_0()
            .text_color(ui::fg())
            .child(measure.absolute().size_full())
            .child(self.render_steps())
            .child(body)
            .when(self.busy, |page| page.child(ui::each_second()))
    }
}

/// A page among the view's.
pub(super) struct AnonymizerTab {
    id: usize,
    page: Entity<Anonymizer>,
    hands: Rc<Hands>,
}

impl AnonymizerTab {
    /// Its connection's `@@SPID`, while it has one.
    pub(super) fn session(&self) -> Option<i32> {
        self.hands.session()
    }
}

/// The page's tab, and what it asks of the view it is in.
impl DatabaseView {
    pub(super) fn anonymizer(&self, id: usize) -> Option<&Entity<Anonymizer>> {
        let mut tabs = self.anonymizers.iter();
        tabs.find(|tab| tab.id == id).map(|tab| &tab.page)
    }

    /// The page that has the run `id`'s tab shown.
    pub(super) fn shown_anonymizer(&self) -> Option<&Entity<Anonymizer>> {
        self.anonymizer(self.shown_page?)
    }

    pub(super) fn focus_anonymizer(&self, window: &mut Window, cx: &mut App) -> bool {
        let Some(page) = self.shown_anonymizer() else {
            return false;
        };
        let focus = page.read(cx).focus.clone();
        window.focus(&focus, cx);
        true
    }

    fn add_anonymizer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(usize, Entity<Anonymizer>)> {
        let origin = self.origin()?;
        let file = self.connections.file.as_ref().ok();
        let data = file.and_then(|file| file.parent()).map(PathBuf::from);
        let id = self.next_page;
        self.next_page += 1;
        let view = cx.weak_entity();
        let page = cx.new(|cx| Anonymizer::new(id, view, origin, data, window, cx));
        self.anonymizers.push(AnonymizerTab {
            id,
            page: page.clone(),
            hands: page.read(cx).hands.clone(),
        });
        Some((id, page))
    }

    /// Of `database`, or of a backup.
    pub(super) fn open_anonymizer(
        &mut self,
        database: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // One that hasn't begun anything is as good.
        let mut tabs = self.anonymizers.iter();
        let idle = tabs.find(|tab| tab.page.read(cx).is_idle());
        let idle = idle.map(|tab| (tab.id, tab.page.clone()));
        let Some((id, page)) = idle.or_else(|| self.add_anonymizer(window, cx)) else {
            return;
        };
        page.update(cx, |page, cx| page.start_from(database, cx));
        self.show_page(id, window, cx);
    }

    /// Asks first when it would leave something.
    pub(super) fn close_anonymizer(
        &mut self,
        id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(page) = self.anonymizer(id).cloned() {
            remains::ask_to_close(&page, window, cx);
        }
    }

    fn drop_anonymizer(&mut self, id: usize, cx: &mut Context<Self>) {
        self.anonymizers.retain(|tab| tab.id != id);
        if self.shown_page == Some(id) {
            self.uncover_query(cx);
        }
        cx.notify();
    }

    /// The ones with a tab: the others have nothing to say yet.
    pub(super) fn anonymizer_tabs(&self, cx: &App) -> Vec<usize> {
        let tabs = self.anonymizers.iter();
        let tabs = tabs.filter(|tab| tab.page.read(cx).quiet.is_none());
        tabs.map(|tab| tab.id).collect()
    }

    /// The pages whose runs have something on the server.
    pub(super) fn leaving(&self, cx: &App) -> Vec<Entity<Anonymizer>> {
        let pages = self.anonymizers.iter().map(|tab| &tab.page);
        pages
            .filter(|page| page.read(cx).leaves_something())
            .cloned()
            .collect()
    }

    pub(super) fn anonymizing(&self, cx: &App) -> usize {
        let tabs = self.anonymizers.iter();
        tabs.filter(|tab| tab.page.read(cx).is_running()).count()
    }
}
