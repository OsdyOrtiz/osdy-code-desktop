//! The Database screen's assistant: a conversation in a card over the screen,
//! in a session that has only five tools (`gentle-database.ts`): reading the
//! screen, reading the schema, writing in the editor, and reading and saving its
//! notes. It runs nothing, and sees rows, messages and plans only once the person
//! shares them.
//!
//! `DatabaseAgent` is what the screen holds: `mailbox` carries the tools' calls,
//! `desk` answers them on the view shown, `memory` keeps its notes in Engram and
//! `shares` what was shared.

mod desk;
mod mailbox;
mod memory;
mod shares;
/// What the assistant would be told of `view`, with nothing shared.
#[cfg(test)]
pub(super) fn read_for_test(
    view: &Entity<super::view::DatabaseView>,
    request: Request,
    window: &mut Window,
    cx: &mut App,
) -> Result<String, String> {
    desk::answer(view, request, &Shares::default(), &mut None, window, cx)
}

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Once};
use std::time::Duration;

use gentle_core::engram::MemoryTarget;
use gentle_core::notifications::Alert;
use gentle_core::quit::Running;
use gentle_core::sql::agent::{PROMPT, Request, TOOLS};
use gentle_core::transcript::NoticeLevel;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use self::desk::Seen;
use self::mailbox::Mailbox;
use self::memory::Memory;
use self::shares::{Share, Shares};
use super::query::Query;
use super::results::rows_label;
use super::screen::DatabaseScreen;
use super::view::warn;
use crate::features::session::agent_window::AgentWindowEvent;
use crate::features::session::floating_agent::{AGENT_W, FloatingAgent};
use crate::features::session::isolated::Isolated;
use crate::features::session::{SessionEvent, SessionView};
use crate::shared::i18n::{Message, t};
use crate::shared::ui;

const SOURCE: &str = include_str!("gentle-database.ts");
const MAILBOX_ENV: &str = "GENTLE_DATABASE_DIR";
const POLL: Duration = Duration::from_millis(200);

const SUBTITLE: &str = "helps with your queries; you run them";
const HINT: &str = "It sees the structure and your script. Rows only if you share them.";
const EXPLAIN: &str = "Explain this plan and tell me what I can improve.";
const GREETING: &str = "Ask about this database, or for a query. It writes in the editor and never runs anything: you do. What it reads is sent to your model's provider.";
const EXAMPLES: &[&str] = &[
    "Which tables are related to the one in my script?",
    "Write a query with the ten customers who bought the most this year",
    "Explain what my script does, and whether it can be faster",
    "Help me write an UPDATE I can check before I keep it",
];

/// What the assistant asks of the screen's owner.
#[derive(Clone)]
pub enum AgentEvent {
    /// Its conversation's file, or whether it works, may have changed.
    Changed,
    OpenProviders,
    /// The Memory screen, on its notes.
    OpenMemory(MemoryTarget),
    Notice {
        level: NoticeLevel,
        message: String,
    },
    Alert(Alert),
}

/// What can be shared of a query.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Shared {
    Result,
    Messages,
}

/// What its card takes of the screen's right side, with its margins.
pub(super) const ROOM: Pixels = px(AGENT_W + 18.);

pub struct DatabaseAgent {
    screen: WeakEntity<DatabaseScreen>,
    /// The one the screen is in: what it writes goes there.
    window: AnyWindowHandle,
    /// The app's data folder.
    data: Option<PathBuf>,
    focus: FocusHandle,
    chat: Option<Chat>,
    /// The conversation to go on with when it opens.
    resume: Option<PathBuf>,
    shares: Shares,
    memory: Memory,
}

struct Chat {
    floating: FloatingAgent,
    /// Which of the session's conversations read `seen`.
    conversation: u64,
    seen: Option<Seen>,
    _mailbox: Mailbox,
    _calls: Task<()>,
    _events: Subscription,
}

impl EventEmitter<AgentEvent> for DatabaseAgent {}

