//! What a run that was cut has on the server, now or when the app opens again,
//! and the question before leaving it there. Only what is proved to be of the
//! run is dropped; one left without it, when a person writes its name; the rest,
//! never.

use std::cell::Cell;
use std::rc::Rc;

use gentle_core::attachments::human_size;
use gentle_core::sql::anonymize::run::{Cleanup, Is, Remains, What};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::screen::DatabaseScreen;
use super::super::view::DatabaseView;
use super::parts::{self, button, heading, line, noted, title};
use super::work::Engine;
use super::{Anonymizer, Known, records, words};
use crate::shared::i18n::t;
use crate::shared::ui;

impl Anonymizer {
    /// Only the cleaning of a run from another day.
    pub(super) fn is_cleaning_only(&self) -> bool {
        matches!(self.engine, Some(Engine::Cleanup(_))) || self.over.is_some()
    }

    pub(super) fn render_remains(&self, cx: &mut Context<Self>) -> AnyElement {
        let why = self.why().map(words::why);
        let another_day = self.why().is_none() && self.left.is_some();
        let (head, more) = match (why, &self.over) {
            (Some(why), _) => why,
            (None, Some(over)) if over.known == Known::OtherServer => (
                t("This connection goes to another server now").into(),
                t("What was made can't be looked at from here.").into(),
            ),
            (None, Some(_)) => (t("It was cancelled").into(), String::new()),
            (None, None) => (
                t("An anonymized copy was left halfway").into(),
                t("The app closed, or you left it for another day. This is what it left on the server.").into(),
            ),
        };
        let tone = match another_day {
            true => ui::warning(),
            false => ui::danger(),
        };
        let (done, tables) = self.filling.counts();
        let filled = (tables > 0).then(|| {
            t("{done} of {all} tables were filled.")
                .replace("{done}", &parts::grouped(done as u64))
                .replace("{all}", &parts::grouped(tables as u64))
        });
        let lead = [filled, Some(more).filter(|more| !more.is_empty())];
        let mut lead: Vec<_> = lead.into_iter().flatten().collect();
        lead.push(t("The original and the backup are as they were.").into());
        let head = h_flex()
            .items_start()
            .gap_2()
            .child(
                div()
                    .pt(rems(3. / 16.))
                    .child(Icon::new(IconName::CircleAlert).small().text_color(tone)),
            )
            .child(title(head, lead.join(" ")).flex_1().min_w_0());
        let remains = match (&self.left, &self.over) {
            (Some(left), _) => left.remains.as_slice(),
            (None, Some(over)) => over.left.remains.as_slice(),
            _ => &[],
        };
        let known = self.over.as_ref().map(|over| over.known);
        let what = match known {
            Some(Known::Gone) => v_flex()
                .gap_2()
                .child(heading(t("Nothing of it is left on the server")))
                .child(
                    noted(
                        IconName::CircleCheck,
                        ui::success(),
                        t("The temporary copy, with the real data, isn't there any more."),
                    )
                    .debug_selector(|| "database-anonymize-gone".into()),
                ),
            Some(Known::Unknown | Known::OtherServer) => {
                let over = self.over.as_ref();
                let names = over
                    .map(|over| over.databases.as_slice())
                    .unwrap_or_default();
                let names = names.iter().map(|(name, real)| named(name, *real));
                v_flex()
                    .debug_selector(|| "database-anonymize-unknown".into())
                    .gap_2()
                    .child(heading(t("It isn't known what is left on the server")))
                    .child(line(
                        t("It had made these, or was about to. When you connect to that server again, the app looks for them."),
                        ui::muted(),
                    ))
                    .children(names)
            }
            None => v_flex().child(heading(t("What is left on the server"))),
        };
        let rows = remains.iter().enumerate();
        let rows: Vec<_> = rows.map(|(at, one)| self.render_one(at, one, cx)).collect();
        let retry = self.left.as_ref().is_some_and(|left| left.retry);
        let opens = self.left.as_ref().is_some_and(|left| left.opens);
        let how = (retry && self.place == super::Place::Progress).then(|| {
            v_flex()
                .gap_1p5()
                .child(heading(t("How to go on")))
                .child(line(
                    t("It starts again with the same temporary copy, your decisions and the same invented values. The new database is dropped and filled from the first table: of one that was left halfway, nobody can prove which tables are right."),
                    ui::fg(),
                ))
        });
        let body = v_flex()
            .debug_selector(|| "database-anonymize-remains".into())
            .gap_5()
            .max_w(rems(820. / 16.))
            .child(head)
            .child(what.children(rows))
            .children(how)
            .children(self.render_said());
        let ours = remains.iter().filter(|one| one.is == Is::Ours).count();
        let busy = self.busy;
        let first = match self.left.is_some() {
            true => button("database-anonymize-leave", "Leave it for another day")
                .ghost()
                .disabled(busy)
                .on_click(cx.listener(|this, _, _, cx| this.leave(cx))),
            false => button("database-anonymize-close", "Close")
                .ghost()
                .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
        };
        let mut last = Vec::new();
        if ours > 0 && self.left.is_some() {
            let label = if ours == 1 { "Drop it" } else { "Drop them" };
            last.push(
                button("database-anonymize-clean", label)
                    .danger()
                    .outline()
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.clean(cx)))
                    .into_any_element(),
            );
        }
        if retry || opens {
            let label = match (opens && !retry, self.place) {
                (true, _) => "Open the new database",
                (_, super::Place::Progress) => "Start again",
                _ => "Go on",
            };
            last.push(
                button("database-anonymize-retry", label)
                    .primary()
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.retry(cx)))
                    .into_any_element(),
            );
        }
        parts::page(
            body,
            parts::footer(
                Some(first.into_any_element()),
                div().into_any_element(),
                last,
            ),
        )
    }

    fn render_one(&self, at: usize, one: &Remains, cx: &mut Context<Self>) -> Div {
        let text = match (one.is, one.what) {
            (Is::Unknown, _) if one.created.is_empty() => {
                "It can't be known whether it is still there: this login can't see the databases of others. Its record stays."
            }
            (Is::Unknown, _) if one.offline => {
                "It is offline, so it can't be known whether it is this run's. The app doesn't drop it: its files would stay on the server's disk. Bring it online, and the app looks at it again on the next connection."
            }
            (Is::Unknown, _) => {
                "It can't be known whether it is the one this run made: its mark can't be read, or something of it isn't as it was. The app doesn't drop it, and its record stays."
            }
            (Is::Foreign, What::Photo | What::Copy) => {
                "It has the name this run gave to its own and is another's: the app doesn't touch it."
            }
            (Is::Foreign, What::New) => {
                "It has the name you wanted for the new one and isn't of this run: the app doesn't touch it."
            }
            (Is::Finished, _) => "The new database, finished and open.",
            (Is::Unproved, _) => {
                "It has the name this run gave it, but not its mark: the app can't prove that it is its own, and doesn't drop it unless you write its name."
            }
            (_, What::Photo) => {
                "The snapshot of the original. While it exists, the data of your customers are in it."
            }
            (_, What::Copy) if self.source.live => {
                "The lists of real values beside the invented ones. While it exists, they can be read."
            }
            (_, What::Copy) => {
                "The temporary copy. While it exists, the data of your customers are on this server."
            }
            (_, What::New) => "The new database, unfinished or unchecked. Don't use it.",
        };
        let size = one.size.map(human_size);
        let about = [
            Some(t(text).to_owned()),
            size,
            Some(one.created.replace('T', " ")).filter(|created| !created.is_empty()),
        ];
        let about: Vec<_> = about.into_iter().flatten().collect();
        let real = one.is != Is::Foreign && one.what != What::New;
        let ask = (one.is == Is::Unproved && self.left.is_some()).then(|| {
            let typed = self.written.read(cx).value() == one.name;
            h_flex()
                .gap_2()
                .child(
                    parts::field("database-anonymize-written", &self.written, self.busy, true)
                        .flex_1()
                        .min_w_0(),
                )
                .child(
                    Button::new(("database-anonymize-drop", at))
                        .debug_selector(move || format!("database-anonymize-drop-{at}"))
                        .danger()
                        .outline()
                        .small()
                        .label(t("Drop it"))
                        .disabled(!typed || self.busy)
                        .on_click(cx.listener(|this, _, _, cx| this.drop_named(cx))),
                )
        });
        named(&one.name, real)
            .child(line(about.join(" · "), ui::muted()))
            .children(ask)
    }

    /// Follows a run that was left behind. It has no tab until there is
    /// something to say of it: then it is told.
    fn clean_up(
        &mut self,
        record: gentle_core::sql::anonymize::run::Record,
        cx: &mut Context<Self>,
    ) -> async_channel::Receiver<()> {
        let (tell, told) = async_channel::bounded(1);
        self.held = records::Held::new(&record.run);
        if self.held.is_some() {
            self.quiet = Some(tell);
            self.cutting = true;
            self.record = Some(record.clone());
            self.source.live = record.photo.is_some();
            self.engine = Some(Engine::Cleanup(Box::new(Cleanup::new(record))));
            self.go(cx);
        }
        told
    }
}

