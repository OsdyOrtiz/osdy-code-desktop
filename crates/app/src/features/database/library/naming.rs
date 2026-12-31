//! The dialog that names a favorite: a new one, or one that has a name.

use gentle_core::sql::library::{self, Favorite};
use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::view::DatabaseView;
use super::new_id;
use crate::shared::i18n::t;
use crate::shared::ui;

/// What the dialog is for.
enum Of {
    New {
        sql: String,
        /// The one it can stay tied to, and whether it does.
        database: Option<(String, bool)>,
        /// It had a password, which isn't saved.
        masked: bool,
    },
    Named {
        id: String,
    },
}

struct Naming {
    of: Of,
    name: Entity<InputState>,
    /// It was accepted without a name.
    blank: bool,
}

impl DatabaseView {
    /// The selection, or the whole script, as a favorite.
    pub(in super::super) fn save_favorite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.query();
        let database = query.database.clone();
        let (sql, _) = query.script.to_run(cx);
        if !sql.trim().is_empty() {
            self.name_favorite(sql, database, window, cx);
        }
    }

    pub(super) fn name_favorite(
        &mut self,
        sql: String,
        database: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let masked = library::masked(&sql).1;
        let database = database.filter(|name| !name.is_empty());
        let of = Of::New {
            sql,
            database: database.map(|name| (name, true)),
            masked,
        };
        self.ask_name(of, "", window, cx);
    }

    pub(super) fn rename_favorite(
        &mut self,
        favorite: &Favorite,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = favorite.id.clone();
        self.ask_name(Of::Named { id }, &favorite.name, window, cx);
    }

    fn ask_name(&mut self, of: Of, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let title = match of {
            Of::New { .. } => t("Save as favorite"),
            Of::Named { .. } => t("Rename the favorite"),
        };
        let name = name.to_owned();
        let naming = cx.new(|cx| {
            let name = cx.new(|cx| InputState::new(window, cx).default_value(name));
            Naming {
                of,
                name,
                blank: false,
            }
        });
        let field = naming.read(cx).name.clone();
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, accepted) = (this.clone(), naming.clone());
            alert
                .title(title)
                // Solid: the script behind it would show through the field.
                .bg(ui::popover_bg())
                .child(naming.clone())
                .ok_text(t("Save"))
                .cancel_text(t("Cancel"))
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let saved = this.update(cx, |this, cx| this.accept_name(&accepted, window, cx));
                    saved.unwrap_or(true)
                })
        });
        field.update(cx, |field, cx| field.focus(window, cx));
    }

    /// Whether the dialog can close.
    fn accept_name(
        &mut self,
        naming: &Entity<Naming>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let name = naming.read(cx).name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            naming.update(cx, |naming, cx| {
                naming.blank = true;
                cx.notify();
            });
            return false;
        }
        match &naming.read(cx).of {
            Of::New { sql, database, .. } => {
                let Some(id) = new_id() else {
                    return true;
                };
                let kept = database.clone().filter(|(_, keep)| *keep);
                let favorite = Favorite {
                    id,
                    name,
                    sql: sql.clone(),
                    database: kept.map(|(database, _)| database),
                };
                self.change_favorites(
                    move |all| {
                        // The name isn't blank, and the dialog said what is masked.
                        let _ = all.add(favorite);
                    },
                    window,
                    cx,
                );
            }
            Of::Named { id } => {
                let id = id.clone();
                self.change_favorites(
                    move |all| {
                        let _ = all.rename(&id, &name);
                    },
                    window,
                    cx,
                );
            }
        }
        true
    }
}

fn note(icon: IconName, text: &'static str, tone: Hsla) -> Div {
    h_flex()
        .gap_1p5()
        .text_xs()
        .text_color(tone)
        .child(Icon::new(icon).xsmall())
        .child(div().flex_1().min_w_0().child(t(text)))
}

impl Render for Naming {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (database, masked) = match &self.of {
            Of::New {
                database, masked, ..
            } => (database.clone(), *masked),
            Of::Named { .. } => (None, false),
        };
        v_flex()
            .gap_3()
            .child(
                v_flex()
                    .gap_1()
                    .child(div().text_xs().text_color(ui::muted()).child(t("Name")))
                    .child(
                        ui::field()
                            .debug_selector(|| "database-favorite-name".into())
                            .child(Input::new(&self.name).appearance(false).small()),
                    )
                    .when(self.blank, |field| {
                        let text = "Type a name for it.";
                        field.child(div().text_xs().text_color(ui::danger()).child(t(text)))
                    }),
            )
            .children(database.map(|(name, keep)| {
                h_flex()
                    .debug_selector(|| "database-favorite-database".into())
                    .self_start()
                    .child(
                        Checkbox::new("database-favorite-keep")
                            .small()
                            .checked(keep)
                            .label(t("Open in {database}").replace("{database}", &name))
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                if let Of::New {
                                    database: Some((_, keep)),
                                    ..
                                } = &mut this.of
                                {
                                    *keep = *on;
                                }
                                cx.notify();
                            })),
                    )
            }))
            .when(masked, |form| {
                let text =
                    "The passwords in this script aren't saved: asterisks go in their place.";
                form.child(
                    note(IconName::KeyRound, text, ui::warning())
                        .debug_selector(|| "database-favorite-masked".into()),
                )
            })
    }
}
