//! Who is connected to the server, what they run and who blocks whom, in a tab
//! of the server; and the way to cut one of them off.
//!
//! It has a connection of its own and asks one thing at a time: the sessions,
//! then the names it lacks, then what the selected one holds. The next look
//! waits [`EVERY`] and until the page is drawn: hidden, closed or behind a
//! question, nothing is asked. A server that fails or takes long is asked less.
//! Without its connection it says so and waits for the person.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use async_channel::Sender;
use gentle_core::i18n::Language;
use gentle_core::sql::activity::{
    self, Blocker, Cut, ObjectName, Resource, Session, State, activity_query, held_query,
    objects_query, parse_activity, parse_cut, parse_held, parse_objects,
};
use gentle_core::sql::results::ResultSet;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::*;

use super::driver::{Driver, Event, Message, Problem};
use super::view::DatabaseView;
use crate::shared::i18n::{language, sync_placeholder, t};

mod cut;
mod details;
mod render;
#[cfg(test)]
mod tests;
mod words;

use render::Column;

actions!(database_activity, [PrevSession, NextSession, CloseDetails]);

const CONTEXT: &str = "GentleDatabaseActivity";
const FILTER: &str = "Filter sessions";
/// Between an answer and the next look.
const EVERY: Duration = Duration::from_secs(5);
/// While someone was just cut off.
const SOON: Duration = Duration::from_secs(2);
const SLOWEST: Duration = Duration::from_secs(60);
/// An answer that takes this long is a server with enough to do.
const SLOW: Duration = Duration::from_secs(2);

pub(super) fn bind_keys(cx: &mut App) {
    let context = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("up", PrevSession, context),
        KeyBinding::new("down", NextSession, context),
        KeyBinding::new("escape", CloseDetails, context),
    ]);
}

/// Nothing to see, but it calls `then` after each draw it is in: what isn't on
/// screen isn't drawn.
pub(super) fn when_drawn(
    view: WeakEntity<DatabaseView>,
    then: fn(&mut DatabaseView, &mut Window, &mut Context<DatabaseView>),
) -> Canvas<()> {
    canvas(
        move |_, window, cx| {
            window.defer(cx, move |window, cx| {
                let _ = view.update(cx, |view, cx| then(view, window, cx));
            });
        },
        |_, (), _, _| {},
    )
    .absolute()
    .size_0()
}

/// A session and when it signed in: the server gives its number to others.
type Key = (i32, String);

fn key(session: &Session) -> Key {
    (session.id, session.login_time.clone())
}

/// What a look asks for; each one has the ones before.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Look {
    /// What the selected session holds.
    Held,
    /// The ones cut off too.
    Cuts,
    All,
}

/// How cutting a session goes.
enum Fate {
    /// The script is on its way.
    Sent,
    /// It ran: what the server says since.
    Going(Cut),
    /// Nothing was done.
    Refused(String),
    /// The connection was lost before it was known.
    Unknown,
}

struct CutOff {
    session: Session,
    fate: Fate,
}

/// Which list the arrows go through.
#[derive(Clone, Copy, PartialEq, Eq)]
enum List {
    Chains,
    Table,
}

pub(super) struct ActivityPage {
    /// Tells it from the other pages.
    pub(super) id: usize,
    pub(super) focus: FocusHandle,
    /// Its connection, with the task that follows it. `None` once it ended.
    link: Option<(Rc<Driver>, Task<()>)>,
    /// Its `@@SPID`.
    server_id: Option<i32>,
    trouble: Option<Problem>,
    /// The last answer, kept while the next ones fail.
    found: Option<activity::Activity>,
    /// Why the last look failed.
    failed: Option<String>,
    /// `None` for what was asked and has no name.
    names: HashMap<Resource, Option<ObjectName>>,
    /// Of the session it says, what it holds.
    held: Option<(Key, Vec<Resource>)>,
    /// To be asked again though it is known.
    stale: bool,
    selected: Option<Key>,
    /// Its details are open, where they cover the rest.
    open: bool,
    list: List,
    cuts: Vec<CutOff>,
    /// To say once it is seen.
    told: Vec<String>,
    /// What comes next waits until the page is drawn.
    drawn: Option<Sender<()>>,
    auto: bool,
    /// It is time to look, once it is drawn.
    due: bool,
    /// The answer on its way takes long.
    slow: bool,
    /// Until it does.
    late: Option<Task<()>>,
    wait: Duration,
    /// Dropping it ignores the answers.
    looking: Option<Task<()>>,
    /// What was asked for meanwhile.
    again: Option<Look>,
    timer: Option<Task<()>>,
    /// The question before cutting is open.
    asking: bool,
    filter: Entity<InputState>,
    filter_language: Language,
    /// The table's order, and whether it goes up.
    sort: (Column, bool),
    _typed: Subscription,
}

