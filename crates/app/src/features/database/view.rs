//! `DatabaseView`: the pane's state, what the driver tells it and the shape of
//! the pane. Without a connection it shows the saved ones; with one, or after
//! losing it, the script over its results.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use async_channel::Receiver;
use gentle_core::sql::connection::{Auth, Connection};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::input::Editor;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::connections::{Connections, Secret};
use super::driver::{Driver, Event, Problem, ProblemKind, Session};
use super::explorer::{self, Explorer};
use super::results::{Entry, Results};
use super::script::{Encoding, Script};
use super::store;
use crate::features::workspaces::SavedDatabase;
use crate::shared::i18n::t;
use crate::shared::pane::{PaneItem, PaneKind};
use crate::shared::{floating, ui};

actions!(
    database,
    [
        /// Run the selection, or the whole script.
        RunScript,
        SaveScript,
        /// Copy the grid's selected cell.
        CopyCell
    ]
);

const CONTEXT: &str = "GentleDatabase";
/// The results' grid.
pub(super) const GRID: &str = "GentleDatabaseGrid";

pub fn bind_keys(cx: &mut App) {
    let key = |mac, other| {
        if cfg!(target_os = "macos") {
            mac
        } else {
            other
        }
    };
    let run = key("cmd-enter", "ctrl-enter");
    cx.bind_keys([
        KeyBinding::new(run, RunScript, Some(CONTEXT)),
        // The editor's own meaning for it, a new line, gives way.
        KeyBinding::new(run, RunScript, Some("GentleDatabase > Input")),
        KeyBinding::new("f5", RunScript, Some(CONTEXT)),
        KeyBinding::new(key("cmd-s", "ctrl-s"), SaveScript, Some(CONTEXT)),
        KeyBinding::new(key("cmd-c", "ctrl-c"), CopyCell, Some(GRID)),
    ]);
    explorer::bind_keys(cx);
}

pub enum DatabaseEvent {
    /// The connection or the file changed: the title, and what is saved.
    Changed,
}

/// The pane's connection to a server. Dropping it closes it.
pub(super) enum Link {
    Off,
    Connecting {
        connection: Connection,
        /// `None` while the saved password is read.
        driver: Option<Driver>,
        /// What to save once it connects.
        keep: Option<Secret>,
        password: String,
        _work: Task<()>,
    },
    On {
        connection: Connection,
        driver: Driver,
        session: Session,
        /// The editor's last run left a transaction open.
        open_transaction: bool,
        /// For the pane's other connections to the same server. The driver
        /// keeps its own copy as long as it is connected.
        password: String,
        _work: Task<()>,
    },
}

/// Opens a connection; the tests' answers with a server they play.
pub(super) type Dial = Rc<dyn Fn(Connection, String) -> (Driver, Receiver<Event>)>;

/// Opens connections to one server, wherever the pane goes meanwhile.
#[derive(Clone)]
pub(super) struct Origin {
    pub(super) connection: Connection,
    password: String,
    dial: Dial,
}

impl Origin {
    pub(super) fn dial(&self) -> (Driver, Receiver<Event>) {
        (self.dial)(self.connection.clone(), self.password.clone())
    }

    /// In `master`: the login's own database may be the one that can't be
    /// opened.
    pub(super) fn dial_master(&self) -> (Driver, Receiver<Event>) {
        let connection = Connection {
            database: "master".into(),
            ..self.connection.clone()
        };
        (self.dial)(connection, self.password.clone())
    }
}

impl Link {
    pub(super) fn session(&self) -> Option<&Session> {
        match self {
            Self::On { session, .. } => Some(session),
            _ => None,
        }
    }

    pub(super) fn is_connecting(&self) -> bool {
        matches!(self, Self::Connecting { .. })
    }
}

/// The script that is running.
pub(super) struct Run {
    pub(super) started: Instant,
    /// The editor's line its text started at.
    pub(super) first: usize,
    pub(super) stopping: bool,
}

