//! The bar under a query, always there: where it runs and as whom, how its
//! connection is and how long its last run took, in the connection's color.

use gentle_core::sql::connection::product;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Icon, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::environment;
use super::results::{rows_label, seconds};
use super::view::{DatabaseView, Link, Trouble};
use crate::shared::i18n::t;
use crate::shared::ui;

/// A part of the bar in px at 100 %: about what a character takes, the space
/// after it and its icon's, and the characters past which a name is cut.
const CHAR: f32 = 6.4;
const GAP: f32 = 12.;
const ICON: f32 = 18.;
const LONGEST: usize = 34;

fn room(text: &str) -> f32 {
    text.chars().count().min(LONGEST) as f32 * CHAR + GAP
}

/// What a narrow bar leaves out: the version first, then the login. What
/// always stays takes a second line when it has to.
#[derive(Debug, PartialEq)]
struct Fit {
    version: bool,
    login: bool,
    one_line: bool,
}

fn fit(width: f32, always: f32, login: f32, version: f32) -> Fit {
    Fit {
        version: always + login + version <= width,
        login: always + login <= width,
        one_line: always <= width,
    }
}

/// "01:02:05"
fn clock(seconds: u64) -> String {
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    format!("{hours:02}:{minutes:02}:{:02}", seconds % 60)
}

/// A part of the bar. `name` and its text find it in the tests.
fn part(name: &'static str, text: String, tip: Option<String>) -> Stateful<Div> {
    let selector = format!("{name}: {text}");
    div()
        .id(name)
        .debug_selector(move || selector)
        .flex_none()
        .whitespace_nowrap()
        .when_some(tip, |part, tip| {
            part.tooltip(move |window, cx| ui::tooltip(tip.clone()).build(window, cx))
        })
        .child(text)
}

/// A name that is cut when it has no room, whole in its tooltip.
fn name(text: String) -> Div {
    div()
        .min_w(rems(40. / 16.))
        .max_w(rems(LONGEST as f32 * CHAR / 16.))
        .truncate()
        .child(text)
}

