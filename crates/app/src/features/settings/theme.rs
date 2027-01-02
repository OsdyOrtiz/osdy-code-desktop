//! The Theme section: the app's theme grid, the window's glass
//! (transparency, blur, opacity), and sharing themes (export one as a
//! `.gentletheme` file, import one from a file, a link or a drop).

use std::path::PathBuf;
use std::time::Duration;

use gentle_core::interface_size;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::SettingsView;
use super::layout::section;
use crate::shared::backdrop::{self, SHARE_EXTENSION};
use crate::shared::i18n::t;
use crate::{shared::themes, shared::ui};

const PICKER_GROUPS: &[(&str, &[themes::Source])] = &[
    ("Animated backgrounds", &[themes::Source::App]),
    ("Your Pi themes", &[themes::Source::Pi]),
    (
        "Popular",
        &[themes::Source::Builtin, themes::Source::Gentle],
    ),
];

/// A shared theme bigger than this isn't downloaded.
const MAX_DOWNLOAD: u64 = 32 << 20;

/// Sharing themes: the link field and how the last import or export went.
pub(super) struct ThemeShare {
    url: Entity<InputState>,
    /// `(text, failed)`.
    note: Option<(String, bool)>,
    /// A link being downloaded.
    busy: bool,
    _url: Subscription,
}

impl ThemeShare {
    pub(super) fn new(window: &mut Window, cx: &mut Context<SettingsView>) -> Self {
        let url = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("Paste a theme link (https://…/name.gentletheme)"))
        });
        let subscription = cx.subscribe_in(
            &url,
            window,
            |this, input, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    let link = input.read(cx).value().trim().to_string();
                    if !link.is_empty() {
                        input.update(cx, |s, cx| s.set_value("", window, cx));
                        this.import_theme_link(link, cx);
                    }
                }
            },
        );
        Self {
            url,
            note: None,
            busy: false,
            _url: subscription,
        }
    }
}

impl SettingsView {
    fn theme_note(&mut self, note: Result<String, String>, cx: &mut Context<Self>) {
        self.theme_share.note = Some(match note {
            Ok(text) => (text, false),
            Err(text) => (text, true),
        });
        cx.notify();
    }

    fn install_theme(&mut self, text: Result<String, String>, cx: &mut Context<Self>) {
        let result = text.and_then(|text| themes::install_shared(&text, cx));
        self.theme_note(
            result.map(|name| t("Added “{name}” and switched to it.").replace("{name}", &name)),
            cx,
        );
    }