/// The extension's text, with the assistant's instructions in it.
fn extension() -> String {
    let prompt = serde_json::Value::from(PROMPT).to_string();
    SOURCE.replacen("\"@PROMPT@\"", &prompt, 1)
}

/// Where its conversations are, in its folder.
fn sessions(home: &Path) -> PathBuf {
    home.join("sessions")
}

/// Its folder, extension and mailbox in the app's `data` folder.
fn install(data: &Path) -> std::io::Result<(PathBuf, Isolated, Mailbox)> {
    static LEFTOVERS: Once = Once::new();
    let home = data.join("database-agent");
    // Before anything is removed or changed: it would be somewhere else.
    for dir in [&home, &sessions(&home), &mailbox::all(&home)] {
        if dir.is_symlink() {
            let why = format!("{} is a link", dir.display());
            return Err(std::io::Error::other(why));
        }
    }
    if !cfg!(test) {
        LEFTOVERS.call_once(|| Mailbox::clear(&home));
    }
    mailbox::private_dir(&home)?;
    mailbox::private_dir(&sessions(&home))?;
    // The new ones are too: its extension sets the umask they are made with.
    #[cfg(unix)]
    for file in std::fs::read_dir(sessions(&home))? {
        use std::os::unix::fs::PermissionsExt as _;
        let file = file?;
        if file.file_type()?.is_file() {
            std::fs::set_permissions(file.path(), std::fs::Permissions::from_mode(0o600))?;
        }
    }
    let file = data.join("extensions").join("gentle-database.ts");
    crate::features::genui::write_if_changed(&file, &extension())
        .ok_or_else(|| std::io::Error::other(file.display().to_string()))?;
    let mailbox = Mailbox::create(&home)?;
    let isolated = Isolated {
        tools: &TOOLS,
        extension: file,
        mailbox_env: MAILBOX_ENV,
        mailbox: mailbox.dir().to_owned(),
        sessions: sessions(&home),
        hint: HINT,
        greeting: GREETING,
        examples: EXAMPLES,
    };
    Ok((home, isolated, mailbox))
}

/// `file` without links, if it is one of its own conversations: another one,
/// with other tools behind it, isn't opened here.
fn own(file: &Path, home: &Path) -> Option<PathBuf> {
    let file = dunce::canonicalize(file).ok()?;
    let folder = dunce::canonicalize(sessions(home)).ok()?;
    (file.is_file() && file.parent() == Some(&folder)).then_some(file)
}

