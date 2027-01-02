//! The panel over the queries: the history and the favorites, their search and
//! what can be done with each.

use std::ops::Range;

use gentle_core::sessions::relative_time_in;
use gentle_core::sql::library::{Favorites, History, Outcome, headline, is_masked, masked};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Selectable as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::results::{preview, rows_label, seconds};
use super::super::view::{DatabaseView, Link, warn};
use super::{Item, TABS, Tab, favorites, history, is_at, quiet, tell};
use crate::features::usage::now_ms;
use crate::shared::i18n::{language, t};
use crate::shared::ui;

actions!(
    database_library,
    [PrevScript, NextScript, OpenScript, CloseLibrary]
);

const CONTEXT: &str = "GentleDatabaseLibrary";
/// In px at 100 %.
const WIDTH: f32 = 440.;
const ROW: f32 = 50.;

pub(in super::super) fn bind_keys(cx: &mut App) {
    // The search field has the keyboard, and its own meaning for these.
    let context = Some("GentleDatabaseLibrary > Input");
    cx.bind_keys([
        KeyBinding::new("up", PrevScript, context),
        KeyBinding::new("down", NextScript, context),
        KeyBinding::new("enter", OpenScript, context),
        KeyBinding::new("escape", CloseLibrary, context),
    ]);
}

/// It comes back with asterisks where its passwords were, and would run with
/// them.
fn warn_if_masked(sql: &str, window: &mut Window, cx: &mut App) {
    if is_masked(sql) {
        let text = "The passwords of this script weren't kept: write them in place of the asterisks before running it.";
        warn(t(text).into(), window, cx);
    }
}

type Act = Box<dyn Fn(&mut DatabaseView, &mut Window, &mut Context<DatabaseView>)>;

/// How a run ended, in words.
fn ended(outcome: Outcome) -> (IconName, Hsla, String) {
    match outcome {
        Outcome::Done { rows } => {
            let text = match rows {
                Some(rows) => rows_label(rows as usize),
                None => t("Finished").into(),
            };
            (IconName::CircleCheck, ui::success(), text)
        }
        Outcome::Failed { number } => {
            let text = t("Error {number}").replace("{number}", &number.to_string());
            (IconName::CircleX, ui::danger(), text)
        }
        Outcome::Cancelled => (IconName::Ban, ui::muted(), t("Cancelled").into()),
        Outcome::Lost => (IconName::Unplug, ui::warning(), t("Connection lost").into()),
    }
}

