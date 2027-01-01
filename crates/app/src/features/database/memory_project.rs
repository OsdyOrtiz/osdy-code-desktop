//! The connection form's "Also use the memory of the project…": one of the
//! projects in Engram, whose memories the assistant may then read there. None
//! unless the person chooses it.

use gentle_core::sql::connection::Connection;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::*;

use super::connections::line;
use super::view::DatabaseView;
use crate::features::memory::client::Engram;
use crate::features::memory::notes;
use crate::shared::i18n::t;
use crate::shared::ui;

pub(super) struct MemoryProject {
    pub(super) chosen: Option<String>,
    /// The ones in Engram, or why they can't be read; `None` until they are.
    known: Option<Result<Vec<String>, &'static str>>,
    _read: Task<()>,
}

impl MemoryProject {
    pub(super) fn new(of: Option<&Connection>, cx: &mut Context<DatabaseView>) -> Self {
        let engram = Engram::of(cx);
        let read = cx.background_spawn(async move { notes::projects(&engram) });
        Self {
            chosen: of.and_then(|of| of.memory_project().map(Into::into)),
            known: None,
            // Of this form: it goes with it.
            _read: cx.spawn(async move |this, cx| {
                let known = read.await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(form) = &mut this.connections.form {
                        form.memory.known = Some(known);
                        cx.notify();
                    }
                });
            }),
        }
    }

    /// What there is to say of the choice, and whether it is a problem.
    fn note(&self) -> (String, bool) {
        match (&self.known, &self.chosen) {
            (Some(Err(why)), _) => (
                t("The projects can't be read: {why}").replace("{why}", t(why)),
                true,
            ),
            (Some(Ok(known)), Some(chosen)) if !known.contains(chosen) => (
                t("“{project}” isn't in Engram any more, so the assistant finds nothing there.")
                    .replace("{project}", chosen),
                true,
            ),
            _ => (
                t("The assistant can read that project's memories while it is on this connection, and what it reads goes to your model's provider. It never writes in it.").into(),
                false,
            ),
        }
    }

    pub(super) fn render(&self, view: &WeakEntity<DatabaseView>) -> Div {
        let (note, wrong) = self.note();
        let color = if wrong { ui::warning() } else { ui::muted() };
        let (view, chosen) = (view.clone(), self.chosen.clone());
        // One that is gone stays there until another is chosen.
        let mut names = match &self.known {
            Some(Ok(known)) => known.clone(),
            _ => Vec::new(),
        };
        if let Some(chosen) = chosen.as_ref().filter(|chosen| !names.contains(chosen)) {
            names.insert(0, chosen.clone());
        }
        let label = chosen.clone().unwrap_or_else(|| t("None").into());
        let choice = Button::new("database-form-memory")
            .outline()
            .small()
            .label(label)
            .dropdown_caret(true)
            .dropdown_menu(move |menu, window, _| {
                let height = rems(280. / 16.).to_pixels(window.rem_size());
                let menu = menu.scrollable(true).max_h(height);
                let options = std::iter::once(None).chain(names.iter().cloned().map(Some));
                options.fold(menu, |menu, option| {
                    let (view, chosen) = (view.clone(), chosen.clone());
                    let label = option.clone().unwrap_or_else(|| t("None").into());
                    menu.item(
                        PopupMenuItem::new(label)
                            .checked(chosen == option)
                            .on_click(move |_, _, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    if let Some(form) = &mut this.connections.form {
                                        form.memory.chosen.clone_from(&option);
                                    }
                                    cx.notify();
                                });
                            }),
                    )
                })
            });
        v_flex()
            .gap_1()
            .child(line(t("Also use the memory of the project…"), ui::muted()))
            .child(
                h_flex()
                    .debug_selector(|| "database-form-memory".into())
                    .child(choice),
            )
            .child(line(note, color))
    }

    #[cfg(test)]
    pub(super) fn known_for_test(&self) -> Option<&Result<Vec<String>, &'static str>> {
        self.known.as_ref()
    }

    #[cfg(test)]
    pub(super) fn note_for_test(&self) -> String {
        self.note().0
    }
}
