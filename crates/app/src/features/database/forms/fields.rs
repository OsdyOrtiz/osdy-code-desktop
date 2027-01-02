//! How the forms draw their fields. Each change goes to the form and writes
//! the script again.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::*;

use super::super::driver::Message;
use super::super::results::heading;
use super::runner::{Page, Runner};
use crate::shared::i18n::t;
use crate::shared::ui;

pub(super) fn line(text: impl Into<SharedString>, color: Hsla) -> Div {
    div().text_xs().text_color(color).child(text.into())
}

/// A line after its icon.
pub(super) fn said(icon: IconName, text: impl Into<SharedString>, tone: Hsla) -> Div {
    h_flex()
        .items_start()
        .gap_2()
        .child(
            Icon::new(icon)
                .xsmall()
                .flex_none()
                .mt_0p5()
                .text_color(tone),
        )
        .child(line(text, tone).flex_1().min_w_0())
}

/// The server's own words.
pub(super) fn words(message: &Message) -> Div {
    v_flex()
        .text_xs()
        .text_color(ui::muted())
        .children(heading(message))
        .child(message.text.clone())
}

/// A text field's state.
pub(super) fn text<F: Page>(
    value: impl Into<SharedString>,
    hint: &'static str,
    window: &mut Window,
    cx: &mut Context<Runner<F>>,
) -> Entity<InputState> {
    let value = value.into();
    let input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(hint)
            .default_value(value)
    });
    cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
        if matches!(event, InputEvent::Change) {
            this.changed(window, cx);
        }
    })
    .detach();
    input
}

/// What was typed, without the spaces around it.
pub(super) fn typed(input: &Entity<InputState>, cx: &App) -> String {
    input.read(cx).value().trim().to_owned()
}

/// Put `new` in a field that still has what was last suggested for it.
pub(super) fn suggest<F>(
    input: &Entity<InputState>,
    suggested: &mut String,
    new: String,
    window: &mut Window,
    cx: &mut Context<F>,
) {
    if *suggested != new && input.read(cx).value() == *suggested {
        input.update(cx, |input, cx| input.set_value(new.clone(), window, cx));
    }
    *suggested = new;
}

/// A password, typed twice.
pub(super) struct NewPassword {
    pub(super) first: Entity<InputState>,
    pub(super) again: Entity<InputState>,
}

impl NewPassword {
    pub(super) fn new<F: Page>(window: &mut Window, cx: &mut Context<Runner<F>>) -> Self {
        let mut masked = || {
            let input = text("", "", window, cx);
            input.update(cx, |input, cx| input.set_masked(true, window, cx));
            input
        };
        Self {
            first: masked(),
            again: masked(),
        }
    }

    /// Empty when nothing was typed, which a script refuses by itself.
    pub(super) fn typed(&self, cx: &App) -> Result<String, String> {
        let first = self.first.read(cx).value();
        if !first.is_empty() && first != self.again.read(cx).value() {
            return Err(t("The two passwords aren't the same.").into());
        }
        Ok(first.to_string())
    }

