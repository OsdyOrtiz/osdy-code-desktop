//! The composer's session profile chip: which routing profile this session
//! uses ("default" when none is bound) and a list to switch it, clear it or
//! open the Profiles screen. Gentle Shell applies the profile where it
//! offers `apply_profile`; an older Shell gets the Profiles screen's
//! fallback (the orchestrator's model). Its confirmations stay in the
//! Profiles screen, which owns that dialog.

use gentle_core::commands::Screen;
use gentle_core::profiles::{ProfilesFile, parse_model_ref, parse_profiles};
use gentle_core::transcript::NoticeLevel;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pi_rpc::desktop_rpc::{
    ApplyProfileOutcome, ClearBindingStatus, ConfigStatus, ConfigStore, ProfileApplyMode,
    ProfileNote, ProfileNoteLevel,
};

use crate::features::profiles::{ConfigOutcome, ConfigSupport, ConfigTicket, ProfileApply};
use crate::features::session::{SessionEvent, SessionView};
use crate::shared::i18n::t;
use crate::shared::ui;

/// The saved profiles the picker lists, and its requests in flight.
#[derive(Default)]
pub(in crate::features::session) struct ProfileList {
    names: Vec<String>,
    /// The saved routing, for a Shell without `apply_profile`: the app
    /// switches the orchestrator to the profile's model itself.
    file: Option<ProfilesFile>,
    loading: bool,
    error: Option<String>,
    read: Option<ConfigTicket>,
    apply: Option<(ConfigTicket, String)>,
    clear: Option<ConfigTicket>,
}

impl ProfileList {
    fn adopt(&mut self, file: ProfilesFile) {
        self.names = file.names().map(str::to_string).collect();
        self.file = Some(file);
        self.error = None;
    }

