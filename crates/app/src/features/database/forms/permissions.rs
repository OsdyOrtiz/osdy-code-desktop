use std::collections::BTreeMap;

use gentle_core::sql::scripts::{
    Change, Missing, Secret, Securable, WITH_GRANT_OPTION, change_permissions,
    database_roles_query, logins_query, parse_names, parse_permissions, permissions_for,
    permissions_query, users_query,
};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::fields::{labelled, line, options, pick};
use super::runner::{Page, Runner, explain};
use crate::shared::i18n::t;
use crate::shared::ui;

const CHANGES: [(Option<Change>, &str); 5] = [
    (None, "Unchanged"),
    (Some(Change::Grant), "Grant"),
    (
        Some(Change::GrantWithGrantOption),
        "Grant with grant option",
    ),
    (Some(Change::Deny), "Deny"),
    (Some(Change::Revoke), "Revoke"),
];

pub(super) struct Permissions {
    on: Securable,
    principal: Option<String>,
    /// Whether the form chooses it.
    choosing: bool,
    principals: Vec<String>,
    /// Name and state; `None` until the server says.
    current: Option<Vec<(String, String)>>,
    pub(super) changes: BTreeMap<&'static str, Change>,
}

impl Permissions {
    pub(super) fn new(on: Securable, principal: Option<String>) -> Self {
        Self {
            on,
            choosing: principal.is_none(),
            principal,
            principals: Vec::new(),
            current: None,
            changes: BTreeMap::new(),
        }
    }

    /// Read what the principal has now, and forget what was to change.
    pub(super) fn read(
        runner: &mut Runner<Self>,
        window: &mut Window,
        cx: &mut Context<Runner<Self>>,
    ) {
        let form = &mut runner.form;
        form.current = None;
        form.changes.clear();
        let Some(principal) = form.principal.clone() else {
            return;
        };
        let query = permissions_query(&form.on, &principal);
        runner.unread = None;
        runner.ask(query, window, cx, move |this, set, _, _| {
            if this.form.principal.as_ref() == Some(&principal) {
                this.form.current = Some(parse_permissions(&set));
            }
        });
    }

    fn state(&self, permission: &str) -> Option<&str> {
        let mut current = self.current.iter().flatten();
        let (_, state) = current.find(|(name, _)| name == permission)?;
        Some(state)
    }

    fn render_row(
        &self,
        at: usize,
        permission: &'static str,
        cx: &mut Context<Runner<Self>>,
    ) -> Div {
        let (state, tone) = match self.state(permission) {
            Some("GRANT") => (t("Granted"), ui::success()),
            Some(WITH_GRANT_OPTION) => (t("Granted, can grant it"), ui::success()),
            Some("DENY") => (t("Denied"), ui::danger()),
            _ => ("—", ui::faint()),
        };
        let choices = CHANGES.map(|(change, label)| (change, t(label).into()));
        let change = pick(
            ("database-form-permission", at).into(),
            t("Unchanged"),
            Some(&self.changes.get(permission).copied()),
            choices.into(),
            cx,
            move |this: &mut Runner<Self>, change, _, _| {
                match change {
                    Some(change) => this.form.changes.insert(permission, change),
                    None => this.form.changes.remove(permission),
                };
            },
        );
        h_flex()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(ui::mono())
                    .text_size(ui::code_rems(12.))
                    .child(permission),
            )
            .child(line(state, tone).w(rems(150. / 16.)).flex_none())
            .child(change.w(rems(190. / 16.)).flex_none())
    }
}

impl Page for Permissions {
    fn title(&self) -> String {
        let on = match &self.on {
            Securable::Server => t("Permissions on the server").to_owned(),
            Securable::Database(name) => {
                t("Permissions on the database “{name}”").replace("{name}", name)
            }
            Securable::Schema { database, name } => t("Permissions on the schema “{name}”")
                .replace("{name}", &format!("{database}.{name}")),
            Securable::Object {
                database,
                schema,
                name,
            } => t("Permissions on “{name}”")
                .replace("{name}", &format!("{database}.{schema}.{name}")),
        };
        match &self.principal {
            Some(principal) if !self.choosing => format!("{on} · {principal}"),
            _ => on,
        }
    }

    fn database(&self, _: &App) -> Option<String> {
        match &self.on {
            Securable::Server => Some("master".into()),
            Securable::Database(database)
            | Securable::Schema { database, .. }
            | Securable::Object { database, .. } => Some(database.clone()),
        }
    }

    fn load(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        if !runner.form.choosing {
            return Self::read(runner, window, cx);
        }
        let queries = match runner.form.database(cx) {
            Some(database) if runner.form.on != Securable::Server => {
                vec![users_query(&database), database_roles_query(&database)]
            }
            _ => vec![logins_query()],
        };
        for query in queries {
            runner.ask(query, window, cx, |this, set, _, _| {
                this.form.principals.extend(parse_names(&set));
            });
        }
    }

    fn script(&self, _: Secret, _: &App) -> Result<String, String> {
        let Some(principal) = &self.principal else {
            return Err(explain(Missing::Principal));
        };
        let Some(current) = &self.current else {
            return Err(t("Reading the current permissions…").into());
        };
        let changes: Vec<_> = self.changes.iter().map(|(name, to)| (*name, *to)).collect();
        change_permissions(current, &changes, &self.on, principal).map_err(explain)
    }

    fn done(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        Self::read(runner, window, cx);
    }

    fn fields(runner: &Runner<Self>, cx: &mut Context<Runner<Self>>) -> Div {
        let form = &runner.form;
        let who = form.choosing.then(|| {
            let principal = pick(
                "database-form-principal".into(),
                t("Choose"),
                form.principal.as_ref(),
                options(None, &form.principals),
                cx,
                |this: &mut Runner<Self>, principal, window, cx| {
                    this.form.principal = Some(principal);
                    Self::read(this, window, cx);
                },
            );
            let label = match form.on {
                Securable::Server => t("Login"),
                _ => t("User or role"),
            };
            labelled(label, principal)
        });
        let rows = permissions_for(&form.on).iter().enumerate();
        v_flex()
            .gap_3()
            .children(who)
            .when(form.current.is_some(), |fields| {
                fields
                    .child(
                        v_flex()
                            .gap_1()
                            .children(rows.map(|(at, name)| form.render_row(at, name, cx))),
                    )
                    .child(line(
                        t("Only what was given to it directly, not what it has through a role."),
                        ui::muted(),
                    ))
            })
    }
}
