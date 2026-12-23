//! Several questions at once (`ask_user_question`): one card to move back and
//! forth between them, change answers and submit them together.

use crate::shared::i18n::t;
use gentle_core::questionnaire::{Questionnaire, Row, TOOL};
use gentle_core::transcript::{Item, ToolStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::{Disableable as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pi_rpc::{UiAnswer, UiMethod, UiRequest};

use super::dialogs::{dialog_card, dialog_header, option_row};
use crate::features::session::SessionView;
use crate::features::session::state::QuestionRun;
use crate::shared::ui;

impl SessionView {
    /// Match a dialog with the questions of the running tool call. Returns the
    /// answer when the user already submitted it.
    pub(in crate::features::session) fn route_question(
        &mut self,
        request: &UiRequest,
    ) -> Option<UiAnswer> {
        if !matches!(
            request.method,
            UiMethod::Select { .. } | UiMethod::Input { .. }
        ) {
            return None;
        }
        let (call_id, args) = self
            .transcript
            .items
            .iter()
            .rev()
            .find_map(|item| match item {
                Item::Tool {
                    call_id,
                    name,
                    args,
                    status: ToolStatus::Running,
                    ..
                } if name == TOOL => Some((call_id, args)),
                _ => None,
            })?;
        let run = &mut self.extension.questions;
        if run.as_ref().is_none_or(|run| run.call_id != *call_id) {
            *run = Questionnaire::parse(args).map(|form| QuestionRun {
                call_id: call_id.clone(),
                request: String::new(),
                form,
            });
        }
        let run = run.as_mut()?;
        match &request.method {
            UiMethod::Select { title, options } if run.form.submitted() => {
                run.form.reply_select(title, options).map(UiAnswer::Value)
            }
            UiMethod::Select { title, options } => {
                if run.form.ask(title, options) {
                    run.request = request.id.clone();
                }
                None
            }
            UiMethod::Input { title, .. } if run.form.submitted() => {
                run.form.reply_input(title).map(UiAnswer::Value)
            }
            _ => None,
        }
    }

    /// The questionnaire, while its dialog is the front one.
    pub(in crate::features::session) fn questionnaire(&self) -> Option<&Questionnaire> {
        let front = self.extension.dialogs.front()?;
        let run = self.extension.questions.as_ref()?;
        (run.request == front.id).then_some(&run.form)
    }

    /// Change the questionnaire, then show and focus where it ended up.
    fn edit_questions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Questionnaire),
    ) {
        if self.questionnaire().is_none() {
            return;
        }
        if let Some(run) = &mut self.extension.questions {
            let page = run.form.page();
            edit(&mut run.form);
            if run.form.page() != page {
                self.live.dialog_cursor = None;
            }
        }
        self.focus_question(window, cx);
        cx.notify();
    }

    /// The keyboard goes to the written answer, or to the rows.
    pub(in crate::features::session) fn focus_question(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(custom) = self
            .questionnaire()
            .and_then(|form| form.question().custom())
            .map(str::to_string)
        else {
            window.focus(&self.focus_handle, cx);
            return;
        };
        self.dialog_input.update(cx, |state, cx| {
            state.set_submit_on_enter(true, cx);
            state.set_placeholder(t("Type your answer"), window, cx);
            if state.value() != custom {
                state.set_value(custom, window, cx);
            }
            state.focus(window, cx);
        });
    }

    /// Keep what is being typed, so Submit knows whether it is an answer.
    pub(in crate::features::session) fn question_typed(&mut self, cx: &mut Context<Self>) {
        if self.questionnaire().is_none() {
            return;
        }
        let text = self.dialog_input.read(cx).value().to_string();
        if let Some(run) = &mut self.extension.questions {
            run.form.write_custom(&text);
            cx.notify();
        }
    }

    /// Enter on something already answered: the next question, or submit on
    /// the last one.
    pub(in crate::features::session) fn next_question(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.questionnaire() else {
            return;
        };
        if form.can_go_forward() {
            self.edit_questions(window, cx, Questionnaire::go_forward);
        } else {
            self.submit_questions(window, cx);
        }
    }

    fn choose_row(&mut self, row: Row, window: &mut Window, cx: &mut Context<Self>) {
        let last = self.questionnaire().is_some_and(|f| !f.can_go_forward());
        self.edit_questions(window, cx, |form| form.choose(row));
        if last && row == Row::Done {
            self.submit_questions(window, cx);
        }
    }

    /// Answer the open dialog; the next ones are answered as they arrive.
    fn submit_questions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.questionnaire().is_none() {
            return;
        }
        let (Some(front), Some(run)) = (
            self.extension.dialogs.front(),
            &mut self.extension.questions,
        ) else {
            return;
        };
        if let UiMethod::Select { title, options } = &front.method
            && run.form.submit()
            && let Some(answer) = run.form.reply_select(title, options)
        {
            self.answer_dialog(UiAnswer::Value(answer), window, cx);
        }
    }

    fn question_cursor(&self, form: &Questionnaire) -> usize {
        let question = form.question();
        let rows = question.rows();
        match &self.live.dialog_cursor {
            Some((id, cursor)) if self.extension.dialogs.front().is_some_and(|d| d.id == *id) => {
                (*cursor).min(rows.len() - 1)
            }
            _ => rows
                .iter()
                .position(|row| question.is_picked(*row))
                .unwrap_or(0),
        }
    }

    /// ←/→ between questions, ↑/↓, Enter and 1–9 on their rows. Returns
    /// whether the key was one of them.
    pub(super) fn on_question_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(form) = self.questionnaire() else {
            return false;
        };
        let rows = form.question().rows();
        let cursor = self.question_cursor(form);
        let n = rows.len();
        let moved = match key {
            "left" => {
                self.edit_questions(window, cx, Questionnaire::go_back);
                return true;
            }
            "right" => {
                self.edit_questions(window, cx, Questionnaire::go_forward);
                return true;
            }
            "up" => (cursor + n - 1) % n,
            "down" => (cursor + 1) % n,
            "enter" => {
                let row = rows[cursor];
                let question = form.question();
                if !question.multi() && question.is_picked(row) {
                    self.next_question(window, cx);
                } else {
                    self.choose_row(row, window, cx);
                }
                return true;
            }
            digit => match digit.parse::<usize>() {
                Ok(d) if (1..=9).contains(&d) && d <= n => {
                    self.choose_row(rows[d - 1], window, cx);
                    return true;
                }
                _ => return false,
            },
        };
        self.live.dialog_cursor = self
            .extension
            .dialogs
            .front()
            .map(|dialog| (dialog.id.clone(), moved));
        cx.notify();
        true
    }

    pub(super) fn render_questionnaire(
        &self,
        id: &str,
        form: &Questionnaire,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let question = form.question();
        let cursor = self.question_cursor(form);
        let header = dialog_header(IconName::ListTodo, question.title()).child(
            ui::chip(
                t("{done} of {total}")
                    .replace("{done}", &(form.page() + 1).to_string())
                    .replace("{total}", &form.len().to_string()),
                ui::accent(),
            )
            .flex_shrink_0(),
        );

        let mut rows = v_flex().w_full().gap_0p5();
        let mut done = None;
        for (i, row) in question.rows().into_iter().enumerate() {
            let choose = cx.listener(move |this, _, window, cx| this.choose_row(row, window, cx));
            let label = match row {
                Row::Option(option) => question.label(option),
                Row::Custom => t("Type something else"),
                Row::Done => {
                    done = Some(
                        Button::new("question-done")
                            .small()
                            .ghost()
                            .selected(i == cursor)
                            .label(t("Done"))
                            .on_click(choose),
                    );
                    continue;
                }
            };
            let picked = question.is_picked(row);
            rows = rows.child(
                option_row(
                    i,
                    label.to_string(),
                    question.multi().then_some(picked),
                    i == cursor,
                    !question.multi() && picked,
                )
                .debug_selector(move || format!("question-row-{i}"))
                .on_click(choose),
            );
        }
        let body = v_flex()
            .gap_2()
            .child(rows)
            .when(question.custom().is_some(), |this| {
                this.child(
                    div()
                        .w_full()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(ui::well())
                        .border_1()
                        .border_color(ui::border_strong())
                        .text_size(rems(13. / 16.))
                        .child(Textarea::new(&self.dialog_input).appearance(false)),
                )
            });

        let unanswered = form.unanswered();
        let actions = h_flex()
            .gap_2()
            .child(
                div().debug_selector(|| "question-back".into()).child(
                    Button::new("question-back")
                        .small()
                        .ghost()
                        .icon(Icon::new(IconName::ArrowLeft))
                        .label(t("Previous"))
                        .disabled(!form.can_go_back())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.edit_questions(window, cx, Questionnaire::go_back)
                        })),
                ),
            )
            .child(
                div().debug_selector(|| "question-next".into()).child(
                    Button::new("question-next")
                        .small()
                        .ghost()
                        .icon(Icon::new(IconName::ArrowRight))
                        .label(t("Next"))
                        .disabled(!form.can_go_forward())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.edit_questions(window, cx, Questionnaire::go_forward)
                        })),
                ),
            )
            .child(div().flex_1())
            .children(done)
            .when(unanswered > 0, |this| {
                this.child(
                    div()
                        .text_size(rems(11. / 16.))
                        .text_color(ui::faint())
                        .child(t("{count} unanswered").replace("{count}", &unanswered.to_string())),
                )
            })
            .child(
                div().debug_selector(|| "question-submit".into()).child(
                    Button::new("question-submit")
                        .small()
                        .primary()
                        .label(t("Submit"))
                        .disabled(unanswered > 0)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.submit_questions(window, cx)),
                        ),
                ),
            );

        let hints = [
            ("↑↓", t("navigate")),
            ("←→", t("change question")),
            ("↵", t("choose")),
            ("esc", t("cancel")),
        ];
        let hints = hints
            .into_iter()
            .map(|(key, what)| h_flex().gap_1().child(ui::kbd(key)).child(what))
            .collect();
        let footer = self.dialog_footer(hints, cx);
        dialog_card(id, header, body.child(actions), footer)
    }
}
