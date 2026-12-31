//! Creating a login, and changing the ones there are.

use gentle_core::sql::scripts::{
    self, LoginKind, Secret, change_password, databases_query, login_roles_query, parse_names,
    server_role_members, server_roles_query, set_login_enabled,
};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{Disableable as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::fields::{
    NewPassword, Roles, check, choice, field, labelled, line, options, pick, text, typed,
};
use super::runner::{Page, Runner, explain};
use crate::shared::i18n::t;
use crate::shared::ui;

pub(super) struct CreateLogin {
    windows: bool,
    pub(super) name: Entity<InputState>,
    pub(super) password: NewPassword,
    enforce_policy: bool,
    must_change: bool,
    databases: Vec<String>,
    /// Empty: the server's default.
    default_database: String,
}

impl CreateLogin {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Runner<Self>>) -> Self {
        Self {
            windows: false,
            name: text("", "", window, cx),
            password: NewPassword::new(window, cx),
            enforce_policy: true,
            must_change: false,
            databases: Vec::new(),
            default_database: String::new(),
        }
    }
}

impl Page for CreateLogin {
    fn title(&self) -> String {
        t("Create a login").into()
    }

    fn load(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        runner.ask(databases_query(), window, cx, |this, set, _, _| {
            this.form.databases = parse_names(&set);
        });
    }

    fn script(&self, secret: Secret, cx: &App) -> Result<String, String> {
        let kind = if self.windows {
            LoginKind::Windows
        } else {
            LoginKind::Sql {
                password: self.password.typed(cx)?,
                enforce_policy: self.enforce_policy,
                must_change: self.must_change,
            }
        };
        scripts::CreateLogin {
            name: typed(&self.name, cx),
            kind,
            default_database: self.default_database.clone(),
        }
        .script(secret)
        .map_err(explain)
    }

    fn done(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        runner.form.password.clear(window, cx);
    }

    fn fields(runner: &Runner<Self>, cx: &mut Context<Runner<Self>>) -> Div {
        let (form, busy) = (&runner.form, runner.is_running());
        let kind = choice(
            "database-form-login-kind",
            &[t("SQL login"), t("Windows / Active Directory")],
            Some(form.windows.into()),
            cx,
            |form: &mut Self, at| form.windows = at == 1,
        );
        let database = pick(
            "database-form-default-database".into(),
            t("Server default"),
            Some(&form.default_database),
            options(Some(t("Server default")), &form.databases),
            cx,
            |this: &mut Runner<Self>, name, _, _| this.form.default_database = name,
        );
        v_flex()
            .gap_3()
            .child(kind)
            .child(
                field("Name", &form.name, busy).when(form.windows, |column| {
                    column.child(line(t("As DOMAIN\\user, or DOMAIN\\group."), ui::muted()))
                }),
            )
            .when(!form.windows, |fields| {
                fields
                    .children(form.password.render(busy))
                    .child(
                        check(
                            "database-form-policy",
                            t("Enforce the server's password policy"),
                            form.enforce_policy || form.must_change,
                            cx,
                            |form: &mut Self, on| form.enforce_policy = on,
                        )
                        // Asking for the change demands the policy.
                        .disabled(form.must_change),
                    )
                    .child(check(
                        "database-form-must-change",
                        t("Must change the password at the next sign-in"),
                        form.must_change,
                        cx,
                        |form: &mut Self, on| form.must_change = on,
                    ))
            })
            .child(labelled(t("Default database"), database))
    }
}

/// What to change of a login: each is its own script.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    Roles,
    Access,
    Password,
}

const PARTS: [Part; 3] = [Part::Roles, Part::Access, Part::Password];

pub(super) struct Login {
    login: String,
    pub(super) part: Part,
    pub(super) roles: Roles,
    /// `None` until chosen.
    enable: Option<bool>,
    pub(super) password: NewPassword,
    unlock: bool,
}

impl Login {
    pub(super) fn new(login: String, window: &mut Window, cx: &mut Context<Runner<Self>>) -> Self {
        Self {
            login,
            part: Part::Roles,
            roles: Roles::default(),
            enable: None,
            password: NewPassword::new(window, cx),
            unlock: false,
        }
    }

    fn read_roles(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        runner.form.roles.forget_current();
        let query = login_roles_query(&runner.form.login);
        runner.ask(query, window, cx, |this, set, _, _| {
            this.form.roles.set_current(parse_names(&set));
        });
    }
}

impl Page for Login {
    fn title(&self) -> String {
        t("Login “{name}”").replace("{name}", &self.login)
    }

    fn load(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        runner.ask(server_roles_query(), window, cx, |this, set, _, _| {
            this.form.roles.all = parse_names(&set);
        });
        Self::read_roles(runner, window, cx);
    }

    fn script(&self, secret: Secret, cx: &App) -> Result<String, String> {
        match self.part {
            Part::Roles => {
                let (add, remove) = self.roles.changes()?;
                Ok(server_role_members(&self.login, &add, &remove))
            }
            Part::Access => match self.enable {
                Some(enable) => Ok(set_login_enabled(&self.login, enable)),
                None => Err(t("Choose whether the login can sign in.").into()),
            },
            Part::Password => {
                let password = self.password.typed(cx)?;
                change_password(&self.login, &password, self.unlock, secret).map_err(explain)
            }
        }
    }

    fn done(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        runner.form.password.clear(window, cx);
        // What else was checked meanwhile stays only if it is another part's.
        if runner.form.part == Part::Roles {
            Self::read_roles(runner, window, cx);
        }
    }

    fn fields(runner: &Runner<Self>, cx: &mut Context<Runner<Self>>) -> Div {
        let (form, busy) = (&runner.form, runner.is_running());
        let part = choice(
            "database-form-part",
            &[t("Server roles"), t("Access"), t("Password")],
            PARTS.iter().position(|part| *part == form.part),
            cx,
            |form: &mut Self, at| form.part = PARTS[at],
        );
        let fields = v_flex().gap_3().child(part);
        match form.part {
            Part::Roles => fields.child(form.roles.render(cx, |form: &mut Self| &mut form.roles)),
            Part::Access => fields.child(choice(
                "database-form-enable",
                &[t("Enable"), t("Disable")],
                form.enable.map(|enable| usize::from(!enable)),
                cx,
                |form: &mut Self, at| form.enable = Some(at == 0),
            )),
            Part::Password => fields.children(form.password.render(busy)).child(check(
                "database-form-unlock",
                t("Unlock it too, if failed sign-ins locked it"),
                form.unlock,
                cx,
                |form: &mut Self, on| form.unlock = on,
            )),
        }
    }
}
