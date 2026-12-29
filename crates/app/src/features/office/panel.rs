//! The chosen session beside the scene: its team, its conversation, the
//! question it waits on and a composer.

use std::{collections::HashMap, sync::Arc};

use gentle_core::office::Look;
use gentle_core::remote::protocol::{DialogKind, Reply};
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::*;

use super::feed::{self, ConversationId, Detail, Question, Refusal, Target};
use crate::features::session::SessionView;
use crate::features::workspace::{OfficeClose, OfficeCopy, SessionChanged};
use crate::shared::i18n::t;

#[cfg(all(test, unix))]
mod tests;
mod view;

/// Everything the panel draws, but for what is being typed.
#[derive(PartialEq)]
pub(super) struct Shown {
    /// Its office.
    pub id: String,
    pub title: String,
    pub workspace: String,
    /// Their name and look.
    pub boss: Option<(String, Look)>,
    /// Who in the office has each task, by [`super::feed::Member::id`]: their
    /// name and look.
    pub people: HashMap<String, (String, Look)>,
    pub working: usize,
    pub target: Option<Target>,
    pub detail: Option<Detail>,
}

/// What is typed for one conversation of an agent, kept while another agent is
/// chosen or the agent has another conversation.
struct Draft {
    agent: WeakEntity<SessionView>,
    /// `None` until the agent, chosen while it changes conversation, says which
    /// one it has. There is no composer until then.
    conversation: Option<ConversationId>,
    message: Entity<TextareaState>,
    answer: Option<Answer>,
    failure: Option<Refusal>,
    _enter: Subscription,
}

/// A written answer, for the question it was started for.
struct Answer {
    question: Question,
    text: Entity<TextareaState>,
    _enter: Subscription,
}

/// What closing the shown session came to, while there is something to say.
enum Closing {
    /// It is in several panes: which one?
    Choose {
        session: OfficeClose,
        copies: Vec<OfficeCopy>,
    },
    Refused(SessionChanged),
}

pub(super) struct OfficePanel {
    shown: Option<Shown>,
    closing: Option<Closing>,
    /// The one of each agent's current conversation.
    drafts: HashMap<EntityId, Draft>,
    /// The ones of the conversations agents left.
    put_away: Vec<Draft>,
    scroll: ScrollHandle,
    /// The conversation follows its end until the user scrolls up.
    follow: bool,
    portraits: HashMap<(Look, u32), Arc<RenderImage>>,
    placeholder: &'static str,
    _release: Subscription,
}

