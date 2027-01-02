//! The selected session: what it waits for, what it has changed and holds, what
//! it runs, and cutting it off.

use gentle_core::sql::activity::{Cut, Session, State};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::properties::words::size;
use super::super::view::DatabaseView;
use super::{ActivityPage, Fate, List, Own, key, words};
use crate::shared::i18n::t;
use crate::shared::ui;

/// What is drawn of a batch; the buttons take all of it.
const DRAWN: usize = 4_000;

fn quiet(text: impl Into<SharedString>) -> Div {
    div().text_xs().text_color(ui::muted()).child(text.into())
}

fn fact(name: &'static str, value: impl IntoElement) -> Div {
    h_flex()
        .items_start()
        .gap_2p5()
        .text_xs()
        .child(
            div()
                .flex_none()
                .w(rems(88. / 16.))
                .text_color(ui::muted())
                .child(t(name)),
        )
        .child(div().flex_1().min_w_0().child(value))
}

/// A line with its mark, in a tone.
fn said(icon: IconName, tone: Hsla, text: String) -> Div {
    h_flex()
        .items_start()
        .gap_2()
        .text_size(rems(13. / 16.))
        .text_color(tone)
        .child(Icon::new(icon).small().mt_0p5().flex_none())
        .child(div().flex_1().min_w_0().child(text))
}

impl DatabaseView {
    pub(super) fn render_session_details(
        &self,
        page: &ActivityPage,
        over: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let body = match page.selected() {
            Some(session) => self.render_session(page, session, over, cx),
            None => v_flex().gap_3().child(
                h_flex()
                    .items_start()
                    .child(
                        quiet(t(
                            "This session ended. Select another one to see its details.",
                        ))
                        .debug_selector(|| "database-activity-ended".into())
                        .flex_1()
                        .min_w_0(),
                    )
                    .when(over, |row| row.child(self.render_close_details(cx))),
            ),
        };
        v_flex()
            .id("database-activity-details")
            .debug_selector(|| "database-activity-details".into())
            .overflow_y_scroll()
            .child(body)
    }

    fn render_close_details(&self, cx: &mut Context<Self>) -> Button {
        Button::new("database-activity-close-details")
            .debug_selector(|| "database-activity-close-details".into())
            .ghost()
            .xsmall()
            .icon(Icon::new(IconName::X))
            .tooltip(t("Close the details"))
            .on_click(cx.listener(|this, _, _, cx| this.close_details(cx)))
    }