    /// Import… : pick `.gentletheme` (or theme `.json`) files.
    fn import_theme_files(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t("Import theme").into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| this.import_theme_paths(paths, cx));
        })
        .detach();
    }

    fn import_theme_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        for path in paths {
            let text = std::fs::read_to_string(&path)
                .map_err(|e| format!("{} {}: {e}", t("Couldn't read"), path.display()));
            self.install_theme(text, cx);
        }
    }

    fn import_theme_link(&mut self, link: String, cx: &mut Context<Self>) {
        if !(link.starts_with("https://") || link.starts_with("http://")) {
            self.theme_note(Err(t("A theme link starts with https://").into()), cx);
            return;
        }
        self.theme_share.busy = true;
        cx.notify();
        let download = cx.background_executor().spawn(async move {
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .http_status_as_error(false)
                .timeout_global(Some(Duration::from_secs(30)))
                .build()
                .into();
            let mut response = agent.get(&link).call().map_err(|e| {
                t("Couldn't download the theme: {error}").replace("{error}", &e.to_string())
            })?;
            if !response.status().is_success() {
                return Err(t("Couldn't download the theme: HTTP {status}")
                    .replace("{status}", &response.status().to_string()));
            }
            response
                .body_mut()
                .with_config()
                .limit(MAX_DOWNLOAD)
                .read_to_string()
                .map_err(|e| {
                    t("Couldn't download the theme: {error}").replace("{error}", &e.to_string())
                })
        });
        cx.spawn(async move |this, cx| {
            let text = download.await;
            let _ = this.update(cx, |this, cx| {
                this.theme_share.busy = false;
                this.install_theme(text, cx);
            });
        })
        .detach();
    }

    /// Share: save the theme as one `.gentletheme` file, scene and image inside.
    fn share_theme(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(theme) = cx.global::<themes::Themes>().catalog.get(index).cloned() else {
            return;
        };
        let (stem, text) = match themes::share_text(&theme) {
            Some(Ok(shared)) => shared,
            Some(Err(err)) => {
                return self.theme_note(
                    Err(t("Couldn't share it: {error}").replace("{error}", &err)),
                    cx,
                );
            }
            None => return,
        };
        let directory = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        let chosen = cx.prompt_for_new_path(&directory, Some(&format!("{stem}.{SHARE_EXTENSION}")));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let written = std::fs::write(&path, text)
                .map(|()| {
                    t("Saved {path}: send it to anyone with the app, they import it here.")
                        .replace("{path}", &path.display().to_string())
                })
                .map_err(|e| t("Couldn't save it: {error}").replace("{error}", &e.to_string()));
            let _ = this.update(cx, |this, cx| {
                if written.is_ok() {
                    cx.reveal_path(&path);
                }
                this.theme_note(written, cx);
            });
        })
        .detach();
    }

    fn confirm_delete_theme(
        &self,
        theme: themes::Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.weak_entity();
        window.open_dialog(cx, move |dialog, _, _| {
            let (view, theme) = (view.clone(), theme.clone());
            dialog
                .title(t("Delete theme?"))
                .child(
                    t("This permanently deletes “{name}”. Separate scene and image files are kept.")
                        .replace("{name}", &theme.name),
                )
                .footer(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .justify_end()
                        .child(ui::click_through(
                            Button::new("theme-delete-cancel")
                                .secondary()
                                .small()
                                .label(t("Cancel")),
                            true,
                            |_, window, cx| window.close_dialog(cx),
                        ))
                        .child(ui::click_through(
                            Button::new("theme-delete-confirm")
                                .danger()
                                .small()
                                .icon(Icon::new(IconName::Trash))
                                .label(t("Delete theme")),
                            true,
                            move |_, window, cx| {
                                window.close_dialog(cx);
                                let _ = view.update(cx, |this, cx| {
                                    let result = themes::delete_app_theme(&theme, cx)
                                        .map(|()| t("Deleted “{name}”.").replace("{name}", &theme.name))
                                        .map_err(|error| {
                                            t("Couldn't delete the theme: {error}")
                                                .replace("{error}", &error.to_string())
                                        });
                                    this.theme_note(result, cx);
                                });
                            },
                        )),
                )
        });
    }

    /// Tern-style theme grid: a card per theme drawn in its own colors;
    /// clicking applies it to every window and remembers it. Above it, the
    /// Transparency, Blur, Opacity and Panel color sliders set the glass and a stepper
    /// sets the interface size.
    pub(super) fn theme_section(&self, cx: &mut Context<Self>) -> Div {
        let state = cx.global::<themes::Themes>();
        let glass = state.glass;
        let size = state.interface_size;
        let active = state.active_theme().clone();
        // Blur softens the theme's own picture or scene; a sky gradient is
        // already soft, and without a backdrop there is nothing to blur.
        let blurrable = active
            .background
            .as_ref()
            .is_some_and(|b| b.image.is_some() || b.scene.is_some());
        let blur_note = match active.background.as_ref() {
            _ if !blurrable => t("This theme has no background picture to blur."),
            Some(b) if b.scene.is_some() && b.image.is_none() => {
                t("Softens the theme's animated scene (scenes are faded, not blurred).")
            }
            Some(b) if b.scene.is_some() => {
                t("Blurs the theme's picture; its animated scene is faded, not blurred.")
            }
            _ => t("Blurs the theme's background picture."),
        };
        let mut card = section(IconName::Sparkles, t("Theme"))
            .child(
                div().pt_1().pb_1().child(ui::section_label(t("Window & interface"))),
            )
            .child(glass_row(
                t("Transparency"),
                &self.glass.transparency,
                glass.transparency,
                t("How much the desktop or the theme's background shows through the window. Past 80%, text trades readability for glass."),
                true,
            ))
            .child(glass_row(
                t("Blur"),
                &self.glass.blur,
                glass.blur,
                blur_note,
                blurrable,
            ))
            .child(glass_row(
                t("Opacity"),
                &self.glass.opacity,
                glass.opacity,
                t("How solid the areas with text are. Up to 80% transparency, text always stays readable (WCAG AA)."),
                true,
            ))
            .child(glass_row(
                t("Panel color"),
                &self.glass.color,
                glass.color_on(&active),
                t("How much of the theme's color tells the panels apart. At 0% they all share one tint."),
                true,
            ))
            .child(interface_size_row(size))
            .child(div().pt_1().pb_1().child(ui::section_label(t("Fonts"))))
            // Above the rows, so a picker opening below never covers it.
            .child(self.reading_desk(cx))
            .children(self.fonts_rows(cx))
            .when(active.background.as_ref().is_some_and(backdrop::Backdrop::moves), |d| {
                let motion = backdrop::motion(cx);
                let labels = backdrop::Motion::ALL.map(|motion| t(motion.label()));
                // One line, like the other rows: what the choice does, or why
                // the power state overrides it; the rules sit in the tooltip.
                let note = t(backdrop::power_note(cx).unwrap_or(motion.summary()));
                d.child(
                    h_flex()
                        .pb_2()
                        .gap_3()
                        .child(
                            div()
                                .w(rems(120. / 16.))
                                .text_sm()
                                .text_color(ui::muted())
                                .child(t("Scene motion")),
                        )
                        .child(ui::segmented(
                            "backdrop-motion",
                            &labels,
                            backdrop::Motion::ALL.iter().position(|m| *m == motion),
                            cx.listener(|_, index: &usize, _, cx| {
                                backdrop::set_motion(backdrop::Motion::ALL[*index], cx);
                                cx.notify();
                            }),
                        ))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_xs()
                                        .text_color(ui::faint())
                                        .child(note),
                                )
                                .child(
                                    // Informational only: no click, just the tooltip.
                                    div()
                                        .id("backdrop-motion-info")
                                        .flex_none()
                                        .child(
                                            Icon::new(IconName::Info)
                                                .xsmall()
                                                .text_color(ui::faint()),
                                        )
                                        // Three short lines: the tooltip has no width of its own.
                                        .tooltip(|window, cx| {
                                            ui::tooltip(
                                                t("Scenes only move while this window is in front.\nOn battery, they move at Calm at most.\nWhile saving power, they hold still."),
                                            )
                                            .build(window, cx)
                                        }),
                                ),
                        ),
                )
            })
            .when(active.oled, |d| {
                d.child(
                    div()
                        .pb_2()
                        .text_xs()
                        .text_color(ui::muted())
                        .child(t("OLED Black stays solid black at any transparency, so an OLED screen keeps those pixels off.")),
                )
            })
            .when_some(backdrop::scene_error(&active.name), |d, error| {
                d.child(
                    div()
                        .pb_2()
                        .text_xs()
                        .text_color(ui::danger())
                        .child(t("This theme's scene stopped: {error}").replace("{error}", &error)),
                )
            });
        let cards_of = |sources: &[themes::Source], cx: &mut Context<Self>| -> Vec<Stateful<Div>> {
            let state = cx.global::<themes::Themes>();
            let entries: Vec<(usize, themes::Theme)> = state
                .catalog
                .iter()
                .enumerate()
                .filter(|(_, t)| sources.contains(&t.source))
                .map(|(i, t)| (i, t.clone()))
                .collect();
            let active = state.active;
            entries
                .into_iter()
                .map(|(i, t)| theme_card(i, &t, i == active, cx))
                .collect()
        };
        card = card.child(
            div()
                .pt_3()
                .pb_1()
                .child(ui::section_label(t("Theme library"))),
        );
        for &(label, sources) in PICKER_GROUPS {
            let cards = cards_of(sources, cx);
            if cards.is_empty() {
                continue;
            }
            card = card
                .child(div().pt_2().pb_1p5().child(ui::section_label(t(label))))
                .when(sources.contains(&themes::Source::App), |d| {
                    d.child(self.share_bar(cx))
                })
                .child(div().grid().grid_cols(4).gap_2().children(cards));
        }
        card
    }

    /// Above the animated themes: how to get more, and importing them.
    fn share_bar(&self, cx: &mut Context<Self>) -> Div {
        let share = &self.theme_share;
        v_flex()
            .gap_2()
            .pb_2()
            .child(
                div()
                    .text_xs()
                    .text_color(ui::muted())
                    .child(t("Ask an agent for one (“a theme with koi in a pond, in my colors”): it writes the theme and its scene to the app's themes folder and it shows up here. Share any of them with the share button on its card; import one you got with a link, Import…, or by dropping its file here.")),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&share.url).small()))
                    .when(share.busy, |d| {
                        d.child(div().text_xs().text_color(ui::muted()).child(t("Downloading…")))
                    })
                    .child(
                        Button::new("theme-import")
                            .small()
                            .icon(Icon::new(IconName::Download))
                            .label(t("Import…"))
                            .on_click(cx.listener(|this, _, _, cx| this.import_theme_files(cx))),
                    )
                    .when_some(themes::app_themes_dir(), |d, dir| {
                        d.child(
                            Button::new("theme-folder")
                                .small()
                                .ghost()
                                .icon(Icon::new(IconName::FolderOpen))
                                .tooltip(t("Open the themes folder"))
                                .on_click(move |_, _, cx| {
                                    let _ = std::fs::create_dir_all(&dir);
                                    cx.open_url(&format!("file://{}", dir.display()))
                                }),
                        )
                    }),
            )
            .when_some(share.note.clone(), |d, (text, failed)| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(if failed { ui::danger() } else { ui::success() })
                        .child(text),
                )
            })
    }

    /// Theme files dropped on the section are imported.
    pub(super) fn theme_drop(&mut self, paths: &ExternalPaths, cx: &mut Context<Self>) {
        let themes: Vec<PathBuf> = paths
            .paths()
            .iter()
            .filter(|p| {
                p.extension()
                    .is_some_and(|x| x == SHARE_EXTENSION || x == "json")
            })
            .cloned()
            .collect();
        if !themes.is_empty() {
            self.import_theme_paths(themes, cx);
        }
    }
}

