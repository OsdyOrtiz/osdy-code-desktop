use std::path::PathBuf;

use gentle_core::office::{conversation::Excerpt, world::SessionState};
use gentle_core::remote::protocol::{DialogKind, ErrorCode, Reply};
use gpui_kit::{
    AnyWindowHandle, App, Context, Entity, EntityId, Focusable as _, WeakEntity, Window, base::Root,
};

use crate::features::remote::{agent_id, root_workspace, workspace_windows};
use crate::features::session::SessionView;
use crate::features::sessions::discovery::same_file;
use crate::features::workspace::{OfficeClose, OfficeCopy, SessionChanged, Workspace};

#[derive(PartialEq)]
pub(crate) struct OfficeSession {
    pub state: SessionState,
    pub title: String,
    pub workspace: String,
    /// `None` for a tab that hasn't started.
    pub target: Option<Target>,
}

/// The agent an office shows and the window it was in. Actions go to exactly
/// this one, never to whatever a tab holds by then.
#[derive(Clone, PartialEq)]
pub(crate) struct Target {
    pub agent: WeakEntity<SessionView>,
    pub window: AnyWindowHandle,
}

/// What the side panel shows of the chosen session, beyond its office.
#[derive(Clone, PartialEq)]
pub(crate) struct Detail {
    pub status: String,
    pub running: bool,
    pub team: Vec<Member>,
    pub question: Option<Question>,
    pub conversation: Excerpt,
    /// Which one it is; `None` while the agent changes to another.
    pub conversation_id: Option<ConversationId>,
}

/// One conversation of one agent.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ConversationId {
    /// Differs from every other conversation this agent has had.
    pub turn: (u64, u64),
    /// Its file, the same one when resumed; `None` while the agent has none.
    pub file: Option<PathBuf>,
}

impl ConversationId {
    /// Whether `now`, read later, is still this conversation, or it again.
    pub(crate) fn continues_as(&self, now: &Self) -> bool {
        match (&self.file, &now.file) {
            (Some(file), Some(now)) => same_file(file, now),
            _ => self.turn == now.turn,
        }
    }
}

/// Why what was typed or clicked here reached no agent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Refusal {
    /// The agent has another conversation than the one drawn.
    OtherConversation,
    Code(ErrorCode),
}

impl From<ErrorCode> for Refusal {
    fn from(code: ErrorCode) -> Self {
        Self::Code(code)
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct Member {
    pub id: String,
    pub agent: String,
    pub queued: bool,
    pub task: String,
}

#[derive(Clone, PartialEq)]
pub(crate) struct Question {
    pub id: String,
    /// Tells it from any other question of this run, even an identical one.
    pub serial: u64,
    pub title: String,
    /// `None`: only its tab can answer it.
    pub form: Option<DialogKind>,
}

impl Target {
    pub(super) fn id(&self) -> EntityId {
        self.agent.entity_id()
    }

    pub(super) fn detail(&self, cx: &App) -> Option<Detail> {
        Some(self.agent.upgrade()?.read(cx).office_detail())
    }

    /// Run `f` on the agent if its window still has it in a tab. Not from
    /// inside an update of that window: defer it.
    fn with_owner<R>(
        &self,
        cx: &mut App,
        f: impl FnOnce(Entity<Workspace>, Entity<SessionView>, &mut Window, &mut App) -> R,
    ) -> Result<R, ErrorCode> {
        self.window
            .update(cx, |root, window, cx| {
                let agent = self.agent.upgrade()?;
                let workspace = root_workspace(root.downcast::<Root>().ok()?.read(cx))?;
                (workspace.read(cx).remote_session(&agent_id(self.id())) == Some(&agent))
                    .then(|| f(workspace, agent, window, cx))
            })
            .ok()
            .flatten()
            .ok_or(ErrorCode::NotFound)
    }

    /// Send `text` if the agent still has the conversation it was typed for.
    pub(super) fn send(
        &self,
        text: String,
        drawn: Option<&ConversationId>,
        cx: &mut App,
    ) -> Result<(), Refusal> {
        self.with_owner(cx, |_, agent, _, cx| {
            agent.update(cx, |agent, cx| {
                let (Some(drawn), Some(now)) = (drawn, agent.office_conversation()) else {
                    return Err(ErrorCode::NotReady.into());
                };
                if !drawn.continues_as(&now) {
                    return Err(Refusal::OtherConversation);
                }
                agent
                    .remote_prompt(text, Vec::new(), &[], cx)
                    .map_err(|(code, _)| code.into())
            })
        })?
    }

    /// Answer `question` if it is still the one the agent waits on: a
    /// restarted backend can reuse a request's id for another question.
    pub(super) fn answer(
        &self,
        question: &Question,
        reply: Reply,
        cx: &mut App,
    ) -> Result<(), ErrorCode> {
        if question.form.is_none() {
            return Err(ErrorCode::BadRequest);
        }
        self.with_owner(cx, |_, agent, window, cx| {
            let elsewhere = window
                .focused(cx)
                .filter(|_| !agent.focus_handle(cx).contains_focused(window, cx));
            let answered = agent.update(cx, |agent, cx: &mut Context<SessionView>| {
                if agent.office_question().as_ref() != Some(question) {
                    return Err(ErrorCode::StaleRequest);
                }
                agent.answer_dialog_by_id(&question.id, reply, window, cx)
            });
            // Answering focuses that agent's composer, in a tab that may be hidden.
            if let Some(focus) = elsewhere {
                focus.focus(window, cx);
            }
            answered
        })?
    }

    pub(super) fn reveal(&self, cx: &mut App) -> Result<(), ErrorCode> {
        self.with_owner(cx, |workspace, agent, window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.reveal_office_agent(&agent, window, cx)
            })
        })
    }
}

/// Close `session` in the window that has it: its only pane, or `chosen` among
/// the ones listed before. Lists them, closing nothing, when it has several and
/// none is chosen. Not from inside an update of a window: defer it.
pub(super) fn close(
    session: &OfficeClose,
    chosen: Option<(&[OfficeCopy], usize)>,
    cx: &mut App,
) -> Result<Vec<OfficeCopy>, SessionChanged> {
    for window in workspace_windows(cx) {
        let closed = window.update(cx, |root, window, cx| {
            let workspace = root_workspace(root.downcast::<Root>().ok()?.read(cx))?;
            workspace.update(cx, |workspace, cx| {
                workspace.close_office_session(session, chosen, window, cx)
            })
        });
        if let Ok(Some(closed)) = closed {
            return closed;
        }
    }
    Err(SessionChanged)
}

/// Read only the scene's inputs. A window for a floating panel isn't a workspace.
pub(super) fn sessions(cx: &App) -> Vec<OfficeSession> {
    let mut sessions = Vec::new();
    for window in workspace_windows(cx) {
        let _ = window.read::<Root, _, _>(cx, |root, cx| {
            if let Some(workspace) = root_workspace(root.read(cx)) {
                sessions.extend(workspace.read(cx).office_sessions(window, cx));
            }
        });
    }
    sessions
}
