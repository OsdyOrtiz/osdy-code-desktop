//! Packages: `gentle-shell install|remove`, Pi's own package manager
//! against the resolved home. Update badges come from the active agent
//! tab's Desktop RPC when available.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::claude::forget_claude_auth;
use super::layout::{row, section};
use super::snapshot::Snapshot;
use super::{SettingsEvent, SettingsView};
use crate::shared::i18n::t;
use crate::shared::ui;

/// The Advanced / Packages page's input, status and event subscription.
/// The subscription lives with its input so it cannot be dropped by accident.
pub(super) struct PackageUiState {
    pub(super) input: Entity<InputState>,
    pub(super) running: Option<String>,
    pub(super) log: Vec<String>,
    _subscription: Subscription,
}

impl PackageUiState {
    pub(super) fn new(window: &mut Window, cx: &mut Context<SettingsView>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("npm:package-name, git:github.com/…, or a local path")
        });
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this, input, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    let source = input.read(cx).value().trim().to_string();
                    if !source.is_empty() && !this.shell_update.blocks_packages() {
                        input.update(cx, |s, cx| s.set_value("", window, cx));
                        this.run_package("install", source, cx);
                    }
                }
            },
        );

        Self {
            input,
            running: None,
            log: Vec::new(),
            _subscription: subscription,
        }
    }
}

fn package_folder_button(input: WeakEntity<InputState>, disabled: bool) -> Div {
    div()
        .debug_selector(|| "browse-package-folder".into())
        .child(
            Button::new("browse-package-folder")
                .xsmall()
                .ghost()
                .icon(Icon::new(IconName::Plus))
                .tooltip(t("Select a package folder"))
                .disabled(disabled)
                .on_click(move |_, window, cx| {
                    let paths = cx.prompt_for_paths(PathPromptOptions {
                        files: false,
                        directories: true,
                        multiple: false,
                        prompt: Some(t("Select a package folder").into()),
                    });
                    let input = input.clone();
                    window
                        .spawn(cx, async move |cx| {
                            let Ok(Ok(Some(paths))) = paths.await else {
                                return;
                            };
                            let Some(path) = paths.first().and_then(|path| path.to_str()) else {
                                return;
                            };
                            let _ = cx.update(|window, cx| {
                                let _ = input.update(cx, |input, cx| {
                                    input.set_value(path, window, cx);
                                });
                            });
                        })
                        .detach();
                }),
        )
}

