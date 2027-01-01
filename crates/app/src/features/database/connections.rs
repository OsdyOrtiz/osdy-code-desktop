//! The saved connections and the form that creates, edits and opens one.

use std::path::PathBuf;

use gentle_core::sql::connection::{Auth, Connection, Encryption, Environment, Invalid, Tone};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::environment;
use super::memory_project::MemoryProject;
use super::store;
use super::tabs::tab_frame;
use super::view::{DatabaseView, Link, ViewEvent, connecting_line, sign_in, trouble_card, warn};
use crate::shared::i18n::{Message, t};
use crate::shared::ui;

/// What to do with a connection's saved password. Never `Debug`.
pub(super) enum Secret {
    /// Leave the saved one.
    Keep,
    Save(String),
    Forget,
}

pub(super) struct Connections {
    /// The file they are saved in, or why there is none.
    pub(super) file: Result<PathBuf, String>,
    pub(super) list: Vec<Connection>,
    /// The file can't be read: nothing is saved over it.
    pub(super) broken: Option<String>,
    pub(super) form: Option<Form>,
}

impl Connections {
    pub(super) fn new(file: Result<PathBuf, String>) -> Self {
        let mut this = Self {
            file,
            list: Vec::new(),
            broken: None,
            form: None,
        };
        this.reload();
        this
    }

    pub(super) fn reload(&mut self) {
        let read =
            (self.file.clone()).and_then(|file| store::load(&file).map_err(|e| format!("{e:#}")));
        match read {
            Ok(list) => (self.list, self.broken) = (list, None),
            Err(error) => self.broken = Some(error),
        }
    }

    pub(super) fn find(&self, id: &str) -> Option<&Connection> {
        self.list.iter().find(|connection| connection.id == id)
    }

    /// Change the list on disk.
    fn update(&mut self, change: impl FnOnce(&mut Vec<Connection>)) -> Result<(), String> {
        let saved = (self.file.clone())
            .and_then(|file| store::update(&file, change).map_err(|e| format!("{e:#}")));
        match saved {
            Ok(list) => (self.list, self.broken) = (list, None),
            Err(error) => {
                // Unreadable, or it couldn't be written.
                self.reload();
                return Err(error);
            }
        }
        Ok(())
    }
}

/// A field the form can point at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Field {
    Server,
    User,
    Password,
}

pub(super) struct Form {
    /// The connection's id: a new one until it is saved.
    id: String,
    pub(super) name: Entity<InputState>,
    pub(super) server: Entity<InputState>,
    pub(super) user: Entity<InputState>,
    pub(super) password: Entity<InputState>,
    database: Entity<InputState>,
    windows: bool,
    encryption: Encryption,
    trust: bool,
    environment: Option<Environment>,
    tone: Tone,
    /// Keep the password in the credential store.
    pub(super) remember: bool,
    pub(super) wrong: Option<(Field, String)>,
    pub(super) memory: MemoryProject,
    _submit: Vec<Subscription>,
}

impl Form {
    fn new(
        of: Option<&Connection>,
        window: &mut Window,
        cx: &mut Context<DatabaseView>,
    ) -> Option<Self> {
        let id = match of {
            Some(connection) => connection.id.clone(),
            None => format!("{:016x}", getrandom::u64().ok()?),
        };
        let mut input = |value: &str, hint: &'static str, masked: bool| {
            let value = value.to_owned();
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(hint)
                    .masked(masked)
                    .default_value(value)
            })
        };
        let user = match of.map(|c| &c.auth) {
            Some(Auth::Sql { user }) => user.as_str(),
            _ => "",
        };
        let of_text = |text: fn(&Connection) -> &str| of.map_or("", text);
        let name = input(of_text(|c| &c.name), t("Optional"), false);
        let server = input(
            of_text(|c| &c.server),
            t("host, host,1433 or host\\instance"),
            false,
        );
        let user = input(user, "", false);
        let password = input("", "", true);
        let database = input(
            of_text(|c| &c.database),
            t("Optional: the login's default"),
            false,
        );
        let submit = [&name, &server, &user, &password, &database].map(|input| {
            cx.subscribe_in(input, window, |this, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.submit(true, window, cx);
                }
            })
        });
        Some(Self {
            id,
            name,
            server,
            user,
            password,
            database,
            windows: of.is_some_and(|c| c.auth == Auth::Windows),
            encryption: of.map_or(Encryption::default(), |c| c.encryption),
            trust: of.is_some_and(|c| c.trust_certificate),
            environment: of.and_then(|c| c.environment()),
            tone: of.map_or(Tone::None, |c| c.tone()),
            remember: true,
            wrong: None,
            memory: MemoryProject::new(of, cx),
            _submit: submit.into(),
        })
    }

    fn typed(&self, cx: &App) -> Connection {
        let text = |input: &Entity<InputState>| input.read(cx).value().to_string();
        let mut typed = Connection {
            id: self.id.clone(),
            name: text(&self.name),
            server: text(&self.server),
            auth: if self.windows {
                Auth::Windows
            } else {
                Auth::Sql {
                    user: text(&self.user),
                }
            },
            database: text(&self.database),
            encryption: self.encryption,
            trust_certificate: self.trust,
            production: false,
            environment: None,
            color: None,
            memory_project: self.memory.chosen.clone(),
        };
        typed.mark(self.environment, self.tone);
        typed
    }
}

