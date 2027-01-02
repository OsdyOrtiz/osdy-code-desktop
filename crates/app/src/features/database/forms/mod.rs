//! The dialogs that write a script, show it and run it. `runner` is what they
//! share: a connection of their own, the script as it will run, running it and
//! what the server answers. `fields` draws their fields, and each other file is
//! one form.

mod attach;
mod backup;
mod changes;
mod create_database;
mod design;
mod detach;
mod dump;
mod fields;
mod folders;
mod import;
mod login;
mod permissions;
mod restore;
mod runner;
mod shrink;
mod state;
#[cfg(test)]
mod tests;
mod user;

use gentle_core::sql::catalog::Node;
use gentle_core::sql::connection::Connection;
use gentle_core::sql::scripts::{BackupKind, Securable};
use gpui_kit::{Context, Window};

use self::attach::Attach;
use self::backup::Backup;
pub(super) use self::changes::{RowChanges, open_changes};
use self::create_database::CreateDatabase;
pub(super) use self::design::open_design_changes;
use self::detach::Detach;
use self::login::{CreateLogin, Login};
use self::permissions::Permissions;
use self::restore::Restore;
pub(super) use self::runner::confirm;
use self::runner::{Page, Runner, open, open_on};
use self::shrink::Shrink;
use self::shrink::logs::ShrinkLogs;
use self::state::SetState;
use self::user::{CreateUser, User};
use super::view::{DatabaseView, warn};
use crate::shared::i18n::t;

/// What a form is about, chosen in the object explorer.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Form {
    CreateDatabase,
    /// Bring back a database from its files.
    Attach,
    Backup {
        database: String,
    },
    /// The same form, for its log.
    BackupLog {
        database: String,
    },
    /// `None`: into a database that doesn't exist yet.
    Restore {
        database: Option<String>,
    },
    /// Take a database offline, or bring it back.
    SetState {
        database: String,
        offline: bool,
    },
    /// Take a database out of the server.
    Detach {
        database: String,
        /// Nobody can be using it.
        offline: bool,
    },
    /// Give the disk what its log, or its data files, don't use.
    Shrink {
        database: String,
    },
    /// The logs of the server's databases.
    ShrinkLogs,
    CreateLogin,
    /// Password, enabled or not, and server roles.
    Login {
        login: String,
    },
    CreateUser {
        database: String,
    },
    /// Database roles.
    User {
        database: String,
        user: String,
    },
    /// Of a login on the server, or of a user or role inside a database.
    Permissions {
        on: Securable,
        principal: Option<String>,
    },
    /// Scripts of a database's objects and data, with these ones chosen.
    Dump {
        database: String,
        objects: Vec<Node>,
    },
    /// A file into a new table, or into this one.
    Import {
        database: String,
        table: Option<Node>,
    },
}

impl DatabaseView {
    pub(super) fn open_form(&mut self, form: Form, window: &mut Window, cx: &mut Context<Self>) {
        match form {
            Form::CreateDatabase => {
                open(self, CreateDatabase::new, window, cx);
            }
            Form::Attach => {
                let file = self.connections.file.clone().ok();
                self.open_on_master(|w, cx, on| Attach::new(file, on, w, cx), window, cx);
            }
            Form::Backup { database } => {
                open(self, |w, cx| Backup::new(database, w, cx), window, cx);
            }
            Form::BackupLog { database } => {
                open(
                    self,
                    |w, cx| Backup::new(database, w, cx).of(BackupKind::Log),
                    window,
                    cx,
                );
            }
            Form::Restore { database } => {
                open(self, |w, cx| Restore::new(database, w, cx), window, cx);
            }
            Form::SetState { database, offline } => {
                let form = SetState::new(database, offline);
                self.open_on_master(|_, _, _| form, window, cx);
            }
            Form::Detach { database, offline } => {
                let file = self.connections.file.clone().ok();
                self.open_on_master(
                    |w, cx, on| Detach::new(database, offline, file.map(|file| (file, on)), w, cx),
                    window,
                    cx,
                );
            }
            Form::Shrink { database } => {
                let form = |on: Connection| Shrink::new(database, on.production);
                self.open_on_master(|_, _, on| form(on), window, cx);
            }
            Form::ShrinkLogs => {
                self.open_on_master(|_, _, _| ShrinkLogs::new(), window, cx);
            }
            Form::CreateLogin => {
                open(self, CreateLogin::new, window, cx);
            }
            Form::Login { login } => {
                open(self, |w, cx| Login::new(login, w, cx), window, cx);
            }
            Form::CreateUser { database } => {
                open(self, |w, cx| CreateUser::new(database, w, cx), window, cx);
            }
            Form::User { database, user } => {
                open(self, |_, _| User::new(database, user), window, cx);
            }
            Form::Permissions { on, principal } => {
                open(self, |_, _| Permissions::new(on, principal), window, cx);
            }
            Form::Dump { database, objects } => {
                dump::open(self, database, objects, window, cx);
            }
            Form::Import { database, table } => {
                import::open(self, database, table, window, cx);
            }
        }
    }

    /// The form of a backup with its kind chosen.
    pub(super) fn open_backup(
        &mut self,
        database: String,
        kind: BackupKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        open(
            self,
            |w, cx| Backup::new(database, w, cx).of(kind),
            window,
            cx,
        );
    }

    /// For a form that closes, opens or shrinks databases: the login's own may
    /// be one of them.
    /// It gets the connection it is on.
    fn open_on_master<F: Page>(
        &self,
        form: impl FnOnce(&mut Window, &mut Context<Runner<F>>, Connection) -> F,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.origin() {
            Some(origin) => {
                let on = origin.connection.clone();
                open_on(
                    origin.at("master"),
                    |window, cx| form(window, cx, on),
                    window,
                    cx,
                );
            }
            None => warn(
                t("Connect to a server to run the script.").into(),
                window,
                cx,
            ),
        }
    }
}
