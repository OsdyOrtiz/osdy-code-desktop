//! Tab placement, sidebar visibility and live layout preview for Configuration →
//! Appearance → Panels & tabs. State belongs to the workspace's existing
//! saved layout; the view forwards changes through `SettingsEvent`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::layout::{control, section};
use super::{FilesSidebarStyle, SettingsEvent, SettingsView};
use crate::features::workspaces::TabLayout;
use crate::shared::i18n::t;
use crate::shared::ui;

impl SettingsView {
    pub(super) fn interface_section(&self, cx: &mut Context<Self>) -> Div {
        let vertical = self.tab_layout == TabLayout::Vertical;
        section(IconName::PanelLeft, t("Panels & tabs"))
            .debug_selector(|| "settings-panels-and-tabs".into())
            .child(control(
                t("Tabs"),
                false,
                h_flex()
                    .debug_selector(|| "settings-tab-placement-options".into())
                    .gap_1()
                    .child(
                        Button::new("settings-horizontal-tabs")
                            .ghost()
                            .small()
                            .selected(self.tab_layout == TabLayout::Horizontal)
                            .icon(Icon::new(IconName::List))
                            .label(t("Horizontal"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.select_tab_layout(TabLayout::Horizontal, cx)
                            })),
                    )
                    .child(
                        Button::new("settings-vertical-tabs")
                            .ghost()
                            .small()
                            .selected(vertical)
                            .icon(Icon::new(IconName::PanelLeft))
                            .label(t("Vertical"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.select_tab_layout(TabLayout::Vertical, cx)
                            })),
                    ),
            ))
            .when(vertical, |card| {
                card.child(control(
                    t("Navigator style"),
                    false,
                    ui::segmented(
                        "settings-sidebar-compact",
                        &[t("Expanded"), t("Icon rail")],
                        Some(usize::from(self.sidebar_compact)),
                        cx.listener(move |this, index: &usize, _, cx| {
                            this.select_sidebar_compact(*index == 1, cx)
                        }),
                    )
                    .debug_selector(|| "settings-navigator-style-options".into()),
                ))
            })
            .child(control(
                t("Files"),
                false,
                ui::segmented(
                    "settings-files-sidebar",
                    &[t("Expanded"), t("Icon rail"), t("Hidden")],
                    Some(match self.files_style() {
                        FilesSidebarStyle::Expanded => 0,
                        FilesSidebarStyle::IconRail => 1,
                        FilesSidebarStyle::Hidden => 2,
                    }),
                    cx.listener(move |this, index: &usize, _, cx| {
                        this.select_files_sidebar(
                            match index {
                                0 => FilesSidebarStyle::Expanded,
                                1 => FilesSidebarStyle::IconRail,
                                _ => FilesSidebarStyle::Hidden,
                            },
                            cx,
                        )
                    }),
                )
                .debug_selector(|| "settings-files-options".into()),
            ))
            .child(div().pt_2().text_xs().text_color(ui::faint()).child(t(
                "Tabs are always visible at the top or on the left. Files always opens on the right.",
            )))
            .child(div().pt_2().child(layout_preview(
                self.tab_layout,
                self.sidebar_compact,
                self.files_style(),
            )))
    }

    fn select_tab_layout(&mut self, layout: TabLayout, cx: &mut Context<Self>) {
        if self.tab_layout == layout {
            return;
        }
        self.tab_layout = layout;
        cx.emit(SettingsEvent::TabLayoutChanged(layout));
        cx.notify();
    }

    fn select_sidebar_compact(&mut self, compact: bool, cx: &mut Context<Self>) {
        if self.sidebar_compact == compact {
            return;
        }
        self.sidebar_compact = compact;
        cx.emit(SettingsEvent::SidebarCompactChanged(compact));
        cx.notify();
    }

    fn files_style(&self) -> FilesSidebarStyle {
        match (self.files_sidebar, self.files_sidebar_compact) {
            (false, _) => FilesSidebarStyle::Hidden,
            (true, false) => FilesSidebarStyle::Expanded,
            (true, true) => FilesSidebarStyle::IconRail,
        }
    }

    fn select_files_sidebar(&mut self, style: FilesSidebarStyle, cx: &mut Context<Self>) {
        // Selecting Icon rail again also ends a temporary expansion.
        if self.files_style() == style && style != FilesSidebarStyle::IconRail {
            return;
        }
        self.files_sidebar = style != FilesSidebarStyle::Hidden;
        if self.files_sidebar {
            self.files_sidebar_compact = style == FilesSidebarStyle::IconRail;
        }
        cx.emit(SettingsEvent::FilesSidebarStyleChanged(style));
        cx.notify();
    }
}

fn preview_line(width: f32) -> Div {
    div()
        .w(relative(width))
        .h(rems(3. / 16.))
        .rounded_full()
        .bg(ui::muted().opacity(0.35))
}

fn preview_icon(icon: IconName) -> Icon {
    Icon::new(icon).xsmall().text_color(ui::muted())
}

