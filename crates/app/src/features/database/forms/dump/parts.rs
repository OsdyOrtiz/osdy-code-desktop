//! What the forms that aren't a script to run share: generating scripts and
//! importing. Their dialog, their own connection to the view's server, opened
//! in the form's database, and how they draw their fields.

use std::sync::Arc;

use async_channel::Receiver;
use gentle_core::sql::results::ResultSet;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::features::database::driver::{Driver, Event, Problem};
use crate::features::database::edits::check_database;
use crate::features::database::view::{DatabaseView, Origin, connecting_line, production_chip};
use crate::shared::i18n::t;
use crate::shared::ui;

/// As tall as a text field, so that what goes beside one is level with it.
pub(in super::super) const CONTROL: Rems = rems(34. / 16.);

/// The form's connection.
pub(in super::super) struct Link {
    pub(in super::super) origin: Origin,
    pub(in super::super) database: String,
    /// `None` once the connection was refused or lost.
    pub(in super::super) driver: Option<Arc<Driver>>,
    pub(in super::super) events: Receiver<Event>,
    pub(in super::super) connected: bool,
    gone: Option<(&'static str, String)>,
    _follow: Task<()>,
}

impl Link {
    /// `None`, and says why, when the view has no server.
    pub(in super::super) fn open<S: Sheet>(
        view: &DatabaseView,
        database: String,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Self> {
        let Some(origin) = view.origin() else {
            let note = Notification::info(t("Connect to a server first."));
            window.push_notification(note, cx);
            return None;
        };
        let origin = origin.at(&database);
        let (driver, events) = origin.dial();
        Some(Self {
            origin,
            database,
            driver: Some(Arc::new(driver)),
            events,
            connected: false,
            gone: None,
            _follow: Task::ready(()),
        })
    }

    /// Whether the form can ask it for something.
    pub(in super::super) fn ready(&self) -> Option<&Arc<Driver>> {
        self.driver.as_ref().filter(|_| self.connected)
    }

    /// Whether it connected now, in the right database.
    fn on_event(&mut self, event: Event) -> bool {
        match event {
            Event::Connected(session) => match check_database(&session.database, &self.database) {
                Ok(()) => self.connected = true,
                Err(why) => self.close("This can't be done here.", why),
            },
            Event::Refused(problem) => self.close("The connection failed.", problem.detail),
            Event::Lost(problem) => self.lost(problem),
            _ => return false,
        }
        self.connected
    }

    pub(in super::super) fn lost(&mut self, problem: Problem) {
        self.close("The connection was lost.", problem.detail);
    }

    fn close(&mut self, text: &'static str, detail: String) {
        self.driver = None;
        self.connected = false;
        self.gone = Some((text, detail));
    }

    /// Connecting, or why there is no connection.
    pub(in super::super) fn render(&self) -> Option<Div> {
        if let Some((text, detail)) = &self.gone {
            return Some(
                v_flex()
                    .debug_selector(|| "database-form-gone".into())
                    .gap_2()
                    .child(div().text_sm().text_color(ui::danger()).child(t(text)))
                    .child(
                        ui::well_box()
                            .px_3()
                            .py_2()
                            .text_color(ui::muted())
                            .child(detail.clone()),
                    ),
            );
        }
        (!self.connected).then(|| connecting_line(&self.origin.connection.server))
    }
}

/// One of these forms, in its dialog.
pub(in super::super) trait Sheet: Render + Sized + 'static {
    fn link(&mut self) -> &mut Link;
    fn connection(&self) -> &Origin;
    fn title(&self) -> String;

    /// It can ask the server now.
    fn connected(&mut self, window: &mut Window, cx: &mut Context<Self>);

    /// Whether the dialog can close now. While it works, it asks.
    fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool;
}

/// Wait for what the connection says by itself.
pub(in super::super) fn follow<S: Sheet>(sheet: &mut S, window: &mut Window, cx: &mut Context<S>) {
    let events = sheet.link().events.clone();
    sheet.link()._follow = cx.spawn_in(window, async move |this, cx| {
        while let Ok(event) = events.recv().await {
            let alive = this.update_in(cx, |this, window, cx| {
                if this.link().on_event(event) {
                    this.connected(window, cx);
                }
                cx.notify();
            });
            if alive.is_err() {
                break;
            }
        }
    });
}

/// Leave the connection's events to someone else, until the next [`follow`].
pub(in super::super) fn unfollow(link: &mut Link) {
    link._follow = Task::ready(());
}

/// What `sql` answers, whole, given to `then`, or why it didn't.
pub(in super::super) fn ask<S: Sheet>(
    sheet: &mut S,
    sql: String,
    window: &mut Window,
    cx: &mut Context<S>,
    then: impl FnOnce(&mut S, Result<ResultSet, String>, &mut Window, &mut Context<S>) + 'static,
) {
    let Some(driver) = sheet.link().ready() else {
        return;
    };
    let answer = driver.query(sql);
    cx.spawn_in(window, async move |this, cx| {
        // Closed without an answer: the connection's own event says why.
        let Ok(answer) = answer.recv().await else {
            return;
        };
        let answer = match answer {
            Ok(set) if set.truncated() => Err(t("The server's list is too long to read.").into()),
            Ok(set) => Ok(set),
            Err(message) => Err(message.text),
        };
        let _ = this.update_in(cx, |this, window, cx| {
            then(this, answer, window, cx);
            cx.notify();
        });
    })
    .detach();
}

/// Put the form in a dialog, which owns it: closing it closes the connection.
pub(in super::super) fn show<S: Sheet>(
    sheet: Entity<S>,
    width: f32,
    window: &mut Window,
    cx: &mut App,
) {
    sheet.update(cx, |sheet, cx| follow(sheet, window, cx));
    window.open_dialog(cx, move |dialog, window, cx| {
        let this = sheet.read(cx);
        let connection = &this.connection().connection;
        let title = h_flex()
            .gap_2()
            .pr_6()
            .child(div().min_w_0().truncate().child(this.title()))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .font_weight(FontWeight::NORMAL)
                    .text_color(ui::muted())
                    .child(connection.server.clone()),
            )
            .when(connection.production, |row| row.child(production_chip()));
        let closing = sheet.clone();
        dialog
            .title(title)
            .width(rems(width / 16.).to_pixels(window.rem_size()))
            // Solid: the grid behind it would show through the fields.
            .bg(ui::popover_bg())
            // A stray click would lose what was chosen.
            .overlay_closable(false)
            .child(sheet.clone())
            // Enter does nothing by itself: what it does is chosen on a button.
            .on_ok(|_, _, _| false)
            .on_cancel(move |_, window, cx| {
                closing.update(cx, |this, cx| this.may_close(window, cx))
            })
    });
}