/// Why there is no connection, when it isn't the person's choice.
pub(super) enum Trouble {
    Refused(Problem),
    Lost(Problem),
}

/// Dragging a divider of the pane: between the script and its results
/// (`Vertical`), or between the explorer and both (`Horizontal`).
#[derive(Clone, Copy)]
pub(super) struct Divider {
    pub(super) view: EntityId,
    pub(super) along: Axis,
}

impl Divider {
    pub(super) fn handle(self, id: &'static str) -> Stateful<Div> {
        let side = self.along == Axis::Horizontal;
        div()
            .id(id)
            .debug_selector(move || id.into())
            .group(id)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .when(side, |d| d.w(px(6.)).h_full().cursor_col_resize())
            .when(!side, |d| d.h(px(6.)).w_full().cursor_row_resize())
            .on_drag(self, |drag, _, _, cx| cx.new(|_| *drag))
            .child(floating::divider_handle(id, side))
    }
}

impl Render for Divider {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub struct DatabaseView {
    focus: FocusHandle,
    /// Where file dialogs start.
    pub(super) cwd: PathBuf,
    pub(super) connections: Connections,
    /// The id saved with the pane, kept even while the list can't be read.
    pub(super) selected: Option<String>,
    /// The one `link` uses, or used last.
    pub(super) connection: Option<Connection>,
    pub(super) link: Link,
    pub(super) trouble: Option<Trouble>,
    /// Show the saved connections instead of the script.
    pub(super) picking: bool,
    pub(super) script: Script,
    pub(super) results: Results,
    pub(super) run: Option<Run>,
    pub(super) dial: Dial,
    /// Each form's running script holds a copy.
    pub(super) forms_at_work: Rc<()>,
    /// The script's share of the height it splits with the results.
    share: f32,
    pub(super) explorer: Explorer,
    _focused: Subscription,
}

impl EventEmitter<DatabaseEvent> for DatabaseView {}

impl DatabaseView {
    pub fn pane(cwd: PathBuf, window: &mut Window, cx: &mut App) -> PaneItem {
        let file = store::path().map_err(|e| e.to_string());
        Self::pane_with_store(cwd, file, window, cx)
    }

    pub(super) fn pane_with_store(
        cwd: PathBuf,
        file: Result<PathBuf, String>,
        window: &mut Window,
        cx: &mut App,
    ) -> PaneItem {
        let view = cx.new(|cx| Self::with_store(cwd, file, window, cx));
        let (title, unsaved) = (view.clone(), view.clone());
        PaneItem {
            kind: PaneKind::Database,
            focus: view.focus_handle(cx),
            view: view.into(),
            title: Rc::new(move |cx| title.read(cx).title()),
            unsaved: Some(Rc::new(move |cx| unsaved.read(cx).script.unsaved)),
        }
    }

    /// `file` holds the saved connections.
    pub(super) fn with_store(
        cwd: PathBuf,
        file: Result<PathBuf, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        Self {
            cwd,
            connections: Connections::new(file),
            selected: None,
            connection: None,
            link: Link::Off,
            trouble: None,
            picking: true,
            script: Script::new(String::new(), None, Encoding::default(), window, cx),
            results: Results::new(),
            run: None,
            dial: Rc::new(Driver::connect),
            forms_at_work: Rc::default(),
            share: 0.5,
            explorer: Explorer::new(window, cx),
            _focused: cx.on_focus(&focus, window, |this, window, cx| {
                if !this.picking {
                    this.focus_editor(window, cx);
                }
            }),
            focus,
        }
    }

    fn focus_editor(&self, window: &mut Window, cx: &mut Context<Self>) {
        (self.script.editor).update(cx, |editor, cx| editor.focus(window, cx));
    }

