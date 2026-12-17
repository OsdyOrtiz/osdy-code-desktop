//! Desktop-held messages sit outside the conversation, just above the composer.

use crate::shared::{i18n::t, ui};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::SessionView;

impl SessionView {
    pub(super) fn render_held_queue(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.held.is_empty() && self.held_edit.is_none() {
            return None;
        }
        let paused = self.held.is_paused();
        let rows = self.held.iter().map(|entry| {
            let id = entry.id;
            let text = entry.text.clone();
            let preview = gentle_core::text::first_line(&text, 120);
            let attachments = entry.attachments.images.len() + entry.attachments.files.len();
            h_flex()
                .id(("held-message", id))
                .min_w_0()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .id("held-text")
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(ui::fg())
                        .child(preview)
                        .tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx)),
                )
                .when(attachments > 0, |row| {
                    row.child(
                        t("Attachments: {count}").replace("{count}", &attachments.to_string()),
                    )
                })
                .child(
                    Button::new(("edit-held", id))
                        .ghost()
                        .xsmall()
                        .label(t("Edit"))
                        .disabled(self.held_edit.is_some())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.begin_held_edit(id, window, cx);
                        })),
                )
                .child(
                    Button::new(("remove-held", id))
                        .ghost()
                        .xsmall()
                        .label(t("Remove"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(removed) = this.held.remove(id) {
                                for image in removed.attachments.images {
                                    image.image.remove_asset(cx);
                                }
                                cx.notify();
                            }
                        })),
                )
        });
        let resume_ready = !self.busy() && self.backend.is_ready() && !self.backend.restart_pending;
        let heading = if paused {
            t("Queue paused · not sent")
        } else {
            t("Held on desktop · not sent")
        };
        Some(
            v_flex()
                .debug_selector(|| "held-queue".into())
                .min_w_0()
                .gap_1()
                .rounded_md()
                .bg(ui::well())
                .px_2()
                .py_1()
                .text_sm()
                .text_color(ui::muted())
                .when(!self.held.is_empty(), |panel| {
                    panel
                        .child(
                            h_flex()
                                .justify_between()
                                .items_center()
                                .child(heading)
                                .when(paused, |row| {
                                    row.child(
                                        Button::new("resume-held")
                                            .ghost()
                                            .xsmall()
                                            .label(t("Resume queue"))
                                            .disabled(!resume_ready)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if !this.busy()
                                                    && this.backend.is_ready()
                                                    && !this.backend.restart_pending
                                                    && let Some(entry) = this.held.resume()
                                                {
                                                    this.dispatch_held(entry, cx);
                                                    this.sync_view(cx);
                                                    cx.notify();
                                                }
                                            })),
                                    )
                                }),
                        )
                        .child(
                            v_flex()
                                .id("held-messages")
                                .max_h(rems(8.))
                                .overflow_y_scroll()
                                .children(rows),
                        )
                })
                .children(self.render_held_editor(cx)),
        )
    }

    fn begin_held_edit(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.held_edit.is_some() {
            return;
        }
        let Some(entry) = self.held.iter().find(|entry| entry.id == id) else {
            return;
        };
        let text = entry.text.clone();
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .default_value(text)
                .auto_grow(1, 4)
        });
        input.update(cx, |state, cx| state.focus(window, cx));
        self.held_edit = Some((id, input));
        cx.notify();
    }

    fn render_held_editor(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (id, input) = self.held_edit.as_ref()?;
        let still_held = self.held.iter().any(|entry| entry.id == *id);
        let label = if still_held {
            t("Edit queued message")
        } else {
            t("This message left the queue. Your edit was not sent.")
        };
        Some(
            v_flex()
                .gap_1()
                .child(label)
                .child(Textarea::new(input).aria_label(label))
                .child(
                    h_flex()
                        .justify_end()
                        .gap_1()
                        .child(
                            Button::new("cancel-held-edit")
                                .ghost()
                                .xsmall()
                                .label(if still_held { t("Cancel") } else { t("Close") })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.held_edit = None;
                                    this.focus_composer(window, cx);
                                    cx.notify();
                                })),
                        )
                        .when(still_held, |row| {
                            row.child(
                                Button::new("save-held-edit")
                                    .primary()
                                    .xsmall()
                                    .label(t("Save edit"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let Some((id, input)) = &this.held_edit else {
                                            return;
                                        };
                                        let text = input.read(cx).value().trim().to_string();
                                        if text.is_empty()
                                            && this.held.iter().any(|entry| {
                                                entry.id == *id
                                                    && entry.attachments.images.is_empty()
                                                    && entry.attachments.files.is_empty()
                                            })
                                        {
                                            this.warn(
                                                t("Enter a message or remove it from the queue.")
                                                    .into(),
                                                window,
                                                cx,
                                            );
                                        } else if this.held.edit(*id, text) {
                                            this.held_edit = None;
                                            this.focus_composer(window, cx);
                                            cx.notify();
                                        }
                                    })),
                            )
                        }),
                ),
        )
    }
}
