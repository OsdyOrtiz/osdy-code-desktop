//! The button that names the server shown, and its menu: the saved connections
//! with their state, and what can be done with this one.

use gentle_core::sql::connection::Connection;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::*;

use super::environment;
use super::screen::DatabaseScreen;
use super::view::sign_in;
use crate::shared::i18n::t;
use crate::shared::ui;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum State {
    Off,
    Connecting,
    On,
}

/// A saved connection, or an open one.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Row {
    pub(super) connection: Connection,
    pub(super) state: State,
    /// Its server is the one shown.
    pub(super) shown: bool,
}

pub(super) struct ServerPicker {
    screen: WeakEntity<DatabaseScreen>,
}

fn address(connection: &Connection) -> String {
    format!("{} · {}", connection.server, sign_in(&connection.auth))
}

fn render_row(row: &Row) -> Div {
    let (label, tone) = match row.state {
        State::Off => (None, ui::faint()),
        State::Connecting => (Some(t("Connecting…")), ui::warning()),
        State::On => (Some(t("Connected")), ui::success()),
    };
    h_flex()
        .w_full()
        .gap_2()
        .py_0p5()
        .child(
            div()
                .flex_none()
                .size(rems(7. / 16.))
                .rounded_full()
                .bg(tone),
        )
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
                                .text_color(ui::fg())
                                .child(row.connection.title().to_owned()),
                        )
                        .children(environment::chip(
                            &row.connection,
                            "database-menu-environment",
                        )),
                )
                .child(
                    div()
                        .truncate()
                        .text_xs()
                        .text_color(ui::muted())
                        .child(address(&row.connection)),
                ),
        )
        .children(label.map(|label| {
            div()
                .flex_none()
                .text_xs()
                .text_color(ui::muted())
                .child(label)
        }))
}

impl ServerPicker {
    pub(super) fn new(screen: WeakEntity<DatabaseScreen>) -> Self {
        Self { screen }
    }

    /// Whether it goes to another server than the one being signed in to.
    pub(super) fn leads_away(&self, cx: &App) -> bool {
        (self.screen.upgrade()).is_some_and(|screen| screen.read(cx).count() > 1)
    }

    fn menu(
        screen: &WeakEntity<DatabaseScreen>,
        menu: PopupMenu,
        window: &Window,
        cx: &App,
    ) -> PopupMenu {
        type Act = Box<dyn Fn(&mut DatabaseScreen, &mut Window, &mut Context<DatabaseScreen>)>;
        let Some(rows) = screen.upgrade().map(|screen| screen.read(cx).rows(cx)) else {
            return menu;
        };
        let on_click = |act: Act| {
            let screen = screen.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                let _ = screen.update(cx, |screen, cx| act(screen, window, cx));
            }
        };
        let item =
            |label: &'static str, act: Act| PopupMenuItem::new(t(label)).on_click(on_click(act));
        let shown = rows.iter().find(|row| row.shown).cloned();
        let menu = menu
            .scrollable(true)
            .max_h(rems(460. / 16.).to_pixels(window.rem_size()))
            .min_w(rems(280. / 16.).to_pixels(window.rem_size()));
        let menu = rows.into_iter().fold(menu, |menu, row| {
            let connection = row.connection.clone();
            let open: Act = Box::new(move |screen, window, cx| {
                screen.open(connection.clone(), window, cx);
            });
            menu.item(
                PopupMenuItem::element({
                    let row = row.clone();
                    move |_, _| render_row(&row)
                })
                .checked(row.shown)
                .on_click(on_click(open)),
            )
        });
        let new: Act = Box::new(|screen, window, cx| screen.edit(None, window, cx));
        let menu = menu.separator().item(item("New connection…", new));
        let Some(Row {
            connection, state, ..
        }) = shown
        else {
            return menu;
        };
        let edit: Act = Box::new(move |screen, window, cx| {
            screen.edit(Some(connection.clone()), window, cx);
        });
        let menu = menu.item(item("Edit", edit));
        if state != State::On {
            return menu;
        }
        let disconnect: Act = Box::new(|screen, window, cx| screen.disconnect(window, cx));
        menu.item(item("Disconnect", disconnect))
    }
}

impl Render for ServerPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(screen) = self.screen.upgrade() else {
            return div().into_any_element();
        };
        let screen = screen.read(cx);
        let (shown, version) = screen.shown(cx);
        let (name, about) = match &shown {
            Some(connection) => (connection.title().to_owned(), address(connection)),
            None => (t("New connection").to_owned(), t("Not connected").into()),
        };
        let tip = match version {
            Some(version) => format!("{about}\n{version}"),
            None => about.clone(),
        };
        let weak = self.screen.clone();
        let edge = shown.as_ref().and_then(environment::color);
        let chip = shown
            .as_ref()
            .and_then(|shown| environment::chip(shown, "database-server-environment"));
        Button::new("database-server")
            .debug_selector(|| "database-server".into())
            .ghost()
            .w(screen.column_width(cx) - px(16.))
            .h(rems(46. / 16.))
            .px_2()
            .bg(ui::well())
            .border_1()
            .border_color(edge.map_or_else(ui::input, |color| color.opacity(0.75)))
            .tooltip(tip)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(Icon::new(IconName::Server).small().text_color(ui::muted()))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .items_start()
                            .child(
                                h_flex()
                                    .max_w_full()
                                    .gap_2()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(rems(13. / 16.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(ui::fg())
                                            .child(name),
                                    )
                                    .children(chip),
                            )
                            .child(
                                div()
                                    .max_w_full()
                                    .truncate()
                                    .text_xs()
                                    .text_color(ui::muted())
                                    .child(about),
                            ),
                    ),
            )
            .dropdown_caret(true)
            .dropdown_menu(move |menu, window, cx| Self::menu(&weak, menu, window, cx))
            .into_any_element()
    }
}