fn explain(invalid: Invalid) -> (Field, &'static str) {
    match invalid {
        Invalid::Server => (Field::Server, "Type the server's name or address."),
        Invalid::Port => (Field::Server, "The port is a number from 1 to 65535."),
        Invalid::User => (Field::User, "Type the user."),
    }
}

impl DatabaseView {
    pub(super) fn edit_connection(
        &mut self,
        of: Option<&Connection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.picking = true;
        self.connections.form = Form::new(of, window, cx);
        if let Some(form) = &self.connections.form {
            let first = form.server.clone();
            first.update(cx, |input, cx| input.focus(window, cx));
        }
        cx.notify();
    }

    /// The form on `connection`'s password, which isn't saved or can't be
    /// read (`why`).
    fn ask_password(
        &mut self,
        connection: &Connection,
        why: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.link = Link::Off;
        self.pick(cx);
        let open = self.connections.form.as_ref();
        if open.is_none_or(|form| form.id != connection.id) {
            self.edit_connection(Some(connection), window, cx);
        }
        if let Some(form) = &mut self.connections.form {
            let text = why.unwrap_or_else(|| t("Type the password.").into());
            form.wrong = Some((Field::Password, text));
            let password = form.password.clone();
            password.update(cx, |input, cx| input.focus(window, cx));
        }
        cx.notify();
    }

    /// Connect with the saved password, or ask for it.
    pub(super) fn connect_saved(
        &mut self,
        connection: Connection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.connect(connection, None, None, window, cx);
    }

