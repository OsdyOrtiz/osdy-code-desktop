//! Closing a session from Osdy Office: exactly one of the panes that show it,
//! open or not started yet, with the tab's own confirmations and history.

use super::*;
use crate::features::office::ConversationId;

#[cfg(test)]
mod tests;

/// The session the user asked to close, as it was drawn.
#[derive(Clone)]
pub(crate) struct OfficeClose {
    /// Its office.
    pub id: String,
    /// `None` for a session that hasn't started.
    pub agent: Option<WeakEntity<SessionView>>,
    pub conversation: Option<ConversationId>,
}

/// One pane showing a session, and where it is.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OfficeCopy {
    pane: CopyPane,
    pub place: String,
}

#[derive(Clone, Debug, PartialEq)]
enum CopyPane {
    Open(PaneId),
    /// In a tab that hasn't started.
    Saved {
        tab: usize,
        leaf: usize,
        pane: SavedPane,
    },
}

/// What was drawn isn't what is there now, so nothing was closed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SessionChanged;

impl SessionChanged {
    pub(crate) fn text(self) -> &'static str {
        t("This session changed. Nothing was closed; try again.")
    }
}

impl OfficeClose {
    /// Whether `agent` still has the conversation that was drawn.
    fn same_conversation(&self, agent: &Entity<SessionView>, cx: &App) -> bool {
        match (
            &self.conversation,
            agent.read(cx).office_conversation().as_ref(),
        ) {
            (Some(drawn), Some(now)) => drawn.continues_as(now),
            _ => false,
        }
    }
}