/// The Appearance sliders (`themes::Glass`).
pub(super) struct GlassSliders {
    transparency: Entity<SliderState>,
    blur: Entity<SliderState>,
    opacity: Entity<SliderState>,
    color: Entity<SliderState>,
    _changes: [Subscription; 4],
}

impl GlassSliders {
    pub(super) fn new(cx: &mut Context<SettingsView>) -> Self {
        let glass = cx.global::<themes::Themes>().glass;
        let (transparency, a) = glass_slider(glass.transparency, 1., |g, v| g.transparency = v, cx);
        let (blur, b) = glass_slider(glass.blur, 1., |g, v| g.blur = v, cx);
        let (opacity, c) = glass_slider(glass.opacity, 1., |g, v| g.opacity = v, cx);
        let most = themes::Glass::MAX_COLOR;
        let color = glass.color_on(cx.global::<themes::Themes>().active_theme());
        let (color, d) = glass_slider(color, most, |g, v| g.color = Some(v), cx);
        Self {
            transparency,
            blur,
            opacity,
            color,
            _changes: [a, b, c, d],
        }
    }

    /// Until a person chooses a Panel color, its slider shows the theme's.
    pub(super) fn follow_theme(&self, window: &mut Window, cx: &mut Context<SettingsView>) {
        let themes = cx.global::<themes::Themes>();
        if themes.glass.color.is_some() {
            return;
        }
        let value = (themes.glass.color_on(themes.active_theme()) * 100.).round();
        if self.color.read(cx).value().start() != value {
            (self.color).update(cx, |slider, cx| slider.set_value(value, window, cx));
        }
    }
}

