use std::sync::Arc;

use gentle_core::office::{
    Look, art,
    conversation::{Message, Voice},
    world::DESKS,
};
use gentle_core::remote::protocol::{DialogKind, ErrorCode, Reply};
use gentle_core::text::first_line;
use gpui_kit::component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Textarea,
    text::TextView,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::feed::{Detail, Member, Question, Refusal};
use super::{Closing, Draft, OfficePanel};
use crate::features::workspace::OfficeCopy;
use crate::shared::{i18n::t, ui};

fn failure_text(failure: Refusal) -> &'static str {
    let code = match failure {
        Refusal::OtherConversation => {
            return t(
                "The agent changed conversation. Nothing was sent; your message is kept with the other one.",
            );
        }
        Refusal::Code(code) => code,
    };
    match code {
        ErrorCode::NotFound => t("This session is no longer open here. Nothing was sent."),
        ErrorCode::StaleRequest => t("That question is no longer pending. Nothing was sent."),
        ErrorCode::NotReady => t("The agent isn't ready. Nothing was sent."),
        _ => t("The agent can't take that here. Open its tab."),
    }
}

fn note(text: impl Into<SharedString>) -> Div {
    div().text_xs().text_color(ui::muted()).child(text.into())
}

fn field(state: &Entity<gpui_kit::component::input::TextareaState>, label: &'static str) -> Div {
    ui::field()
        .h_auto()
        .py_1p5()
        .flex_1()
        .min_w_0()
        .text_sm()
        .child(Textarea::new(state).appearance(false).aria_label(label))
}