/// A schematic of the current panel settings, with no input of its own.
fn layout_preview(tabs: TabLayout, compact: bool, files: FilesSidebarStyle) -> Div {
    let horizontal = tabs == TabLayout::Horizontal;
    v_flex()
        .debug_selector(|| "settings-layout-preview".into())
        .w_full()
        .h(rems(152. / 16.))
        .min_w_0()
        .rounded_lg()
        .bg(ui::well())
        .overflow_hidden()
        .child(
            h_flex()
                .h(rems(23. / 16.))
                .flex_none()
                .px_2()
                .gap_2()
                .bg(ui::surface())
                .child(
                    h_flex()
                        .w(rems(44. / 16.))
                        .gap_1()
                        .child(preview_icon(IconName::Folder))
                        .child(preview_line(0.5)),
                )
                .when(horizontal, |title| {
                    title.child(
                        h_flex()
                            .debug_selector(|| "layout-preview-horizontal".into())
                            .gap_1()
                            .children([ui::raised(), ui::panel()].map(|color| {
                                div()
                                    .w(rems(28. / 16.))
                                    .h(rems(12. / 16.))
                                    .rounded_sm()
                                    .bg(color)
                            }))
                            .child(preview_icon(IconName::Plus)),
                    )
                }),
        )
        .child(
            h_flex()
                .flex_1()
                .min_h_0()
                .items_stretch()
                .gap_1()
                .p_1()
                .when(!horizontal, |body| body.child(preview_navigator(compact)))
                .child(preview_chat())
                .when(files == FilesSidebarStyle::Expanded, |body| {
                    body.child(preview_files())
                })
                .when(files == FilesSidebarStyle::IconRail, |body| {
                    body.child(preview_files_rail())
                }),
        )
}

fn preview_navigator(compact: bool) -> Div {
    v_flex()
        .debug_selector(move || {
            if compact {
                "layout-preview-compact".into()
            } else {
                "layout-preview-expanded".into()
            }
        })
        .flex_none()
        .min_w_0()
        .gap_1()
        .p_1()
        .rounded_md()
        .bg(ui::surface())
        .overflow_hidden()
        .when(compact, |nav| nav.w(rems(28. / 16.)).items_center())
        .when(!compact, |nav| nav.w(relative(0.24)))
        .children(
            [
                IconName::Folder,
                IconName::Bot,
                IconName::Bot,
                IconName::Bot,
            ]
            .into_iter()
            .enumerate()
            .map(|(index, icon)| {
                h_flex()
                    .gap_1()
                    .px_1()
                    .h(rems(15. / 16.))
                    .rounded_sm()
                    .when(index == 1, |row| row.bg(ui::raised()))
                    .child(preview_icon(icon))
                    .when(!compact, |row| row.child(preview_line(0.5)))
            }),
        )
}

fn preview_chat() -> Div {
    v_flex()
        .flex_1()
        .min_w_0()
        .gap_1()
        .p_1()
        .rounded_md()
        .bg(ui::panel())
        .child(
            h_flex()
                .gap_1()
                .child(preview_icon(IconName::Bot))
                .child(preview_line(0.4)),
        )
        .child(
            v_flex()
                .gap_1()
                .p_1()
                .rounded_md()
                .bg(ui::surface())
                .children([0.86, 0.64, 0.76].map(preview_line)),
        )
        .child(preview_line(0.72))
        .child(div().flex_1())
        .child(
            h_flex()
                .h(rems(23. / 16.))
                .gap_1()
                .px_1()
                .rounded_md()
                .bg(ui::surface())
                .child(div().flex_1().min_w_0().child(preview_line(0.64)))
                .child(
                    Icon::new(IconName::ArrowUp)
                        .xsmall()
                        .text_color(ui::accent()),
                ),
        )
}

fn preview_files_rail() -> Div {
    v_flex()
        .debug_selector(|| "layout-preview-files-rail".into())
        .w(rems(28. / 16.))
        .flex_none()
        .items_center()
        .p_1()
        .gap_1()
        .rounded_md()
        .bg(ui::surface())
        .children(
            [
                IconName::Files,
                IconName::Diff,
                IconName::GitBranch,
                IconName::GitGraph,
            ]
            .map(preview_icon),
        )
}

fn preview_files() -> Div {
    v_flex()
        .debug_selector(|| "layout-preview-files".into())
        .w(relative(0.28))
        .min_w(rems(72. / 16.))
        .flex_none()
        .p_1()
        .gap_1()
        .rounded_md()
        .bg(ui::surface())
        .child(
            h_flex().gap_0p5().children(
                [
                    IconName::Files,
                    IconName::Diff,
                    IconName::GitBranch,
                    IconName::GitGraph,
                ]
                .map(preview_icon),
            ),
        )
        .children(
            [
                IconName::Folder,
                IconName::File,
                IconName::File,
                IconName::File,
            ]
            .map(|icon| {
                h_flex()
                    .gap_0p5()
                    .child(preview_icon(icon))
                    .child(preview_line(0.45))
            }),
        )
}
