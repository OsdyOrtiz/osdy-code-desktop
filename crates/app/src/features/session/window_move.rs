//! Moving a live session between windows (popped-out floating agents): the
//! composer's and the dialog's input handlers run in the window they were
//! subscribed in, so a move subscribes them again in the new one.

use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::*;
use pi_rpc::{UiAnswer, UiMethod};

use super::SessionView;

/// Where [`SessionView::new`] puts the two window-bound subscriptions.
pub(super) const COMPOSER_SUBSCRIPTION: usize = 0;
pub(super) const DIALOG_SUBSCRIPTION: usize = 1;

impl SessionView {
    /// Rebinds the window-bound input handlers to `window`, keeping the
    /// inputs, the conversation and its backend.
    pub(crate) fn move_to_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let destination = window.window_handle();
        if self.window_handle == destination {
            return;
        }
        self._subscriptions[COMPOSER_SUBSCRIPTION] =
            Self::subscribe_composer(&self.composer.clone(), window, cx);
        self._subscriptions[DIALOG_SUBSCRIPTION] =
            Self::subscribe_dialog(&self.dialog_input.clone(), window, cx);
        self.window_handle = destination;
    }

    /// Enter sends, typing syncs pasted files, focus pulses the composer.
    pub(super) fn subscribe_composer(
        composer: &Entity<TextareaState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.subscribe_in(
            composer,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { shift: false, .. } => this.submit(window, cx),
                InputEvent::Change => {
                    this.sync_pasted(window, cx);
                    this.emit_typing_particle(cx);
                    cx.notify();
                }
                InputEvent::Focus | InputEvent::Blur => {
                    this.composer_focused = matches!(event, InputEvent::Focus);
                    if this.composer_focused {
                        this.start_composer_pulse(cx);
                    }
                    cx.notify();
                }
                _ => {}
            },
        )
    }

    /// Enter answers an extension's input dialog (secondary Enter an editor's).
    pub(super) fn subscribe_dialog(
        dialog_input: &Entity<TextareaState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.subscribe_in(
            dialog_input,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.question_typed(cx);
                }
                if let InputEvent::PressEnter {
                    secondary,
                    shift: false,
                } = event
                {
                    if this.questionnaire().is_some() {
                        this.next_question(window, cx);
                        return;
                    }
                    let submits = match this.extension.dialogs.front().map(|d| &d.method) {
                        Some(UiMethod::Input { .. }) => true,
                        Some(UiMethod::Editor { .. }) => *secondary,
                        _ => false,
                    };
                    if submits {
                        let value = this.dialog_input.read(cx).value().to_string();
                        this.answer_dialog(UiAnswer::Value(value), window, cx);
                    }
                }
            },
        )
    }
}