/// What the window leaves to the form's scrolling part.
pub(in super::super) fn room(window: &Window) -> Pixels {
    let rest = rems(170. / 16.).to_pixels(window.rem_size());
    (window.viewport_size().height * 0.9 - rest).max(px(160.))
}

pub(in super::super) fn button(id: &'static str, label: &'static str) -> Button {
    Button::new(id)
        .debug_selector(move || id.into())
        .small()
        .label(t(label))
}

pub(in super::super) fn close_button<S: Sheet>(cx: &mut Context<S>) -> Button {
    button("database-form-close", "Close")
        .ghost()
        .on_click(cx.listener(|this, _, window, cx| {
            if this.may_close(window, cx) {
                window.close_dialog(cx);
            }
        }))
}

pub(in super::super) fn check<S: 'static>(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    cx: &mut Context<S>,
    set: impl Fn(&mut S, bool, &mut Window, &mut Context<S>) + 'static,
) -> Div {
    let id: ElementId = id.into();
    let selector = id.to_string();
    h_flex()
        .self_start()
        .debug_selector(move || selector)
        .child(
            Checkbox::new(id)
                .small()
                .checked(on)
                .label(label.into())
                .on_click(cx.listener(move |this, on: &bool, window, cx| {
                    set(this, *on, window, cx);
                    cx.notify();
                })),
        )
}

pub(in super::super) fn choice<S: 'static>(
    id: &'static str,
    labels: &[&'static str],
    selected: Option<usize>,
    cx: &mut Context<S>,
    set: impl Fn(&mut S, usize, &mut Window, &mut Context<S>) + 'static,
) -> Div {
    let choose = cx.listener(move |this, at: &usize, window, cx| {
        set(this, *at, window, cx);
        cx.notify();
    });
    h_flex()
        .h(CONTROL)
        .debug_selector(move || id.into())
        .child(ui::segmented(id, labels, selected, choose))
}

/// A menu of `options`, by their place, showing the chosen one or `empty`.
pub(in super::super) fn menu<S: 'static>(
    id: &'static str,
    empty: impl Into<SharedString>,
    options: Vec<SharedString>,
    chosen: Option<usize>,
    disabled: bool,
    cx: &mut Context<S>,
    set: impl Fn(&mut S, usize, &mut Window, &mut Context<S>) + Clone + 'static,
) -> Div {
    let label = chosen.and_then(|at| options.get(at).cloned());
    let form = cx.weak_entity();
    let button = Button::new(id)
        .outline()
        .small()
        .label(label.unwrap_or_else(|| empty.into()))
        .dropdown_caret(true)
        .disabled(disabled)
        .dropdown_menu(move |menu, window, _| {
            let height = rems(280. / 16.).to_pixels(window.rem_size());
            let menu = menu.scrollable(true).max_h(height);
            (options.iter().enumerate()).fold(menu, |menu, (at, label)| {
                let (form, set) = (form.clone(), set.clone());
                menu.item(
                    PopupMenuItem::new(label.clone())
                        .checked(chosen == Some(at))
                        .on_click(move |_, window, cx| {
                            let _ = form.update(cx, |this, cx| {
                                set(this, at, window, cx);
                                cx.notify();
                            });
                        }),
                )
            })
        });
    h_flex()
        .h(CONTROL)
        .debug_selector(move || id.into())
        .child(button)
}

/// `1.5 MB`.
pub(in super::super) fn size(bytes: u64) -> String {
    let mut size = bytes as f64;
    let mut unit = "B";
    for larger in ["KB", "MB", "GB", "TB"] {
        if size < 1024. {
            break;
        }
        size /= 1024.;
        unit = larger;
    }
    if size < 10. && unit != "B" {
        format!("{size:.1} {unit}")
    } else {
        format!("{size:.0} {unit}")
    }
}