impl OfficePanel {
    /// A face about `points` wide, in whole device pixels.
    fn portrait(&mut self, look: Look, points: f32, window: &mut Window) -> Img {
        let factor = window.scale_factor();
        let art = || art::portrait(&look);
        let scale = (points / 24. * factor).round().max(1.) as u32;
        let image = self
            .portraits
            .entry((look, scale))
            .or_insert_with(|| {
                let mut art = art().scaled(scale);
                art::bgra(&mut art.rgba, None);
                let buffer = image::RgbaImage::from_raw(art.width, art.height, art.rgba)
                    .expect("portrait buffer matches its dimensions");
                Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]))
            })
            .clone();
        let side = px(24. * scale as f32 / factor);
        img(image).size(side).flex_none()
    }

    fn head(&mut self, window: &mut Window, cx: &Context<Self>) -> Option<Div> {
        let shown = self.shown.as_ref()?;
        let status = shown
            .detail
            .as_ref()
            .map_or_else(|| t("not started").to_owned(), |d| d.status.clone());
        let mut about = format!("{} · {status}", shown.workspace);
        if let Some((name, _)) = &shown.boss {
            about = format!("{name} · {about}");
        }
        let title = shown.title.clone();
        let look = shown.boss.as_ref().map(|(_, look)| *look);
        let face = look.map(|look| self.portrait(look, 48., window));
        Some(
            h_flex()
                .gap_3()
                .children(face.map(|face| div().rounded_xl().bg(ui::surface()).child(face)))
                .child(
                    v_flex()
                        .min_w_0()
                        .flex_1()
                        .child(
                            div()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        )
                        .child(note(about).truncate()),
                )
                .child(
                    Button::new("office-close")
                        .debug_selector(|| "office-close".into())
                        .ghost()
                        .small()
                        .label(t("Close pane"))
                        .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
                ),
        )
    }

    fn closing(&self, cx: &Context<Self>) -> Option<Div> {
        let copies = match self.closing.as_ref()? {
            Closing::Refused(changed) => {
                return Some(
                    note(changed.text())
                        .text_color(ui::danger())
                        .debug_selector(|| "office-close-refused".into()),
                );
            }
            Closing::Choose { copies, .. } => copies,
        };
        let row = |ix: usize, copy: &OfficeCopy| {
            Button::new(("office-close-copy", ix))
                .small()
                .debug_selector(move || format!("office-close-copy-{ix}"))
                .w_full()
                .h_auto()
                .py_1()
                .accessibility_label(copy.place.clone())
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .whitespace_normal()
                        .child(copy.place.clone()),
                )
                .on_click(cx.listener(move |this, _, window, cx| this.close_chosen(ix, window, cx)))
        };
        Some(
            v_flex()
                .flex_none()
                .gap_2()
                .p_3()
                .rounded_lg()
                .bg(ui::raised())
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(t("Which pane do you want to close?")),
                )
                .child(note(t("The session stays open in the others.")))
                .child(
                    v_flex()
                        .id("office-close-copies")
                        .max_h(rems(11.))
                        .overflow_y_scroll()
                        .gap_1()
                        .children(copies.iter().enumerate().map(|(ix, copy)| row(ix, copy))),
                )
                .child(
                    h_flex().justify_end().child(
                        Button::new("office-close-cancel")
                            .debug_selector(|| "office-close-cancel".into())
                            .ghost()
                            .small()
                            .label(t("Cancel"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.closing = None;
                                cx.notify();
                            })),
                    ),
                ),
        )
    }

    fn team(&mut self, window: &mut Window) -> Option<Div> {
        let shown = self.shown.as_ref()?;
        let (people, working) = (shown.people.clone(), shown.working);
        let team = shown.detail.as_ref()?.team.clone();
        let mut count = t("{working} of {count} desks")
            .replace("{working}", &working.to_string())
            .replace("{count}", &DESKS.to_string());
        let waiting = team.len().saturating_sub(working);
        if waiting > 0 {
            count.push_str(" · ");
            count.push_str(&t("{count} waiting").replace("{count}", &waiting.to_string()));
        }
        let mut rows = v_flex()
            .id("office-team")
            .debug_selector(|| "office-team".into())
            .max_h(rems(11.))
            .overflow_y_scroll()
            .p_2()
            .gap_2()
            .rounded_lg()
            .bg(ui::well());
        if team.is_empty() {
            rows = rows.child(note(t(
                "No tasks underway. All five are in the office and take a desk when the agent hands out work.",
            )));
        }
        for Member {
            id,
            agent,
            queued,
            task,
        } in team
        {
            let task = if queued {
                t("Waiting for its turn").to_owned()
            } else {
                task
            };
            // Nobody has it while every seat is taken.
            let person = people.get(&id);
            let face = person.map(|(_, look)| self.portrait(*look, 36., window));
            let (title, about) = match person {
                Some((name, _)) if task.is_empty() => (name.clone(), agent),
                Some((name, _)) => (name.clone(), format!("{agent} · {task}")),
                None => (agent, task),
            };
            rows = rows.child(
                h_flex()
                    .flex_none()
                    .debug_selector(move || format!("office-member-{id}"))
                    .gap_2()
                    .children(face.map(|face| face.when(queued, |face| face.opacity(0.55))))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().text_sm().child(title))
                            .child(note(about).truncate()),
                    ),
            );
        }
        Some(
            v_flex()
                .flex_none()
                .gap_1p5()
                .child(
                    h_flex()
                        .justify_between()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(t("Team")),
                        )
                        .child(note(count)),
                )
                .child(rows),
        )
    }

    fn conversation(&self, id: EntityId, detail: &Detail, cx: &Context<Self>) -> impl IntoElement {
        let excerpt = &detail.conversation;
        v_flex()
            .id(("office-conversation", id))
            .flex_1()
            .min_h(rems(6.))
            .gap_3()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_scroll(cx.listener(|_, _, window, cx| {
                // Read where it ended up, after the list itself scrolls.
                cx.defer_in(window, |this, _, _| this.follow_end());
            }))
            .when(excerpt.messages.is_empty() && !detail.running, |log| {
                log.child(note(t("No messages yet.")))
            })
            .when(excerpt.earlier, |log| {
                log.child(note(t("Earlier messages are in its tab.")))
            })
            .children(excerpt.messages.iter().map(|m| message(id, m)))
            .when(detail.running && detail.question.is_none(), |log| {
                log.child(note(t("Working…")))
            })
    }

    fn question(
        &self,
        id: EntityId,
        question: &Question,
        draft: &Draft,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let button = |name: &'static str, ix: usize, reply: Reply| {
            let asked = question.clone();
            Button::new((name, ix))
                .small()
                .debug_selector(move || format!("{name}-{ix}"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.answer(id, asked.clone(), reply.clone(), window, cx)
                }))
        };
        let cancel = || {
            button("office-cancel", 0, Reply::Cancelled)
                .ghost()
                .label(t("Cancel"))
        };
        let body = match &question.form {
            None => h_flex()
                .gap_2()
                .justify_between()
                .child(note(t("Answer this one in its tab.")))
                .child(
                    Button::new("office-go-to-tab")
                        .debug_selector(|| "office-go-to-tab".into())
                        .small()
                        .label(t("Go to tab"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.deliver(id, |target, cx| target.reveal(cx), |_, _| {}, window, cx)
                        })),
                ),
            Some(DialogKind::Select { options }) => v_flex()
                .gap_1()
                .children(options.iter().enumerate().map(|(ix, option)| {
                    button("office-option", ix, Reply::Value(option.clone()))
                        .w_full()
                        .h_auto()
                        .py_1()
                        .accessibility_label(option.clone())
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .whitespace_normal()
                                .child(option.clone()),
                        )
                }))
                .child(h_flex().justify_end().child(cancel())),
            Some(DialogKind::Confirm { message }) => v_flex()
                .gap_2()
                .when(!message.is_empty(), |body| {
                    body.child(
                        div()
                            .text_sm()
                            .text_color(ui::muted())
                            .child(message.clone()),
                    )
                })
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            button("office-yes", 0, Reply::Confirmed(true))
                                .primary()
                                .label(t("Yes")),
                        )
                        .child(button("office-no", 0, Reply::Confirmed(false)).label(t("No")))
                        .child(cancel()),
                ),
            Some(DialogKind::Input { .. } | DialogKind::Editor { .. }) => {
                let asked = question.clone();
                v_flex()
                    .gap_2()
                    .children(
                        draft
                            .answer
                            .as_ref()
                            .map(|answer| field(&answer.text, t("Type your answer"))),
                    )
                    .child(
                        h_flex().justify_end().gap_2().child(cancel()).child(
                            Button::new("office-submit")
                                .primary()
                                .small()
                                .label(t("Submit"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.answer_written(id, asked.clone(), window, cx)
                                })),
                        ),
                    )
            }
        };
        v_flex()
            .id("office-question")
            .flex_none()
            .max_h(rems(18.))
            .overflow_y_scroll()
            .gap_2()
            .p_3()
            .rounded_lg()
            .bg(ui::raised())
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(
                if question.form.is_some() {
                    question.title.clone()
                } else {
                    first_line(&question.title, 200)
                },
            ))
            .child(body)
    }
}