impl ActivityPage {
    fn selected(&self) -> Option<&Session> {
        let (id, time) = self.selected.as_ref()?;
        let session = self.found.as_ref()?.session(*id)?;
        (session.login_time == *time).then_some(session)
    }

    fn cut_of(&self, session: &Session) -> Option<&CutOff> {
        let of = key(session);
        self.cuts.iter().find(|cut| key(&cut.session) == of)
    }

    /// What is being cut and hasn't ended.
    fn going(&self) -> impl Iterator<Item = &CutOff> {
        let cuts = self.cuts.iter();
        cuts.filter(|cut| matches!(cut.fate, Fate::Going(_)))
    }

    /// What the selected session holds, if that was asked.
    fn held(&self, session: &Session) -> Option<&[Resource]> {
        let (of, held) = self.held.as_ref()?;
        (*of == key(session)).then_some(held)
    }

    fn name(&self, resource: &Resource) -> Option<&ObjectName> {
        self.names.get(resource)?.as_ref()
    }

    /// The selected one, when what it holds has to be asked. Without
    /// permission the server tells nobody's.
    fn holder(&self) -> Option<&Session> {
        let complete = self.found.as_ref()?.complete;
        let session = self.selected()?;
        let asks = self.stale || self.held(session).is_none();
        (complete && asks && session.transaction.is_some()).then_some(session)
    }

    /// Those without a name that nobody asked for.
    fn nameless(&self) -> Vec<Resource> {
        let waited = self.found.as_ref().map(|found| found.resources());
        let held = self.held.iter().flat_map(|(_, held)| held.clone());
        let all = waited.unwrap_or_default().into_iter().chain(held);
        all.filter(|one| !matches!(one, Resource::Other(_)) && !self.names.contains_key(one))
            .collect()
    }

    /// Whoever stops the most, or else the one that leads the table.
    fn select_first(&mut self) {
        let Some(found) = &self.found else {
            return;
        };
        let chains = found.chains();
        let head = chains.iter().find_map(|chain| match chain.head {
            Blocker::Session(id) => found.session(id),
            _ => None,
        });
        let others = || found.sessions.iter().filter(|session| !session.own);
        let first = head.or_else(|| others().max_by_key(|session| session.seconds));
        self.selected = first.or(found.sessions.first()).map(key);
    }
}

/// What the page's connection answers to `sql`, once the page is seen; `None`
/// if it is gone.
async fn ask(
    this: &WeakEntity<DatabaseView>,
    sql: String,
    cx: &mut AsyncApp,
) -> Option<Result<ResultSet, Message>> {
    let (seen, drawn) = async_channel::bounded(1);
    let page = this.update(cx, |this, cx| {
        this.activity.as_mut()?.drawn = Some(seen);
        cx.notify();
        Some(())
    });
    page.ok()??;
    drawn.recv().await.ok()?;
    let answer = this.update(cx, |this, cx| {
        let page = this.activity.as_mut()?;
        let (driver, _) = page.link.as_ref()?;
        let answer = driver.query(sql);
        page.late = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SLOW).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(page) = &mut this.activity {
                    page.slow = true;
                    cx.notify();
                }
            });
        }));
        Some(answer)
    });
    let answer = answer.ok()??.recv().await.ok();
    let _ = this.update(cx, |this, _| {
        if let Some(page) = &mut this.activity {
            page.late = None;
        }
    });
    answer
}

