//! Writing the changes made in a result's grid: the script, already written
//! and the only one that runs, and the rows read again after it.

use std::rc::Rc;

use gentle_core::sql::results::ResultSet;
use gentle_core::sql::rows::{Counts, NAMED};
use gentle_core::sql::scripts::Secret;
use gpui_kit::component::{WindowExt as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::view::{DatabaseView, Origin};
use super::fields::line;
use super::runner::{Ended, Page, Runner, open_on};
use crate::shared::i18n::t;
use crate::shared::ui;

type Read = Rc<dyn Fn(ResultSet, &mut Window, &mut App)>;

pub(in super::super) struct RowChanges {
    pub(in super::super) script: String,
    /// The columns where someone else's change wouldn't be noticed.
    pub(in super::super) unchecked: Vec<String>,
    /// The table's columns that weren't in the result: the same.
    pub(in super::super) unseen: Vec<String>,
    pub(in super::super) table: String,
    pub(in super::super) database: String,
    pub(in super::super) counts: Counts,
    /// The database the result was read on.
    pub(in super::super) on: String,
    /// What gave the result.
    pub(in super::super) select: String,
    /// It never runs twice.
    pub(in super::super) written: bool,
    pub(in super::super) ended: Ended,
    /// Takes the rows read again.
    pub(in super::super) read: Read,
}

pub(in super::super) fn open_changes(
    changes: RowChanges,
    origin: &Origin,
    window: &mut Window,
    cx: &mut Context<DatabaseView>,
) {
    let origin = origin.at(&changes.on);
    open_on(origin, |_, _| changes, window, cx);
}

impl Page for RowChanges {
    const SAYS_WRITTEN: bool = true;
    /// Its fields are two lines.
    const SCRIPT_SHARE: f32 = 0.8;

    fn title(&self) -> String {
        t("Write the changes to {table}").replace("{table}", &self.table)
    }

    fn database(&self, _: &App) -> Option<String> {
        Some(self.database.clone())
    }

    fn opens_in(&self) -> Option<&str> {
        Some(&self.on)
    }

    fn script(&self, _: Secret, _: &App) -> Result<String, String> {
        if self.written {
            return Err(t("The changes are written.").into());
        }
        Ok(self.script.clone())
    }

    fn if_stopped(&self, _: &App) -> String {
        t("It isn't known whether it was written: refresh the grid to see what the server has.")
            .into()
    }

    fn ended(&self) -> Option<Ended> {
        Some(self.ended.clone())
    }

    /// Triggers, defaults and identities give other values than the typed
    /// ones: only the server knows them.
    fn done(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        runner.form.written = true;
        let select = runner.form.select.clone();
        runner.ask(select, window, cx, |runner, set, window, cx| {
            let read = runner.form.read.clone();
            let quiet = runner.said_nothing();
            // Not while the dialog is being updated: it may close.
            window.defer(cx, move |window, cx| {
                read(set, window, cx);
                if quiet {
                    window.close_dialog(cx);
                }
            });
        });
    }

    fn fields(runner: &Runner<Self>, _: &mut Context<Runner<Self>>) -> Div {
        let form = &runner.form;
        let place = t("Server {server}, database {database}.")
            .replace("{server}", &runner.origin().connection.server)
            .replace("{database}", &form.database);
        let counts = t("Rows changed: {changed} · deleted: {deleted} · added: {added}. All of it is written, or nothing.")
            .replace("{changed}", &form.counts.changed.to_string())
            .replace("{deleted}", &form.counts.deleted.to_string())
            .replace("{added}", &form.counts.added.to_string());
        v_flex()
            .gap_1()
            .child(line(place, ui::fg()))
            .child(line(counts, ui::muted()))
            .when(!form.unchecked.is_empty(), |fields| {
                let text = t("Not compared with what you read, so a change someone else made there isn't noticed: {columns}.");
                let text = text.replace("{columns}", &form.unchecked.join(", "));
                fields.child(
                    line(text, ui::warning()).debug_selector(|| "database-form-unchecked".into()),
                )
            })
            .when(!form.unseen.is_empty(), |fields| {
                let mut columns = form.unseen[..form.unseen.len().min(NAMED)].join(", ");
                if let Some(more @ 1..) = form.unseen.len().checked_sub(NAMED) {
                    let more = t("…and {count} more").replace("{count}", &more.to_string());
                    columns.push_str(&format!(" {more}"));
                }
                let text = t("Columns of the table that aren't in the result, so a change someone else made there isn't noticed: {columns}.");
                let text = text.replace("{columns}", &columns);
                fields.child(
                    line(text, ui::warning()).debug_selector(|| "database-form-unseen".into()),
                )
            })
    }
}
