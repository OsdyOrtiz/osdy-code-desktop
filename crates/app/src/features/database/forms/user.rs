//! A database's users: creating one, and the roles it is in.

use gentle_core::sql::scripts::{
    self, Secret, database_role_members, database_roles_query, logins_query, parse_names,
    schemas_query, user_roles_query,
};
use gpui_kit::component::input::InputState;
use gpui_kit::component::v_flex;
use gpui_kit::*;

use super::fields::{Roles, field, labelled, options, pick, suggest, text, typed};
use super::runner::{Page, Runner, explain};
use crate::shared::i18n::t;

pub(super) struct CreateUser {
    database: String,
    logins: Vec<String>,
    login: String,
    pub(super) name: Entity<InputState>,
    suggested: String,
    schemas: Vec<String>,
    /// Empty: the server's default.
    schema: String,
    roles: Roles,
}

impl CreateUser {
    pub(super) fn new(
        database: String,
        window: &mut Window,
        cx: &mut Context<Runner<Self>>,
    ) -> Self {
        Self {
            database,
            logins: Vec::new(),
            login: String::new(),
            name: text("", "", window, cx),
            suggested: String::new(),
            schemas: Vec::new(),
            schema: String::new(),
            roles: Roles::default(),
        }
    }
}

impl Page for CreateUser {
    fn title(&self) -> String {
        t("Create a user in “{name}”").replace("{name}", &self.database)
    }

    fn database(&self, _: &App) -> Option<String> {
        Some(self.database.clone())
    }

    fn load(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        let database = runner.form.database.clone();
        runner.ask(logins_query(), window, cx, |this, set, _, _| {
            this.form.logins = parse_names(&set);
        });
        runner.ask(schemas_query(&database), window, cx, |this, set, _, _| {
            this.form.schemas = parse_names(&set);
        });
        let roles = database_roles_query(&database);
        runner.ask(roles, window, cx, |this, set, _, _| {
            this.form.roles.all = parse_names(&set);
        });
    }

    fn settle(&mut self, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        let login = self.login.clone();
        suggest(&self.name, &mut self.suggested, login, window, cx);
    }

    fn script(&self, _: Secret, cx: &App) -> Result<String, String> {
        // The first field of the form, before the name it fills.
        if self.login.is_empty() {
            return Err(explain(scripts::Missing::Login));
        }
        scripts::CreateUser {
            database: self.database.clone(),
            name: typed(&self.name, cx),
            login: self.login.clone(),
            default_schema: self.schema.clone(),
            roles: self.roles.chosen.clone(),
        }
        .script()
        .map_err(explain)
    }

    fn fields(runner: &Runner<Self>, cx: &mut Context<Runner<Self>>) -> Div {
        let (form, busy) = (&runner.form, runner.is_running());
        let login = pick(
            "database-form-user-login".into(),
            t("Choose a login"),
            Some(&form.login),
            options(None, &form.logins),
            cx,
            |this: &mut Runner<Self>, login, _, _| this.form.login = login,
        );
        let schema = pick(
            "database-form-schema".into(),
            t("Server default"),
            Some(&form.schema),
            options(Some(t("Server default")), &form.schemas),
            cx,
            |this: &mut Runner<Self>, schema, _, _| this.form.schema = schema,
        );
        let roles = form.roles.render(cx, |form: &mut Self| &mut form.roles);
        v_flex()
            .gap_3()
            .child(labelled(t("Login"), login))
            .child(field("User name", &form.name, busy))
            .child(labelled(t("Default schema"), schema))
            .child(labelled(t("Database roles"), roles))
    }
}

pub(super) struct User {
    database: String,
    user: String,
    roles: Roles,
}

impl User {
    pub(super) fn new(database: String, user: String) -> Self {
        Self {
            database,
            user,
            roles: Roles::default(),
        }
    }

    fn read_roles(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        runner.form.roles.forget_current();
        let query = user_roles_query(&runner.form.database, &runner.form.user);
        runner.ask(query, window, cx, |this, set, _, _| {
            this.form.roles.set_current(parse_names(&set));
        });
    }
}

impl Page for User {
    fn title(&self) -> String {
        t("User “{user}” in “{name}”")
            .replace("{user}", &self.user)
            .replace("{name}", &self.database)
    }

    fn database(&self, _: &App) -> Option<String> {
        Some(self.database.clone())
    }

    fn load(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        let roles = database_roles_query(&runner.form.database);
        runner.ask(roles, window, cx, |this, set, _, _| {
            this.form.roles.all = parse_names(&set);
        });
        Self::read_roles(runner, window, cx);
    }

    fn script(&self, _: Secret, _: &App) -> Result<String, String> {
        let (add, remove) = self.roles.changes()?;
        Ok(database_role_members(
            &self.database,
            &self.user,
            &add,
            &remove,
        ))
    }

    fn done(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        Self::read_roles(runner, window, cx);
    }

    fn fields(runner: &Runner<Self>, cx: &mut Context<Runner<Self>>) -> Div {
        let roles = &runner.form.roles;
        let roles = roles.render(cx, |form: &mut Self| &mut form.roles);
        labelled(t("Database roles"), roles)
    }
}