impl DatabaseAgent {
    pub fn new(
        screen: WeakEntity<DatabaseScreen>,
        data: Option<PathBuf>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            screen,
            memory: Memory::new(data.as_deref()),
            window: window.window_handle(),
            data,
            focus: cx.focus_handle(),
            chat: None,
            resume: None,
            shares: Shares::default(),
        }
    }

    /// The conversation to save; the one to go on with before it opens.
    pub fn conversation(&self, cx: &App) -> Option<PathBuf> {
        match &self.chat {
            Some(chat) => chat.floating.session.read(cx).session_file(),
            None => self.resume.clone(),
        }
    }

    /// Go on with the saved conversation `file` when it opens.
    pub fn resume(&mut self, file: PathBuf) {
        self.resume = Some(file);
    }

    /// What quitting would stop.
    pub fn running_work(&self, cx: &App) -> Running {
        self.chat.as_ref().map_or_else(Running::default, |chat| {
            chat.floating.session.read(cx).running_work()
        })
    }

    pub fn is_running(&self, cx: &App) -> bool {
        !self.running_work(cx).is_empty()
    }

    /// The keyboard is in its card.
    pub fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    #[cfg(test)]
    pub(crate) fn focus(&self, window: &mut Window, cx: &mut App) {
        if let Some(chat) = &self.chat {
            chat.floating.focus(window, cx);
        }
    }

    #[cfg(test)]
    pub(crate) fn session_for_test(&self) -> Option<Entity<SessionView>> {
        Some(self.chat.as_ref()?.floating.session.clone())
    }

    /// Leave a turn running.
    #[cfg(test)]
    pub(crate) fn run_for_test(&self, window: &mut Window, cx: &mut App) {
        let start = serde_json::json!({"type": "agent_start"});
        let batch = vec![pi_rpc::Incoming::Event(start)];
        let session = self.session_for_test().unwrap();
        session.update(cx, |session, cx| {
            session.receive_for_test(batch, window, cx)
        });
    }

    /// Ask its process to end, as every tab's when the app quits; whether one
    /// was running.
    pub fn shutdown(&self, cx: &App) -> bool {
        let chat = self.chat.as_ref();
        chat.is_some_and(|chat| chat.floating.session.read(cx).shutdown_backend())
    }

    pub fn is_shown(&self) -> bool {
        let chat = self.chat.as_ref();
        chat.is_some_and(|chat| chat.floating.shown || chat.floating.popped())
    }

    /// Its card is on the screen, not in a window of its own.
    pub fn is_card_shown(&self) -> bool {
        self.chat.as_ref().is_some_and(|chat| chat.floating.shown)
    }

    /// Show it, starting it the first time, or hide it: hidden, it goes on.
    pub fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &mut self.chat {
            Some(chat) if chat.floating.popped() => return chat.floating.raise_window(cx),
            Some(chat) if chat.floating.shown => {
                chat.floating.shown = false;
                self.focus_editor(window, cx);
            }
            Some(chat) => {
                chat.floating.shown = true;
                chat.floating.focus(window, cx);
            }
            None => self.open_chat(None, window, cx),
        }
        cx.notify();
    }

    fn open_chat(&mut self, ask: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        match self.data.clone() {
            Some(data) => self.start(&data, ask, window, cx),
            None => warn(t("no data folder").into(), window, cx),
        }
    }

    /// `ask` is sent as soon as it can hear it.
    fn start(
        &mut self,
        data: &Path,
        ask: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (home, isolated, mailbox) = match install(data) {
            Ok(installed) => installed,
            Err(error) => {
                let text = Message::with_error("The assistant couldn't start: {error}", error);
                return warn(text.render(), window, cx);
            }
        };
        let resume = self.resume.take().and_then(|file| own(&file, &home));
        let session = cx.new(|cx| {
            let mut session = SessionView::new(home, ask, window, cx, false);
            session.set_isolated(isolated);
            if let Some(file) = resume {
                session.resume_when_ready(file, cx);
            }
            #[cfg(test)]
            session.suppress_backend_start();
            session.ensure_started(window, cx);
            session
        });
        let floating = FloatingAgent::new(session.clone(), true);
        floating.focus(window, cx);
        self.memory.clear();
        self.check_memory(cx);
        self.chat = Some(Chat {
            floating,
            conversation: session.read(cx).conversation(),
            seen: None,
            _calls: Self::follow_calls(mailbox.dir().to_owned(), cx),
            _mailbox: mailbox,
            _events: cx.subscribe(&session, Self::on_event),
        });
    }

    /// Answer the tools' calls for as long as the session lives.
    fn follow_calls(dir: PathBuf, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL).await;
                let from = dir.clone();
                let calls = cx.background_spawn(async move { mailbox::take(&from) });
                let calls = calls.await;
                if calls.is_empty() {
                    continue;
                }
                let Ok(window) = this.read_with(cx, |this, _| this.window) else {
                    return;
                };
                let mut answers = Vec::new();
                for call in calls {
                    let (id, request) = call.parts();
                    let answer = cx.update_window(window, |_, window, cx| {
                        this.update(cx, |this, cx| this.answer(request, window, cx))
                    });
                    let gone =
                        || Task::ready(Err("The Database screen's window was closed.".into()));
                    answers.push((id, answer.ok().and_then(Result::ok).unwrap_or_else(gone)));
                }
                // They are all being looked for by now.
                for (id, answer) in answers {
                    let (to, answer) = (dir.clone(), answer.await);
                    cx.background_spawn(async move { mailbox::answer(&to, &id, answer) })
                        .await;
                }
            }
        })
    }

    fn answer(
        &mut self,
        request: Result<Request, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Result<String, String>> {
        let request = match request {
            Ok(Request::Start) => return self.start_memory(cx),
            Ok(Request::Recall(recall)) => return self.recall(recall, cx),
            Ok(Request::Remember(note)) => return self.remember(note, cx),
            Ok(request) => request,
            Err(why) => return Task::ready(Err(why)),
        };
        let (Some(screen), Some(chat)) = (self.screen.upgrade(), &mut self.chat) else {
            return Task::ready(Err("The Database screen was closed.".into()));
        };
        let view = screen.read(cx).view();
        let reads = request == Request::Screen;
        let answer = desk::answer(&view, request, &self.shares, &mut chat.seen, window, cx);
        if let (true, Ok(told)) = (reads, &answer) {
            self.memory.shared.read(told);
        }
        cx.notify();
        Task::ready(answer)
    }

    fn on_event(
        &mut self,
        session: Entity<SessionView>,
        event: &SessionEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            SessionEvent::ChromeChanged => {
                let now = session.read(cx).conversation();
                if let Some(chat) = &mut self.chat
                    && chat.conversation != now
                {
                    // Another conversation hasn't read anything yet.
                    (chat.conversation, chat.seen) = (now, None);
                }
                cx.emit(AgentEvent::Changed);
                cx.notify();
            }
            SessionEvent::OpenProviders => cx.emit(AgentEvent::OpenProviders),
            SessionEvent::Notice { level, message } => cx.emit(AgentEvent::Notice {
                level: *level,
                message: message.clone(),
            }),
            SessionEvent::Alert(alert) => cx.emit(AgentEvent::Alert(*alert)),
            SessionEvent::CloseRequested => self.end(cx),
            // What only an agent with a workspace, a shell or commands asks.
            SessionEvent::OpenCodexAccounts(_)
            | SessionEvent::OpenScreen(_)
            | SessionEvent::Effort(_)
            | SessionEvent::DesignCanvas(_)
            | SessionEvent::Device(_)
            | SessionEvent::DeviceCommand(_)
            | SessionEvent::OpenWeb(_)
            | SessionEvent::AgentWeb(_)
            | SessionEvent::OpenFile { .. }
            | SessionEvent::NewInWorkspace => {}
        }
    }

    /// Its process stops; the next one starts another conversation.
    fn end(&mut self, cx: &mut Context<Self>) {
        if let Some(chat) = self.chat.take() {
            chat.floating.close_window(cx);
            chat.floating.session.read(cx).shutdown_backend();
            self.memory.clear();
        }
        cx.emit(AgentEvent::Changed);
        cx.notify();
    }

    fn pop_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = &mut self.chat else {
            return;
        };
        chat.floating.pop_out(
            t(SUBTITLE),
            window,
            cx,
            |this, event, window, cx| match event {
                AgentWindowEvent::Dock => {
                    if let Some(chat) = &mut this.chat {
                        chat.floating.docked(window, cx);
                        cx.notify();
                    }
                }
                AgentWindowEvent::End => this.end(cx),
            },
        );
        cx.notify();
    }

    /// The screen is drawn in `window` from now on, and its card with it.
    pub fn move_to_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.window = window.window_handle();
        if let Some(chat) = &mut self.chat {
            if chat.floating.popped() {
                // Its window answers to the one the screen left.
                chat.floating.close_window(cx);
                chat.floating.docked(window, cx);
            } else {
                let session = chat.floating.session.clone();
                session.update(cx, |session, cx| session.move_to_window(window, cx));
            }
        }
        cx.notify();
    }

    /// The screen may be what is being updated: afterwards.
    fn focus_editor(&self, window: &mut Window, cx: &mut Context<Self>) {
        let screen = self.screen.clone();
        window.defer(cx, move |window, cx| {
            if let Some(screen) = screen.upgrade() {
                let view = screen.read(cx).view();
                view.update(cx, |view, cx| view.focus_content(window, cx));
            }
        });
    }

    /// Whether it can read the result and the messages that a query shows;
    /// `None` when there is none.
    pub(super) fn can_read(&self, place: shares::Place, query: &Query) -> [Option<bool>; 2] {
        let results = &query.results;
        let [rows, messages] = self.shares.read(place, query);
        [
            (results.shown < results.sets.len()).then_some(rows.is_some()),
            shares::has_messages(query).then_some(messages.is_some()),
        ]
    }

    /// Share one of the two, or take only that one back.
    pub(super) fn turn_share(&mut self, what: Shared, cx: &mut Context<Self>) {
        let Some(screen) = self.screen.upgrade() else {
            return;
        };
        let view = screen.read(cx).view();
        let Some(place) = desk::shown(&view, cx) else {
            return;
        };
        let [rows, said] = self.can_read(place, view.read(cx).query());
        match (what, rows, said) {
            (Shared::Result, Some(true), _) => self.shares.stop_result(place),
            (Shared::Messages, _, Some(true)) => self.shares.stop_messages(place),
            (Shared::Result, ..) => self.share_result(cx),
            (Shared::Messages, ..) => self.share_messages(cx),
        }
        cx.notify();
    }

    /// Let it read the rows that the grid shows, until its filter changes or
    /// another result shows.
    pub fn share_result(&mut self, cx: &mut Context<Self>) {
        self.share(cx, |shares, place, query, watch, cx| {
            shares.share_result(place, query, watch, cx);
        });
    }

    /// Let it read what the shown query's last run said.
    pub fn share_messages(&mut self, cx: &mut Context<Self>) {
        self.share(cx, |shares, place, query, watch, _| {
            shares.share_messages(place, query, watch);
        });
    }

    /// Let it read the plan shown, which goes in `text`, until another plan or
    /// statement shows, and ask it to explain it.
    pub(super) fn explain_plan(
        &mut self,
        text: Arc<str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.share(cx, |shares, place, query, watch, _| {
            shares.share_plan(place, query, text, watch);
        });
        match &mut self.chat {
            Some(chat) => {
                let session = chat.floating.session.clone();
                let heard = session.update(cx, |session, cx| {
                    let ready = session.remote_ready();
                    if ready {
                        session.run_prompt(t(EXPLAIN).into(), cx);
                    }
                    ready
                });
                if !heard {
                    // It is still starting, or couldn't: to be sent by hand.
                    let composer = session.read(cx).composer();
                    composer.update(cx, |composer, cx| {
                        composer.set_value(t(EXPLAIN), window, cx);
                    });
                }
                if chat.floating.popped() {
                    chat.floating.raise_window(cx);
                } else {
                    chat.floating.shown = true;
                }
            }
            None => self.open_chat(Some(t(EXPLAIN).into()), window, cx),
        }
        if self.chat.is_none() {
            // Nobody to read it, nor a card to take it back from.
            self.stop_sharing(cx);
        }
        cx.notify();
    }

    /// What it already read stays in the conversation.
    pub fn stop_sharing(&mut self, cx: &mut Context<Self>) {
        self.share(cx, |shares, place, _, _, _| shares.stop(place));
    }

    fn share(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Shares, shares::Place, &Query, Subscription, &App),
    ) {
        if let Some(screen) = self.screen.upgrade() {
            let view = screen.read(cx).view();
            if let Some(place) = desk::shown(&view, cx) {
                let watch = cx.observe(&view, |this, view, cx| {
                    let queries = &view.read(cx).queries;
                    if this.shares.settle(view.entity_id(), queries) {
                        cx.notify();
                    }
                });
                change(&mut self.shares, place, view.read(cx).query(), watch, cx);
            }
        }
        cx.notify();
    }

    /// What the card says it can read of a query.
    fn told(&self, place: shares::Place, query: &Query) -> String {
        let [rows, messages] = self.shares.read(place, query);
        let text = match (rows, messages) {
            (Some(_), Some(_)) => t("It can read {rows} of result {number}, and the messages."),
            (Some(_), None) => t("It can read {rows} of result {number}."),
            (None, Some(_)) => t("It can read the messages."),
            (None, None) => t("It doesn't see rows or messages."),
        };
        let mut text = text
            .replace("{rows}", &rows_label(rows.map_or(0, Share::count)))
            .replace("{number}", &(query.results.shown + 1).to_string());
        if self.shares.read_plan(place, query).is_some() {
            text.push(' ');
            text += t("It can read this plan.");
        }
        text
    }

    /// What of the shown query is shared, and what could be.
    fn render_sharing(&self, lacks_model: bool, cx: &mut Context<Self>) -> Option<Div> {
        let view = self.screen.upgrade()?.read(cx).view();
        let place = desk::shown(&view, cx);
        let query = view.read(cx).query();
        let [result, messages] = place.map_or([None, None], |place| self.can_read(place, query));
        let rows_shared = result == Some(true);
        let said_shared = messages == Some(true);
        let plan_shared = place.is_some_and(|place| self.shares.read_plan(place, query).is_some());
        let told = place.map(|place| self.told(place, query));
        let told = told.unwrap_or_else(|| t("It doesn't see rows or messages.").into());

        type Press = fn(&mut DatabaseAgent, &mut Context<DatabaseAgent>);
        let button = |id: &'static str, label: &'static str, press: Press| {
            Button::new(id)
                .debug_selector(move || id.into())
                .ghost()
                .xsmall()
                .label(label)
                .on_click(cx.listener(move |this, _, _, cx| press(this, cx)))
        };
        let line = h_flex()
            .flex_wrap()
            .gap_1()
            .child(div().flex_1().child(told))
            .when(result == Some(false), |line| {
                let id = "database-agent-share-result";
                line.child(button(id, t("Share result"), Self::share_result))
            })
            .when(messages == Some(false), |line| {
                let id = "database-agent-share-messages";
                line.child(button(id, t("Share messages"), Self::share_messages))
            })
            .when(rows_shared || said_shared || plan_shared, |line| {
                let id = "database-agent-stop-sharing";
                line.child(button(id, t("Stop sharing"), Self::stop_sharing))
            });
        Some(
            div()
                .flex_none()
                .px_3()
                .pb_2()
                .text_size(rems(11. / 16.))
                .text_color(ui::muted())
                .when(lacks_model, |strip| {
                    let text = "Your usual model isn't available in this chat, which loads no extensions. Choose another one above.";
                    strip.child(div().pb_1().text_color(ui::warning()).child(t(text)))
                })
                .child(line)
                .child(self.render_memory(cx)),
        )
    }
}