/// A database, and whether it has real data.
fn named(name: &str, real: bool) -> Div {
    v_flex().p_3().gap_1p5().rounded_lg().bg(ui::well()).child(
        h_flex()
            .flex_wrap()
            .gap_2()
            .child(
                Icon::new(IconName::Database)
                    .small()
                    .text_color(ui::champagne()),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .font_family(ui::mono())
                    .child(name.to_owned()),
            )
            .when(real, |row| {
                row.child(ui::chip(t("Real data"), ui::warning()))
            }),
    )
}

/// What is asked about, which changes its words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Leaving {
    Stop,
    Tab,
    Connection,
    App,
}

pub(super) fn ask_to_stop(page: &Entity<Anonymizer>, window: &mut Window, cx: &mut App) {
    let stopped = page.clone();
    let then = move |clean: bool, _: &mut Window, cx: &mut App| {
        stopped.update(cx, |page, cx| match clean {
            true => _ = page.end(true, false, cx),
            false => page.stop(cx),
        });
    };
    ask(
        Leaving::Stop,
        std::slice::from_ref(page),
        Vec::new(),
        then,
        window,
        cx,
    );
}

pub(super) fn ask_to_close(page: &Entity<Anonymizer>, window: &mut Window, cx: &mut App) {
    if !page.read(cx).leaves_something() {
        page.update(cx, |page, cx| _ = page.end(false, true, cx));
        return;
    }
    let closed = page.clone();
    let then = move |clean: bool, _: &mut Window, cx: &mut App| {
        closed.update(cx, |page, cx| _ = page.end(clean, true, cx));
    };
    ask(
        Leaving::Tab,
        std::slice::from_ref(page),
        Vec::new(),
        then,
        window,
        cx,
    );
}