impl SettingsView {
    /// `gentle-shell install|remove <source>`: Pi's own package manager
    /// against the resolved home.
    pub(super) fn run_package(
        &mut self,
        verb: &'static str,
        source: String,
        cx: &mut Context<Self>,
    ) {
        if self.package.running.is_some() || self.shell_update.blocks_packages() {
            return;
        }
        self.package.running = Some(format!("{verb} {source}"));
        self.package.log.clear();
        let cwd = self.cwd.clone();
        self._job = cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(
                    async move { crate::features::setup::run_gentle_shell(&cwd, &[verb, &source]) },
                )
                .await;
            let _ = this.update(cx, |this, cx| {
                this.package.running = None;
                forget_claude_auth();
                let (ok, text) = match result {
                    Ok(text) => (true, text),
                    Err(text) => (false, text),
                };
                this.package.log = text
                    .lines()
                    .rev()
                    .take(8)
                    .map(str::to_string)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect();
                if ok {
                    cx.emit(SettingsEvent::Changed);
                }
                this.reload_with(verb == "update", cx);
                cx.notify();
            });
        });
        cx.notify();
    }

    /// Installed packages (remove each) and a field to install any source.
    pub(super) fn packages_section(&self, s: &Snapshot, cx: &mut Context<Self>) -> Div {
        let updates = self.shell_updates.status.as_ref();
        let updating_shell = self.shell_update.blocks_packages();
        let available = updates.map_or(0, crate::features::updates::status::packages_with_updates);
        // gentle-ai updates the packages of an install it manages.
        let managed = s.managed
            || updates.is_some_and(|status| {
                status.gentle_shell.channel == pi_rpc::desktop_rpc::ShellChannel::GentleAiManaged
            });
        section(IconName::Layers, t("Packages"))
            .when(available > 0, |d| {
                d.child(
                    h_flex()
                        .gap_2()
                        .px_2()
                        .pb_1()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(ui::accent())
                                .child(if available == 1 {
                                    t("1 package has an update").to_string()
                                } else {
                                    t("{count} packages have updates")
                                        .replace("{count}", &available.to_string())
                                }),
                        )
                        .when(!managed, |d| {
                            d.child(
                                Button::new("update-packages")
                                    .xsmall()
                                    .ghost()
                                    .icon(Icon::new(IconName::ArrowUp))
                                    .label(t("Update packages"))
                                    .tooltip("gentle-shell update --extensions")
                                    .disabled(self.package.running.is_some() || updating_shell)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.run_package("update", "--extensions".into(), cx)
                                    })),
                            )
                        }),
                )
            })
            .children(
                updates
                    .and_then(|status| {
                        crate::features::updates::status::packages_note(status, available)
                    })
                    .map(|note| {
                        div()
                            .px_2()
                            .pb_1()
                            .text_xs()
                            .text_color(ui::muted())
                            .child(t(note))
                    }),
            )
            .children(s.packages.iter().enumerate().map(|(i, p)| {
                let source = p.source.clone();
                h_flex()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_lg()
                    .hover(|d| d.bg(ui::surface_hover()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(ui::code_rems(12.))
                            .font_family(ui::mono())
                            .text_color(ui::fg())
                            .child(p.source.clone()),
                    )
                    .when_some(p.version.clone(), |d, v| {
                        d.child(ui::chip(v, ui::info()).flex_shrink_0())
                    })
                    .children(
                        updates
                            .and_then(|status| {
                                crate::features::updates::status::package_status(
                                    &p.source,
                                    &status.packages.items,
                                )
                            })
                            .and_then(|item| {
                                let update = item.state
                                    == pi_rpc::desktop_rpc::PackageUpdateState::UpdateAvailable;
                                crate::features::updates::status::package_chip(item).map(|text| {
                                    let color = if update { ui::accent() } else { ui::muted() };
                                    ui::chip(text, color).flex_shrink_0()
                                })
                            }),
                    )
                    .child(
                        Button::new(("remove-package", i))
                            .xsmall()
                            .ghost()
                            .icon(Icon::new(IconName::Trash))
                            .tooltip("gentle-shell remove")
                            .disabled(updating_shell)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.run_package("remove", source.clone(), cx)
                            })),
                    )
            }))
            .when(!s.extensions.is_empty(), |d| {
                d.child(row(t("Extension filters"), s.extensions.join(", ")))
            })
            .child(
                h_flex()
                    .pt_3()
                    .gap_2()
                    .child(
                        ui::field()
                            .flex_1()
                            .min_w_0()
                            .child(package_folder_button(
                                self.package.input.downgrade(),
                                self.package.running.is_some() || updating_shell,
                            ))
                            .child(Input::new(&self.package.input).appearance(false).small()),
                    )
                    .child(
                        Button::new("install-package")
                            .primary()
                            .icon(Icon::new(IconName::ArrowDown))
                            .label(t("Install"))
                            .disabled(self.package.running.is_some() || updating_shell)
                            .on_click(cx.listener(|this, _, window, cx| {
                                let source = this.package.input.read(cx).value().trim().to_string();
                                if !source.is_empty() {
                                    this.package
                                        .input
                                        .update(cx, |s, cx| s.set_value("", window, cx));
                                    this.run_package("install", source, cx);
                                }
                            })),
                    ),
            )
            .when_some(self.package.running.clone(), |d, job| {
                d.child(
                    h_flex()
                        .pt_2()
                        .gap_2()
                        .text_xs()
                        .text_color(ui::muted())
                        .child(Spinner::new().xsmall().color(ui::accent()))
                        .child(format!("gentle-shell {job}…")),
                )
            })
            .when(!self.package.log.is_empty(), |d| {
                d.child(
                    ui::well_box().mt_2().px_3().py_2().gap_0p5().children(
                        self.package
                            .log
                            .iter()
                            .map(|l| div().text_color(ui::muted()).child(l.clone())),
                    ),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{
        AppContext as _, Context, Entity, IntoElement, Modifiers, ParentElement as _, Render,
        Subscription, TestAppContext, VisualTestContext, Window,
    };

    use super::{Input, InputEvent, InputState, h_flex, package_folder_button};

    struct PickerHost {
        input: Entity<InputState>,
        _subscription: Subscription,
    }

    impl Render for PickerHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            h_flex()
                .child(package_folder_button(self.input.downgrade(), false))
                .child(Input::new(&self.input))
        }
    }

    #[gpui::test]
    fn package_plus_prefills_one_folder_without_submitting(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let mut captured = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let input = cx.new(|cx| {
                let mut input = InputState::new(window, cx);
                input.set_value("npm:prior-source", window, cx);
                input
            });
            captured = Some(input.clone());
            let view = cx.new(|cx| PickerHost {
                _subscription: cx.subscribe(&input, |_, _, event: &InputEvent, _| {
                    assert!(!matches!(event, InputEvent::PressEnter { .. }));
                }),
                input,
            });
            gpui_kit::base::Root::new(view, window, cx)
        });
        let input = captured.unwrap();
        let click_plus = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                let _ = window.draw(cx);
            });
            let button = cx.debug_bounds("browse-package-folder").unwrap();
            cx.simulate_click(button.center(), Modifiers::none());
            assert!(cx.did_prompt_for_paths(), "clicking + must open the picker");
        };
        let value = |cx: &mut VisualTestContext| input.read_with(cx, |input, _| input.value());

        click_plus(cx);
        cx.simulate_path_prompt_response(|options| {
            assert!(options.directories && !options.files && !options.multiple);
            None
        });
        cx.run_until_parked();
        assert_eq!(value(cx).as_ref(), "npm:prior-source");

        let chosen = std::env::temp_dir().join("Example Package");
        click_plus(cx);
        cx.simulate_path_prompt_response(|_| Some(vec![chosen.clone()]));
        cx.run_until_parked();
        assert_eq!(value(cx).as_ref(), chosen.to_str().unwrap());
    }
}
