//! How a connection's environment looks: its word, always with its color and
//! its icon, and the edge of the editors that run on it.

use gentle_core::sql::connection::{Connection, Environment, Tone};
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::*;

use crate::shared::i18n::t;
use crate::shared::ui;

pub(super) fn word(environment: Environment) -> &'static str {
    t(match environment {
        Environment::Production => "Production",
        Environment::Testing => "Testing",
        Environment::Development => "Development",
    })
}

/// `None` is without a color.
pub(super) fn tone(tone: Tone) -> Option<Hsla> {
    match tone {
        Tone::Green => Some(ui::success()),
        Tone::Teal => Some(ui::teal()),
        Tone::Blue => Some(ui::info()),
        Tone::Purple => Some(ui::purple()),
        Tone::None => None,
    }
}

/// What a connection tints.
pub(super) fn color(connection: &Connection) -> Option<Hsla> {
    match connection.environment()? {
        Environment::Production => Some(ui::danger()),
        _ => tone(connection.tone()),
    }
}

/// `place` names it in the tests.
pub(super) fn chip(connection: &Connection, place: &'static str) -> Option<Div> {
    let environment = connection.environment()?;
    let color = color(connection).unwrap_or_else(ui::muted);
    let surface = ui::wash(color);
    let ink = ui::ink_on(color, surface);
    let icon = match environment {
        Environment::Production => Icon::new(IconName::TriangleAlert)
            .size(rems(11. / 16.))
            .into_any_element(),
        _ => div()
            .size(rems(6. / 16.))
            .rounded_full()
            .bg(ink)
            .into_any_element(),
    };
    let word = word(environment);
    Some(
        ui::chip(word, ink)
            .debug_selector(move || format!("{place}: {word}"))
            .flex_none()
            .flex()
            // The chip has its word already: this puts the icon before it.
            .flex_row_reverse()
            .items_center()
            .gap_1()
            .whitespace_nowrap()
            .font_weight(FontWeight::MEDIUM)
            .bg(surface)
            .child(icon),
    )
}

/// Around an editor: thicker on production, and none without an environment.
pub(super) fn edge(connection: &Connection) -> Option<(Pixels, Hsla)> {
    Some(match connection.environment()? {
        Environment::Production => (px(2.), ui::danger().opacity(0.82)),
        _ => (
            px(1.),
            color(connection).map_or_else(ui::border, |color| color.opacity(0.7)),
        ),
    })
}

pub(super) fn edged(editor: Div, connection: Option<&Connection>) -> Div {
    match connection.and_then(edge) {
        Some((width, color)) => editor.border(width).border_color(color),
        None => editor,
    }
}

#[cfg(test)]
mod tests {
    use gentle_core::sql::connection::{Environment, Tone};
    use gpui_kit::px;

    use super::{color, edge};
    use crate::features::database::tests::connection;
    use crate::shared::ui;

    #[test]
    fn production_is_red_with_a_thicker_edge_and_the_others_have_their_color() {
        let of = |environment: Option<Environment>, tone: Tone| {
            let mut connection = connection(false);
            connection.mark(environment, tone);
            (
                color(&connection),
                edge(&connection).map(|(width, _)| width),
            )
        };
        let (testing, development) = (Environment::Testing, Environment::Development);
        for (environment, tone, expected) in [
            (
                Some(Environment::Production),
                Tone::Green,
                (Some(ui::danger()), Some(px(2.))),
            ),
            (
                Some(testing),
                testing.tone(),
                (Some(ui::success()), Some(px(1.))),
            ),
            (
                Some(development),
                development.tone(),
                (Some(ui::info()), Some(px(1.))),
            ),
            (Some(testing), Tone::Teal, (Some(ui::teal()), Some(px(1.)))),
            (Some(testing), Tone::None, (None, Some(px(1.)))),
            (None, Tone::Green, (None, None)),
        ] {
            assert_eq!(of(environment, tone), expected, "{environment:?} {tone:?}");
        }
    }
}