/// Ends all of `pages`, and then, if it was all done, `then`.
fn end_all(
    pages: Vec<Entity<Anonymizer>>,
    clean: bool,
    then: impl FnOnce(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let told = pages.into_iter().map(|page| {
        let told = page.update(cx, |page, cx| page.end(clean, true, cx));
        // It is kept until it says so.
        (page, told)
    });
    let told: Vec<_> = told.collect();
    window
        .spawn(cx, async move |cx| {
            let mut well = true;
            for (page, told) in told {
                well &= told.recv().await.unwrap_or(false);
                drop(page);
            }
            if well {
                let _ = cx.update(then);
            }
        })
        .detach();
}

/// What goes on once nothing is left to ask.
type Then = Rc<dyn Fn(&mut Window, &mut App)>;
/// Told when the question comes up and when it goes.
type Asking = Rc<dyn Fn(bool, &mut App)>;

/// Before quitting the app, when a run has something on a server. `more` is
/// what else quitting stops. Whether it asked.
pub(in crate::features) fn ask_to_quit(
    screen: &Entity<DatabaseScreen>,
    more: Option<String>,
    asking: Asking,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let pages = screen.read(cx).leaving(cx);
    if pages.is_empty() {
        return false;
    }
    asking(true, cx);
    let (screen, all, lines) = (screen.clone(), pages.clone(), more.clone());
    let closed = asking.clone();
    let then = move |clean: bool, window: &mut Window, cx: &mut App| {
        let (screen, more, asking) = (screen.clone(), more.clone(), asking.clone());
        let asked = all.clone();
        let quit = move |window: &mut Window, cx: &mut App| {
            quit_or_ask(&screen, &asked, more, asking, window, cx);
        };
        match clean {
            true => end_all(all.clone(), true, quit, window, cx),
            // What runs stops with it, and its record stays.
            false => quit(window, cx),
        }
    };
    ask_then(
        Leaving::App,
        &pages,
        lines.into_iter().collect(),
        then,
        move |cx| closed(false, cx),
        window,
        cx,
    );
    true
}

/// Quits, unless a run that wasn't among the `asked` ones has something by now:
/// the Database can be in a window of its own, and cleaning takes its time.
fn quit_or_ask(
    screen: &Entity<DatabaseScreen>,
    asked: &[Entity<Anonymizer>],
    more: Option<String>,
    asking: Asking,
    window: &mut Window,
    cx: &mut App,
) {
    let now = screen.read(cx).leaving(cx);
    if now.iter().all(|page| asked.contains(page)) {
        return cx.quit();
    }
    window.activate_window();
    ask_to_quit(screen, more, asking, window, cx);
}

fn ask(
    leaving: Leaving,
    pages: &[Entity<Anonymizer>],
    more: Vec<String>,
    then: impl Fn(bool, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    ask_then(leaving, pages, more, then, |_| {}, window, cx);
}

fn ask_then(
    leaving: Leaving,
    pages: &[Entity<Anonymizer>],
    more: Vec<String>,
    then: impl Fn(bool, &mut Window, &mut App) + 'static,
    closed: impl Fn(&mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let databases: Vec<_> = pages
        .iter()
        .flat_map(|page| page.read(cx).databases())
        .collect();
    let (title, back) = match leaving {
        Leaving::Stop => ("Stop the anonymization?", "Go on with it"),
        Leaving::Tab => ("Cancel the anonymization?", "Back"),
        Leaving::Connection => ("Disconnect from the server?", "Back"),
        Leaving::App => ("Quit Osdy Code?", "Back"),
    };
    let clean = Rc::new(Cell::new(true));
    let (then, closed) = (Rc::new(then), Rc::new(closed));
    let (cancel, accept) = (cx.focus_handle(), cx.focus_handle());
    let default = cancel.clone();
    window.open_alert_dialog(cx, move |alert, _, _| {
        let drops = clean.get();
        let yes = match (leaving, drops) {
            (Leaving::Stop, true) => "Stop and drop",
            (Leaving::Stop, false) => "Stop",
            (Leaving::Tab, true) => "Cancel and drop",
            (Leaving::Tab, false) => "Cancel and leave it",
            (Leaving::Connection, true) => "Drop and disconnect",
            (Leaving::Connection, false) => "Disconnect and leave it",
            (Leaving::App, true) => "Drop and quit",
            (Leaving::App, false) => "Quit and leave it",
        };
        let several = databases.len() > 1;
        let left = match several {
            true => "These databases are on the server:",
            false => "This database is on the server:",
        };
        let rows = databases.iter().map(|(name, real)| named(name, *real));
        let kept = clean.clone();
        let (by_key, by_back, by_yes) = (closed.clone(), closed.clone(), closed.clone());
        let check = Checkbox::new("database-anonymize-ask-clean")
            .small()
            .checked(drops)
            .label(t(if several {
                "Drop them now"
            } else {
                "Drop it now"
            }))
            .on_click(move |on: &bool, window, _| {
                kept.set(*on);
                window.refresh();
            });
        let text = match (drops, leaving) {
            (true, Leaving::App) => line(
                t("The app quits once they are dropped. The original and the backup aren't touched."),
                ui::muted(),
            ),
            (true, _) => line(t("The original and the backup aren't touched."), ui::muted()),
            (false, _) => line(
                t("Your customers' data stay on the server until you drop it. When you connect again, the app reminds you."),
                ui::warning(),
            ),
        };
        let (then, clean) = (then.clone(), clean.clone());
        alert
            .title(t(title))
            .bg(ui::popover_bg())
            .child(
                v_flex()
                    .gap_3()
                    .text_sm()
                    .child(t(left))
                    .child(v_flex().gap_1p5().children(rows))
                    .children(more.iter().map(|text| line(text.clone(), ui::warning())))
                    .child(
                        div()
                            .debug_selector(|| "database-anonymize-ask-clean".into())
                            .self_start()
                            .child(check),
                    )
                    .child(text),
            )
            .footer(
                h_flex()
                    .w_full()
                    .justify_end()
                    .gap_2()
                    .child(
                        button("database-anonymize-ask-back", back)
                            .track_focus(&cancel)
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                by_back(cx);
                            }),
                    )
                    .child(
                        button("database-anonymize-ask-yes", yes)
                            .track_focus(&accept)
                            .danger()
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                by_yes(cx);
                                then(clean.get(), window, cx);
                            }),
                    ),
            )
            .on_close(move |_, _, cx| by_key(cx))
    });
    window.focus(&default, cx);
}