    /// Without a `typed` password it is read from the credential store.
    fn connect(
        &mut self,
        connection: Connection,
        typed: Option<String>,
        keep: Option<Secret>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.link, Link::Off) {
            return;
        }
        let password = match (&connection.auth, typed) {
            (Auth::Windows, _) => Some(String::new()),
            (_, typed) => typed,
        };
        if let Some(password) = password {
            return self.open_link(connection, password, keep, window, cx);
        }
        let read = store::read_password(&connection, cx);
        self.trouble = None;
        self.link = Link::Connecting {
            connection: connection.clone(),
            opened: None,
            keep: None,
            password: String::new(),
            _work: cx.spawn_in(window, async move |this, cx| {
                let read = read.await;
                let _ = this.update_in(cx, |this, window, cx| match read {
                    Ok(Some(password)) => {
                        this.open_link(connection, password, keep, window, cx);
                    }
                    Ok(None) => this.ask_password(&connection, None, window, cx),
                    Err(error) => {
                        let text = Message::with_error(
                            "The saved password can't be read: {error}. Type it to connect.",
                            format!("{error:#}"),
                        );
                        this.ask_password(&connection, Some(text.render()), window, cx);
                    }
                });
            }),
        };
        cx.notify();
    }

    /// The form's Save, or its Connect, which also saves once connected.
    pub(super) fn submit(&mut self, connect: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Connected already: what changed waits for the next time.
        let connect = connect && !self.link.is_on();
        let Some(form) = &mut self.connections.form else {
            return;
        };
        let connection = match form.typed(cx).checked() {
            Ok(connection) => connection,
            Err(invalid) => {
                let (field, text) = explain(invalid);
                form.wrong = Some((field, t(text).into()));
                return cx.notify();
            }
        };
        form.wrong = None;
        let password = form.password.read(cx).value().to_string();
        let sql = connection.auth != Auth::Windows;
        // A saved password only goes to the server and user it was saved for.
        let same = (self.connections.list.iter()).any(|saved| {
            saved.id == connection.id
                && saved.server == connection.server
                && saved.auth == connection.auth
        });
        let secret = match (sql && form.remember, password.is_empty()) {
            (false, _) => Secret::Forget,
            (true, false) => Secret::Save(password.clone()),
            (true, true) if same => Secret::Keep,
            (true, true) => Secret::Forget,
        };
        if !connect {
            if self.remember(&connection, secret, window, cx) {
                self.connections.form = None;
                self.leave_form(window, cx);
            }
        } else if sql && password.is_empty() && !same {
            form.wrong = Some((Field::Password, t("Type the password.").into()));
        } else {
            let typed = (!password.is_empty()).then_some(password);
            self.connect(connection, typed, Some(secret), window, cx);
        }
        cx.notify();
    }

    /// A connected server's queries again.
    fn leave_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.link.is_on() {
            self.picking = false;
            self.focus_content(window, cx);
        }
    }

    /// Save the connection, then its password; whether the first was saved.
    pub(super) fn remember(
        &mut self,
        connection: &Connection,
        secret: Secret,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let entry = connection.clone();
        let saved = self.connections.update(move |list| {
            match list.iter_mut().find(|saved| saved.id == entry.id) {
                Some(saved) => *saved = entry,
                None => list.push(entry),
            }
        });
        if let Err(error) = saved {
            let text = Message::with_error("The connection wasn't saved: {error}", error);
            warn(text.render(), window, cx);
            return false;
        }
        if self.selected.as_ref() == Some(&connection.id) {
            self.select(connection, cx);
        }
        let written = match secret {
            Secret::Keep => return true,
            Secret::Save(password) => store::write_password(connection, password, cx),
            Secret::Forget => store::delete_password(&connection.id, cx),
        };
        self.tell_failure(
            written,
            "The credential store didn't take the change to the password: {error}",
            window,
            cx,
        );
        true
    }

    fn tell_failure(
        &self,
        work: Task<Result<()>>,
        text: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            if let Err(error) = work.await {
                let text = Message::with_error(text, format!("{error:#}")).render();
                let _ = this.update_in(cx, |_, window, cx| warn(text, window, cx));
            }
        })
        .detach();
    }

    pub(super) fn ask_to_delete(
        &mut self,
        connection: &Connection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = t("Delete the connection “{name}”?").replace("{name}", connection.title());
        let id = connection.id.clone();
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, id) = (this.clone(), id.clone());
            alert
                .title(title.clone())
                .description(t(
                    "Its saved password is deleted too. The server isn't touched.",
                ))
                .ok_text(t("Delete"))
                .cancel_text(t("Cancel"))
                .ok_variant(ButtonVariant::Danger)
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| this.delete_connection(&id, window, cx));
                    true
                })
        });
    }

    fn delete_connection(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(error) = (self.connections).update(|list| list.retain(|c| c.id != id)) {
            let text = Message::with_error("The connection wasn't deleted: {error}", error);
            return warn(text.render(), window, cx);
        }
        if self.selected.as_deref() == Some(id) {
            (self.selected, self.connection) = (None, None);
            cx.emit(ViewEvent::Changed);
        }
        if self.connections.form.as_ref().is_some_and(|f| f.id == id) {
            self.connections.form = None;
        }
        let deleted = store::delete_password(id, cx);
        self.tell_failure(
            deleted,
            "The saved password wasn't deleted: {error}",
            window,
            cx,
        );
        cx.notify();
    }

    pub(super) fn render_connections(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let connecting = match &self.link {
            Link::Connecting { connection, .. } => Some(connection),
            _ => None,
        };
        let busy = connecting.is_some();
        let header = h_flex()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t("SQL Server connections")),
            )
            .when(self.has_script(cx) || self.link.is_on(), |bar| {
                bar.child(
                    Button::new("database-back")
                        .ghost()
                        .xsmall()
                        .label(t("Back to the script"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.picking = false;
                            this.focus_content(window, cx);
                            cx.notify();
                        })),
                )
            })
            .child(
                Button::new("database-new")
                    .debug_selector(|| "database-new".into())
                    .outline()
                    .xsmall()
                    .icon(Icon::new(IconName::Plus))
                    .label(t("New connection"))
                    .disabled(busy)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ViewEvent::Edit(None)))),
            );
        let content = v_flex()
            .w_full()
            .max_w(rems(640. / 16.))
            .mx_auto()
            .p_4()
            .gap_3()
            .children(
                self.picker
                    .clone()
                    .filter(|picker| picker.read(cx).leads_away(cx)),
            )
            .child(header)
            .children(
                self.connections
                    .broken
                    .as_ref()
                    .map(|error| broken(error, cx)),
            )
            .children(connecting.map(|connection| {
                h_flex()
                    .gap_2()
                    .child(connecting_line(&connection.server))
                    .child(self.render_cancel(cx))
            }))
            .children(self.trouble.as_ref().map(trouble_card))
            .children((self.connections.form.as_ref()).map(|form| self.render_form(form, busy, cx)))
            .map(|content| {
                let list = &self.connections.list;
                if list.is_empty() && self.connections.form.is_none() {
                    return content.child(
                        v_flex()
                            .items_center()
                            .py_8()
                            .gap_2()
                            .child(Icon::new(IconName::Database).text_color(ui::faint()))
                            .child(
                                div().text_sm().text_color(ui::muted()).child(t(
                                    "No connections yet. Create one with New connection.",
                                )),
                            ),
                    );
                }
                content.children(
                    (list.iter().enumerate())
                        .map(|(at, connection)| self.render_row(at, connection, busy, cx)),
                )
            });
        div().size_full().child(
            div()
                .id("database-connections")
                .size_full()
                .overflow_y_scroll()
                .children(self.render_intro(window, cx))
                .child(content),
        )
    }

    fn render_row(
        &self,
        at: usize,
        connection: &Connection,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let button = |id: &'static str| Button::new((id, at)).xsmall().disabled(busy);
        let (open, edit, delete) = (connection.clone(), connection.clone(), connection.clone());
        let selected = self.selected.as_ref() == Some(&connection.id);
        h_flex()
            .px_3()
            .py_2()
            .gap_2()
            .rounded_lg()
            .bg(if selected {
                ui::raised()
            } else {
                ui::surface()
            })
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .child(connection.title().to_owned()),
                            )
                            .children(environment::chip(connection, "database-row-environment")),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(ui::muted())
                            .child(format!(
                                "{} · {}",
                                connection.server,
                                sign_in(&connection.auth)
                            )),
                    ),
            )
            .child(
                button("database-edit")
                    .ghost()
                    .icon(Icon::new(IconName::Pencil))
                    .tooltip(t("Edit"))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(ViewEvent::Edit(Some(edit.clone())));
                    })),
            )
            .child(
                button("database-delete")
                    .ghost()
                    .icon(Icon::new(IconName::Trash))
                    .tooltip(t("Delete"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.ask_to_delete(&delete, window, cx);
                    })),
            )
            .child(
                button("database-connect")
                    .outline()
                    .label(t("Connect"))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(ViewEvent::Open(open.clone()));
                    })),
            )
    }

    fn render_form(&self, form: &Form, busy: bool, cx: &mut Context<Self>) -> Div {
        let wrong = |field: Field| {
            let text = form.wrong.as_ref().filter(|(at, _)| *at == field)?;
            Some(line(text.1.clone(), ui::danger()))
        };
        let input = |label: &'static str, state: &Entity<InputState>| {
            v_flex()
                .gap_1()
                .child(line(t(label), ui::muted()))
                .child(ui::field().child(Input::new(state).appearance(false).small()))
        };
        let view = cx.weak_entity();
        let sign_in = ui::segmented(
            "database-form-auth",
            &[t("SQL login"), t("Windows / Active Directory")],
            Some(form.windows.into()),
            change(&view, |form, at| form.windows = at == 1),
        );
        const ENCRYPTION: [Encryption; 3] = [
            Encryption::Mandatory,
            Encryption::Optional,
            Encryption::Strict,
        ];
        let encryption = ui::segmented(
            "database-form-encryption",
            &[t("Mandatory"), t("Optional"), t("Strict")],
            ENCRYPTION.iter().position(|e| *e == form.encryption),
            change(&view, |form, at| form.encryption = ENCRYPTION[at]),
        );
        let check = |id: &'static str, label: &'static str, on: bool, set: fn(&mut Form, bool)| {
            let view = view.clone();
            Checkbox::new(id)
                .small()
                .checked(on)
                .label(t(label))
                .on_click(move |on: &bool, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if let Some(form) = &mut this.connections.form {
                            set(form, *on);
                        }
                        cx.notify();
                    });
                })
        };
        ui::card()
            .p_4()
            .gap_3()
            .child(input("Name", &form.name))
            .child(input("Server", &form.server).children(wrong(Field::Server)))
            .child(render_environment(form, &view))
            .when(form.environment.is_some(), |card| {
                card.child(render_color(form, &view))
                    .child(render_preview(&form.typed(cx)))
            })
            .child(h_flex().child(sign_in))
            .when(form.windows, |card| {
                card.child(line(
                    t(if cfg!(windows) {
                        "Uses the Windows account you are signed in with."
                    } else {
                        "Uses this computer's current Kerberos ticket: get one with “kinit user@DOMAIN” in a terminal."
                    }),
                    ui::muted(),
                ))
            })
            .when(!form.windows, |card| {
                card.child(input("User", &form.user).children(wrong(Field::User)))
                    .child(input("Password", &form.password).children(wrong(Field::Password)))
                    .child(check(
                        "database-form-remember",
                        "Save the password in this computer's credential store",
                        form.remember,
                        |form, on| form.remember = on,
                    ))
            })
            .child(input("Database", &form.database))
            .child(
                v_flex()
                    .gap_1()
                    .child(line(t("Encryption"), ui::muted()))
                    .child(h_flex().child(encryption)),
            )
            .child(form.memory.render(&view))
            .child(
                v_flex()
                    .gap_1()
                    .child(check(
                        "database-form-trust",
                        "Trust the server certificate",
                        form.trust,
                        |form, on| form.trust = on,
                    ))
                    .child(line(
                        t("Someone on the network could pose as the server and read the password and the data."),
                        if form.trust { ui::warning() } else { ui::muted() },
                    )),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("database-form-cancel")
                            .ghost()
                            .small()
                            .label(t("Cancel"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.connections.form = None;
                                this.leave_form(window, cx);
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("database-form-save")
                            .debug_selector(|| "database-form-save".into())
                            .ghost()
                            .small()
                            .label(t("Save"))
                            .disabled(busy || self.connections.broken.is_some())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.submit(false, window, cx);
                            })),
                    )
                    .when(!self.link.is_on(), |row| row.child(
                        Button::new("database-form-connect")
                            .debug_selector(|| "database-form-connect".into())
                            .primary()
                            .small()
                            .label(t("Connect"))
                            .loading(busy)
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.submit(true, window, cx);
                            })),
                    )),
            )
    }
}

