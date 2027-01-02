//! Quitting (⌘Q / Ctrl+Q, the menu, the window's close button) asks first
//! when it would interrupt work ([`Running`]): agents at work or waiting
//! for an answer, subagents, background jobs, commands running in
//! terminals, scripts running or transactions open in the Database screen,
//! unsaved files. Otherwise the app quits at once, as before.

use std::collections::HashSet;
use std::rc::Rc;

use crate::features::database::ask_to_quit;
use crate::features::terminal::TerminalView;
use crate::shared::i18n::{language, t};
use gentle_core::quit::Running;

use super::*;

/// The question is up: another ⌘Q doesn't stack a second one.
struct Asking(bool);

impl Global for Asking {}

impl Workspace {
    /// What quitting now would interrupt or lose, in every workspace and in the
    /// Database screen.
    fn running_work(&self, cx: &App) -> Running {
        let database = self.database.work(cx);
        let assistant = self.database.assistant_work(cx);
        let mut running = Running {
            queries: database.running,
            transactions: database.transactions,
            unsaved: database.unsaved,
            changes: database.changes,
            designs: database.designs,
            ..assistant
        };
        let mut seen_agents = HashSet::new();
        for (&id, pane) in &self.panes {
            if pane
                .item
                .unsaved
                .as_ref()
                .is_some_and(|unsaved| unsaved(cx))
            {
                running.unsaved += 1;
            }
            if let Ok(terminal) = pane.item.view.clone().downcast::<TerminalView>()
                && terminal.read(cx).running_command()
            {
                running.terminals += 1;
            }
            if let Some(agent) = self.closing_agent(id, cx)
                && seen_agents.insert(agent.entity_id())
            {
                let tab = agent.read(cx).running_work();
                running.agents_waiting += tab.agents_waiting;
                running.agents_working += tab.agents_working;
                running.subagents += tab.subagents;
                running.jobs += tab.jobs;
            }
        }
        running
    }

    /// Quit now, or ask first when that would interrupt work.
    pub fn request_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.may_close(window, cx) {
            cx.quit();
        }
    }

    /// The window's close button: whether it may close now (and the app
    /// quit). When work would stop it asks instead, and quits on
    /// "Quit anyway".
    pub fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let warning = self.running_work(cx).warning(language());
        let asking = cx.try_global::<Asking>().is_some_and(|asking| asking.0);
        // A question closed by something other than its buttons left the
        // flag set: no dialog up means it isn't asking any more.
        if asking && window.has_active_dialog(cx) {
            return false;
        }
        // Asked from the Database's own window, which is over this one.
        let apart = self.database.window.is_some();
        // What an anonymized copy has on a server can be dropped first.
        let asking = Rc::new(|up: bool, cx: &mut App| cx.set_global(Asking(up)));
        let screen = self.database.screen.clone();
        if let Some(screen) = &screen
            && ask_to_quit(screen, warning.clone(), asking.clone(), window, cx)
        {
            if apart {
                window.activate_window();
            }
            return false;
        }
        let Some(description) = warning else {
            return true;
        };
        cx.set_global(Asking(true));
        if apart {
            window.activate_window();
        }
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (screen, asking) = (screen.clone(), asking.clone());
            alert
                .title(t("Quit Osdy Code?"))
                .description(description.clone())
                .ok_text(t("Quit anyway"))
                .cancel_text(t("Cancel"))
                .ok_variant(ButtonVariant::Danger)
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let (screen, asking) = (screen.clone(), asking.clone());
                    // Once this one is closed: it may ask about a run that
                    // began behind it.
                    window.defer(cx, move |window, cx| {
                        let asks = |screen| ask_to_quit(screen, None, asking, window, cx);
                        match screen.as_ref().is_some_and(asks) {
                            true => window.activate_window(),
                            false => cx.quit(),
                        }
                    });
                    true
                })
                .on_close(|_, _, cx| cx.set_global(Asking(false)))
        });
        false
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{TestAppContext, component::WindowExt as _};

    use super::{DropZone, Running, language};
    use crate::features::workspace::stages::tests::{mirror_test_agent, with_workspace};

    #[gpui::test]
    fn agent_mirror_quit_counts_each_working_agent_once(cx: &mut TestAppContext) {
        with_workspace(cx, |workspace, window, cx| {
            workspace.update(cx, |w, cx| {
                let source = mirror_test_agent(w, None, window, cx);
                let tab = w.tab().unwrap().id;
                let target = mirror_test_agent(w, None, window, cx);
                w.drop_tab(tab, target, DropZone::Center, window, cx);
                let mirror = w.focused_pane().unwrap();
                assert_ne!(mirror, target);
                let session = w.panes[&source].session.as_ref().unwrap();
                assert_eq!(w.panes[&mirror].session.as_ref(), Some(session));
                session.update(cx, |session, cx| {
                    session.receive_for_test(
                        vec![pi_rpc::Incoming::Event(
                            serde_json::json!({"type": "agent_start"}),
                        )],
                        window,
                        cx,
                    );
                });
                let expected = Running {
                    agents_working: 1,
                    ..Running::default()
                };
                assert!(!w.may_close(window, cx));
                assert!(window.has_active_dialog(cx));
                assert_eq!(
                    w.running_work(cx).warning(language()),
                    expected.warning(language())
                );
                assert_eq!(w.tab().unwrap().leaves(), [target, mirror]);
            });
        });
    }
}