    pub(super) fn clear(&self, window: &mut Window, cx: &mut App) {
        for input in [&self.first, &self.again] {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    pub(super) fn render(&self, busy: bool) -> [Div; 2] {
        [
            field("Password", &self.first, busy),
            field("Password again", &self.again, busy),
        ]
    }
}

/// `label` is the English text, also what the tests find it by.
pub(super) fn field(label: &'static str, state: &Entity<InputState>, busy: bool) -> Div {
    labelled(
        t(label),
        ui::field()
            .debug_selector(move || label.into())
            .child(Input::new(state).appearance(false).small().disabled(busy)),
    )
}

pub(super) fn labelled(label: impl Into<SharedString>, control: impl IntoElement) -> Div {
    v_flex()
        .gap_1()
        .child(line(label, ui::muted()))
        .child(control)
}

pub(super) fn choice<F: Page>(
    id: &'static str,
    labels: &[&'static str],
    selected: Option<usize>,
    cx: &mut Context<Runner<F>>,
    set: impl Fn(&mut F, usize) + 'static,
) -> Div {
    let choose = cx.listener(move |this, at: &usize, window, cx| {
        set(&mut this.form, *at);
        this.changed(window, cx);
    });
    h_flex().child(ui::segmented(id, labels, selected, choose))
}

pub(super) fn check<F: Page>(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    cx: &mut Context<Runner<F>>,
    set: impl Fn(&mut F, bool) + 'static,
) -> Checkbox {
    Checkbox::new(id)
        .small()
        .checked(on)
        .label(label.into())
        .on_click(cx.listener(move |this, on: &bool, window, cx| {
            set(&mut this.form, *on);
            this.changed(window, cx);
        }))
}

/// A menu of `options`, showing the label of the chosen one or `empty`. The
/// tests find it by its id.
pub(super) fn pick<F: Page, T: Clone + PartialEq + 'static>(
    id: ElementId,
    empty: &'static str,
    chosen: Option<&T>,
    options: Vec<(T, SharedString)>,
    cx: &mut Context<Runner<F>>,
    set: impl Fn(&mut Runner<F>, T, &mut Window, &mut Context<Runner<F>>) + Clone + 'static,
) -> Div {
    let label = options
        .iter()
        .find(|(option, _)| Some(option) == chosen)
        .map_or_else(|| empty.into(), |(_, label)| label.clone());
    let (chosen, runner) = (chosen.cloned(), cx.weak_entity());
    let selector = id.to_string();
    let button = Button::new(id)
        .outline()
        .small()
        .label(label)
        .dropdown_caret(true)
        .dropdown_menu(move |menu, window, _| {
            let height = rems(280. / 16.).to_pixels(window.rem_size());
            let menu = menu.scrollable(true).max_h(height);
            options.iter().fold(menu, |menu, (option, label)| {
                let (runner, option, set) = (runner.clone(), option.clone(), set.clone());
                menu.item(
                    PopupMenuItem::new(label.clone())
                        .checked(chosen.as_ref() == Some(&option))
                        .on_click(move |_, window, cx| {
                            let _ = runner.update(cx, |this, cx| {
                                set(this, option.clone(), window, cx);
                                this.changed(window, cx);
                            });
                        }),
                )
            })
        });
    h_flex().debug_selector(move || selector).child(button)
}

/// Names as a menu's options, after `none` for an empty one.
pub(super) fn options(none: Option<&'static str>, names: &[String]) -> Vec<(String, SharedString)> {
    let none = none.map(|label| (String::new(), label.into()));
    let names = names.iter().map(|name| (name.clone(), name.into()));
    none.into_iter().chain(names).collect()
}

/// Roles to check: the ones someone is in, and the ones they will be in.
#[derive(Default)]
pub(super) struct Roles {
    pub(super) all: Vec<String>,
    /// `None` until the server says.
    current: Option<Vec<String>>,
    pub(super) chosen: Vec<String>,
}

impl Roles {
    /// They changed: until read again, nothing can be told from them.
    pub(super) fn forget_current(&mut self) {
        self.current = None;
    }

    pub(super) fn set_current(&mut self, current: Vec<String>) {
        self.chosen.clone_from(&current);
        self.current = Some(current);
    }

    pub(super) fn toggle(&mut self, role: &str, on: bool) {
        self.chosen.retain(|chosen| chosen != role);
        if on {
            self.chosen.push(role.to_owned());
        }
    }

    /// The roles to add and to remove.
    pub(super) fn changes(&self) -> Result<(Vec<String>, Vec<String>), String> {
        let Some(current) = &self.current else {
            return Err(t("Reading the current roles…").into());
        };
        let without = |from: &[String], these: &[String]| -> Vec<String> {
            let from = from.iter().filter(|role| !these.contains(role));
            from.cloned().collect()
        };
        let changes = (
            without(&self.chosen, current),
            without(current, &self.chosen),
        );
        if changes.0.is_empty() && changes.1.is_empty() {
            return Err(t("Check or uncheck a role to change it.").into());
        }
        Ok(changes)
    }

    pub(super) fn render<F: Page>(
        &self,
        cx: &mut Context<Runner<F>>,
        of: fn(&mut F) -> &mut Roles,
    ) -> Div {
        h_flex()
            .flex_wrap()
            .gap_x_4()
            .gap_y_2()
            .children(self.all.iter().enumerate().map(|(at, role)| {
                let name = role.clone();
                let on = self.chosen.contains(role);
                div()
                    .debug_selector(move || format!("role-{at}"))
                    .child(check(
                        ("database-form-role", at),
                        role,
                        on,
                        cx,
                        move |form, on| {
                            of(form).toggle(&name, on);
                        },
                    ))
            }))
    }
}