/// One Appearance slider at `value` (0 to `most`), setting its part of the glass
/// with `set`. Dragging applies live; the file is written once, on release.
fn glass_slider(
    value: f32,
    most: f32,
    set: fn(&mut themes::Glass, f32),
    cx: &mut Context<SettingsView>,
) -> (Entity<SliderState>, Subscription) {
    let slider = cx.new(|_| {
        SliderState::new()
            .min(0.)
            .max(most * 100.)
            .step(1.)
            .default_value((value * 100.).round())
    });
    let subscription = cx.subscribe(&slider, move |_, _, event: &SliderEvent, cx| {
        let (value, persist) = match event {
            SliderEvent::Change(value) => (value.start(), false),
            SliderEvent::Release(value) => (value.start(), true),
        };
        let mut glass = cx.global::<themes::Themes>().glass;
        set(&mut glass, value / 100.);
        themes::set_glass(glass, persist, cx);
    });
    (slider, subscription)
}

/// A labelled slider in percent with a line saying what it does.
fn glass_row(
    label: &'static str,
    slider: &Entity<SliderState>,
    value: f32,
    note: &'static str,
    enabled: bool,
) -> Div {
    let percent = (value * 100.).round();
    v_flex()
        .pb_2()
        .gap_0p5()
        .child(
            h_flex()
                .gap_3()
                .child(
                    div()
                        .w(rems(120. / 16.))
                        .text_sm()
                        .text_color(ui::muted())
                        .child(label),
                )
                .child(
                    div().flex_1().child(
                        Slider::new(slider)
                            .horizontal()
                            .disabled(!enabled)
                            .accessibility_label(label),
                    ),
                )
                .child(
                    div()
                        .w(rems(44. / 16.))
                        .text_right()
                        .text_size(ui::code_rems(14.))
                        .font_family(ui::mono())
                        .text_color(if enabled { ui::fg() } else { ui::faint() })
                        .child(format!("{percent:.0}%")),
                ),
        )
        .child(
            div()
                // Under the slider, past the label column and its gap.
                .pl(rems(132. / 16.))
                .text_xs()
                .text_color(ui::faint())
                .child(note),
        )
}

