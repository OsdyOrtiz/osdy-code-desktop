//! The chosen session beside the scene: its team, its conversation, the
//! question it waits on and a composer.

use std::{collections::HashMap, sync::Arc};

use gentle_core::office::Look;
use gentle_core::remote::protocol::{DialogKind, ErrorCode, Reply};
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::*;

use super::feed::{Detail, Question, Target};
use crate::features::session::SessionView;
use crate::shared::i18n::t;

#[cfg(all(test, unix))]
mod tests;
mod view;

/// Everything the panel draws, but for what is being typed.
#[derive(PartialEq)]
pub(super) struct Shown {
    pub title: String,
    pub workspace: String,
    /// Their name and look.
    pub boss: Option<(String, Look)>,
    /// Indexed by [`gentle_core::office::world::Role`].
    pub roles: [Look; 5],
    pub working: usize,
    pub target: Option<Target>,
    pub detail: Option<Detail>,
}

/// What is typed for one agent, kept while another one is chosen.
struct Draft {
    agent: WeakEntity<SessionView>,
    message: Entity<TextareaState>,
    answer: Option<Answer>,
    failure: Option<ErrorCode>,
    _enter: Subscription,
}

/// A written answer, for the question it was started for.
struct Answer {
    question: Question,
    text: Entity<TextareaState>,
    _enter: Subscription,
}

pub(super) struct OfficePanel {
    shown: Option<Shown>,
    drafts: HashMap<EntityId, Draft>,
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
            drafts: HashMap::new(),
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
        let Some((target, question)) = self.shown.as_ref().and_then(|shown| {
            let question = shown.detail.as_ref().and_then(|d| d.question.clone());
            Some((shown.target.clone()?, question))
        }) else {
            return;
        };
        let id = target.id();
        let placeholder = t("Message the agent");
        if self.placeholder != placeholder {
            self.placeholder = placeholder;
            for draft in self.drafts.values() {
                draft.message.update(cx, |state, cx| {
                    state.set_placeholder(placeholder, window, cx)
                });
            }
        }
        let draft = self.drafts.entry(id).or_insert_with(|| {
            let message = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(1, 6)
                    .submit_on_enter(true)
            });
            message.update(cx, |state, cx| {
                state.set_placeholder(placeholder, window, cx)
            });
            Draft {
                agent: target.agent,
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
        });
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

    fn send(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.drafts.get(&id) else {
            return;
        };
        let message = draft.message.clone();
        let text = message.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        self.follow = true;
        self.deliver(
            id,
            move |target, cx| target.send(text, cx),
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
    fn deliver(
        &mut self,
        id: EntityId,
        act: impl FnOnce(&Target, &mut App) -> Result<(), ErrorCode> + 'static,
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
                        draft.failure = result.err();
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

    fn follow_end(&mut self) {
        self.follow = self.scroll.offset().y <= px(1.) - self.scroll.max_offset().y;
    }
}