impl DatabaseScreen {
    fn leaving(&self, cx: &App) -> Vec<Entity<Anonymizer>> {
        let views = self.views();
        views.flat_map(|view| view.read(cx).leaving(cx)).collect()
    }
}

impl DatabaseView {
    /// Before disconnecting, when a run has something on the server. Whether it
    /// asked. Once they ended it asks again if another one has begun.
    pub(in super::super) fn ask_to_leave_runs(
        &self,
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let pages = self.leaving(cx);
        if pages.is_empty() {
            return false;
        }
        let more = self.at_stake(cx).into_iter().map(Into::into).collect();
        let (all, this) = (pages.clone(), cx.weak_entity());
        let then = move |clean: bool, window: &mut Window, cx: &mut App| {
            let (this, then) = (this.clone(), then.clone());
            let then = move |window: &mut Window, cx: &mut App| {
                let asked = this.update(cx, |this, cx| {
                    this.ask_to_leave_runs(then.clone(), window, cx)
                });
                if !asked.unwrap_or(false) {
                    then(window, cx);
                }
            };
            end_all(all.clone(), clean, then, window, cx);
        };
        ask(Leaving::Connection, &pages, more, then, window, cx);
        true
    }

    /// Once connected: what the records of this computer say that was left on
    /// some server is looked for in this one.
    pub(in super::super) fn look_for_left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let file = self.connections.file.as_ref().ok();
        let Some(data) = file.and_then(|file| file.parent()).map(ToOwned::to_owned) else {
            return;
        };
        let found = cx.background_spawn(async move { records::left(&data) });
        cx.spawn_in(window, async move |this, cx| {
            for record in found.await {
                let Ok(Some((id, told))) = this.update_in(cx, |this, window, cx| {
                    let (id, page) = this.add_anonymizer(window, cx)?;
                    let told = page.update(cx, |page, cx| page.clean_up(record, cx));
                    Some((id, told))
                }) else {
                    return;
                };
                let told = told.recv().await.is_ok();
                let _ = this.update_in(cx, |this, window, cx| match told {
                    true => this.tell_left(id, window, cx),
                    // Nothing of it is here.
                    false => this.drop_anonymizer(id, cx),
                });
            }
        })
        .detach();
    }

    fn tell_left(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        let text = t("An anonymized copy was left halfway on this server, maybe with real data.");
        let note = Notification::warning(text).action(move |_, _, cx| {
            let view = view.clone();
            button("database-anonymize-see-left", "See what is left")
                .primary()
                .on_click(cx.listener(move |note, _, window, cx| {
                    note.dismiss(window, cx);
                    let view = view.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = view.update(cx, |view, cx| view.show_page(id, window, cx));
                    });
                }))
        });
        window.push_notification(note, cx);
        cx.notify();
    }
}