impl DatabaseView {
    pub(super) fn render_status_bar(&self, cx: &mut Context<Self>) -> Div {
        let query = self.query();
        let connection = self.shown_connection();
        let session = query.link.as_ref().and_then(|link| link.on.as_ref());
        let connecting = query.link.is_some() || matches!(self.link, Link::Connecting { .. });
        let (icon, color, state) = match &query.run {
            Some(run) if run.stopping => (IconName::Square, ui::warning(), "Stopping…"),
            Some(run) if run.is_estimate() => {
                (IconName::Workflow, ui::info(), "Working out the plan…")
            }
            Some(_) => (IconName::Play, ui::info(), "Running…"),
            None if session.is_some() => (IconName::Plug, ui::success(), "Connected"),
            None if connecting => (IconName::Plug, ui::warning(), "Connecting…"),
            None => (IconName::Unplug, ui::danger(), "Disconnected"),
        };
        let state = t(state);
        let connect = (query.run.is_none() && session.is_none() && !connecting)
            .then(|| self.render_connect(cx))
            .flatten();

        let address = connection.map_or(String::new(), |c| c.server.clone());
        let version = session.map(|session| product(&session.version));
        let version = version.filter(|version| !version.is_empty());
        let version = version.map(|version| format!("({version})"));
        let login = session.map(|session| format!("{} ({})", session.login, session.id));
        // Connecting, the one it was on is only where it will go.
        let database = match session {
            Some(session) => Some(session.database.clone()),
            None if connecting => None,
            None => query.database.clone(),
        };
        let last = query.results.finished.as_ref().map(|last| last.elapsed);
        let elapsed = match &query.run {
            // The time is the last script's, as the rows are.
            Some(run) if !run.is_estimate() => run.started.elapsed(),
            _ => last.unwrap_or_default(),
        };
        let time = clock(elapsed.as_secs());
        let exact = last.filter(|_| query.run.is_none());
        let exact = exact.map(|last| seconds(last.as_millis() as u64));
        let rows = rows_label(query.results.rows());

        let environment = connection.and_then(|c| c.environment());
        let always = [
            Some(state),
            query.open_transaction.then(|| t("Open transaction")),
            environment.map(environment::word),
            connect.is_some().then(|| t("Reconnect")),
        ]
        .into_iter()
        .flatten()
        .map(|text| room(text) + ICON)
        .sum::<f32>()
            + [&address, &time, &rows]
                .map(|text| room(text))
                .iter()
                .sum::<f32>()
            + database.as_deref().map_or(0., room)
            + if session.is_some_and(|session| session.encrypted) {
                ICON + GAP
            } else {
                0.
            };
        // Its own padding and the space beside the explorer.
        let width = self.width - self.column_width() - 32.;
        let fit = fit(
            width,
            always,
            login.as_deref().map_or(0., room),
            version.as_deref().map_or(0., room),
        );

        let tint = connection.and_then(environment::color);
        let surface = tint.map(ui::wash);
        let ink = |color: Hsla| surface.map_or(color, |surface| ui::ink_on(color, surface));
        let light = |icon: IconName, color: Hsla| {
            Icon::new(icon)
                .size(rems(12. / 16.))
                .flex_none()
                .text_color(ink(color))
        };
        let left = h_flex()
            .flex_none()
            .gap_3()
            .child(
                h_flex().gap_1p5().child(light(icon, color)).child(
                    part("database-bar-state", state.into(), None).text_color(ink(ui::fg())),
                ),
            )
            .children(connect)
            .when(query.open_transaction, |left| {
                let what = t("COMMIT to keep the changes or ROLLBACK to undo them");
                left.child(
                    h_flex()
                        .id("database-open-transaction")
                        .debug_selector(|| "database-open-transaction".into())
                        .gap_1p5()
                        .whitespace_nowrap()
                        .text_color(ink(ui::fg()))
                        .tooltip(move |window, cx| ui::tooltip(what).build(window, cx))
                        .child(light(IconName::CircleAlert, ui::warning()))
                        .child(t("Open transaction")),
                )
            })
            .children(connection.and_then(|c| environment::chip(c, "database-bar-environment")));

        let lock = session.filter(|session| session.encrypted).map(|_| {
            let tip = t("Encrypted connection: what goes to the server and comes back can't be read on the way");
            div()
                .id("database-bar-encrypted")
                .debug_selector(|| "database-bar-encrypted".into())
                .flex_none()
                .tooltip(move |window, cx| ui::tooltip(tip).build(window, cx))
                .child(light(IconName::Lock, ui::muted()))
        });
        let about = match session {
            Some(session) => format!("{address}\nSQL Server {}", session.version),
            None => address.clone(),
        };
        let shown = version.filter(|_| fit.version);
        let selector = match &shown {
            Some(version) => format!("database-bar-server: {address} {version}"),
            None => format!("database-bar-server: {address}"),
        };
        let server = h_flex()
            .id("database-bar-server")
            .debug_selector(move || selector)
            .min_w_0()
            .gap_1()
            .text_color(ink(ui::fg()))
            .tooltip(move |window, cx| ui::tooltip(about.clone()).build(window, cx))
            .child(name(address))
            .children(shown.map(|version| div().flex_none().whitespace_nowrap().child(version)));
        let database = database.map(|database| {
            let (selector, tip) = (
                format!("database-bar-database: {database}"),
                database.clone(),
            );
            div()
                .id("database-bar-database")
                .debug_selector(move || selector)
                .min_w_0()
                .text_color(ink(ui::fg()))
                .tooltip(move |window, cx| ui::tooltip(tip.clone()).build(window, cx))
                .child(name(database))
        });
        let login = login.filter(|_| fit.login).map(|login| {
            let tip = t("Login and session: {login}").replace("{login}", &login);
            part("database-bar-login", login, Some(tip))
                .flex_shrink(1.)
                .max_w(rems(LONGEST as f32 * CHAR / 16.))
                .truncate()
        });
        let right = h_flex()
            .min_w_0()
            .max_w_full()
            .gap_3()
            .children(lock)
            .child(server)
            .children(login)
            .children(database)
            .child(part("database-bar-time", time, exact))
            .child(part("database-bar-rows", rows, None))
            // The one thing that moves, and only while it is on screen.
            .when(query.run.is_some(), |right| {
                right.child(
                    div()
                        .debug_selector(|| "database-bar-ticking".into())
                        .child(ui::each_second()),
                )
            });
        h_flex()
            .debug_selector(|| "database-bar".into())
            .flex_none()
            .w_full()
            .min_h(rems(24. / 16.))
            .px_3()
            .py_1()
            .gap_x_3()
            .gap_y_1()
            .rounded_b_xl()
            .overflow_hidden()
            .text_size(rems(11. / 16.))
            .bg(surface.unwrap_or_else(ui::status_bar))
            .text_color(ink(ui::muted()))
            .child(left)
            .map(|bar| match fit.one_line {
                true => bar.child(div().flex_1()),
                false => bar.flex_wrap(),
            })
            .child(right)
    }

    /// The way back of a query that has no connection: its own, or the
    /// server's.
    fn render_connect(&self, cx: &mut Context<Self>) -> Option<Button> {
        let (id, on) = (self.query().id, self.link.is_on());
        let connection = self.connection.clone();
        if !on && connection.is_none() {
            return None;
        }
        let lost = on || matches!(self.trouble, Some(Trouble::Lost(_)));
        Some(
            Button::new("database-bar-connect")
                .debug_selector(|| "database-bar-connect".into())
                .xsmall()
                .label(t(if lost { "Reconnect" } else { "Connect" }))
                .on_click(
                    cx.listener(move |this, _, window, cx| match connection.clone() {
                        Some(connection) if !on => this.connect_saved(connection, window, cx),
                        _ => this.reconnect(id, window, cx),
                    }),
                ),
        )
    }
}

#[cfg(test)]
mod tests;