/// Ask what `what` takes, one question after another.
async fn look(this: &WeakEntity<DatabaseView>, mut what: Look, cx: &mut AsyncApp) -> Option<()> {
    let page = |cx: &mut AsyncApp, with: &mut dyn FnMut(&mut ActivityPage)| {
        let found = this.update(cx, |this, cx| {
            let page = this.activity.as_mut()?;
            with(page);
            cx.notify();
            Some(())
        });
        found.ok().flatten()
    };
    if what >= Look::Cuts {
        let mut going = Vec::new();
        page(cx, &mut |page| {
            going = page.going().map(|cut| cut.session.clone()).collect();
        })?;
        for session in going {
            let Ok(sql) = session.cut_query() else {
                continue;
            };
            let now = match ask(this, sql, cx).await? {
                Ok(set) => parse_cut(&set),
                // Nothing new is known.
                Err(_) => continue,
            };
            let mut ended = false;
            page(cx, &mut |page| ended = page.went(&session, now))?;
            if ended {
                // The ones that waited for it go on.
                what = Look::All;
            }
        }
    }
    if what == Look::All {
        let answer = ask(this, activity_query(), cx).await?;
        let mut answer = Some(match answer {
            Ok(set) => parse_activity(&set)
                .ok_or_else(|| t("The server's answer isn't one this app knows.").to_owned()),
            Err(error) => Err(error.text),
        });
        page(cx, &mut |page| match answer.take() {
            Some(Ok(found)) => {
                page.found = Some(found);
                page.failed = None;
                if page.selected.is_none() {
                    page.select_first();
                }
            }
            Some(Err(why)) => page.failed = Some(why),
            None => {}
        })?;
    }
    name(this, cx).await?;
    let mut holder = None;
    page(cx, &mut |page| holder = page.holder().cloned())?;
    if let Some(session) = holder {
        let answer = ask(this, held_query(session.id), cx).await?;
        page(cx, &mut |page| {
            page.stale = false;
            let held = answer.as_ref().map(parse_held).unwrap_or_default();
            page.held = Some((key(&session), held));
        })?;
        name(this, cx).await?;
    }
    Some(())
}

/// Ask for the names that nobody has.
async fn name(this: &WeakEntity<DatabaseView>, cx: &mut AsyncApp) -> Option<()> {
    let nameless = this.update(cx, |this, _| Some(this.activity.as_ref()?.nameless()));
    let nameless = nameless.ok()??;
    let Some(sql) = objects_query(&nameless) else {
        return Some(());
    };
    let found = ask(this, sql, cx).await?;
    let mut found = found.map(|set| parse_objects(&set)).unwrap_or_default();
    let _ = this.update(cx, |this, cx| {
        if let Some(page) = &mut this.activity {
            let names = nameless.into_iter().map(|resource| {
                let name = found.remove(&resource);
                (resource, name)
            });
            page.names.extend(names);
            cx.notify();
        }
    });
    Some(())
}

impl DatabaseView {
    pub(super) fn shown_activity(&self) -> Option<&ActivityPage> {
        self.activity
            .as_ref()
            .filter(|page| self.shown_page == Some(page.id))
    }

    /// The server's activity, in its only tab.
    pub(super) fn open_activity(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.activity.as_ref().map(|page| page.id) {
            return self.show_page(id, window, cx);
        }
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder(t(FILTER)));
        let id = self.next_page;
        self.next_page += 1;
        self.activity = Some(ActivityPage {
            id,
            focus: cx.focus_handle(),
            link: None,
            server_id: None,
            trouble: None,
            found: None,
            failed: None,
            names: HashMap::new(),
            held: None,
            stale: false,
            selected: None,
            open: false,
            list: List::Chains,
            cuts: Vec::new(),
            told: Vec::new(),
            drawn: None,
            auto: true,
            due: true,
            slow: false,
            late: None,
            wait: EVERY,
            looking: None,
            again: None,
            timer: None,
            asking: false,
            _typed: cx.subscribe(&filter, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            filter,
            filter_language: language(),
            sort: (Column::Time, false),
        });
        self.connect_activity(cx);
        self.show_page(id, window, cx);
    }

