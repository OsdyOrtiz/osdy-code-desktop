//! Asking before an agent tab leaves its session (another session, a new
//! one, `/new`, `/clone`) while something runs in it: the turn, a
//! `!command`, a question waiting for an answer, subagents or background
//! jobs. Nothing running: the change happens at once, as before.

use std::rc::Rc;

use crate::shared::i18n::{language, t};
use gentle_core::quit::Running;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::*;

use super::SessionView;

impl SessionView {
    /// What this tab runs now, counted the way quitting counts it.
    pub(crate) fn running_work(&self) -> Running {
        let mut running = Running::default();
        if self.needs_you() {
            running.agents_waiting = 1;
        } else if self.is_running() || self.is_running_shell() {
            running.agents_working = 1;
        }
        let resources = self.resources();
        running.subagents = resources.agents_running;
        running.jobs = resources.jobs_running;
        running
    }

    /// When work runs in this tab, ask before changing its session and run
    /// `proceed` only on "Switch anyway"; true when it asked (the caller
    /// stops there). Nothing running: false, and the caller goes on.
    pub(crate) fn ask_before_session_change(
        &self,
        cx: &mut App,
        proceed: impl Fn(&mut Window, &mut App) + 'static,
    ) -> bool {
        let Some(description) = self.running_work().switch_warning(language()) else {
            return false;
        };
        let proceed = Rc::new(proceed);
        let host = self.window_handle;
        // Callers may be inside this tab's update (and without a window);
        // the dialog opens once that is over, on this tab's window.
        cx.defer(move |cx| {
            let _ = host.update(cx, |_, window, cx| {
                // Dialogs live in the kit's root; a window without one
                // cannot ask, so it switches as before.
                if window.root::<gpui_kit::base::Root>().flatten().is_none() {
                    proceed(window, cx);
                    return;
                }
                window.open_alert_dialog(cx, move |alert, _, _| {
                    let proceed = proceed.clone();
                    alert
                        .title(t("Switch session?"))
                        .description(description.clone())
                        .ok_text(t("Switch anyway"))
                        .cancel_text(t("Cancel"))
                        .ok_variant(ButtonVariant::Danger)
                        .show_cancel(true)
                        .on_ok(move |_, window, cx| {
                            proceed(window, cx);
                            true
                        })
                });
            });
        });
        true
    }
}