fn message(id: EntityId, message: &Message) -> AnyElement {
    let Message {
        index,
        voice,
        text,
        images,
        cut,
    } = message;
    let body = match voice {
        Voice::You => div()
            .self_end()
            .max_w(relative(0.85))
            .px_3()
            .py_2()
            .rounded_xl()
            .bg(ui::raised())
            .text_sm()
            .child(text.clone())
            .when(*images > 0, |body| {
                body.child(note(format!("{} × {images}", t("Image"))))
            }),
        Voice::Agent => div().max_w(relative(0.95)).text_sm().child(
            TextView::markdown(
                SharedString::from(format!("office-text-{id}-{index}")),
                text.clone(),
            )
            .selectable(true)
            .style(ui::compact_prose_style())
            .list_style(ui::prose_list_style()),
        ),
        Voice::Notice => note(text.clone()),
        Voice::Error => note(text.clone()).text_color(ui::danger()),
    };
    v_flex()
        .flex_none()
        .min_w_0()
        .gap_1()
        .child(body)
        .when(*cut, |row| row.child(note(t("The rest is in its tab."))))
        .into_any_element()
}

impl Render for OfficePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::shared::diagnostics::render("OfficePanel");
        self.prepare(window, cx);
        if self.follow {
            self.scroll.scroll_to_bottom();
        }
        let (head, team) = (self.head(window, cx), self.team(window));
        let panel = v_flex()
            .size_full()
            .min_h_0()
            .p_4()
            .gap_3()
            .rounded_xl()
            .bg(ui::panel())
            .text_color(ui::fg())
            .children(head)
            .children(self.closing(cx))
            .children(team);
        let live = self.shown.as_ref().and_then(|shown| {
            let id = shown.target.as_ref()?.id();
            Some((id, shown.detail.as_ref()?, self.drafts.get(&id)?))
        });
        let Some((id, detail, draft)) = live else {
            return panel.child(note(t("Open this session's tab to start it.")));
        };
        panel
            .child(self.conversation(id, detail, cx))
            .children(
                detail
                    .question
                    .as_ref()
                    .map(|question| self.question(id, question, draft, cx)),
            )
            .children(
                draft
                    .failure
                    .map(|failure| note(failure_text(failure)).text_color(ui::danger())),
            )
            .child(if draft.conversation.is_none() {
                note(t("Changing conversation…"))
                    .flex_none()
                    .debug_selector(|| "office-changing".into())
            } else {
                h_flex()
                    .flex_none()
                    .items_end()
                    .gap_2()
                    .child(
                        field(&draft.message, t("Message"))
                            .debug_selector(|| "office-composer".into()),
                    )
                    .child(
                        Button::new("office-send")
                            .primary()
                            .label(t("Send"))
                            .on_click(
                                cx.listener(move |this, _, window, cx| this.send(id, window, cx)),
                            ),
                    )
            })
    }
}
