//! What the activity's tab shows: how it is being read, who blocks whom as
//! trees, and the sessions as a table.

use gentle_core::sql::activity::{Activity, Blocker, Chain, Line, Session};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::results::preview;
use super::super::view::{DatabaseView, Link};
use super::{
    ActivityPage, CONTEXT, CloseDetails, EVERY, List, NextSession, PrevSession, key, when_drawn,
    words,
};
use crate::shared::i18n::t;
use crate::shared::ui;

/// The details' width in px at 100 %, and under which widths of the page they
/// take less, and are over the rest.
const DETAILS: f32 = 316.;
const LESS_DETAILS: f32 = 286.;
const TIGHT: f32 = 1000.;
const NARROW: f32 = 860.;
/// Under this the chains don't say the computer and the program.
const SHORT: f32 = 740.;
/// Under this the table scrolls sideways.
const LEAST: f32 = 1080.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Column {
    Id,
    Login,
    Database,
    State,
    Time,
    Wait,
    Text,
    Host,
    Program,
}

const COLUMNS: [(Column, &str); 9] = [
    (Column::Id, "Session"),
    (Column::Login, "Login"),
    (Column::Database, "Database"),
    (Column::State, "State"),
    (Column::Time, "Time"),
    (Column::Wait, "Wait"),
    (Column::Text, "What it runs"),
    (Column::Host, "Computer"),
    (Column::Program, "Program"),
];

impl Column {
    fn is_number(self) -> bool {
        matches!(self, Self::Id | Self::Time)
    }

    /// Its cell, in px at 100 %; what it runs takes the rest.
    fn cell(self) -> Div {
        let cell = div().px_2p5().truncate();
        let fixed = |width: f32| cell.flex_none().w(rems(width / 16.));
        match self {
            Self::Id => fixed(68.).text_right(),
            Self::Login => fixed(170.),
            Self::Database => fixed(110.),
            Self::State => fixed(120.),
            Self::Time => fixed(96.).text_right(),
            Self::Wait => fixed(140.),
            Self::Host => fixed(112.),
            Self::Program => fixed(140.),
            Self::Text => div().px_2p5().truncate().flex_1().min_w_0(),
        }
    }
}

pub(super) fn blocks(count: usize) -> Div {
    let text = t("Blocks {count}").replace("{count}", &count.to_string());
    let selector = format!("database-activity-blocks: {text}");
    ui::chip(text, ui::danger())
        .debug_selector(move || selector)
        .flex_none()
        .whitespace_nowrap()
}

/// What the table's waiting column says.
fn waits(session: &Session) -> Option<(String, bool)> {
    let wait = session.wait.as_ref()?;
    Some(match wait.blocker {
        Some(Blocker::Session(id)) => {
            (t("For session {id}").replace("{id}", &id.to_string()), true)
        }
        Some(_) => (t("For another transaction").into(), true),
        None => (wait.kind.clone(), false),
    })
}

/// The lines that go to a session from the one it waits for.
fn branches(trail: &[bool], last: bool) -> impl Iterator<Item = Div> {
    let line = || div().absolute().bg(ui::border_strong());
    let cell = || {
        div()
            .relative()
            .flex_none()
            .w(rems(14. / 16.))
            .h(rems(32. / 16.))
    };
    let down = move || line().left(relative(0.5)).top_0().w(px(1.5));
    let passes: Vec<_> = trail
        .iter()
        .map(|goes_on| cell().when(*goes_on, |cell| cell.child(down().h_full())))
        .collect();
    let own = cell()
        .child(match last {
            true => down().h(relative(0.5)),
            false => down().h_full(),
        })
        .child(
            line()
                .left(relative(0.5))
                .top(relative(0.5))
                .right(px(-4.))
                .h(px(1.5)),
        );
    passes.into_iter().chain([own])
}