    /// The tab's title: the file, else the connection, marked when unsaved.
    pub fn title(&self) -> SharedString {
        let file = self.script.file.as_ref();
        let name = match (file.and_then(|f| f.file_name()), &self.connection) {
            (Some(name), _) => name.to_string_lossy().into_owned(),
            (None, Some(connection)) => format!("{} · {}", connection.title(), t("Database")),
            (None, None) => t("Database").to_owned(),
        };
        if self.script.unsaved {
            format!("{name} •").into()
        } else {
            name.into()
        }
    }

    /// Whether a script, the editor's or a form's, is running, which closing
    /// the pane would stop.
    pub fn is_running(&self) -> bool {
        self.run.is_some() || Rc::strong_count(&self.forms_at_work) > 1
    }

    /// Whether the script's session has a transaction open, which closing the
    /// pane would undo.
    pub fn has_open_transaction(&self) -> bool {
        matches!(
            self.link,
            Link::On {
                open_transaction: true,
                ..
            }
        )
    }

    /// Never the script's text: it may hold passwords.
    pub fn snapshot(&self) -> SavedDatabase {
        SavedDatabase {
            connection: self.selected.clone(),
            file: self.script.file.clone(),
        }
    }

    /// Select what was saved, without connecting.
    pub fn restore(&mut self, saved: &SavedDatabase, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = saved.connection.clone();
        self.connection = (saved.connection.as_deref())
            .and_then(|id| self.connections.find(id))
            .cloned();
        if let Some(path) = saved.file.clone() {
            self.load_script(path, window, cx);
        }
        cx.notify();
    }

    /// Connect with `password`; the pane then follows the driver's events.
    pub(super) fn open_link(
        &mut self,
        connection: Connection,
        password: String,
        keep: Option<Secret>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let opened = (self.dial)(connection.clone(), password.clone());
        self.follow(connection, password, opened, keep, window, cx);
    }

    /// The server the pane is on now.
    pub(super) fn origin(&self) -> Option<Origin> {
        match &self.link {
            Link::On {
                connection,
                password,
                ..
            } => Some(Origin {
                connection: connection.clone(),
                password: password.clone(),
                dial: self.dial.clone(),
            }),
            _ => None,
        }
    }

    /// Another connection to the server the pane is on, so that what it does
    /// neither waits for the script nor shares its session.
    pub(super) fn dial_again(&self) -> Option<(Driver, Receiver<Event>)> {
        self.origin().map(|origin| origin.dial())
    }