impl Render for DatabaseAgent {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(floating) = (self.chat.as_ref())
            .map(|chat| &chat.floating)
            .filter(|floating| floating.shown)
        else {
            // Hidden or in its own window, its notes are still to be seen.
            let notes = self.render_notes(cx).map(|notes| {
                notes
                    .absolute()
                    .right_3()
                    .bottom_3()
                    .w(px(AGENT_W))
                    .pt_2()
                    .rounded_xl()
                    .bg(ui::popover_bg())
                    .occlude()
            });
            return match notes {
                Some(notes) => notes.into_any_element(),
                None => div().absolute().into_any_element(),
            };
        };
        let lacks_model = floating.session.read(cx).lacks_model();
        floating
            .card(
                [
                    "database-agent-card",
                    "database-agent-hide",
                    "database-agent-pop-out",
                    "database-agent-close",
                ],
                t(SUBTITLE),
                cx.listener(|this, _, window, cx| this.toggle(window, cx)),
                cx.listener(|this, _, window, cx| this.pop_out(window, cx)),
                cx.listener(|this, _, window, cx| {
                    this.end(cx);
                    this.focus_editor(window, cx);
                }),
                cx,
            )
            .debug_selector(|| "database-agent-card".into())
            .track_focus(&self.focus)
            .children(self.render_notes(cx))
            .children(self.render_sharing(lacks_model, cx))
            .absolute()
            .top_3()
            .right_3()
            .bottom_3()
            .w(px(AGENT_W))
            .into_any_element()
    }
}