pub(super) fn line(text: impl Into<SharedString>, color: Hsla) -> Div {
    div().text_xs().text_color(color).child(text.into())
}

/// What the server is for, and what the app does there.
fn render_environment(form: &Form, view: &WeakEntity<DatabaseView>) -> Div {
    const ENVIRONMENTS: [Option<Environment>; 4] = [
        Some(Environment::Production),
        Some(Environment::Testing),
        Some(Environment::Development),
        None,
    ];
    let words = ENVIRONMENTS.map(|of| of.map_or_else(|| t("None"), environment::word));
    let choice = ui::segmented(
        "database-form-environment",
        &words,
        ENVIRONMENTS.iter().position(|of| *of == form.environment),
        change(view, |form, at| {
            form.environment = ENVIRONMENTS[at];
            form.tone = form.environment.map_or(Tone::None, Environment::tone);
        }),
    );
    let asks = match form.environment {
        Some(Environment::Production) => "Asks before changing anything.",
        Some(_) => "Only asks before what can't be undone, like a DROP or a DELETE without WHERE.",
        None => {
            "The connection has no mark. Only asks before what can't be undone, like a DROP or a DELETE without WHERE."
        }
    };
    v_flex()
        .gap_1()
        .child(line(t("Environment"), ui::muted()))
        .child(h_flex().child(choice))
        .child(line(t(asks), ui::muted()))
}