impl OfficePanel {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            shown: None,
            closing: None,
            drafts: HashMap::new(),
            put_away: Vec::new(),
            scroll: ScrollHandle::new(),
            follow: true,
            portraits: HashMap::new(),
            placeholder: t("Message the agent"),
            _release: cx.on_release_in(window, |this, window, _| {
                for (_, image) in this.portraits.drain() {
                    let _ = window.drop_image(image);
                }
            }),
        }
    }

    pub(super) fn show(&mut self, shown: Option<Shown>, cx: &mut Context<Self>) {
        if self.shown == shown {
            return;
        }
        let agent = |shown: &Option<Shown>| shown.as_ref()?.target.as_ref().map(Target::id);
        if agent(&self.shown) != agent(&shown) {
            self.follow = true;
            self.drafts
                .retain(|_, draft| draft.agent.upgrade().is_some());
            self.put_away
                .retain(|draft| draft.agent.upgrade().is_some());
        }
        let office = |shown: &Option<Shown>| shown.as_ref().map(|shown| shown.id.clone());
        if office(&self.shown) != office(&shown) {
            self.closing = None;
        }
        self.shown = shown;
        cx.notify();
    }

    /// The shown agent, only while it is still the one `id` names.
    fn target(&self, id: EntityId) -> Option<Target> {
        self.shown
            .as_ref()?
            .target
            .clone()
            .filter(|target| target.id() == id)
    }

    /// Make the fields the shown agent needs, keeping the ones it has.
    fn prepare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((target, question, conversation)) = self.shown.as_ref().and_then(|shown| {
            let detail = shown.detail.as_ref()?;
            Some((
                shown.target.clone()?,
                detail.question.clone(),
                detail.conversation_id.clone(),
            ))
        }) else {
            return;
        };
        let id = target.id();
        let placeholder = t("Message the agent");
        if self.placeholder != placeholder {
            self.placeholder = placeholder;
            for draft in self.drafts.values().chain(&self.put_away) {
                draft.message.update(cx, |state, cx| {
                    state.set_placeholder(placeholder, window, cx)
                });
            }
        }
        self.follow_conversation(target, conversation, window, cx);
        let Some(draft) = self.drafts.get_mut(&id) else {
            return;
        };
        let written = question.filter(|question| {
            matches!(
                question.form,
                Some(DialogKind::Input { .. } | DialogKind::Editor { .. })
            )
        });
        if draft.answer.as_ref().map(|answer| &answer.question) == written.as_ref() {
            return;
        }
        draft.answer = written.map(|question| {
            let editor = matches!(question.form, Some(DialogKind::Editor { .. }));
            let text = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(1, 6)
                    .submit_on_enter(!editor)
            });
            text.update(cx, |state, cx| match &question.form {
                Some(DialogKind::Input {
                    placeholder: Some(hint),
                }) => state.set_placeholder(hint.clone(), window, cx),
                Some(DialogKind::Editor {
                    prefill: Some(prefill),
                }) => state.set_value(prefill.clone(), window, cx),
                _ => {}
            });
            let asked = question.clone();
            Answer {
                question,
                _enter: cx.subscribe_in(
                    &text,
                    window,
                    move |this, _, event: &InputEvent, window, cx| {
                        if let InputEvent::PressEnter {
                            secondary,
                            shift: false,
                        } = event
                            && (*secondary || !editor)
                        {
                            this.answer_written(id, asked.clone(), window, cx);
                        }
                    },
                ),
                text,
            }
        });
    }

    /// Show the draft of the agent's `conversation`, putting away the one of
    /// the conversation it left.
    fn follow_conversation(
        &mut self,
        target: Target,
        conversation: Option<ConversationId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = target.id();
        let mut failure = None;
        if let Some(draft) = self.drafts.get_mut(&id) {
            let Some(now) = &conversation else {
                return;
            };
            match &mut draft.conversation {
                Some(drawn) if drawn == now => return,
                Some(drawn) if drawn.continues_as(now) => {
                    drawn.turn = now.turn;
                    if now.file.is_some() {
                        drawn.file.clone_from(&now.file);
                    }
                    return;
                }
                None => {
                    draft.conversation = conversation;
                    return;
                }
                Some(_) => {}
            }
            // Say it where the user looks now.
            failure = draft
                .failure
                .take()
                .filter(|failure| *failure == Refusal::OtherConversation);
            self.follow = true;
            if let Some(left) = self.drafts.remove(&id)
                && !left.message.read(cx).value().is_empty()
            {
                self.put_away.push(left);
            }
        }
        let kept = conversation.as_ref().and_then(|now| {
            self.put_away.iter().position(|draft| {
                draft.agent == target.agent
                    && (draft.conversation.as_ref()).is_some_and(|left| left.continues_as(now))
            })
        });
        let mut draft = match kept {
            Some(ix) => self.put_away.swap_remove(ix),
            None => Self::new_draft(target, window, cx),
        };
        draft.conversation = conversation;
        draft.failure = failure;
        self.drafts.insert(id, draft);
    }

    fn new_draft(target: Target, window: &mut Window, cx: &mut Context<Self>) -> Draft {
        let id = target.id();
        let message = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .submit_on_enter(true)
        });
        message.update(cx, |state, cx| {
            state.set_placeholder(t("Message the agent"), window, cx)
        });
        Draft {
            agent: target.agent,
            conversation: None,
            _enter: cx.subscribe_in(
                &message,
                window,
                move |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { shift: false, .. }) {
                        this.send(id, window, cx);
                    }
                },
            ),
            message,
            answer: None,
            failure: None,
        }
    }

    fn send(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.drafts.get(&id) else {
            return;
        };
        let (message, drawn) = (draft.message.clone(), draft.conversation.clone());
        let text = message.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        self.follow = true;
        self.deliver(
            id,
            move |target, cx| target.send(text, drawn.as_ref(), cx),
            move |window, cx| {
                message.update(cx, |state, cx| state.set_value("", window, cx));
            },
            window,
            cx,
        );
    }

    fn answer_written(
        &mut self,
        id: EntityId,
        question: Question,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = self
            .drafts
            .get(&id)
            .and_then(|draft| draft.answer.as_ref())
            .filter(|answer| answer.question == question)
            .map(|answer| answer.text.read(cx).value().to_string());
        if let Some(text) = text {
            self.answer(id, question, Reply::Value(text), window, cx);
        }
    }

    fn answer(
        &mut self,
        id: EntityId,
        question: Question,
        reply: Reply,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.deliver(
            id,
            move |target, cx| target.answer(&question, reply, cx),
            |_, _| {},
            window,
            cx,
        );
    }

    /// Run `act` once this window's update ends, since the agent can be in
    /// this very window. What was typed is only cleared (`sent`) if it worked.
    fn deliver<E: Into<Refusal> + 'static>(
        &mut self,
        id: EntityId,
        act: impl FnOnce(&Target, &mut App) -> Result<(), E> + 'static,
        sent: impl FnOnce(&mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.target(id) else {
            return;
        };
        let own = window.window_handle();
        let panel = cx.weak_entity();
        cx.defer(move |cx| {
            let result = act(&target, cx);
            let _ = own.update(cx, |_, window, cx| {
                if result.is_ok() {
                    sent(window, cx);
                }
                let _ = panel.update(cx, |panel, cx| {
                    if let Some(draft) = panel.drafts.get_mut(&id) {
                        draft.failure = result.err().map(Into::into);
                    }
                    if panel.target(id).is_some()
                        && let Some(shown) = &mut panel.shown
                    {
                        shown.detail = target.detail(cx);
                    }
                    cx.notify();
                });
            });
        });
    }

    /// Close the shown session's pane, or list them to choose one.
    fn close(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(shown) = &self.shown else {
            return;
        };
        let session = OfficeClose {
            id: shown.id.clone(),
            agent: shown.target.as_ref().map(|target| target.agent.clone()),
            conversation: (shown.detail.as_ref()).and_then(|detail| detail.conversation_id.clone()),
        };
        self.close_copy(session, None, window, cx);
    }

    /// Close the pane at `index` of the listed ones.
    fn close_chosen(&mut self, index: usize, window: &Window, cx: &mut Context<Self>) {
        if let Some(Closing::Choose { session, copies }) = self.closing.take() {
            self.close_copy(session, Some((copies, index)), window, cx);
        }
    }

    /// As in [`Self::deliver`], once this window's update ends.
    fn close_copy(
        &mut self,
        session: OfficeClose,
        chosen: Option<(Vec<OfficeCopy>, usize)>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.closing = None;
        cx.notify();
        let own = window.window_handle();
        let panel = cx.weak_entity();
        cx.defer(move |cx| {
            let chosen = (chosen.as_ref()).map(|(copies, index)| (copies.as_slice(), *index));
            let closing = match feed::close(&session, chosen, cx) {
                Ok(copies) if copies.is_empty() => return,
                Ok(copies) => Closing::Choose { session, copies },
                Err(changed) => Closing::Refused(changed),
            };
            let _ = own.update(cx, |_, _, cx| {
                let _ = panel.update(cx, |panel, cx| {
                    panel.closing = Some(closing);
                    cx.notify();
                });
            });
        });
    }

    fn follow_end(&mut self) {
        self.follow = self.scroll.offset().y <= px(1.) - self.scroll.max_offset().y;
    }
}
