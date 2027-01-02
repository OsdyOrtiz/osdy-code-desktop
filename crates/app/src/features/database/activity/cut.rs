//! Cutting a session off: the question, with what is lost and the script, the
//! script itself and what becomes of the session after.
//!
//! Everything is about the session that was on the page when the person chose
//! it: the script checks when it signed in, so the next one with its number is
//! safe.

use std::rc::{Rc, Weak};

use gentle_core::sql::activity::{Cut, Session, nothing_cut};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::driver::Driver;
use super::super::environment;
use super::super::properties::words::size;
use super::super::view::{DatabaseView, Link};
use super::{ActivityPage, CutOff, Fate, Look, key, words};
use crate::shared::i18n::t;
use crate::shared::ui;

impl ActivityPage {
    /// What the server says of a session that was cut; whether it ended.
    pub(super) fn went(&mut self, session: &Session, now: Cut) -> bool {
        let of = key(session);
        let Some(at) = self.cuts.iter().position(|cut| key(&cut.session) == of) else {
            return false;
        };
        let id = session.id.to_string();
        let text = match now {
            Cut::Gone => match self.cuts[at].fate {
                Fate::Going(Cut::RollingBack(_)) => {
                    "Session {id} finished undoing its changes. The ones that waited for it can go on."
                }
                _ => "Session {id} is no longer connected.",
            },
            Cut::Unknown => {
                "The server took the script for session {id}, but this login can't see what became of it."
            }
            now => {
                self.cuts[at].fate = Fate::Going(now);
                return false;
            }
        };
        self.cuts.remove(at);
        self.told.push(t(text).replace("{id}", &id));
        true
    }
}

fn point(icon: IconName, tone: Hsla, title: String, text: String) -> Div {
    h_flex()
        .items_start()
        .gap_2p5()
        .child(
            Icon::new(icon)
                .small()
                .mt_0p5()
                .flex_none()
                .text_color(tone),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .when(!text.is_empty(), |point| {
                    point.child(div().text_color(ui::muted()).child(text))
                }),
        )
}