/// Interface size: smaller and bigger a step at a time (also via the
/// platform's shortcut keys), back to 100 %, and the size now.
fn interface_size_row(size: u16) -> Div {
    let keys = t("{bigger} bigger · {smaller} smaller · {reset} resets")
        .replace("{bigger}", &ui::shortcut("="))
        .replace("{smaller}", &ui::shortcut("-"))
        .replace("{reset}", &ui::shortcut("0"));
    h_flex()
        .pb_2()
        .gap_3()
        .child(
            div()
                .w(rems(120. / 16.))
                .text_sm()
                .text_color(ui::muted())
                .child(t("Interface size")),
        )
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    Button::new("interface-smaller")
                        .small()
                        .icon(Icon::new(IconName::Minus))
                        .tooltip(t("Smaller"))
                        .disabled(size <= interface_size::MIN)
                        .on_click(move |_, _, cx| {
                            themes::set_interface_size(interface_size::smaller(size), cx)
                        }),
                )
                .child(
                    Button::new("interface-bigger")
                        .small()
                        .icon(Icon::new(IconName::Plus))
                        .tooltip(t("Bigger"))
                        .disabled(size >= interface_size::MAX)
                        .on_click(move |_, _, cx| {
                            themes::set_interface_size(interface_size::bigger(size), cx)
                        }),
                )
                .when(size != interface_size::DEFAULT, |d| {
                    d.child(
                        Button::new("interface-reset")
                            .small()
                            .ghost()
                            .label(t("Reset"))
                            .on_click(|_, _, cx| {
                                themes::set_interface_size(interface_size::DEFAULT, cx)
                            }),
                    )
                })
                .child(
                    div()
                        .pl_2()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(ui::faint())
                        .child(keys),
                ),
        )
        .child(
            div()
                .w(rems(44. / 16.))
                .text_right()
                .text_size(ui::code_rems(14.))
                .font_family(ui::mono())
                .text_color(ui::fg())
                .child(format!("{size}%")),
        )
}