    fn render_session(
        &self,
        page: &ActivityPage,
        session: &Session,
        over: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let found = page.found.as_ref();
        let chains = found.map(|found| found.chains()).unwrap_or_default();
        let behind = chains
            .iter()
            .find_map(|chain| words::behind(chain, session.id))
            .unwrap_or_default();
        let own = self.own(session);
        let title = h_flex()
            .flex_1()
            .min_w_0()
            .flex_wrap()
            .gap_2()
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t("Session {id}").replace("{id}", &session.id.to_string())),
            )
            .when(behind > 0, |title| {
                title.child(super::render::blocks(behind))
            })
            .children(own.as_ref().map(|own| {
                let text = words::own(own);
                let selector = format!("database-activity-own: {text}");
                ui::chip(text, ui::accent()).debug_selector(move || selector)
            }));
        let who = match session.program.trim() {
            "" => session.login.clone(),
            program => format!("{} · {program}", session.login),
        };
        v_flex()
            .gap_3p5()
            .child(
                v_flex()
                    .child(
                        h_flex()
                            .items_start()
                            .gap_2()
                            .child(title)
                            .when(over, |row| row.child(self.render_close_details(cx))),
                    )
                    .child(
                        div()
                            .text_size(rems(13. / 16.))
                            .text_color(ui::muted())
                            .child(who),
                    ),
            )
            .child(self.render_cutting(page, session, own.as_ref(), cx))
            .children(self.render_session_wait(page, session, cx))
            .children(self.render_transaction(page, session, own.is_some()))
            .children(self.render_text(page, session, cx))
            .child(self.render_about(page, session))
    }

    /// The way to cut it, how that goes or why it can't be.
    fn render_cutting(
        &self,
        page: &ActivityPage,
        session: &Session,
        own: Option<&Own>,
        cx: &mut Context<Self>,
    ) -> Div {
        if let Some(own) = own {
            let text = match own {
                Own::Query(..) => "It is this app's: it is stopped from its tab.",
                Own::Explorer => {
                    "It is this app's and isn't cut from here. The object explorer uses it."
                }
                Own::Activity => {
                    "It is this app's and isn't cut from here. It reads what you see on this page."
                }
                Own::Other => "It is this app's and isn't cut from here.",
            };
            let go = match own {
                Own::Query(id, name) => Some((*id, name.clone())),
                _ => None,
            };
            return v_flex()
                .gap_1()
                .children(go.map(|(id, name)| {
                    h_flex().child(
                        Button::new("database-activity-go")
                            .debug_selector(|| "database-activity-go".into())
                            .small()
                            .icon(Icon::new(IconName::FileCode))
                            .label(t("Go to {query}").replace("{query}", &name))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let at = this.queries.iter().position(|query| query.id == id);
                                if let Some(at) = at {
                                    this.show_query(at, window, cx);
                                }
                            })),
                    )
                }))
                .child(quiet(t(text)));
        }
        if session.system {
            return quiet(t("It is one of the server's own: it isn't cut."));
        }
        if let Some(done) = page.undoing(session) {
            let text = match done {
                Some(done) => t("The server is undoing its changes: {done} %.")
                    .replace("{done}", &done.to_string()),
                None => t("The server is undoing its changes.").into(),
            };
            let text = match page.cut_of(session) {
                Some(_) => format!("{} {text}", t("Cut off.")),
                None => text,
            };
            return said(IconName::Undo2, ui::danger(), text)
                .debug_selector(|| "database-activity-undoing".into());
        }
        let fate = page.cut_of(session).map(|cut| &cut.fate);
        match fate {
            Some(Fate::Sent) => {
                return said(IconName::Clock, ui::warning(), t("Cutting it off…").into())
                    .debug_selector(|| "database-activity-cutting".into());
            }
            Some(Fate::Going(Cut::StillThere)) => {
                let text = "The server took the script, and the session is still there.";
                return said(IconName::Clock, ui::warning(), t(text).into())
                    .debug_selector(|| "database-activity-still".into());
            }
            _ => {}
        }
        let refused = match fate {
            Some(Fate::Refused(why)) => Some(
                said(
                    IconName::CircleAlert,
                    ui::danger(),
                    t("It wasn't cut: {error}").replace("{error}", why),
                )
                .debug_selector(|| "database-activity-refused".into()),
            ),
            Some(Fate::Unknown) => Some(
                said(
                    IconName::CircleAlert,
                    ui::warning(),
                    t("The connection was lost: it isn't known whether the session was cut.")
                        .into(),
                )
                .debug_selector(|| "database-activity-unknown".into()),
            ),
            _ => None,
        };
        let button = Button::new("database-activity-cut")
            .debug_selector(|| "database-activity-cut".into())
            .small()
            .danger()
            .outline()
            .icon(Icon::new(IconName::X))
            .label(t("Cut session…"))
            .on_click(cx.listener(|this, _, window, cx| this.ask_to_cut(window, cx)));
        v_flex()
            .gap_2()
            .children(refused)
            // Without its number and its time it can't be told from another.
            .when(
                session.kill_script().is_ok() && page.link.is_some(),
                |acts| acts.child(h_flex().child(button)),
            )
    }

    fn render_session_wait(
        &self,
        page: &ActivityPage,
        session: &Session,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        use gentle_core::sql::activity::Blocker;
        let wait = session.wait.as_ref()?;
        let blocker = wait.blocker?;
        let found = page.found.as_ref()?;
        let wants = t("It wants {object} {want}.")
            .replace("{object}", &words::resource(page, wait.resource.as_ref()))
            .replace(
                " {want}",
                &match words::want(wait) {
                    "" => String::new(),
                    want => format!(" {want}"),
                },
            );
        let holder = match blocker {
            Blocker::Session(id) => found.session(id).map(|holder| (id, key(holder))),
            _ => None,
        };
        let who = match holder {
            Some((id, of)) => h_flex()
                .flex_wrap()
                .gap_1()
                .child(t("Who has it is"))
                .child(
                    div()
                        .id("database-activity-blocker")
                        .debug_selector(|| "database-activity-blocker".into())
                        .cursor_pointer()
                        .underline()
                        .hover(|link| link.text_color(ui::accent()))
                        .child(t("session {id}").replace("{id}", &id.to_string()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.select_session(of.clone(), List::Chains, cx);
                        })),
                ),
            None => {
                let text = words::absent(blocker, found.complete);
                let text = match blocker {
                    Blocker::Session(id) => {
                        format!(
                            "{}: {text}",
                            t("Session {id}").replace("{id}", &id.to_string())
                        )
                    }
                    _ => text,
                };
                div().child(format!("{text}."))
            }
        };
        Some(
            v_flex()
                .gap_0p5()
                .text_xs()
                .child(said(
                    IconName::Clock,
                    ui::warning(),
                    t("It has waited for {time}").replace("{time}", &words::time(wait.seconds)),
                ))
                .child(wants)
                .child(who)
                .child(quiet(wait.kind.clone()).font_family(ui::mono())),
        )
    }

    fn render_transaction(&self, page: &ActivityPage, session: &Session, own: bool) -> Option<Div> {
        let Some(transaction) = &session.transaction else {
            return (!own).then(|| quiet(t("Without an open transaction.")));
        };
        let title = match &transaction.since {
            Some(since) => {
                t("Transaction open for {time}").replace("{time}", &words::time(since.seconds))
            }
            None => t("It has an open transaction").into(),
        };
        let mut lines = Vec::new();
        if let Some(since) = &transaction.since {
            lines.push(t("It began at {time}.").replace("{time}", words::clock(&since.at)));
        }
        if let Some(log) = transaction.log {
            lines.push(t("It has {size} of changes not committed.").replace("{size}", &size(log)));
        }
        let held = words::names(page, page.held(session).unwrap_or_default());
        if !held.is_empty() {
            lines.push(t("It holds {tables}.").replace("{tables}", &held));
        }
        let idle = session.state == State::Idle && page.undoing(session).is_none();
        Some(
            v_flex()
                .debug_selector(|| "database-activity-transaction".into())
                .gap_0p5()
                .text_xs()
                .child(
                    div()
                        .text_size(rems(13. / 16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .when(!lines.is_empty(), |part| part.child(lines.join(" ")))
                .when(idle, |part| {
                    part.child(quiet(t(
                        "It finished running and nobody committed or rolled back.",
                    )))
                }),
        )
    }

    fn render_text(
        &self,
        page: &ActivityPage,
        session: &Session,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        // The batch has what goes around the statement too.
        let text = session.batch.as_deref().unwrap_or(session.text());
        if text.trim().is_empty() {
            return None;
        }
        let last = session.state == State::Idle || page.undoing(session).is_some();
        let (copied, opened) = (text.to_owned(), text.to_owned());
        let database = (!session.database.is_empty()).then(|| session.database.clone());
        let mut drawn: String = text.chars().take(DRAWN).collect();
        if session.batch_cut || drawn.len() < text.len() {
            drawn.push('…');
        }
        Some(
            v_flex()
                .gap_1()
                .child(
                    h_flex()
                        .gap_1()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(t(if last {
                                    "The last thing it ran"
                                } else {
                                    "What it runs"
                                })),
                        )
                        .child(
                            Button::new("database-activity-copy")
                                .debug_selector(|| "database-activity-copy".into())
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::Copy))
                                .tooltip(t("Copy"))
                                .on_click(move |_, _, cx| {
                                    let text = copied.clone();
                                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                                }),
                        )
                        .child(
                            Button::new("database-activity-open")
                                .debug_selector(|| "database-activity-open".into())
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::FileCode))
                                .tooltip(t("Open in a new query, without running it"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let (sql, database) = (opened.clone(), database.clone());
                                    this.open_in_new_query(sql, database, window, cx);
                                })),
                        ),
                )
                .child(
                    ui::well_box().child(
                        div()
                            .id("database-activity-text")
                            .max_h(rems(190. / 16.))
                            .overflow_y_scroll()
                            .px_2p5()
                            .py_2()
                            .child(drawn),
                    ),
                ),
        )
    }

    fn render_about(&self, page: &ActivityPage, session: &Session) -> Div {
        let (icon, tone, state) = words::state(page, session);
        let other = session.wait.as_ref().filter(|wait| wait.blocker.is_none());
        let unsaid = |text: &str| match text.trim() {
            "" => "—".to_owned(),
            text => text.to_owned(),
        };
        v_flex()
            .gap_1()
            .child(fact("Computer", unsaid(&session.host)))
            .child(fact("Database", unsaid(&session.database)))
            .child(fact(
                "State",
                h_flex()
                    .gap_1p5()
                    .child(Icon::new(icon).xsmall().text_color(tone))
                    .child(div().text_color(tone).child(state))
                    // Of one that is undoing, the time is of what it did before.
                    .when(page.undoing(session).is_none(), |state| {
                        let time = words::time(session.seconds);
                        state.child(
                            div()
                                .text_color(ui::muted())
                                .child(t("for {time}").replace("{time}", &time)),
                        )
                    }),
            ))
            .children(other.map(|wait| {
                fact(
                    "Wait",
                    div().font_family(ui::mono()).child(wait.kind.clone()),
                )
            }))
            .child(fact(
                "Session opened",
                t("since {time}").replace(
                    "{time}",
                    &session
                        .login_time
                        .get(..19)
                        .map_or_else(|| session.login_time.clone(), |time| time.replace('T', " ")),
                ),
            ))
    }
}