impl Workspace {
    /// Close the only pane that shows `session`, or `chosen` among the ones
    /// listed before. With several and none chosen it closes nothing and lists
    /// them. `None` when the session isn't in this window.
    pub(crate) fn close_office_session(
        &mut self,
        session: &OfficeClose,
        chosen: Option<(&[OfficeCopy], usize)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Result<Vec<OfficeCopy>, SessionChanged>> {
        let agent = self
            .office_sessions(window.window_handle(), cx)
            .into_iter()
            .find(|office| office.state.id == session.id)?
            .target
            .map(|target| target.agent);
        if agent != session.agent {
            return Some(Err(SessionChanged));
        }
        let agent = agent.and_then(|agent| agent.upgrade());
        if (agent.as_ref()).is_some_and(|agent| !session.same_conversation(agent, cx)) {
            return Some(Err(SessionChanged));
        }
        let copies = self.office_copies(&session.id, agent.as_ref(), window, cx);
        let copy = match (chosen, copies.as_slice()) {
            (Some((listed, _)), now) if listed != now => return Some(Err(SessionChanged)),
            (Some((_, index)), now) => now.get(index),
            (None, [only]) => Some(only),
            (None, _) => return Some(Ok(copies)),
        };
        let Some(copy) = copy else {
            return Some(Err(SessionChanged));
        };
        match (&copy.pane, agent) {
            (CopyPane::Open(pane), Some(agent)) => {
                self.close_office_pane(*pane, agent, session.clone(), window, cx)
            }
            (CopyPane::Saved { tab, leaf, pane }, _) => {
                self.close_saved_pane(*tab, *leaf, pane, &session.id, window, cx)
            }
            (CopyPane::Open(_), None) => return Some(Err(SessionChanged)),
        }
        // What closing asks is asked in this window, which can be another
        // than the office's.
        if window.has_active_dialog(cx) {
            window.activate_window();
        }
        Some(Ok(Vec::new()))
    }

    /// Every pane showing the session of office `id`, in workspace and tab
    /// order, with the ones that would open it once their tab starts.
    fn office_copies(
        &self,
        id: &str,
        agent: Option<&Entity<SessionView>>,
        window: &Window,
        cx: &App,
    ) -> Vec<OfficeCopy> {
        let window_id = window.window_handle().window_id().as_u64();
        let file = match agent {
            Some(agent) => agent.read(cx).session_file(),
            // A saved conversation whose file is gone is shared with nobody.
            None => self
                .spaces
                .iter()
                .flat_map(|space| &space.tabs)
                .flat_map(|tab| Self::saved_agents(window_id, tab))
                .find(|(place, _)| SwappedOffices::at(place, cx) == id)
                .and_then(|(_, pane)| pane.session)
                .filter(|file| file.exists()),
        };
        let mut copies = Vec::new();
        for space in &self.spaces {
            for (index, tab) in space.tabs.iter().enumerate() {
                let count = tab.state.len();
                let place = |leaf: usize| {
                    let text = if count > 1 {
                        t("{workspace} · tab {tab}, pane {pane} of {count}")
                    } else {
                        t("{workspace} · tab {tab}")
                    };
                    // The name last: it can have braces of its own.
                    text.replace("{tab}", &(index + 1).to_string())
                        .replace("{pane}", &(leaf + 1).to_string())
                        .replace("{count}", &count.to_string())
                        .replace("{workspace}", &space.name)
                };
                for (leaf, pane) in tab.leaves().into_iter().enumerate() {
                    if agent.is_some() && self.panes[&pane].session.as_ref() == agent {
                        copies.push(OfficeCopy {
                            pane: CopyPane::Open(pane),
                            place: place(leaf),
                        });
                    }
                }
                for (saved_place, pane) in Self::saved_agents(window_id, tab) {
                    let shares = match (&file, &pane.session) {
                        (Some(file), Some(saved)) => same_file(file, saved),
                        _ => false,
                    };
                    let itself = agent.is_none() && SwappedOffices::at(&saved_place, cx) == id;
                    if !shares && !itself {
                        continue;
                    }
                    let Some(leaf) = saved_leaf(&saved_place) else {
                        continue;
                    };
                    copies.push(OfficeCopy {
                        place: format!("{} · {}", place(leaf), t("not started")),
                        pane: CopyPane::Saved {
                            tab: tab.id,
                            leaf,
                            pane,
                        },
                    });
                }
            }
        }
        copies
    }

    /// Close `pane`, asking first as its own tab does. By the answer the pane
    /// can show something else: then it stays.
    fn close_office_pane(
        &mut self,
        pane: PaneId,
        agent: Entity<SessionView>,
        session: OfficeClose,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Weak: the dialog must not keep a session whose pane closes meanwhile.
        let agent = agent.downgrade();
        self.close_pane_after_asking(pane, window, cx, move |this, window, cx| {
            let agent = agent.upgrade().filter(|agent| {
                let shown = this.panes.get(&pane).and_then(|pane| pane.session.as_ref());
                shown == Some(agent) && session.same_conversation(agent, cx)
            });
            let Some(agent) = agent else {
                window.push_notification(Notification::warning(SessionChanged.text()), cx);
                return;
            };
            let last = this.session_peers(&agent).all(|peer| peer == pane);
            let file = agent.read(cx).session_file().filter(|_| last);
            drop(agent);
            this.close_pane_now(pane, window, cx);
            this.pass_office_on(&session.id, file.as_deref(), None, window, cx);
        });
    }

    /// Close one pane of a tab that hasn't started, without starting the rest.
    fn close_saved_pane(
        &mut self,
        tab: usize,
        leaf: usize,
        pane: &SavedPane,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((space, index)) = self.tab_location(tab) else {
            return;
        };
        let count = self.spaces[space].tabs[index].state.len();
        if count == 1 {
            self.close_tab_in_space(space, index, window, cx);
        } else {
            self.remember_saved_close(space, index, leaf);
            if let TabState::Unbuilt(saved) = &mut self.spaces[space].tabs[index].state {
                let mut at = 0..;
                let rest = saved
                    .layout
                    .filter_map(&mut |pane| (at.next() != Some(leaf)).then(|| pane.clone()));
                if let Some(rest) = rest {
                    saved.layout = rest;
                }
                let focused = saved.focused.min(count - 1);
                saved.focused = if focused >= leaf {
                    focused.saturating_sub(1)
                } else {
                    focused
                };
            }
            Self::move_saved_office(tab, count, (leaf, count - 1), window, cx);
            self.announce_close(window, cx);
            self.schedule_save(cx);
            cx.notify();
        }
        let window_id = window.window_handle().window_id().as_u64();
        let freed = format!("{}/{}", tab_id(window_id, tab), count - 1);
        let file = pane.session.as_deref().filter(|file| file.exists());
        self.pass_office_on(id, file, Some(freed), window, cx);
    }

    /// The offices of a tab's saved panes go by their place: keep each pane's
    /// when the one at `from` goes to `to`, among `count`.
    pub(super) fn move_saved_office(
        tab: usize,
        count: usize,
        (from, to): (usize, usize),
        window: &Window,
        cx: &mut App,
    ) {
        let tab = tab_id(window.window_handle().window_id().as_u64(), tab);
        let mut ids: Vec<_> = (0..count)
            .map(|leaf| SwappedOffices::at(&format!("{tab}/{leaf}"), cx))
            .collect();
        let moved = ids.remove(from);
        ids.insert(to, moved);
        let swapped = &mut cx.default_global::<SwappedOffices>().0;
        swapped.extend(
            ids.into_iter()
                .enumerate()
                .map(|(leaf, id)| (format!("{tab}/{leaf}"), id)),
        );
    }

    /// The session of office `id` closed in one pane and can go on only in
    /// tabs that haven't started: its office is then the first one's, whose
    /// own goes to the place `freed`.
    fn pass_office_on(
        &self,
        id: &str,
        file: Option<&Path>,
        freed: Option<String>,
        window: &Window,
        cx: &mut App,
    ) {
        let Some(file) = file else { return };
        let shows = |shown: Option<PathBuf>| shown.is_some_and(|shown| same_file(&shown, file));
        if self
            .panes
            .values()
            .filter_map(|pane| pane.session.as_ref())
            .any(|session| shows(session.read(cx).session_file()))
        {
            return;
        }
        let window_id = window.window_handle().window_id().as_u64();
        let heir = self
            .spaces
            .iter()
            .flat_map(|space| &space.tabs)
            .flat_map(|tab| Self::saved_agents(window_id, tab))
            .find(|(_, pane)| shows(pane.session.clone()));
        let Some((heir, _)) = heir else { return };
        let left = SwappedOffices::at(&heir, cx);
        if left == id {
            return;
        }
        let swapped = &mut cx.default_global::<SwappedOffices>().0;
        swapped.insert(heir, id.to_owned());
        if let Some(freed) = freed {
            swapped.insert(freed, left);
        }
    }
}

/// The pane's position in its tab, from its place (`Workspace::saved_agents`).
fn saved_leaf(place: &str) -> Option<usize> {
    place.rsplit_once('/')?.1.parse().ok()
}