fn swatch(color: Option<Hsla>) -> Div {
    let dot = div().flex_none().size(rems(11. / 16.)).rounded_full();
    match color {
        Some(color) => dot.bg(color),
        None => dot.border_1().border_dashed().border_color(ui::muted()),
    }
}

/// Production's is red and can't be another's; the rest have a choice.
fn render_color(form: &Form, view: &WeakEntity<DatabaseView>) -> Div {
    const TONES: [(Tone, &str); 5] = [
        (Tone::Green, "Green"),
        (Tone::Teal, "Turquoise"),
        (Tone::Blue, "Blue"),
        (Tone::Purple, "Violet"),
        (Tone::None, "No color"),
    ];
    let row = h_flex().flex_wrap().gap_1p5().text_xs();
    let choice = if form.environment == Some(Environment::Production) {
        row.child(swatch(Some(ui::danger())))
            .child(t("Red"))
            .child(line(
                t("Production is always red, and nothing else can be."),
                ui::muted(),
            ))
    } else {
        row.children(TONES.iter().enumerate().map(|(at, (tone, label))| {
            let (on, pick) = (
                *tone == form.tone,
                change(view, |form, at| form.tone = TONES[at].0),
            );
            h_flex()
                .id(("database-form-color", at))
                .debug_selector(move || format!("database-form-color-{at}"))
                .gap_1p5()
                .px_2p5()
                .py_1()
                .rounded_lg()
                .border_1()
                .cursor_pointer()
                .map(|button| match on {
                    true => button
                        .bg(ui::raised())
                        .border_color(ui::input())
                        .font_weight(FontWeight::SEMIBOLD),
                    false => button
                        .bg(ui::well())
                        .border_color(ui::border())
                        .hover(|button| button.bg(ui::surface_hover())),
                })
                .child(swatch(environment::tone(*tone)))
                .child(t(label))
                .on_click(move |_, window, cx| pick(&at, window, cx))
        }))
    };
    v_flex()
        .gap_1()
        .child(line(t("Color"), ui::muted()))
        .child(choice)
}

