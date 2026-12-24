//! The seasonal greeting inside What's new: the raccoon delivers a sealed
//! letter at Christmas and a wish star at New Year. Sound plays only when the
//! person opens it. The words are Spanish brand text, like the welcome finale.

use std::time::Duration;

use gentle_core::whats_new::Holiday;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::features::alerts;
use crate::shared::{i18n::t, ui};

use super::{Close, WhatsNewView};

mod scene;

struct Greeting {
    screen: &'static str,
    caption: &'static str,
    hint: &'static str,
    title: &'static str,
    letter: [&'static str; 3],
    farewell: &'static str,
    /// The original tune in `alerts::tones`.
    tone: &'static str,
    /// The letter waits for the star to climb and burst.
    letter_after: Duration,
}

const CHRISTMAS: Greeting = Greeting {
    screen: "Correo de Navidad",
    caption: "Tienes un correo:",
    hint: "Haz clic en el sobre para abrirlo",
    title: "Feliz Navidad",
    letter: [
        "Que esta noche te encuentre cerca de quienes más quieres, con la mesa llena y el corazón tranquilo.",
        "Gracias por compartir tus ideas, tus desvelos y hasta tus errores de compilación con este mapache. Hoy el código puede esperar: abraza fuerte, ríe mucho y descansa, que te lo has ganado.",
        "Que nunca te falten la paz, la salud ni las ganas de crear algo bonito.",
    ],
    farewell: "Con cariño, Osdy Code",
    tone: "builtin:christmas",
    letter_after: Duration::from_millis(120),
};

const NEW_YEAR: Greeting = Greeting {
    screen: "Deseo de Año Nuevo",
    caption: "Tienes un deseo:",
    hint: "Haz clic en la estrella para soltarla",
    title: "Feliz Año Nuevo",
    letter: [
        "Tu deseo ya va camino al cielo. Mientras llega, guarda lo bueno, perdona lo que no salió y suelta lo que pesa.",
        "Empieza una página en blanco. Que traiga salud, gente que te quiera bien, proyectos que te ilusionen y el valor de intentarlo una vez más.",
        "Este mapache estará aquí para escribirla contigo.",
    ],
    farewell: "Por todo lo que viene, Osdy Code",
    tone: "builtin:new-year",
    letter_after: Duration::from_millis(1100),
};

fn greeting(kind: Holiday) -> &'static Greeting {
    match kind {
        Holiday::Christmas => &CHRISTMAS,
        Holiday::NewYear => &NEW_YEAR,
    }
}

impl WhatsNewView {
    pub(super) fn render_holiday(
        &mut self,
        kind: Holiday,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let words = greeting(kind);
        let opened = self.opened;
        let content = if opened {
            letter(kind, words).into_any_element()
        } else {
            delivery(kind, words, cx).into_any_element()
        };
        let body = div()
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .children(match kind {
                Holiday::Christmas => Some(scene::snow().into_any_element()),
                Holiday::NewYear => opened.then(|| scene::fireworks().into_any_element()),
            })
            .child(
                div()
                    .id(if opened {
                        "holiday-letter-scroll"
                    } else {
                        "holiday-scroll"
                    })
                    .size_full()
                    .overflow_y_scroll()
                    .child(
                        v_flex()
                            .w_full()
                            .min_h_full()
                            .items_center()
                            .justify_center()
                            .p_6()
                            .child(content),
                    ),
            )
            // Over the letter; it only paints, so clicks and scrolling pass through.
            .when(opened, |el| el.child(scene::celebration(kind)));
        let (veil, panel) = ui::screen(Some(860.));
        veil.occlude().child(ui::pop_in(
            "holiday-screen",
            panel
                .w_full()
                .max_w(rems(860. / 16.))
                .h(rems(660. / 16.))
                .track_focus(&self.focus)
                .debug_selector(|| "holiday-screen".into())
                .child(
                    ui::screen_header()
                        .flex_none()
                        .child(
                            Icon::new(IconName::Sparkles)
                                .small()
                                .text_color(ui::muted()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .text_base()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ui::fg())
                                .child(words.screen),
                        )
                        .child(
                            Button::new("holiday-close")
                                .xsmall()
                                .ghost()
                                .icon(Icon::new(IconName::X))
                                .tooltip(t("Close"))
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(Close))),
                        ),
                )
                .child(body)
                .child(
                    h_flex()
                        .flex_none()
                        .px_4()
                        .py_3()
                        .gap_2()
                        .border_t_1()
                        .border_color(ui::border())
                        .when(opened, |el| {
                            el.child(
                                div().debug_selector(|| "holiday-replay".into()).child(
                                    Button::new("holiday-replay")
                                        .small()
                                        .ghost()
                                        .icon(Icon::new(IconName::RefreshCw))
                                        .label("Reproducir de nuevo")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.opened = false;
                                            cx.notify();
                                        })),
                                ),
                            )
                        })
                        .child(div().flex_1())
                        .child(
                            div().debug_selector(|| "holiday-notes".into()).child(
                                Button::new("holiday-notes")
                                    .small()
                                    .primary()
                                    .label("Ver novedades")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.holiday = None;
                                        cx.notify();
                                    })),
                            ),
                        ),
                ),
        ))
    }
}

