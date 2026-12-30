//! The dialogs that write a script, show it and run it (T5, T6).

use gentle_core::sql::scripts::Securable;
use gpui_kit::{Context, Window};

use super::DatabaseView;

/// What a form is about, chosen in the object explorer.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Form {
    CreateDatabase,
    Backup {
        database: String,
    },
    /// `None`: into a database that doesn't exist yet.
    Restore {
        database: Option<String>,
    },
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
}

impl DatabaseView {
    pub(super) fn open_form(&mut self, _form: Form, _window: &mut Window, _cx: &mut Context<Self>) {
    }
}
