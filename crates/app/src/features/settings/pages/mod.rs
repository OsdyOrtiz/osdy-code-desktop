//! Page composition for Configuration.
//!
//! Navigation selects a category; each page owns its content composition.
//! Interactive state, subscriptions and persistence continue to be handled by
//! the existing feature modules until their ownership can be migrated safely.

mod about;
mod agents;
mod appearance;
mod devices;
mod extensions;
mod general;
mod integrations;
mod models;
mod notifications;
mod osdy_pal;
pub(super) mod remote;
mod updates;

use super::{SettingsView, navigation::SettingsPage};
use crate::shared::i18n::t;
use crate::shared::ui;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::h_flex;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::*;

impl SettingsView {
    pub(super) fn render_page(
        &mut self,
        page: SettingsPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sections = match (page, self.snapshot.as_ref()) {
            // The studio uses the workspace companion and app settings, not
            // the asynchronously loaded Gentle Shell snapshot.
            (SettingsPage::OsdyPal, _) => osdy_pal::render(self, window, cx),
            // The bridge is the app's own, not Gentle Shell's.
            (SettingsPage::RemoteAccess, _) => {
                remote::render(self.apk_qr.clone(), &self.remote_relay, cx)
            }
            (_, None) => {
                return h_flex()
                    .p_6()
                    .gap_2()
                    .justify_center()
                    .text_sm()
                    .text_color(ui::muted())
                    .child(Spinner::new().small().color(ui::accent()))
                    .child(t("Reading your Gentle Shell configuration…"))
                    .into_any_element();
            }
            (SettingsPage::General, Some(snapshot)) => general::render(self, snapshot, cx),
            (SettingsPage::Appearance, Some(snapshot)) => appearance::render(self, snapshot, cx),
            (SettingsPage::Agents, Some(snapshot)) => agents::render(self, snapshot, cx),
            (SettingsPage::Models, Some(snapshot)) => models::render(self, snapshot, cx),
            (SettingsPage::Devices, Some(_)) => devices::render(self, cx),
            (SettingsPage::Integrations, Some(snapshot)) => {
                integrations::render(self, snapshot, cx)
            }
            (SettingsPage::Notifications, Some(_)) => notifications::render(self, cx),
            (SettingsPage::Updates, Some(snapshot)) => updates::render(self, snapshot, cx),
            (SettingsPage::Extensions, Some(snapshot)) => extensions::render(self, snapshot, cx),
            (SettingsPage::About, Some(_)) => about::render(),
        };
        ui::appear("settings-content", sections.p_4()).into_any_element()
    }
}