    pub(super) fn follow(
        &mut self,
        connection: Connection,
        password: String,
        (driver, events): (Driver, Receiver<Event>),
        keep: Option<Secret>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let work = cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let mut batch = vec![event];
                while let Ok(event) = events.try_recv() {
                    batch.push(event);
                }
                let alive = this.update_in(cx, |this, window, cx| {
                    for event in batch {
                        this.on_event(event, window, cx);
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        self.trouble = None;
        self.close_explorer();
        self.link = Link::Connecting {
            connection,
            driver: Some(driver),
            keep,
            password,
            _work: work,
        };
        cx.notify();
    }

    fn on_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Connected(session) => self.connected(session, window, cx),
            Event::Refused(problem) => {
                self.link = Link::Off;
                self.trouble = Some(Trouble::Refused(problem));
            }
            Event::Result(set) => self.add_result(set, window, cx),
            Event::Affected(rows) => self.results.say(Entry::Affected(rows)),
            Event::Message(mut message) => {
                let first = self.run.as_ref().map_or(0, |run| run.first);
                message.line = message.line.map(|line| first + line);
                self.results.say(Entry::Said(message));
            }
            Event::Finished(finished) => {
                if let Link::On {
                    session,
                    open_transaction,
                    ..
                } = &mut self.link
                {
                    session.database.clone_from(&finished.database);
                    *open_transaction = finished.open_transaction;
                }
                self.run = None;
                self.results.finish(finished);
            }
            Event::Lost(problem) => {
                self.link = Link::Off;
                self.close_explorer();
                self.run = None;
                self.trouble = Some(Trouble::Lost(problem));
            }
        }
    }

    fn connected(&mut self, session: Session, window: &mut Window, cx: &mut Context<Self>) {
        let Link::Connecting {
            connection,
            driver: Some(driver),
            keep,
            password,
            _work,
        } = std::mem::replace(&mut self.link, Link::Off)
        else {
            return;
        };
        let focused = self.focus.contains_focused(window, cx);
        self.link = Link::On {
            connection: connection.clone(),
            driver,
            session,
            open_transaction: false,
            password,
            _work,
        };
        self.open_explorer(window, cx);
        self.select(&connection, cx);
        self.picking = false;
        // With it goes the password that was typed.
        self.connections.form = None;
        if let Some(secret) = keep {
            self.remember(&connection, secret, window, cx);
        }
        if focused {
            self.focus_editor(window, cx);
        }
    }

    pub(super) fn select(&mut self, connection: &Connection, cx: &mut Context<Self>) {
        self.selected = Some(connection.id.clone());
        self.connection = Some(connection.clone());
        cx.emit(DatabaseEvent::Changed);
    }

    /// Asks first when a script is running or left a transaction open.
    fn disconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (title, text, ok) = if self.run.is_some() {
            (
                "Stop the script and disconnect?",
                "What it already did outside a transaction stays.",
                "Stop and disconnect",
            )
        } else if self.has_open_transaction() {
            (
                "Disconnect with an open transaction?",
                "Its changes are undone. Run COMMIT first to keep them.",
                "Disconnect",
            )
        } else {
            return self.disconnect_now(cx);
        };
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            alert
                .title(t(title))
                .description(t(text))
                .ok_text(t(ok))
                .cancel_text(t("Cancel"))
                .ok_variant(ButtonVariant::Danger)
                .show_cancel(true)
                .on_ok(move |_, _, cx| {
                    let _ = this.update(cx, |this, cx| this.disconnect_now(cx));
                    true
                })
        });
    }

    fn disconnect_now(&mut self, cx: &mut Context<Self>) {
        self.link = Link::Off;
        self.close_explorer();
        self.run = None;
        self.pick(cx);
    }

    /// Show the saved connections, as they are on disk now.
    pub(super) fn pick(&mut self, cx: &mut Context<Self>) {
        self.connections.reload();
        self.picking = true;
        cx.notify();
    }

    /// Whether leaving the connections shows something.
    pub(super) fn has_script(&self, cx: &App) -> bool {
        self.script.file.is_some() || !self.script.is_blank(cx) || !self.results.sets.is_empty()
    }

    fn render_header(&self, cx: &mut Context<Self>) -> Div {
        let bar = h_flex().flex_none().px_4().pt_2().gap_2().overflow_hidden();
        let name = |connection: &Connection| {
            div()
                .flex_none()
                .max_w(relative(0.5))
                .truncate()
                .text_size(rems(13. / 16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(connection.title().to_owned())
        };
        let Link::On {
            connection,
            session,
            ..
        } = &self.link
        else {
            let connecting = self.link.is_connecting();
            let connect = match self.trouble {
                Some(Trouble::Lost(_)) => t("Reconnect"),
                _ => t("Connect"),
            };
            return bar
                .children(self.connection.as_ref().map(name))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(ui::muted())
                        .child(t("Not connected")),
                )
                .child(
                    Button::new("database-connections")
                        .ghost()
                        .xsmall()
                        .label(t("Connections…"))
                        .disabled(connecting)
                        .on_click(cx.listener(|this, _, _, cx| this.pick(cx))),
                )
                .children(self.connection.clone().map(|connection| {
                    Button::new("database-reconnect")
                        .debug_selector(|| "database-reconnect".into())
                        .primary()
                        .xsmall()
                        .label(connect)
                        .loading(connecting)
                        .disabled(connecting)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.connect_saved(connection.clone(), window, cx);
                        }))
                }))
                .children(connecting.then(|| self.render_cancel(cx)));
        };
        let about = [&session.login, &session.database, &session.version].map(String::as_str);
        let about = about.join(" · ");
        bar.child(name(connection))
            .when(connection.production, |bar| bar.child(production_chip()))
            .child(
                div()
                    .id("database-session")
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(ui::muted())
                    .child(about.clone())
                    .tooltip(move |window, cx| ui::tooltip(about.clone()).build(window, cx)),
            )
            .child(
                Button::new("database-disconnect")
                    .debug_selector(|| "database-disconnect".into())
                    .ghost()
                    .xsmall()
                    .label(t("Disconnect"))
                    .on_click(cx.listener(|this, _, window, cx| this.disconnect(window, cx))),
            )
    }

    pub(super) fn render_cancel(&self, cx: &mut Context<Self>) -> Button {
        Button::new("database-connect-cancel")
            .debug_selector(|| "database-connect-cancel".into())
            .ghost()
            .xsmall()
            .label(t("Cancel"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.link = Link::Off;
                cx.notify();
            }))
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> Div {
        let running = self.run.is_some();
        let stopping = self.run.as_ref().is_some_and(|run| run.stopping);
        let keys = ui::platform_shortcut("⌘↩", "Ctrl+Enter");
        let file = self.script.file.as_ref().and_then(|file| file.file_name());
        h_flex()
            .flex_none()
            .px_4()
            .py_2()
            .gap_1()
            .overflow_hidden()
            .children(self.render_explorer_toggle(cx))
            .child(
                Button::new("database-run")
                    .debug_selector(|| "database-run".into())
                    .primary()
                    .xsmall()
                    .icon(Icon::new(IconName::Play))
                    .label(t("Run"))
                    .tooltip(
                        t("Run the selection, or everything ({shortcut} or F5)")
                            .replace("{shortcut}", keys),
                    )
                    .disabled(running || self.link.session().is_none())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.run_script(&RunScript, window, cx);
                    })),
            )
            .child(
                Button::new("database-stop")
                    .danger()
                    .outline()
                    .xsmall()
                    .icon(Icon::new(IconName::Square))
                    .label(t("Stop"))
                    .disabled(!running || stopping)
                    .on_click(cx.listener(|this, _, _, cx| this.stop_script(cx))),
            )
            .child(
                Button::new("database-open")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::FolderOpen))
                    .tooltip(t("Open a SQL script"))
                    .on_click(cx.listener(|this, _, window, cx| this.open_script(window, cx))),
            )
            .child(
                Button::new("database-save")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::Save))
                    .tooltip(
                        t("Save ({shortcut})")
                            .replace("{shortcut}", ui::platform_shortcut("⌘S", "Ctrl+S")),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.save_script(&SaveScript, window, cx);
                    })),
            )
            .children(file.map(|name| {
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(ui::muted())
                    .child(name.to_string_lossy().into_owned())
            }))
            .when(self.script.unsaved, |bar| {
                bar.child(
                    div()
                        .flex_none()
                        .size(rems(7. / 16.))
                        .rounded_full()
                        .bg(ui::accent()),
                )
            })
    }

    /// Why the connection failed or ended, in plain words, over the server's
    /// or the driver's own.
    pub(super) fn render_trouble(&self) -> Option<Div> {
        let (text, problem) = match self.trouble.as_ref()? {
            Trouble::Refused(problem) => (refused(problem.kind), problem),
            Trouble::Lost(problem) => (lost(problem.kind), problem),
        };
        Some(
            ui::card()
                .flex_none()
                .p_3()
                .gap_2()
                .border_color(ui::danger().opacity(0.35))
                .child(
                    h_flex()
                        .items_start()
                        .gap_2()
                        .child(
                            Icon::new(IconName::CircleAlert)
                                .small()
                                .text_color(ui::danger()),
                        )
                        .child(div().flex_1().min_w_0().text_sm().child(t(text))),
                )
                .child(
                    ui::well_box()
                        .px_3()
                        .py_2()
                        .text_color(ui::muted())
                        .child(problem.detail.clone()),
                ),
        )
    }

    fn render_script(&self, cx: &mut Context<Self>) -> Div {
        let view = cx.entity_id();
        let along = Axis::Vertical;
        let part = |share: f32, child: AnyElement| {
            div()
                .flex()
                .flex_basis(px(0.))
                .flex_grow(share)
                .flex_shrink(1.)
                .min_h_0()
                .w_full()
                .child(child)
        };
        let editor = Editor::new(&self.script.editor)
            .appearance(false)
            .font_family(ui::mono())
            .text_size(ui::code_rems(12.5))
            .size_full();
        let script = v_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<Divider>, _, cx| {
                    let drag = event.drag(cx);
                    if drag.view == view && drag.along == along {
                        let at = event.event.position.y - event.bounds.top();
                        let share = at / event.bounds.size.height;
                        this.share = share.clamp(0.1, 0.9);
                        cx.notify();
                    }
                }),
            )
            .child(part(self.share, editor.into_any_element()))
            .child(Divider { view, along }.handle("database-divider"))
            .child(part(
                1. - self.share,
                self.render_results(cx).into_any_element(),
            ));
        v_flex()
            .size_full()
            .min_h_0()
            .child(self.render_header(cx))
            .children(self.render_trouble().map(|card| card.mx_4().mt_2()))
            .child(self.render_toolbar(cx))
            .child(self.beside_explorer(script, cx))
    }
}