fn theme_card(
    index: usize,
    theme: &themes::Theme,
    selected: bool,
    cx: &mut Context<SettingsView>,
) -> Stateful<Div> {
    let solid = |hex: u32| -> Hsla { rgb(hex).into() };
    // Red, yellow, green, cyan, blue, magenta, then the accent.
    let swatches = [1usize, 3, 2, 6, 4, 5]
        .into_iter()
        .map(|i| theme.ansi[i])
        .chain([theme.accent]);
    let sky = theme
        .background
        .as_ref()
        .filter(|b| b.sky.len() > 1)
        .map(|b| (b.sky[0], b.sky[b.sky.len() - 1]));
    let shareable = theme.source == themes::Source::App;
    div()
        .id(("theme-card", index))
        .flex()
        .flex_col()
        .gap_1p5()
        .p_1p5()
        .rounded_xl()
        .border_2()
        .border_color(if selected { ui::accent() } else { ui::border() })
        .when(selected, |d| d.bg(ui::accent().opacity(0.08)))
        .cursor_pointer()
        .hover(|d| d.bg(ui::surface_hover()))
        .on_click(move |_, _, cx| themes::select(index, cx))
        .child(
            v_flex()
                .gap_2()
                .px_2p5()
                .py_2()
                .rounded_lg()
                .bg(solid(theme.bg))
                // An animated theme's card shows its sky.
                .when_some(sky, |d, (top, bottom)| {
                    d.bg(linear_gradient(
                        180.,
                        linear_color_stop(solid(top), 0.),
                        linear_color_stop(solid(bottom), 1.),
                    ))
                })
                .border_1()
                .border_color(solid(theme.border).opacity(0.7))
                .font_family(ui::mono())
                .text_size(ui::code_rems(12.))
                .child(
                    h_flex()
                        .gap_1()
                        .overflow_hidden()
                        .child(div().text_color(solid(theme.accent)).child("❯"))
                        .child(div().text_color(solid(theme.fg)).child("Aa"))
                        .child(div().text_color(solid(theme.ansi[2])).child("ok"))
                        .child(div().text_color(solid(theme.muted)).child("~/src")),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .children(swatches.map(|c| div().size_2().rounded_full().bg(solid(c)))),
                ),
        )
        .child(
            h_flex()
                .gap_1()
                .px(px(2.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(if selected { ui::fg() } else { ui::muted() })
                        .child(theme.name.clone()),
                )
                .when(selected, |d| {
                    d.child(Icon::new(IconName::Check).xsmall().text_color(ui::accent()))
                })
                .when(shareable, |d| {
                    d.child(
                        Button::new(("theme-share", index))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Share2))
                            .tooltip(t("Share: save it as one file"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.share_theme(index, cx);
                            })),
                    )
                })
                .when(themes::can_delete_app_theme(theme), |d| {
                    let theme = theme.clone();
                    d.child(ui::click_through(
                        Button::new(("theme-delete", index))
                            .danger()
                            .outline()
                            .xsmall()
                            .icon(Icon::new(IconName::Trash))
                            .tooltip(t("Delete theme")),
                        true,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.confirm_delete_theme(theme.clone(), window, cx);
                        }),
                    ))
                }),
        )
}

#[cfg(test)]
mod tests {
    use super::{PICKER_GROUPS, themes};

    #[test]
    fn retained_gentle_themes_appear_only_in_popular() {
        let catalog = themes::load_catalog(Vec::new(), Vec::new());
        for name in ["Studio Light", "Clay Light"] {
            let theme = catalog.iter().find(|theme| theme.name == name).unwrap();
            let labels: Vec<_> = PICKER_GROUPS
                .iter()
                .filter(|(_, sources)| sources.contains(&theme.source))
                .map(|(label, _)| *label)
                .collect();
            assert_eq!(labels, ["Popular"], "{name}");
        }
        assert!(
            !PICKER_GROUPS
                .iter()
                .any(|(label, _)| *label == "Gentle Shell")
        );
    }
}