impl DatabaseView {
    /// Ask before cutting the selected session, as it is on the page.
    pub(super) fn ask_to_cut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.activity else {
            return;
        };
        let Some(session) = page.selected().cloned() else {
            return;
        };
        let Ok(script) = session.kill_script() else {
            return;
        };
        let Some(through) = page.link.as_ref().map(|(driver, _)| Rc::downgrade(driver)) else {
            return;
        };
        let behind = page.found.as_ref().map_or(0, |found| {
            let chains = found.chains();
            let mut counts = chains.iter().map(|chain| words::behind(chain, session.id));
            counts.find_map(|count| count).unwrap_or_default()
        });
        // What is lost, as it is now.
        page.stale = true;
        page.asking = true;
        self.look_at_activity(Look::Held, cx);
        let chip = match &self.link {
            Link::On { connection, .. } => {
                environment::chip(connection, "database-activity-environment").map(|chip| {
                    let server = connection.title().to_owned();
                    (connection.clone(), chip, server)
                })
            }
            _ => None,
        };
        let connection = chip.map(|(connection, _, server)| (connection, server));
        let (view, session) = (cx.entity(), Rc::new(session));
        let (cancel, accept) = (cx.focus_handle(), cx.focus_handle());
        let default = cancel.clone();
        window.open_dialog(cx, move |dialog, window, cx| {
            let title = t("Cut session {id} of {login}?")
                .replace("{id}", &session.id.to_string())
                .replace("{login}", &session.login);
            let points = view.read(cx).what_cutting_does(&session, behind);
            let yes = {
                let (view, session) = (view.clone(), session.clone());
                let (through, script) = (through.clone(), script.clone());
                move |window: &mut Window, cx: &mut App| {
                    window.close_dialog(cx);
                    view.update(cx, |this, cx| {
                        this.cut(&session, &through, script.clone(), cx);
                    });
                }
            };
            let (by_key, focused) = (yes.clone(), accept.clone());
            let environment = connection.as_ref().map(|(connection, server)| {
                h_flex()
                    .gap_2()
                    .children(environment::chip(
                        connection,
                        "database-activity-environment",
                    ))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(ui::muted())
                            .child(match connection.production {
                                true => t("{server} is marked as production")
                                    .replace("{server}", server),
                                false => server.clone(),
                            }),
                    )
            });
            let body = v_flex()
                .debug_selector(|| "database-activity-question".into())
                .gap_3()
                .text_size(rems(13. / 16.))
                .child(div().text_color(ui::muted()).child(words::about(&session)))
                .children(environment)
                .children(points)
                .child(
                    v_flex()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(ui::muted())
                                .child(t("The script that will run")),
                        )
                        .child(
                            ui::well_box().child(
                                div()
                                    .id("database-activity-script")
                                    .debug_selector(|| "database-activity-script".into())
                                    .max_h(rems(280. / 16.))
                                    .overflow_y_scroll()
                                    .px_3()
                                    .py_2()
                                    .child(script.clone()),
                            ),
                        ),
                );
            dialog
                .title(title)
                .width(rems(540. / 16.).to_pixels(window.rem_size()))
                .bg(ui::popover_bg())
                .overlay_closable(false)
                .child(body)
                .footer(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("database-activity-no")
                                .debug_selector(|| "database-activity-no".into())
                                .track_focus(&cancel)
                                .label(t("Cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("database-activity-yes")
                                .debug_selector(|| "database-activity-yes".into())
                                .track_focus(&accept)
                                .danger()
                                .label(
                                    t("Cut session {id}").replace("{id}", &session.id.to_string()),
                                )
                                .on_click(move |_, window, cx| yes(window, cx)),
                        ),
                )
                .on_ok(move |_, window, cx| {
                    if focused.is_focused(window) {
                        by_key(window, cx);
                        return false;
                    }
                    true
                })
        });
        window.focus(&default, cx);
        cx.notify();
    }

    fn what_cutting_does(&self, session: &Session, behind: usize) -> Vec<Div> {
        let held = self.activity.as_ref().map_or(String::new(), |page| {
            let held = page.held(session).unwrap_or_default();
            words::names(page, held)
        });
        let mut points = Vec::new();
        match &session.transaction {
            Some(transaction) => {
                let log = transaction.log.filter(|log| *log > 0).map(size);
                let text = match (&log, held.is_empty()) {
                    (Some(_), false) => "{size} of changes are undone in {tables}.",
                    (Some(_), true) => "{size} of changes are undone.",
                    (None, false) => "Its changes in {tables} are undone.",
                    (None, true) => "Everything it did since it began its transaction is undone.",
                };
                let mut text = t(text)
                    .replace("{size}", &log.unwrap_or_default())
                    .replace("{tables}", &held);
                if let Some(since) = &transaction.since {
                    let time = words::clock(&since.at);
                    text = format!(
                        "{text} {}",
                        t("It began at {time}.").replace("{time}", time)
                    );
                }
                points.push(point(
                    IconName::Undo2,
                    ui::danger(),
                    t("What it didn't commit is lost.").into(),
                    text,
                ));
                points.push(point(
                    IconName::Clock,
                    ui::warning(),
                    t("Undoing can take as long as doing it did.").into(),
                    t("Until it ends it goes on blocking, and it can't be stopped.").into(),
                ));
            }
            None => points.push(point(
                IconName::Undo2,
                ui::muted(),
                t("It has no open transaction.").into(),
                t("If it is changing data, what that statement did is undone.").into(),
            )),
        }
        let program = match session.program.trim() {
            "" => t("its program"),
            program => program,
        };
        points.push(point(
            IconName::X,
            ui::muted(),
            t("Its connection closes.").into(),
            t("{login} will see an error in {program}.")
                .replace("{login}", &session.login)
                .replace("{program}", program),
        ));
        if behind > 0 {
            let text = match behind {
                1 => "Then the session that waits can go on.",
                _ => "Then the {count} sessions that wait can go on.",
            };
            points.push(point(
                IconName::Check,
                ui::success(),
                t(text).replace("{count}", &behind.to_string()),
                String::new(),
            ));
        }
        points
    }

    /// Send the script that was shown, of the session it was shown for and
    /// `through` the connection that showed it.
    fn cut(
        &mut self,
        session: &Session,
        through: &Weak<Driver>,
        script: String,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = &mut self.activity else {
            return;
        };
        let answer = through.upgrade().map(|driver| driver.query(script));
        let of = key(session);
        page.cuts.retain(|cut| key(&cut.session) != of);
        page.cuts.push(CutOff {
            session: session.clone(),
            fate: match answer {
                Some(_) => Fate::Sent,
                None => Fate::Refused(
                    t("the connection that showed the session was lost before.").into(),
                ),
            },
        });
        cx.notify();
        let Some(answer) = answer else {
            return;
        };
        cx.spawn(async move |this, cx| {
            // Without an answer the connection died, and says so itself.
            let Ok(answer) = answer.recv().await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let Some(page) = &mut this.activity else {
                    return;
                };
                let Some(at) = page.cuts.iter().position(|cut| key(&cut.session) == of) else {
                    return;
                };
                match answer {
                    Ok(set) if nothing_cut(&set) => {
                        let text = "Nothing was cut: session {id} was already gone, or its number is another one's now.";
                        page.told.push(t(text).replace("{id}", &of.0.to_string()));
                        page.cuts.remove(at);
                    }
                    Ok(_) => page.cuts[at].fate = Fate::Going(Cut::StillThere),
                    Err(error) => page.cuts[at].fate = Fate::Refused(error.text),
                }
                this.look_at_activity(Look::All, cx);
                cx.notify();
            });
        })
        .detach();
    }
}