/// A query's tab and its editor, as the connection would have them.
fn render_preview(connection: &Connection) -> Div {
    let word = |text: &'static str| div().text_color(ui::accent()).child(text);
    let editor = h_flex()
        .px_3()
        .py_1p5()
        .gap_1p5()
        .rounded_lg()
        .bg(ui::popover_bg())
        .font_family(ui::mono())
        .text_size(ui::code_rems(12.))
        .child(word("SELECT"))
        .child("Nombre")
        .child(word("FROM"))
        .child("dbo.Clientes;");
    let tab = tab_frame("database-form-preview".into(), true)
        .pr(rems(10. / 16.))
        .cursor_default()
        .child(
            Icon::new(IconName::FileCode)
                .xsmall()
                .text_color(ui::petal()),
        )
        .child(t("Query {number}").replace("{number}", "1"))
        .children(environment::chip(connection, "database-form-preview"));
    v_flex()
        .gap_1()
        .child(line(t("This is how it looks"), ui::muted()))
        .child(
            v_flex()
                .p_2()
                .gap_1p5()
                .rounded_lg()
                .bg(ui::panel())
                .child(h_flex().child(tab))
                .child(environment::edged(editor, Some(connection))),
        )
}

/// A segmented control's choice, applied to the open form.
fn change(
    view: &WeakEntity<DatabaseView>,
    set: impl Fn(&mut Form, usize) + 'static,
) -> impl Fn(&usize, &mut Window, &mut App) + 'static {
    let view = view.clone();
    move |at, _, cx| {
        let _ = view.update(cx, |this, cx| {
            if let Some(form) = &mut this.connections.form {
                set(form, *at);
            }
            cx.notify();
        });
    }
}

fn broken(error: &str, cx: &mut Context<DatabaseView>) -> Div {
    ui::card()
        .p_3()
        .gap_2()
        .border_color(ui::danger().opacity(0.35))
        .child(
            h_flex()
                .gap_2()
                .child(
                    Icon::new(IconName::CircleAlert)
                        .small()
                        .text_color(ui::danger()),
                )
                .child(div().flex_1().min_w_0().text_sm().child(t(
                    "The saved connections can't be read. Nothing is saved over them.",
                )))
                .child(
                    Button::new("database-reload")
                        .ghost()
                        .xsmall()
                        .label(t("Retry"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.connections.reload();
                            cx.notify();
                        })),
                ),
        )
        .child(
            ui::well_box()
                .px_3()
                .py_2()
                .text_color(ui::muted())
                .child(error.to_owned()),
        )
}