    fn forget(&mut self) {
        self.names.clear();
        self.file = None;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Row {
    /// No session profile: the routing the session started with.
    Default,
    Profile(String),
    /// Open the Profiles screen.
    Manage,
}

fn rows(names: &[String]) -> Vec<Row> {
    std::iter::once(Row::Default)
        .chain(names.iter().cloned().map(Row::Profile))
        .chain(std::iter::once(Row::Manage))
        .collect()
}

/// The row of the bound profile, or "default" when none is (or it is no
/// longer saved).
fn current_row(names: &[String], bound: Option<&str>) -> usize {
    bound
        .and_then(|bound| names.iter().position(|name| name == bound))
        .map_or(0, |index| index + 1)
}

fn notes_text(notes: &[ProfileNote]) -> String {
    notes
        .iter()
        .map(|note| note.text.trim())
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

impl SessionView {
    #[cfg(test)]
    pub(in crate::features::session) fn profile_picker_state_for_test(
        &self,
    ) -> (bool, bool, bool, Option<&str>) {
        let list = &self.profiles;
        (
            self.live.profile_picker,
            list.loading,
            list.read.is_some(),
            list.error.as_deref(),
        )
    }

    /// Open the picker (the chip, or the palette's Change session profile).
    pub(crate) fn open_profile_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_profile_picker(true, window, cx);
    }

    pub(in crate::features::session) fn set_profile_picker(
        &mut self,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.live.profile_picker == open {
            return;
        }
        self.live.profile_picker = open;
        if open {
            self.load_profiles(cx);
            self.live.profile_cursor = current_row(&self.profiles.names, self.session_profile());
            self.profile_picker_focus.focus(window, cx);
        } else if self.profile_picker_focus.contains_focused(window, cx) {
            self.focus_composer(window, cx);
        }
        cx.notify();
    }

    /// Read the saved profiles again on every open: Profiles or the
    /// terminal may have changed them since.
    fn load_profiles(&mut self, cx: &mut Context<Self>) {
        if self.profiles.read.is_some() || self.profiles.loading {
            return;
        }
        self.profiles.error = None;
        match self.config_support() {
            ConfigSupport::Rpc => match self.config_get(ConfigStore::Profiles, cx) {
                Ok(ticket) => {
                    self.profiles.read = Some(ticket);
                    self.profiles.loading = true;
                }
                Err(failure) => self.profiles.error = Some(failure.localized()),
            },
            ConfigSupport::Legacy => {
                self.profiles.loading = true;
                cx.spawn(async move |this, cx| {
                    let text = cx
                        .background_executor()
                        .spawn(async move {
                            let path = pi_rpc::resolve_homes().config.join("profiles.json");
                            std::fs::read_to_string(path)
                        })
                        .await;
                    let _ = this.update(cx, |this, cx| this.profiles_file_read(text, cx));
                })
                .detach();
            }
            ConfigSupport::NotReady => {
                self.profiles.error = Some(t("Gentle Shell is still starting.").into())
            }
            ConfigSupport::Unavailable => {
                self.profiles.error =
                    Some(t("This tab cannot reach Gentle Shell's profiles.").into())
            }
        }
    }

    fn profiles_file_read(&mut self, text: std::io::Result<String>, cx: &mut Context<Self>) {
        let list = &mut self.profiles;
        list.loading = false;
        match text {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => list.forget(),
            Err(e) => list.error = Some(e.to_string()),
            Ok(text) => match parse_profiles(&text) {
                Some((file, _)) => list.adopt(file),
                None => list.error = Some(t("profiles.json is not valid.").into()),
            },
        }
        self.profiles_landed(cx);
    }

    fn profiles_store_read(&mut self, outcome: ConfigOutcome, cx: &mut Context<Self>) {
        let list = &mut self.profiles;
        list.loading = false;
        match outcome {
            ConfigOutcome::Read(state) => match (state.status, state.value) {
                (ConfigStatus::Missing, _) => list.forget(),
                (ConfigStatus::Ok, Some(value)) => match parse_profiles(&value.to_string()) {
                    Some((file, _)) => list.adopt(file),
                    None => list.error = Some(t("profiles.json is not valid.").into()),
                },
                _ => list.error = Some(t("profiles.json is not valid.").into()),
            },
            ConfigOutcome::Failed(failure) => list.error = Some(failure.localized()),
            _ => {}
        }
        self.profiles_landed(cx);
    }

    fn profiles_landed(&mut self, cx: &mut Context<Self>) {
        self.live.profile_cursor = current_row(&self.profiles.names, self.session_profile());
        cx.notify();
    }

    /// Take the answers to the picker's own tickets; the rest stay for the
    /// Profiles screen.
    pub(in crate::features::session) fn take_profile_outcomes(&mut self, cx: &mut Context<Self>) {
        if let Some(ticket) = self.profiles.read
            && let Some(outcome) = self.desktop.take_config_outcome(ticket)
        {
            self.profiles.read = None;
            self.profiles_store_read(outcome, cx);
        }
        if let Some((ticket, _)) = &self.profiles.apply
            && let Some(outcome) = self.desktop.take_config_outcome(*ticket)
            && let Some((_, name)) = self.profiles.apply.take()
        {
            self.profile_applied(name, outcome, cx);
        }
        if let Some(ticket) = self.profiles.clear
            && let Some(outcome) = self.desktop.take_config_outcome(ticket)
        {
            self.profiles.clear = None;
            self.profile_cleared(outcome, cx);
        }
    }

    fn pick_profile_row(&mut self, row: Row, window: &mut Window, cx: &mut Context<Self>) {
        self.set_profile_picker(false, window, cx);
        match row {
            Row::Manage => cx.emit(SessionEvent::OpenScreen(Screen::Profiles)),
            Row::Default => {
                if self.session_profile().is_some() {
                    self.clear_session_profile(cx);
                }
            }
            Row::Profile(name) => {
                if self.session_profile() != Some(name.as_str()) {
                    self.use_session_profile(name, cx);
                }
            }
        }
    }

    fn use_session_profile(&mut self, name: String, cx: &mut Context<Self>) {
        if self.profiles.apply.is_some() {
            return;
        }
        if self.profile_apply_supported() {
            let request = ProfileApply::new(name.clone(), ProfileApplyMode::Session);
            match self.config_apply_profile(request, cx) {
                Ok(ticket) => self.profiles.apply = Some((ticket, name)),
                Err(failure) => self.profile_notice(
                    NoticeLevel::Warning,
                    t("“{profile}” was not applied: {error}")
                        .replace("{profile}", &name)
                        .replace("{error}", &failure.localized()),
                    cx,
                ),
            }
            return;
        }
        let Some(routing) = self.profiles.file.as_ref().and_then(|file| file.get(&name)) else {
            return;
        };
        let orchestrator = routing.orchestrator();
        let model = orchestrator
            .and_then(|entry| entry.model.as_deref())
            .and_then(parse_model_ref);
        let thinking = model
            .as_ref()
            .and_then(|_| orchestrator.and_then(|entry| entry.thinking.clone()));
        self.use_profile_on_orchestrator(name, model, thinking, cx);
    }

    fn profile_applied(&mut self, name: String, outcome: ConfigOutcome, cx: &mut Context<Self>) {
        let (level, text) = match outcome {
            ConfigOutcome::Applied(result) => match result.outcome {
                ApplyProfileOutcome::ConfirmationRequired(_) => {
                    cx.emit(SessionEvent::OpenScreen(Screen::Profiles));
                    (
                        NoticeLevel::Info,
                        t("Gentle Shell asks to confirm “{profile}”: confirm it in Profiles with Use in this session.")
                            .replace("{profile}", &name),
                    )
                }
                ApplyProfileOutcome::Applied(notes) => {
                    let text = notes_text(&notes);
                    (
                        NoticeLevel::Info,
                        if text.is_empty() {
                            t("Using profile “{profile}” in this session.")
                                .replace("{profile}", &name)
                        } else {
                            text
                        },
                    )
                }
                ApplyProfileOutcome::NotApplied(notes) => {
                    let failed = notes
                        .iter()
                        .any(|note| note.level != ProfileNoteLevel::Info);
                    let text = notes_text(&notes);
                    (
                        if failed {
                            NoticeLevel::Warning
                        } else {
                            NoticeLevel::Info
                        },
                        if text.is_empty() {
                            t("Gentle Shell did not apply “{profile}”.").replace("{profile}", &name)
                        } else {
                            text
                        },
                    )
                }
            },
            ConfigOutcome::Failed(failure) => (
                NoticeLevel::Warning,
                t("“{profile}” was not applied: {error}")
                    .replace("{profile}", &name)
                    .replace("{error}", &failure.localized()),
            ),
            _ => return,
        };
        self.profile_notice(level, text, cx);
    }

    fn clear_session_profile(&mut self, cx: &mut Context<Self>) {
        if self.profiles.clear.is_some() {
            return;
        }
        if self.binding_clear_supported() {
            match self.clear_profile_binding(cx) {
                Ok(ticket) => self.profiles.clear = Some(ticket),
                Err(failure) => self.profile_notice(
                    NoticeLevel::Warning,
                    t("The session binding was not cleared: {error}")
                        .replace("{error}", &failure.localized()),
                    cx,
                ),
            }
            return;
        }
        self.set_session_profile(None, cx);
        self.run_prompt("/gentle:profiles clear".into(), cx);
    }

    fn profile_cleared(&mut self, outcome: ConfigOutcome, cx: &mut Context<Self>) {
        let (level, text) = match outcome {
            ConfigOutcome::Cleared(result) => match result.status {
                ClearBindingStatus::Cleared => (
                    NoticeLevel::Info,
                    match result.binding.profile {
                        Some(profile) => t("Cleared the session binding. This session is back on \"{profile}\".")
                            .replace("{profile}", &profile),
                        None => t("Cleared the session binding. This session is back on the routing without a session profile.").into(),
                    },
                ),
                ClearBindingStatus::Unchanged => (
                    NoticeLevel::Info,
                    t("This session had no profile binding to clear.").into(),
                ),
                ClearBindingStatus::NotCleared => (
                    NoticeLevel::Warning,
                    t("Gentle Shell could not confirm the clear; run /gentle:profiles in the terminal to see why.").into(),
                ),
            },
            ConfigOutcome::Failed(failure) => (
                NoticeLevel::Warning,
                t("The session binding was not cleared: {error}")
                    .replace("{error}", &failure.localized()),
            ),
            _ => return,
        };
        self.profile_notice(level, text, cx);
    }

    fn profile_notice(&mut self, level: NoticeLevel, text: String, cx: &mut Context<Self>) {
        self.transcript.notice(level, text);
        cx.notify();
    }

    /// ↑/↓/Enter/Esc while the picker owns focus, ahead of the composer.
    pub(in crate::features::session) fn profile_picker_key(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.live.profile_picker || !self.profile_picker_focus.contains_focused(window, cx) {
            return false;
        }
        let m = &keystroke.modifiers;
        if m.platform || m.control || m.alt {
            return false;
        }
        let rows = rows(&self.profiles.names);
        let n = rows.len();
        let cursor = self.live.profile_cursor.min(n - 1);
        match keystroke.key.as_str() {
            "up" => self.live.profile_cursor = (cursor + n - 1) % n,
            "down" => self.live.profile_cursor = (cursor + 1) % n,
            "enter" => self.pick_profile_row(rows[cursor].clone(), window, cx),
            "escape" => {
                self.set_profile_picker(false, window, cx);
                self.live.escape_closed = Some(std::time::Instant::now());
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    pub(super) fn render_profile_picker(
        &self,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let weak = cx.entity().downgrade();
        let bound = self.session_profile().map(str::to_string);
        let tooltip = match &bound {
            Some(profile) => {
                t("Session profile: {profile}. Click to switch it").replace("{profile}", profile)
            }
            None => t("No session profile: default routing. Click to choose one").into(),
        };
        let trigger = Button::new("session-profile")
            .ghost()
            .xsmall()
            .text_color(if bound.is_some() {
                ui::info()
            } else {
                ui::faint()
            })
            .icon(Icon::new(IconName::Route))
            .tooltip(tooltip)
            .child(
                div()
                    .min_w_0()
                    .max_w(rems(if narrow { 80. } else { 140. } / 16.))
                    .truncate()
                    .child(bound.clone().unwrap_or_else(|| t("default").into())),
            )
            .dropdown_caret(true);

        let list = &self.profiles;
        let rows = rows(&list.names);
        let cursor = self.live.profile_cursor.min(rows.len() - 1);
        let status = if list.loading {
            Some(t("Loading profiles…").to_string())
        } else if let Some(error) = &list.error {
            Some(error.clone())
        } else if list.names.is_empty() {
            Some(t("No saved profiles yet.").to_string())
        } else {
            None
        };
        let content_weak = weak.clone();
        let focus = self.profile_picker_focus.clone();

        Popover::new("profile-picker")
            .anchor(Anchor::BottomLeft)
            .trigger(trigger)
            .open(self.live.profile_picker)
            .track_focus(&focus)
            .on_open_change(move |open, window, cx| {
                let _ = weak.update(cx, |this, cx| this.set_profile_picker(*open, window, cx));
            })
            .w(rems(260. / 16.))
            .appearance(false)
            .content(move |_, _, cx| {
                let mut list = v_flex()
                    .id("profile-picker-list")
                    .track_focus(&focus)
                    .p(rems(6. / 16.))
                    .child(
                        h_flex()
                            .px_3()
                            .pt_1()
                            .pb_1()
                            .child(ui::section_label(t("Session profile"))),
                    );
                for (i, row) in rows.iter().enumerate() {
                    if *row == Row::Manage
                        && let Some(status) = &status
                    {
                        list = list.child(
                            div()
                                .px_3()
                                .py_2()
                                .text_size(rems(12. / 16.))
                                .text_color(ui::faint())
                                .child(status.clone()),
                        );
                    }
                    let (label, is_current) = match row {
                        Row::Default => (t("default").to_string(), bound.is_none()),
                        Row::Profile(name) => (name.clone(), bound.as_deref() == Some(name)),
                        Row::Manage => (t("Manage profiles…").to_string(), false),
                    };
                    let pick = row.clone();
                    let weak = content_weak.clone();
                    list = list.child(
                        h_flex()
                            .id(("profile-row", i))
                            .w_full()
                            .gap_2()
                            .px_3()
                            .py_1p5()
                            .rounded(rems(ui::ISLAND_ROW / 16.))
                            .cursor_pointer()
                            .hover(|s| s.bg(ui::surface_hover()))
                            .when(i == cursor, |this| this.bg(ui::surface_hover()))
                            .when(*row == Row::Manage, |this| {
                                this.child(
                                    Icon::new(IconName::Settings)
                                        .xsmall()
                                        .text_color(ui::muted()),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(rems(13. / 16.))
                                    .text_color(match row {
                                        _ if is_current => ui::accent(),
                                        Row::Default | Row::Manage => ui::muted(),
                                        Row::Profile(_) => ui::fg(),
                                    })
                                    .child(label),
                            )
                            .when(is_current, |this| {
                                this.child(
                                    Icon::new(IconName::Check).xsmall().text_color(ui::accent()),
                                )
                            })
                            .on_click(move |_, window, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.pick_profile_row(pick.clone(), window, cx)
                                });
                            }),
                    );
                }
                ui::island(cx)
                    .w_full()
                    .child(ui::popover_in(
                        ElementId::Name("profile-picker-in".into()),
                        v_flex()
                            .w_full()
                            .font_family(cx.theme().font_family.clone())
                            .text_color(ui::fg())
                            .child(list),
                    ))
                    .into_any_element()
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{Row, current_row, rows};

    #[test]
    fn the_list_offers_default_every_profile_then_manage() {
        let names = ["deep".to_string(), "fast".to_string()];
        assert_eq!(
            rows(&names),
            [
                Row::Default,
                Row::Profile("deep".into()),
                Row::Profile("fast".into()),
                Row::Manage,
            ]
        );
        assert_eq!(rows(&[]), [Row::Default, Row::Manage]);
    }

    #[test]
    fn the_cursor_starts_on_the_bound_profile_or_default() {
        let names = ["deep".to_string(), "fast".to_string()];
        assert_eq!(current_row(&names, Some("fast")), 2);
        assert_eq!(current_row(&names, None), 0);
        // A binding to a profile no longer saved falls back to "default".
        assert_eq!(current_row(&names, Some("gone")), 0);
    }
}
