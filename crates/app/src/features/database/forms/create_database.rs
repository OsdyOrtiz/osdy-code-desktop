use gentle_core::sql::scripts::{self, Recovery, Secret};
use gpui_kit::component::input::InputState;
use gpui_kit::component::v_flex;
use gpui_kit::*;

use super::fields::{choice, field, labelled, text, typed};
use super::runner::{Page, Runner, explain};
use crate::shared::i18n::t;

const RECOVERY: [Option<Recovery>; 4] = [
    None,
    Some(Recovery::Full),
    Some(Recovery::Simple),
    Some(Recovery::BulkLogged),
];

pub(super) struct CreateDatabase {
    pub(super) name: Entity<InputState>,
    collation: Entity<InputState>,
    recovery: Option<Recovery>,
}

impl CreateDatabase {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Runner<Self>>) -> Self {
        Self {
            name: text("", "", window, cx),
            collation: text("", t("Optional: the server's default"), window, cx),
            recovery: None,
        }
    }
}

impl Page for CreateDatabase {
    fn title(&self) -> String {
        t("Create a database").into()
    }

    fn database(&self, cx: &App) -> Option<String> {
        Some(typed(&self.name, cx))
    }

    fn script(&self, _: Secret, cx: &App) -> Result<String, String> {
        scripts::CreateDatabase {
            name: typed(&self.name, cx),
            collation: typed(&self.collation, cx),
            recovery: self.recovery,
        }
        .script()
        .map_err(explain)
    }

    fn fields(runner: &Runner<Self>, cx: &mut Context<Runner<Self>>) -> Div {
        let (form, busy) = (&runner.form, runner.is_running());
        let recovery = choice(
            "database-form-recovery",
            &[
                t("Server default"),
                t("Full"),
                t("Simple"),
                t("Bulk-logged"),
            ],
            RECOVERY.iter().position(|model| *model == form.recovery),
            cx,
            |form: &mut Self, at| form.recovery = RECOVERY[at],
        );
        v_flex()
            .gap_3()
            .child(field("Name", &form.name, busy))
            .child(field("Collation", &form.collation, busy))
            .child(labelled(t("Recovery model"), recovery))
    }
}