/// The sign-in of a connection, as its row shows it.
pub(super) fn sign_in(auth: &Auth) -> &str {
    match auth {
        Auth::Sql { user } => user,
        Auth::Windows => t("Windows / Active Directory"),
    }
}

pub(super) fn production_chip() -> Div {
    ui::chip(t("Production"), ui::warning()).flex_none()
}

pub(super) fn connecting_line(server: &str) -> Div {
    h_flex()
        .min_w_0()
        .gap_2()
        .text_sm()
        .text_color(ui::muted())
        .child(Spinner::new().small())
        .child(
            div()
                .truncate()
                .child(t("Connecting to {server}…").replace("{server}", server)),
        )
}

/// Why connecting failed.
fn refused(kind: ProblemKind) -> &'static str {
    match kind {
        ProblemKind::Login => {
            "The server refused the sign-in. Check the user, the password and the database."
        }
        ProblemKind::Certificate => {
            "This computer can't verify the server's certificate. If you know the server, edit the connection and turn on “Trust the server certificate”."
        }
        ProblemKind::Unreachable => {
            "The server can't be reached. Check its name and port, that it accepts remote TCP/IP connections and that no firewall blocks them."
        }
        ProblemKind::Kerberos if cfg!(windows) => {
            "Windows couldn't sign you in to this server. Check that your account can use it."
        }
        ProblemKind::Kerberos => {
            "There is no valid Kerberos ticket for this server. Get one with “kinit user@DOMAIN” in a terminal and connect again."
        }
        ProblemKind::Timeout => "The server took too long to answer.",
        ProblemKind::SilentLoop | ProblemKind::Other => "The connection failed.",
    }
}

/// Why a working connection ended.
fn lost(kind: ProblemKind) -> &'static str {
    match kind {
        ProblemKind::SilentLoop => {
            "The connection closed: the driver stops a script after 10,000 statements in a row that answer nothing, like a loop of assignments. Changes made outside a transaction stay."
        }
        _ => {
            "The connection was lost. Changes made outside a transaction stay; an open transaction was undone."
        }
    }
}

impl Focusable for DatabaseView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for DatabaseView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.explorer.sync_language(window, cx);
        let page = if self.picking {
            self.render_connections(cx)
        } else {
            self.render_script(cx)
        };
        div()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::run_script))
            .on_action(cx.listener(Self::save_script))
            .relative()
            .size_full()
            .min_h_0()
            .child(self.explorer.measure(cx))
            .child(page)
    }
}

/// A notice about the pane, kept out of its content.
pub(super) fn warn(text: String, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::warning(text), cx);
}