    pub(super) fn close_activity(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.activity.take().map(|page| page.id);
        if id.is_some() && self.shown_page == id {
            self.show_query(self.active, window, cx);
        }
        cx.notify();
    }

    pub(super) fn sync_activity(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(page) = &mut self.activity {
            sync_placeholder(&page.filter, FILTER, &mut page.filter_language, window, cx);
        }
    }

    /// Never by itself after a failure: a password that changed would lock the
    /// login.
    fn connect_activity(&mut self, cx: &mut Context<Self>) {
        // In `master`, so as not to keep anyone from taking a database away.
        let opened = self.origin().map(|origin| origin.dial_master());
        let (Some(page), Some((driver, events))) = (&mut self.activity, opened) else {
            return;
        };
        let work = cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let _ = this.update(cx, |this, cx| {
                    let Some(page) = &mut this.activity else {
                        return;
                    };
                    match event {
                        Event::Connected(session) => page.server_id = Some(session.id),
                        Event::Refused(problem) | Event::Lost(problem) => page.lost(problem),
                        _ => {}
                    }
                    cx.notify();
                });
            }
        });
        // What is asked before it connects waits in the driver.
        page.link = Some((Rc::new(driver), work));
        // What another connection showed can't be cut through this one.
        page.found = None;
        page.server_id = None;
        page.trouble = None;
        page.failed = None;
        page.looking = None;
        page.wait = EVERY;
        page.due = true;
        cx.notify();
    }

    /// The page was drawn: say what there is to say, and look if it is time.
    fn activity_drawn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.activity else {
            return;
        };
        if let Some(drawn) = page.drawn.take() {
            let _ = drawn.try_send(());
        }
        for text in page.told.drain(..) {
            window.push_notification(Notification::success(text), cx);
        }
        if page.asking && !window.has_active_dialog(cx) {
            page.asking = false;
            cx.notify();
        }
        if !page.due || page.looking.is_some() || page.asking {
            return;
        }
        let what = match page.auto || page.found.is_none() {
            true => Look::All,
            false => Look::Cuts,
        };
        self.look_at_activity(what, cx);
    }

    fn look_at_activity(&mut self, what: Look, cx: &mut Context<Self>) {
        let Some(page) = &mut self.activity else {
            return;
        };
        // One question at a time, and the script to cut someone is one.
        let sending = page.cuts.iter().any(|cut| matches!(cut.fate, Fate::Sent));
        if page.looking.is_some() || sending {
            page.again = page.again.max(Some(what));
            return;
        }
        if page.link.is_none() {
            return;
        }
        let what = page.again.take().map_or(what, |again| again.max(what));
        (page.due, page.slow, page.timer) = (false, false, None);
        page.looking = Some(cx.spawn(async move |this, cx| {
            // Without it, its connection ended, and says so itself.
            if look(&this, what, cx).await.is_some() {
                let _ = this.update(cx, |this, cx| this.looked(cx));
            }
        }));
        cx.notify();
    }

    fn looked(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &mut self.activity else {
            return;
        };
        page.looking = None;
        page.wait = match page.slow || page.failed.is_some() {
            true => (page.wait * 2).min(SLOWEST),
            false => EVERY,
        };
        page.slow = false;
        if let Some(what) = page.again.take() {
            return self.look_at_activity(what, cx);
        }
        self.wait_to_look(cx);
        cx.notify();
    }

    /// Nothing while it is paused and nobody is being cut.
    fn wait_to_look(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &mut self.activity else {
            return;
        };
        let cutting = page.going().next().is_some();
        let wait = match cutting && page.wait == EVERY {
            true => SOON,
            false => page.wait,
        };
        page.timer = (page.auto || cutting).then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(page) = &mut this.activity {
                        page.due = true;
                        cx.notify();
                    }
                });
            })
        });
    }

    /// By hand: everything, now.
    fn refresh_activity(&mut self, cx: &mut Context<Self>) {
        if let Some(page) = &mut self.activity {
            page.stale = true;
        }
        self.look_at_activity(Look::All, cx);
    }

    fn pause_activity(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &mut self.activity else {
            return;
        };
        page.auto = !page.auto;
        page.due = page.auto;
        if !page.auto && page.looking.is_none() {
            self.wait_to_look(cx);
        }
        cx.notify();
    }

    fn select_session(&mut self, of: Key, list: List, cx: &mut Context<Self>) {
        let Some(page) = &mut self.activity else {
            return;
        };
        page.selected = Some(of);
        (page.open, page.list) = (true, list);
        if page.holder().is_some() {
            self.look_at_activity(Look::Held, cx);
        }
        cx.notify();
    }

    /// The session before or after the selected one, in the list it was
    /// selected in.
    fn step_session(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(page) = &self.activity else {
            return;
        };
        let Some(found) = &page.found else {
            return;
        };
        let list = page.list;
        let all: Vec<Key> = match list {
            List::Table => self.table_rows(page, cx).into_iter().map(key).collect(),
            List::Chains => {
                let chains = found.chains();
                let ids = chains.iter().flat_map(|chain| {
                    let head = match chain.head {
                        Blocker::Session(id) => Some(id),
                        _ => None,
                    };
                    let lines = chain.lines.iter().map(|line| line.session);
                    head.into_iter().chain(lines)
                });
                let sessions = ids.filter_map(|id| found.session(id));
                sessions.map(key).collect()
            }
        };
        let now = all
            .iter()
            .position(|one| Some(one) == page.selected.as_ref());
        let to = match (now, forward) {
            (Some(at), true) => at + 1,
            (Some(at), false) => at.wrapping_sub(1),
            (None, _) => 0,
        };
        if let Some(to) = all.get(to).cloned() {
            self.select_session(to, list, cx);
        }
    }

    fn close_details(&mut self, cx: &mut Context<Self>) {
        if let Some(page) = &mut self.activity {
            page.open = false;
            cx.notify();
        }
    }
}