impl DatabaseView {
    fn toggle_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.library.open {
            return self.close_library(window, cx);
        }
        self.search.hide();
        let library = &mut self.library;
        library.open = true;
        library.cursor = 0;
        let search = library.search.clone();
        search.update(cx, |search, cx| search.set_value("", window, cx));
        self.focus_library(window, cx);
        self.read_library(window, cx);
    }

    /// Another window may have changed them.
    fn read_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keep(history, None, quiet, window, cx);
        self.keep(favorites, None, quiet, window, cx);
        self.look_for_scripts(cx);
    }

    fn close_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.library.close();
        self.focus_content(window, cx);
        cx.notify();
    }

    fn focus_library(&self, window: &mut Window, cx: &mut Context<Self>) {
        let search = self.library.search.clone();
        search.update(cx, |search, cx| search.focus(window, cx));
    }

    fn move_in_library(&mut self, forward: bool, cx: &mut Context<Self>) {
        let library = &mut self.library;
        let count = library.found.as_ref().map_or(0, |found| found.len());
        if count > 0 {
            let step = if forward { 1 } else { count - 1 };
            library.cursor = (library.cursor + step) % count;
            let nearest = ScrollStrategy::Nearest;
            library.scroll.scroll_to_item(library.cursor, nearest);
            cx.notify();
        }
    }

    fn item(&self, at: usize) -> Option<Item<'_>> {
        self.library.found.as_ref()?.item(at)
    }

    /// Enter: the chosen one, once what is listed is what was typed.
    fn open_chosen_script(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.library.stale {
            return self.open_script_at(self.library.cursor, window, cx);
        }
        if let Some(looking) = self.library.looking.take() {
            self.library.looking = Some(cx.spawn_in(window, async move |this, cx| {
                looking.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    if this.library.open && !this.library.stale {
                        this.open_script_at(this.library.cursor, window, cx);
                    }
                });
            }));
        }
    }

    fn open_script_at(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((sql, database)) = self.item(at).map(|item| self.to_open(item)) {
            self.open_kept(sql, database, window, cx);
        }
    }

    fn open_kept(
        &mut self,
        sql: String,
        database: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        warn_if_masked(&sql, window, cx);
        self.open_in_new_query(sql, database, window, cx);
    }

    /// A script and the database it goes to.
    fn to_open(&self, item: Item) -> (String, Option<String>) {
        let database = match item {
            // The database of another server may not be in this one.
            Item::Run(entry) => match &self.link {
                Link::On { connection, .. } if is_at(&entry.server, connection) => {
                    Some(entry.database.clone()).filter(|database| !database.is_empty())
                }
                _ => None,
            },
            Item::Favorite(favorite) => favorite.database.clone(),
        };
        (item.sql().to_owned(), database)
    }

    /// The selection, or the whole script, under the name it has.
    fn replace_favorite(
        &mut self,
        id: String,
        tied: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query = self.query();
        let database = query.database.clone().filter(|_| tied);
        let (sql, _) = query.script.to_run(cx);
        if masked(&sql).1 {
            let text = "The passwords in this script aren't saved: asterisks go in their place.";
            warn(t(text).into(), window, cx);
        }
        let replace = move |all: &mut Favorites| {
            all.replace(&id, &sql, database);
        };
        self.change_favorites(replace, window, cx);
    }

    fn ask_to_clear_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            alert
                .title(t("Clear the history of scripts?"))
                .description(t("The favorites stay. This can't be undone."))
                .ok_text(t("Clear history"))
                .cancel_text(t("Cancel"))
                .ok_variant(ButtonVariant::Danger)
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| {
                        let clear = Box::new(History::clear);
                        this.keep(history, Some(clear), tell, window, cx);
                    });
                    true
                })
        });
    }

    /// What can be done with the row `at`.
    fn library_menu(
        &self,
        menu: PopupMenu,
        at: usize,
        view: &WeakEntity<Self>,
        cx: &App,
    ) -> PopupMenu {
        let Some(row) = self.item(at) else {
            return menu;
        };
        let item = |label: &'static str, act: Act| {
            let view = view.clone();
            PopupMenuItem::new(t(label)).on_click(move |_, window, cx| {
                let _ = view.update(cx, |view, cx| act(view, window, cx));
            })
        };
        // The panel stays, with the keyboard back in its search.
        let staying = |act: Act| -> Act {
            Box::new(move |this, window, cx| {
                act(this, window, cx);
                this.focus_library(window, cx);
            })
        };
        // Not by its place: another run can move it while the menu is open.
        let (sql, to) = self.to_open(row);
        let (opened, inserted, copied) = (sql.clone(), sql.clone(), sql.clone());
        let Some(row) = self.item(at) else {
            return menu;
        };
        let menu = menu
            .item(item(
                "Open in a new query",
                Box::new(move |this, window, cx| {
                    this.open_kept(opened.clone(), to.clone(), window, cx);
                }),
            ))
            .item(item(
                "Insert in this query",
                Box::new(move |this, window, cx| {
                    this.library.close();
                    warn_if_masked(&inserted, window, cx);
                    this.insert_script(inserted.clone(), window, cx);
                }),
            ))
            .item(item(
                "Copy",
                staying(Box::new(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                })),
            ))
            .separator();
        match row {
            Item::Run(entry) => {
                let (id, database) = (entry.id.clone(), entry.database.clone());
                menu.item(item(
                    "Save as favorite…",
                    Box::new(move |this, window, cx| {
                        this.name_favorite(sql.clone(), Some(database.clone()), window, cx);
                    }),
                ))
                .separator()
                .item(item(
                    "Delete",
                    staying(Box::new(move |this, window, cx| {
                        let id = id.clone();
                        let delete = Box::new(move |all: &mut History| all.remove(&id));
                        this.keep(history, Some(delete), tell, window, cx);
                    })),
                ))
            }
            Item::Favorite(favorite) => {
                let all = match &self.library.favorites.read {
                    Some(Ok(all)) => all.all(),
                    _ => &[],
                };
                let place = all.iter().position(|other| other.id == favorite.id);
                let last = place.is_none_or(|place| place + 1 >= all.len());
                let step = |forward: bool| {
                    let id = favorite.id.clone();
                    staying(Box::new(move |this, window, cx| {
                        let id = id.clone();
                        let step = move |all: &mut Favorites| {
                            let place = all.all().iter().position(|other| other.id == id);
                            let place = place.unwrap_or_default();
                            let to = match forward {
                                true => place + 1,
                                false => place.saturating_sub(1),
                            };
                            all.move_to(&id, to);
                        };
                        this.change_favorites(step, window, cx);
                    }))
                };
                let (named, replaced) = (favorite.clone(), favorite.clone());
                let id = favorite.id.clone();
                menu.item(item(
                    "Rename…",
                    Box::new(move |this, window, cx| this.rename_favorite(&named, window, cx)),
                ))
                .item(
                    item(
                        "Replace with this script",
                        staying(Box::new(move |this, window, cx| {
                            let tied = replaced.database.is_some();
                            this.replace_favorite(replaced.id.clone(), tied, window, cx);
                        })),
                    )
                    .disabled(self.query().script.is_blank(cx)),
                )
                .item(item("Move up", step(false)).disabled(place == Some(0)))
                .item(item("Move down", step(true)).disabled(last))
                .separator()
                .item(item(
                    "Delete",
                    staying(Box::new(move |this, window, cx| {
                        let id = id.clone();
                        this.change_favorites(move |all| all.remove(&id), window, cx);
                    })),
                ))
            }
        }
    }

    pub(in super::super) fn render_library_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("database-library")
            .debug_selector(|| "database-library".into())
            .ghost()
            .small()
            .icon(Icon::new(IconName::Clock))
            .selected(self.library.open)
            .tooltip(t("History and favorites"))
            .on_click(cx.listener(|this, _, window, cx| this.toggle_library(window, cx)))
    }

    /// Over the right of the script and its results, while it is open.
    pub(in super::super) fn render_library(&self, cx: &mut Context<Self>) -> Option<Div> {
        let library = &self.library;
        if !library.open {
            return None;
        }
        let view = cx.weak_entity();
        let tabs = ui::segmented(
            "database-library-tab",
            &[t("History"), t("Favorites")],
            TABS.iter().position(|tab| *tab == library.tab),
            move |at, window, cx| {
                let _ = view.update(cx, |this, cx| {
                    (this.library.tab, this.library.cursor) = (TABS[*at], 0);
                    this.library.stale = true;
                    this.look_for_scripts(cx);
                    this.focus_library(window, cx);
                });
            },
        );
        let header = h_flex()
            .flex_none()
            .px(rems(10. / 16.))
            .pt(rems(10. / 16.))
            .child(
                div()
                    .debug_selector(|| "database-library-tabs".into())
                    .child(tabs),
            )
            .child(div().flex_1())
            .child(
                Button::new("database-library-close")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::X))
                    .tooltip(t("Close"))
                    .on_click(cx.listener(|this, _, window, cx| this.close_library(window, cx))),
            );
        let clear = matches!(&library.history.read, Some(Ok(all)) if !all.entries().is_empty())
            && library.tab == Tab::History;
        let panel = ui::island(cx)
            .debug_selector(|| "database-library-panel".into())
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &PrevScript, _, cx| this.move_in_library(false, cx)))
            .on_action(cx.listener(|this, _: &NextScript, _, cx| this.move_in_library(true, cx)))
            .on_action(cx.listener(|this, _: &OpenScript, window, cx| {
                this.open_chosen_script(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseLibrary, window, cx| {
                this.close_library(window, cx);
            }))
            .occlude()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(ui::search_well(&library.search).flex_none())
            .child(self.render_scripts(cx))
            .when(clear, |panel| {
                panel.child(
                    h_flex().flex_none().p(rems(6. / 16.)).child(
                        Button::new("database-library-clear")
                            .debug_selector(|| "database-library-clear".into())
                            .ghost()
                            .small()
                            .icon(Icon::new(IconName::Trash))
                            .label(t("Clear history"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.ask_to_clear_history(window, cx);
                            })),
                    ),
                )
            });
        Some(
            div()
                .absolute()
                .top_0()
                .bottom_3()
                .right_3()
                .left_3()
                .flex()
                .justify_end()
                .child(
                    div()
                        .h_full()
                        .w(rems(WIDTH / 16.))
                        .max_w_full()
                        .child(ui::popover_in("database-library-in", panel)),
                ),
        )
    }

    fn render_scripts(&self, cx: &mut Context<Self>) -> AnyElement {
        let library = &self.library;
        let broken = match library.tab {
            Tab::History => library.history.read.as_ref().map(|r| r.as_ref().err()),
            Tab::Favorites => library.favorites.read.as_ref().map(|r| r.as_ref().err()),
        };
        if let Some(Some(error)) = broken {
            return div()
                .flex_1()
                .min_h_0()
                .px_3()
                .py_2()
                .child(unreadable(error, cx))
                .into_any_element();
        }
        let Some(found) = &library.found else {
            return h_flex()
                .flex_1()
                .items_start()
                .px_3()
                .py_2()
                .gap_2()
                .text_sm()
                .text_color(ui::muted())
                .child(Spinner::new().small())
                .child(t("Loading…"))
                .into_any_element();
        };
        if found.len() == 0 {
            let searching = !library.search.read(cx).value().trim().is_empty();
            let (icon, text) = match library.tab {
                _ if searching => (IconName::Search, "No script matches."),
                Tab::History => (
                    IconName::Clock,
                    "The scripts you run are kept here, on this computer only.",
                ),
                Tab::Favorites => (
                    IconName::Star,
                    "Save a script with the star over the editor to have it here.",
                ),
            };
            return v_flex()
                .debug_selector(|| "database-library-empty".into())
                .flex_1()
                .items_center()
                .px_4()
                .py_8()
                .gap_2()
                .child(Icon::new(icon).text_color(ui::faint()))
                .child(
                    div()
                        .text_sm()
                        .text_center()
                        .text_color(ui::muted())
                        .child(t(text)),
                )
                .into_any_element();
        }
        let rows = uniform_list(
            "database-library-rows",
            found.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                range
                    .filter_map(|at| this.render_script(at, cx))
                    .collect::<Vec<_>>()
            }),
        );
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                rows.size_full()
                    .px(rems(6. / 16.))
                    .pb(rems(6. / 16.))
                    .track_scroll(&library.scroll),
            )
            .vertical_scrollbar(&library.scroll)
            .into_any_element()
    }

    fn render_script(&self, at: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let item = self.item(at)?;
        let line = |text: String| {
            div()
                .truncate()
                .font_family(ui::mono())
                .text_size(ui::code_rems(12.))
                .child(text)
        };
        let faint = |text: String| {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(ui::muted())
                .child(text)
        };
        let sql = preview(headline(item.sql()));
        let (first, second) = match item {
            Item::Run(entry) => {
                let when = relative_time_in(language(), now_ms(), entry.started);
                let when = format!("{when} · {}", seconds(entry.elapsed_ms));
                let place = match entry.database.as_str() {
                    "" => entry.server.clone(),
                    database => format!("{} · {database}", entry.server),
                };
                let (icon, tone, text) = ended(entry.outcome);
                let end = h_flex()
                    .flex_none()
                    .gap_1()
                    .text_xs()
                    .text_color(ui::muted())
                    .child(when)
                    .child(Icon::new(icon).xsmall().ml_1().text_color(tone))
                    .child(text);
                (
                    line(sql).text_color(ui::fg()),
                    h_flex().gap_2().child(faint(place)).child(end),
                )
            }
            Item::Favorite(favorite) => {
                let name = div()
                    .truncate()
                    .text_size(rems(13. / 16.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ui::fg())
                    .child(preview(&favorite.name));
                let database = favorite.database.clone().map(|database| {
                    div()
                        .flex_none()
                        .max_w(rems(160. / 16.))
                        .truncate()
                        .text_xs()
                        .text_color(ui::muted())
                        .child(database)
                });
                let sql = line(sql).flex_1().min_w_0().text_color(ui::muted());
                (name, h_flex().gap_2().child(sql).children(database))
            }
        };
        let (view, other) = (cx.weak_entity(), cx.weak_entity());
        let menu = move |view: &WeakEntity<Self>, menu: PopupMenu, cx: &App| match view.upgrade() {
            Some(this) => this.read(cx).library_menu(menu, at, view, cx),
            None => menu,
        };
        let more = Button::new(("database-library-more", at))
            .debug_selector(move || format!("database-library-more-{at}"))
            .ghost()
            .xsmall()
            .icon(Icon::new(IconName::Ellipsis))
            .when(self.open_menu.is_none(), |more| more.tooltip(t("More")))
            .dropdown_menu(move |popup, _, cx| menu(&view, popup, cx));
        let row = h_flex()
            .id(("database-library-row", at))
            .debug_selector(move || format!("database-library-row-{at}"))
            .w_full()
            .h(rems(ROW / 16.))
            .pl_3()
            .pr_1p5()
            .gap_2()
            .rounded(rems(ui::ISLAND_ROW / 16.))
            .cursor_pointer()
            .hover(|row| row.bg(ui::surface_hover()))
            .when(at == self.library.cursor, |row| row.bg(ui::surface_hover()))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_script_at(at, window, cx);
            }))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(first)
                    .child(second),
            )
            .child(
                div()
                    .flex_none()
                    // Its click isn't the row's.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(more),
            )
            .context_menu(move |popup, _, cx| {
                let opened = cx.entity();
                let _ = other.update(cx, |this, cx| this.menu_opened(&opened, cx));
                menu(&other, popup, cx)
            });
        Some(row.into_any_element())
    }
}

fn unreadable(error: &str, cx: &mut Context<DatabaseView>) -> Div {
    ui::card()
        .debug_selector(|| "database-library-broken".into())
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
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .child(t("This list can't be read. Nothing is saved over it.")),
                )
                .child(
                    Button::new("database-library-retry")
                        .ghost()
                        .xsmall()
                        .label(t("Retry"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.read_library(window, cx);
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