impl DatabaseView {
    /// The table's sessions: the ones with what was typed, in its order.
    pub(super) fn table_rows<'a>(&self, page: &'a ActivityPage, cx: &App) -> Vec<&'a Session> {
        let typed = page.filter.read(cx).value().trim().to_lowercase();
        let sessions = page.found.iter().flat_map(|found| &found.sessions);
        let mut rows: Vec<_> = sessions
            .filter(|session| {
                if typed.is_empty() {
                    return true;
                }
                let own = self.own(session).map(|own| words::own(&own));
                let wait = session.wait.as_ref();
                let object = wait.and_then(|wait| page.name(wait.resource.as_ref()?));
                let text = [
                    session.id.to_string(),
                    session.login.clone(),
                    session.host.clone(),
                    session.program.clone(),
                    session.database.clone(),
                    session.text().to_owned(),
                    wait.map_or(String::new(), |wait| wait.kind.clone()),
                    waits(session).map_or(String::new(), |(text, _)| text),
                    object.map_or(String::new(), |name| {
                        format!("{}.{}", name.schema, name.name)
                    }),
                    own.unwrap_or_default(),
                ];
                text.join(" ").to_lowercase().contains(&typed)
            })
            .collect();
        let (column, up) = page.sort;
        let word = |session: &Session| match column {
            Column::Login => session.login.to_lowercase(),
            Column::Database => session.database.to_lowercase(),
            Column::State => words::state(page, session).2.to_lowercase(),
            Column::Wait => waits(session).map_or(String::new(), |(text, _)| text.to_lowercase()),
            Column::Text => session.text().trim().to_lowercase(),
            Column::Host => session.host.to_lowercase(),
            Column::Program => session.program.to_lowercase(),
            Column::Id | Column::Time => String::new(),
        };
        rows.sort_by(|one, other| {
            let order = match column {
                Column::Id => one.id.cmp(&other.id),
                Column::Time => one.seconds.cmp(&other.seconds),
                _ => word(one).cmp(&word(other)),
            };
            let order = if up { order } else { order.reverse() };
            order.then(one.id.cmp(&other.id))
        });
        rows
    }

    /// Beside the explorer's other buttons.
    pub(in super::super) fn render_activity_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("database-activity-button")
            .debug_selector(|| "database-activity-button".into())
            .ghost()
            .xsmall()
            .icon(Icon::new(IconName::Activity))
            .selected(self.shown_activity().is_some())
            .tooltip(t("The server's activity"))
            .on_click(cx.listener(|this, _, window, cx| this.open_activity(window, cx)))
    }

    pub(in super::super) fn render_activity(
        &self,
        page: &ActivityPage,
        cx: &mut Context<Self>,
    ) -> Div {
        let width = self.width - self.column_width() - 12.;
        let over = width < NARROW;
        let details = match width {
            NARROW..TIGHT => LESS_DETAILS,
            _ => DETAILS,
        };
        let main = if over { width } else { width - details };
        let body = match &page.found {
            Some(found) => {
                let list = v_flex()
                    .id("database-activity-main")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .child(self.render_blocking(page, found, main, cx))
                    .child(self.render_sessions(page, found, cx));
                let aside = (!over || page.open).then(|| {
                    let aside = self.render_session_details(page, over, cx);
                    match over {
                        false => aside
                            .flex_none()
                            .w(rems(details / 16.))
                            .h_full()
                            .pl_3()
                            .pr_3p5()
                            .pb_3p5(),
                        true => aside
                            .occlude()
                            .absolute()
                            .right(rems(12. / 16.))
                            .top_0()
                            .w(rems(330. / 16.))
                            .max_w(relative(0.94))
                            .max_h(relative(0.97))
                            .p_3p5()
                            .bg(ui::popover_bg())
                            .border_1()
                            .border_color(ui::border_strong())
                            .rounded(rems(18. / 16.))
                            .shadow_lg(),
                    }
                });
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(list)
                    .children(aside)
            }
            None if page.failed.is_some() || page.trouble.is_some() => div().flex_1(),
            None => div()
                .debug_selector(|| "database-activity-loading".into())
                .flex_1()
                .p_4()
                .child(
                    h_flex()
                        .gap_2()
                        .text_sm()
                        .text_color(ui::muted())
                        .child(Spinner::new().small())
                        .child(t("Reading the server's activity…")),
                ),
        };
        let watch = (page.due || page.asking || page.drawn.is_some() || !page.told.is_empty())
            .then(|| when_drawn(cx.weak_entity(), Self::activity_drawn));
        v_flex()
            .debug_selector(|| "database-activity".into())
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &PrevSession, _, cx| this.step_session(false, cx)))
            .on_action(cx.listener(|this, _: &NextSession, _, cx| this.step_session(true, cx)))
            .on_action(cx.listener(|this, _: &CloseDetails, _, cx| this.close_details(cx)))
            .track_focus(&page.focus)
            .relative()
            .flex_1()
            .min_h_0()
            .children(watch)
            .child(self.render_activity_header(page, cx))
            .children(self.render_activity_trouble(page, cx))
            .child(body)
    }

    fn render_activity_header(&self, page: &ActivityPage, cx: &mut Context<Self>) -> Div {
        let server = match &self.link {
            Link::On { connection, .. } => connection.title().to_owned(),
            _ => String::new(),
        };
        let how = if page.link.is_none() {
            t("Not being updated").to_owned()
        } else if page.asking {
            t("Paused while you decide").into()
        } else if page.slow {
            t("The server is taking long to answer…").into()
        } else if !page.auto {
            t("Paused").into()
        } else {
            let text = match page.wait > EVERY {
                true => "Every {count} s, as the server is slow or fails",
                false => "Every {count} s",
            };
            t(text).replace("{count}", &page.wait.as_secs().to_string())
        };
        let how = match &page.found {
            Some(found) => {
                let time = words::clock(&found.read_at);
                format!("{how} · {}", t("updated at {time}").replace("{time}", time))
            }
            None => how,
        };
        let selector = format!("database-activity-how: {how}");
        let (icon, label) = match page.auto {
            true => (IconName::Pause, "Pause"),
            false => (IconName::Play, "Resume"),
        };
        h_flex()
            .flex_none()
            .flex_wrap()
            .gap_x_3()
            .gap_y_1()
            .px_3p5()
            .pt_2p5()
            .pb_2()
            .child(
                div()
                    .flex_1()
                    .min_w(rems(160. / 16.))
                    .truncate()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t("Activity of {server}").replace("{server}", &server)),
            )
            .child(
                div()
                    .debug_selector(move || selector)
                    .text_xs()
                    .text_color(if page.slow || page.wait > EVERY {
                        ui::warning()
                    } else {
                        ui::muted()
                    })
                    .child(how),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap_1p5()
                    .child(
                        Button::new("database-activity-pause")
                            .debug_selector(|| "database-activity-pause".into())
                            .small()
                            .icon(Icon::new(icon))
                            .label(t(label))
                            .disabled(page.link.is_none())
                            .on_click(cx.listener(|this, _, _, cx| this.pause_activity(cx))),
                    )
                    .child(
                        Button::new("database-activity-refresh")
                            .debug_selector(|| "database-activity-refresh".into())
                            .small()
                            .icon(Icon::new(IconName::RefreshCw))
                            .label(t("Refresh"))
                            .disabled(page.link.is_none() || page.slow)
                            .on_click(cx.listener(|this, _, _, cx| this.refresh_activity(cx))),
                    ),
            )
    }

    /// Why what is shown isn't of now.
    fn render_activity_trouble(&self, page: &ActivityPage, cx: &mut Context<Self>) -> Option<Div> {
        let (text, detail) = match (&page.trouble, &page.failed) {
            (Some(problem), _) => (
                "The activity has no connection to the server. The queries keep their own.",
                problem.detail.clone(),
            ),
            (None, Some(error)) => ("The server's activity couldn't be read.", error.clone()),
            _ => return None,
        };
        let lost = page.trouble.is_some();
        Some(
            ui::card()
                .debug_selector(|| "database-activity-trouble".into())
                .flex_none()
                .mx_3()
                .mb_2()
                .p_3()
                .gap_1()
                .text_size(rems(13. / 16.))
                .border_color(ui::warning().opacity(0.35))
                .child(t(text))
                .child(div().text_xs().text_color(ui::muted()).child(detail))
                .when(lost, |card| {
                    card.child(
                        h_flex().child(
                            Button::new("database-activity-reconnect")
                                .debug_selector(|| "database-activity-reconnect".into())
                                .outline()
                                .xsmall()
                                .label(t("Reconnect"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.connect_activity(cx);
                                })),
                        ),
                    )
                }),
        )
    }

    fn render_blocking(
        &self,
        page: &ActivityPage,
        found: &Activity,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let title = || {
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(t("Blocking"))
        };
        let section = v_flex();
        let chains = found.chains();
        let grant = (!found.complete).then(|| self.render_grant(found));
        if chains.is_empty() {
            let calm = found.complete.then(|| {
                h_flex()
                    .debug_selector(|| "database-activity-calm".into())
                    .mx_3()
                    .px_3()
                    .py_2p5()
                    .gap_2p5()
                    .rounded_xl()
                    .bg(ui::popover_bg())
                    .text_size(rems(13. / 16.))
                    .child(Icon::new(IconName::Check).small().text_color(ui::success()))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("Nobody waits for another session.")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(ui::muted())
                            .child(t("If someone blocks, it shows here.")),
                    )
            });
            return section
                .child(div().px_3p5().pb_2().child(title()))
                .children(calm)
                .children(grant);
        }
        let waiting = found.waiting();
        let text = match (waiting, chains.len()) {
            (1, _) => "1 session waits for another one.",
            (_, 1) => "{count} sessions wait for another one.",
            _ => "{count} sessions wait for {others} others.",
        };
        let text = t(text)
            .replace("{count}", &waiting.to_string())
            .replace("{others}", &chains.len().to_string());
        let longest = found.longest_wait().unwrap_or_default();
        let longest = t("The longest wait is {time}.").replace("{time}", &words::time(longest));
        let summary = format!("{text} {longest}");
        let selector = format!("database-activity-summary: {summary}");
        section
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_x_2p5()
                    .px_3p5()
                    .pb_2()
                    .child(title())
                    .child(
                        div()
                            .debug_selector(move || selector)
                            .text_size(rems(13. / 16.))
                            .text_color(ui::muted())
                            .child(summary),
                    ),
            )
            .child(
                v_flex()
                    .px_3()
                    .gap_2()
                    .children(
                        chains.iter().enumerate().map(|(at, chain)| {
                            self.render_chain(page, found, at, chain, width, cx)
                        }),
                    )
                    .children(grant.map(|grant| grant.mx_0())),
            )
    }

    /// Only this login's own sessions are here, and what it takes to see more.
    fn render_grant(&self, found: &Activity) -> Div {
        let login = found.sessions.iter().find(|session| session.own);
        let login = login.map_or("", |session| session.login.as_str());
        let script = found.grant_script();
        v_flex()
            .debug_selector(|| "database-activity-limited".into())
            .mx_3()
            .p_3p5()
            .gap_2p5()
            .rounded_xl()
            .bg(ui::popover_bg())
            .text_size(rems(13. / 16.))
            .child(
                h_flex()
                    .items_start()
                    .gap_2p5()
                    .child(
                        Icon::new(IconName::Lock)
                            .small()
                            .mt_0p5()
                            .flex_none()
                            .text_color(ui::warning()),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(t("You only see the sessions of your own login")),
                            )
                            .child(div().text_color(ui::muted()).child(
                                t("{login} lacks the VIEW SERVER STATE permission. There may be blocking that doesn't show here.")
                                    .replace("{login}", login),
                            )),
                    ),
            )
            .children(script.map(|script| {
                let copied = script.clone();
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        ui::well_box()
                            .flex_1()
                            .min_w(rems(260. / 16.))
                            .px_3()
                            .py_2()
                            .child(script),
                    )
                    .child(
                        Button::new("database-activity-grant")
                            .debug_selector(|| "database-activity-grant".into())
                            .small()
                            .icon(Icon::new(IconName::Copy))
                            .label(t("Copy script"))
                            .on_click(move |_, _, cx| {
                                let text = copied.clone();
                                cx.write_to_clipboard(ClipboardItem::new_string(text));
                            }),
                    )
            }))
            .child(
                div().text_xs().text_color(ui::muted()).child(t(
                    "Whoever manages the server runs it. It lets this login see what everyone runs.",
                )),
            )
    }

    fn render_chain(
        &self,
        page: &ActivityPage,
        found: &Activity,
        at: usize,
        chain: &Chain,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let head = match chain.head {
            Blocker::Session(id) => found.session(id),
            _ => None,
        };
        let first = match head {
            Some(session) => self.render_head(page, session, chain, width, cx),
            None => {
                let text = words::absent(chain.head, found.complete);
                h_flex()
                    .debug_selector(move || format!("database-activity-absent-{at}"))
                    .min_h(rems(38. / 16.))
                    .px_2()
                    .gap_2()
                    .text_size(rems(13. / 16.))
                    .child(Icon::new(IconName::Lock).small().text_color(ui::danger()))
                    .when_some(
                        match chain.head {
                            Blocker::Session(id) => Some(id),
                            _ => None,
                        },
                        |row, id| {
                            row.child(
                                div()
                                    .font_family(ui::mono())
                                    .text_size(ui::code_rems(12.))
                                    .child(id.to_string()),
                            )
                        },
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(ui::muted())
                            .child(text),
                    )
                    .child(blocks(chain.lines.len()))
            }
        };
        // Whether each level above has more under it.
        let mut trail = Vec::new();
        let lines: Vec<_> = chain
            .lines
            .iter()
            .filter_map(|line| {
                trail.truncate(line.level - 1);
                let row =
                    self.render_line(page, found.session(line.session)?, line, &trail, width, cx);
                trail.push(!line.last);
                Some(row)
            })
            .collect();
        v_flex()
            .debug_selector(move || format!("database-activity-chain-{at}"))
            .p_1()
            .rounded_xl()
            .bg(ui::popover_bg())
            .child(first)
            .children(lines)
            .when(chain.cycle, |body| {
                let text = "They wait for each other. The server cuts one of them by itself in a few seconds.";
                body.child(
                    div()
                        .debug_selector(|| "database-activity-cycle".into())
                        .px_2()
                        .py_1()
                        .text_xs()
                        .text_color(ui::warning())
                        .child(t(text)),
                )
            })
    }

    /// What a row of a chain shares: it selects its session.
    fn chain_row(
        &self,
        page: &ActivityPage,
        session: &Session,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let of = key(session);
        let on = page.selected.as_ref() == Some(&of);
        let id = session.id;
        h_flex()
            .id(("database-activity-line", id as usize))
            .debug_selector(move || format!("database-activity-line-{id}"))
            .relative()
            .w_full()
            .min_h(rems(32. / 16.))
            .px_2()
            .gap_3()
            .rounded_lg()
            .text_size(rems(13. / 16.))
            .cursor_pointer()
            .when(on, |row| row.bg(ui::raised()).child(mark()))
            .when(!on, |row| row.hover(|row| row.bg(ui::surface_hover())))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_session(of.clone(), List::Chains, cx);
            }))
    }

    fn render_head(
        &self,
        page: &ActivityPage,
        session: &Session,
        chain: &Chain,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let since = session.transaction.as_ref().and_then(|t| t.since.as_ref());
        let seconds = since.map_or(session.seconds, |since| since.seconds);
        div().child(
            self.chain_row(page, session, cx)
                .min_h(rems(38. / 16.))
                .child(
                    share()
                        .child(
                            Icon::new(IconName::Lock)
                                .small()
                                .flex_none()
                                .text_color(ui::danger()),
                        )
                        .child(number(session.id))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(session.login.clone()),
                        )
                        .child(blocks(chain.lines.len()))
                        .when(session.own, |who| who.child(own_chip())),
                )
                .when(width >= SHORT, |row| {
                    row.child(share().child(place(session)))
                })
                .child(share().child(div().truncate().child(words::head(page, session))))
                .child(spent(seconds, ui::muted())),
        )
    }

    fn render_line(
        &self,
        page: &ActivityPage,
        session: &Session,
        line: &Line,
        trail: &[bool],
        width: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let wait = session.wait.as_ref();
        let object = words::resource(page, wait.and_then(|wait| wait.resource.as_ref()));
        let want = wait.map_or("", words::want);
        self.chain_row(page, session, cx)
            .child(
                share()
                    .children(branches(trail, line.last))
                    .child(number(session.id))
                    .child(div().min_w_0().truncate().child(session.login.clone()))
                    .when(session.own, |who| who.child(own_chip())),
            )
            .when(width >= SHORT, |row| {
                row.child(share().child(place(session)))
            })
            .child(
                share().gap_1().child(
                    h_flex()
                        .min_w_0()
                        .gap_1()
                        .child(
                            div()
                                .flex_none()
                                .text_color(ui::muted())
                                .child(t("Waits for")),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_family(ui::mono())
                                .text_size(ui::code_rems(12.))
                                .child(object),
                        )
                        .child(div().flex_none().text_color(ui::muted()).child(want)),
                ),
            )
            .child(spent(wait.map_or(0, |wait| wait.seconds), ui::warning()))
    }

    fn render_sessions(
        &self,
        page: &ActivityPage,
        found: &Activity,
        cx: &mut Context<Self>,
    ) -> Div {
        let rows = self.table_rows(page, cx);
        let (shown, all) = (rows.len(), found.sessions.len());
        let typed = page.filter.read(cx).value();
        let only_own = found.sessions.iter().all(|session| session.own);
        let count = if !typed.trim().is_empty() {
            t("{shown} of {count}").replace("{shown}", &shown.to_string())
        } else if found.complete {
            t("{count} · running, waiting or with an open transaction, and this app's").into()
        } else if only_own {
            t("{count}, all of this app").into()
        } else {
            t("{count}, all of your own login").into()
        };
        let count = count.replace("{count}", &all.to_string());
        let selector = format!("database-activity-count: {count}");
        let head = h_flex()
            .h(rems(30. / 16.))
            .text_xs()
            .font_weight(FontWeight::SEMIBOLD)
            .bg(ui::surface())
            .children(COLUMNS.map(|(column, name)| {
                let (by, up) = page.sort;
                let label = h_flex()
                    .gap_1()
                    .when(column.is_number(), |label| label.justify_end())
                    .child(t(name))
                    .when(by == column, |label| {
                        let icon = match up {
                            true => IconName::ArrowUp,
                            false => IconName::ArrowDown,
                        };
                        label.child(Icon::new(icon).xsmall().text_color(ui::muted()))
                    });
                column
                    .cell()
                    .id(SharedString::from(format!(
                        "database-activity-sort-{column:?}"
                    )))
                    .debug_selector(move || format!("database-activity-sort-{column:?}"))
                    .cursor_pointer()
                    .hover(|cell| cell.text_color(ui::accent()))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(page) = &mut this.activity {
                            let (by, up) = page.sort;
                            page.sort = match by == column {
                                true => (column, !up),
                                // What is largest is what one looks for.
                                false => (column, !column.is_number()),
                            };
                            cx.notify();
                        }
                    }))
            }));
        let lines: Vec<_> = rows
            .into_iter()
            .enumerate()
            .map(|(at, session)| self.render_table_row(page, at, session, cx))
            .collect();
        let none = (shown == 0).then(|| {
            h_flex()
                .debug_selector(|| "database-activity-none".into())
                .p_3p5()
                .gap_2()
                .text_xs()
                .text_color(ui::muted())
                .child(t("No session has “{text}”.").replace("{text}", &typed))
                .child(
                    Button::new("database-activity-clear")
                        .debug_selector(|| "database-activity-clear".into())
                        .outline()
                        .xsmall()
                        .label(t("Clear the filter"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(page) = &this.activity {
                                let filter = page.filter.clone();
                                filter.update(cx, |filter, cx| filter.set_value("", window, cx));
                            }
                        })),
                )
        });
        v_flex()
            .child(
                h_flex()
                    .px_3p5()
                    .pt_4()
                    .pb_2()
                    .gap_3()
                    .child(
                        div()
                            .flex_none()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("Active sessions")),
                    )
                    .child(
                        div()
                            .debug_selector(move || selector)
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(ui::muted())
                            .child(count),
                    )
                    .child(
                        ui::field()
                            .debug_selector(|| "database-activity-filter".into())
                            .h(rems(30. / 16.))
                            .w(rems(230. / 16.))
                            .min_w(rems(150. / 16.))
                            .px_2()
                            .child(Icon::new(IconName::Search).xsmall().text_color(ui::faint()))
                            .child(
                                Input::new(&page.filter)
                                    .appearance(false)
                                    .xsmall()
                                    .cleanable(true),
                            ),
                    ),
            )
            .child(
                div()
                    .mx_3()
                    .mb_3()
                    .rounded_lg()
                    .overflow_hidden()
                    .bg(ui::popover_bg())
                    .child(
                        div()
                            .id("database-activity-table")
                            .w_full()
                            .overflow_x_scroll()
                            .child(
                                v_flex()
                                    .w_full()
                                    .min_w(rems(LEAST / 16.))
                                    .child(head)
                                    .children(lines),
                            ),
                    )
                    .children(none),
            )
    }

    fn render_table_row(
        &self,
        page: &ActivityPage,
        at: usize,
        session: &Session,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let of = key(session);
        let on = page.selected.as_ref() == Some(&of);
        let id = session.id;
        let (icon, tone, state) = words::state(page, session);
        let quiet = |column: Column, text: &str| {
            column
                .cell()
                .text_color(ui::muted())
                .child(text.trim().to_owned())
        };
        let wait = match waits(session) {
            Some((text, true)) => Column::Wait.cell().text_color(ui::warning()).child(text),
            Some((text, false)) => Column::Wait
                .cell()
                .font_family(ui::mono())
                .text_color(ui::muted())
                .child(text),
            None => quiet(Column::Wait, "—"),
        };
        h_flex()
            .id(("database-activity-row", id as usize))
            .debug_selector(move || format!("database-activity-row-{at}: {id}"))
            .relative()
            .h(rems(29. / 16.))
            .text_xs()
            .border_t_1()
            .border_color(ui::border())
            .cursor_pointer()
            .when(on, |row| row.bg(ui::raised()).child(mark()))
            .when(!on, |row| row.hover(|row| row.bg(ui::surface_hover())))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_session(of.clone(), List::Table, cx);
            }))
            .child(
                Column::Id
                    .cell()
                    .font_family(ui::mono())
                    .child(id.to_string()),
            )
            .child(
                Column::Login.cell().child(
                    h_flex()
                        .gap_1p5()
                        .child(div().min_w_0().truncate().child(session.login.clone()))
                        .when(session.own, |login| login.child(own_chip())),
                ),
            )
            .child(Column::Database.cell().child(session.database.clone()))
            .child(
                Column::State.cell().child(
                    h_flex()
                        .gap_1p5()
                        .text_color(tone)
                        .child(Icon::new(icon).xsmall())
                        .child(state),
                ),
            )
            .child(Column::Time.cell().child(words::time(session.seconds)))
            .child(wait)
            .child(
                quiet(Column::Text, &preview(session.text().trim_start())).font_family(ui::mono()),
            )
            .child(quiet(Column::Host, &session.host))
            .child(quiet(Column::Program, &session.program))
    }
}

/// At the left of what is selected.
fn mark() -> Div {
    div()
        .absolute()
        .left_0()
        .top_0()
        .h_full()
        .w(px(3.))
        .rounded_l_sm()
        .bg(ui::accent())
}

fn share() -> Div {
    h_flex().flex_basis(px(0.)).flex_grow(1.).min_w_0().gap_2()
}

fn number(id: i32) -> Div {
    div()
        .flex_none()
        .min_w(rems(26. / 16.))
        .text_right()
        .font_family(ui::mono())
        .text_size(ui::code_rems(12.))
        .child(id.to_string())
}

fn place(session: &Session) -> Div {
    let parts = [session.host.trim(), session.program.trim()];
    let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    div()
        .min_w_0()
        .truncate()
        .text_color(ui::muted())
        .child(parts.join(" · "))
}

fn spent(seconds: u64, color: Hsla) -> Div {
    div()
        .flex_none()
        .w(rems(84. / 16.))
        .text_right()
        .whitespace_nowrap()
        .text_color(color)
        .child(words::time(seconds))
}

fn own_chip() -> Div {
    ui::chip(t("This app"), ui::accent())
        .flex_none()
        .whitespace_nowrap()
}