/// The raccoon holding the closed gift; clicking anywhere on it opens it.
fn delivery(
    kind: Holiday,
    words: &'static Greeting,
    cx: &mut Context<WhatsNewView>,
) -> impl IntoElement {
    v_flex()
        .id("holiday-open")
        .debug_selector(|| "holiday-open".into())
        .items_center()
        .gap_2()
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.opened = true;
            alerts::play_pet_tone(words.tone, cx);
            cx.notify();
        }))
        .child(ui::appear_after(
            "holiday-caption",
            Duration::from_millis(850),
            14.,
            div()
                .text_size(rems(34. / 16.))
                .line_height(relative(1.2))
                .font_weight(FontWeight::EXTRA_BOLD)
                .text_color(ui::fg())
                .child(words.caption),
        ))
        .child(scene::raccoon(kind))
        .child(ui::appear_after(
            "holiday-hint",
            Duration::from_millis(1300),
            8.,
            div().text_sm().text_color(ui::muted()).child(words.hint),
        ))
}

fn letter(kind: Holiday, words: &'static Greeting) -> impl IntoElement {
    let tone = match kind {
        Holiday::Christmas => ui::danger(),
        Holiday::NewYear => ui::warning(),
    };
    ui::appear_after(
        "holiday-letter",
        words.letter_after,
        56.,
        v_flex()
            .debug_selector(|| "holiday-letter".into())
            .w_full()
            .max_w(rems(620. / 16.))
            .px_10()
            .py_8()
            .gap_4()
            .rounded_xl()
            .bg(ui::popover_bg())
            .border_1()
            .border_color(ui::border_strong())
            .shadow_2xl()
            .text_color(ui::fg())
            .child(scene::ribbon(kind))
            .child(
                div()
                    .w_full()
                    .text_center()
                    .text_size(rems(46. / 16.))
                    .line_height(relative(1.2))
                    .font_weight(FontWeight::EXTRA_BOLD)
                    .text_color(tone)
                    .child(words.title),
            )
            .children(words.letter.map(|paragraph| {
                div()
                    .w_full()
                    .text_size(rems(17. / 16.))
                    .line_height(relative(1.6))
                    .child(paragraph)
            }))
            .child(
                h_flex()
                    .w_full()
                    .justify_end()
                    .items_center()
                    .gap_3()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(words.farewell)
                    .child(scene::heart()),
            )
            .child(scene::ribbon(kind)),
    )
}

#[cfg(test)]
mod tests {
    use gentle_core::whats_new::Holiday;
    use gpui_kit::{AppContext as _, Modifiers, TestAppContext, VisualTestContext, WindowOptions};

    use super::super::{State, WhatsNewView, inject};
    use crate::features::alerts::TestPetTones;

    #[gpui::test]
    fn only_a_click_opens_the_letter_and_plays_its_tune(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::shared::themes::init(cx);
            cx.set_reduce_motion(true);
            cx.set_global(TestPetTones::default());
        });
        for (kind, tone) in [
            (Holiday::Christmas, "builtin:christmas"),
            (Holiday::NewYear, "builtin:new-year"),
        ] {
            let handle = cx.update(|cx| {
                cx.global_mut::<TestPetTones>().0.clear();
                inject(Default::default(), "2.4.0", None, || Ok(Vec::new()), cx);
                // Nothing to remember, nothing written.
                cx.global_mut::<State>().path = None;
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    let view = cx.new(|cx| {
                        let mut view = WhatsNewView::new(window, cx);
                        view.holiday = Some(kind);
                        view
                    });
                    cx.new(|cx| gpui_kit::base::Root::new(view, window, cx))
                })
                .unwrap()
                .0
            });
            let mut cx = VisualTestContext::from_window(handle, cx);
            let click = |selector: &'static str, cx: &mut VisualTestContext| {
                let at = cx.debug_bounds(selector).expect(selector).center();
                cx.simulate_click(at, Modifiers::none());
                cx.run_until_parked();
            };
            let played = |cx: &mut VisualTestContext| {
                cx.update(|_, cx| cx.global::<TestPetTones>().0.clone())
            };
            cx.run_until_parked();
            assert!(cx.debug_bounds("holiday-letter").is_none());
            assert!(played(&mut cx).is_empty(), "silent on arrival");
            click("holiday-open", &mut cx);
            assert!(cx.debug_bounds("holiday-letter").is_some());
            assert_eq!(played(&mut cx), [tone]);
            click("holiday-replay", &mut cx);
            assert!(cx.debug_bounds("holiday-letter").is_none());
            assert_eq!(played(&mut cx), [tone], "replay waits for the click");
            click("holiday-open", &mut cx);
            assert_eq!(played(&mut cx), [tone, tone]);
            click("holiday-notes", &mut cx);
            assert!(cx.debug_bounds("whats-new-screen").is_some());
        }
    }
}
