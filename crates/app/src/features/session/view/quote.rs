//! Quote a selection from an answer: a drag-select that starts in one of
//! the agent's answers offers a floating Quote button where the mouse let
//! go, and the button puts the selection in the composer as a quote chip
//! (see `SessionView::quote_selection`).

use crate::shared::i18n::t;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::*;

use super::SessionView;

/// The selection a Quote button offers, kept from the release: pressing the
/// button clears the window's selection before its click lands.
pub(in crate::features::session) struct QuoteOffer {
    text: String,
    at: Point<Pixels>,
}

/// Where a quote stands: a press in an answer that may become a selection,
/// then the offer it made.
#[derive(Default)]
pub(in crate::features::session) struct Quoting {
    pressed: bool,
    offer: Option<QuoteOffer>,
}

impl SessionView {
    /// A left press in an answer: a selection may start here, and a
    /// standing offer goes.
    pub(super) fn answer_press(&mut self, cx: &mut Context<Self>) {
        self.quoting.pressed = true;
        self.dismiss_quote(cx);
    }

    /// A left release in the conversation after a press in an answer: offer
    /// to quote what is selected, if anything. The window's selection layer
    /// ends the drag after this handler, so the selection is read once the
    /// event is done.
    pub(super) fn answer_release(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !std::mem::take(&mut self.quoting.pressed) {
            return;
        }
        cx.defer_in(window, move |this, window, cx| {
            let text = gpui_kit::base::TextSelection::selected_text(window, cx);
            if !text.trim().is_empty() {
                this.quoting.offer = Some(QuoteOffer { text, at });
                cx.notify();
            }
        });
    }

    /// Hide the Quote button (a press elsewhere, a scroll, Esc).
    pub(in crate::features::session) fn dismiss_quote(&mut self, cx: &mut Context<Self>) {
        if self.quoting.offer.take().is_some() {
            cx.notify();
        }
    }

    /// The Quote button, beside where the selection ended.
    pub(super) fn render_quote_offer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let offer = self.quoting.offer.as_ref()?;
        Some(
            deferred(
                anchored()
                    .position(offer.at + point(px(6.), px(6.)))
                    .snap_to_window_with_margin(px(8.))
                    .child(
                        div()
                            .debug_selector(|| "quote-selection".into())
                            .occlude()
                            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.dismiss_quote(cx)))
                            .child(
                                Button::new("quote-selection")
                                    .small()
                                    .primary()
                                    .icon(Icon::new(IconName::MessageSquare))
                                    .label(t("Quote"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if let Some(offer) = this.quoting.offer.take() {
                                            this.quote_selection(&offer.text, window, cx);
                                        }
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .with_priority(1)
            .into_any_element(),
        )
    }
}