/// What this app uses a connection of its own for.
enum Own {
    /// Its id and its name.
    Query(usize, String),
    Explorer,
    Activity,
    /// A form's, another server view's or another window's.
    Other,
}

impl DatabaseView {
    fn own(&self, session: &Session) -> Option<Own> {
        if !session.own {
            return None;
        }
        let id = Some(session.id);
        let query = self.queries.iter().find(|query| {
            let on = query.link.as_ref().and_then(|link| link.on.as_ref());
            on.map(|on| on.id) == id
        });
        let activity = self.activity.as_ref().and_then(|page| page.server_id);
        Some(match query {
            Some(query) => Own::Query(query.id, query.name()),
            None if self.explorer.server_id() == id => Own::Explorer,
            None if activity == id => Own::Activity,
            None => Own::Other,
        })
    }
}

impl ActivityPage {
    fn lost(&mut self, problem: Problem) {
        self.link = None;
        self.trouble = Some(problem);
        self.looking = None;
        self.late = None;
        self.again = None;
        self.timer = None;
        for cut in &mut self.cuts {
            if !matches!(cut.fate, Fate::Refused(_)) {
                cut.fate = Fate::Unknown;
            }
        }
    }

    /// Whether the server is undoing what a session did, and how much it has.
    fn undoing(&self, session: &Session) -> Option<Option<u8>> {
        match (session.state, self.cut_of(session).map(|cut| &cut.fate)) {
            (_, Some(Fate::Going(Cut::RollingBack(done)))) => Some(*done),
            (State::RollingBack(done), _) => Some(done),
            _ => None,
        }
    }
}
