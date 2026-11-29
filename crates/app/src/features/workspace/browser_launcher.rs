//! The title bar's Browser button.

use super::*;
use crate::shared::i18n::t;

impl Workspace {
    pub(in crate::features::workspace) fn render_browser_button(&self, cx: &Context<Self>) -> Div {
        let workspace = cx.entity().downgrade();
        div()
            // Clicks here are not title-bar drags.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Popover::new("browser-launcher")
                    .anchor(Anchor::TopRight)
                    .trigger(BrowserTrigger { open: false })
                    .on_open_change(|open, window, cx| {
                        crate::features::browser::popover_open(
                            "browser-launcher",
                            *open,
                            window,
                            cx,
                        );
                    })
                    .w(rems(340. / 16.))
                    .appearance(false)
                    .content(move |_, _, cx| {
                        ui::island(cx).w_full().child(ui::popover_in(
                            ElementId::Name("browser-launcher-in".into()),
                            launcher_panel(&workspace, cx),
                        ))
                    }),
            )
    }

    fn launcher_tabs<'a>(
        &'a self,
        cx: &'a App,
    ) -> impl Iterator<Item = (Choice, String, String)> + 'a {
        self.space().tabs.iter().filter_map(move |tab| {
            if let Some(saved) = tab.state.unbuilt() {
                let pane = saved
                    .layout
                    .leaves()
                    .into_iter()
                    .find(|pane| pane.kind == PaneKind::Browser)?;
                let url = pane
                    .browser
                    .as_ref()
                    .map_or(gentle_core::web::BLANK_PAGE, |page| page.url.as_str());
                return Some((Choice::RestoreTab(tab.id), address(url), String::new()));
            }
            tab.leaves().into_iter().find_map(|id| {
                let view = self.browser_view(id)?;
                let panel = view.read(cx).panel().read(cx);
                Some((
                    Choice::Show(BrowserPage::Tab(id)),
                    panel.title(),
                    address(panel.url()),
                ))
            })
        })
    }
}

#[derive(IntoElement)]
struct BrowserTrigger {
    open: bool,
}

impl Selectable for BrowserTrigger {
    fn selected(mut self, selected: bool) -> Self {
        self.open = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.open
    }
}

impl RenderOnce for BrowserTrigger {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .id("browser-launcher-button")
            .debug_selector(|| "browser-launcher-button".into())
            .size(rems(28. / 16.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .hover(|s| s.bg(ui::surface_hover()))
            .when(self.open, |d| d.bg(ui::surface_hover()))
            .when(!self.open, |d| {
                d.tooltip(|window, cx| Tooltip::new(t("Browser")).build(window, cx))
            })
            .child(Icon::new(IconName::Globe).small().text_color(ui::fg()))
    }
}

#[derive(Clone, Copy)]
enum Choice {
    NewTab,
    NewCard,
    Show(BrowserPage),
    RestoreTab(usize),
}

impl Choice {
    fn select(self, workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
        match self {
            Self::NewTab => workspace.open_browser_tab(window, cx),
            Self::NewCard => workspace.open_blank_card(window, cx),
            Self::Show(page) => workspace.show_browser_page(page, window, cx),
            Self::RestoreTab(id) => {
                if let Some(index) = workspace.space().tabs.iter().position(|tab| tab.id == id) {
                    workspace.activate(index, window, cx);
                }
            }
        }
    }
}

fn launcher_panel(workspace: &WeakEntity<Workspace>, cx: &mut Context<PopoverState>) -> Div {
    let row = |id: String, icon, choice: Choice, title: String, address: String| {
        let workspace = workspace.clone();
        ui::picker_row(
            SharedString::from(id.clone()),
            false,
            false,
            Some(icon),
            v_flex()
                .flex_1()
                .min_w_0()
                .child(div().truncate().child(title))
                .when(!address.is_empty(), |d| {
                    d.child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(ui::muted())
                            .child(address),
                    )
                }),
        )
        .debug_selector(|| id)
        .on_click(cx.listener(move |state, _, window, cx| {
            state.dismiss(window, cx);
            let _ = workspace.update(cx, |workspace, cx| choice.select(workspace, window, cx));
        }))
    };
    let mut panel = v_flex()
        .id("browser-launcher-list")
        .w_full()
        .max_h(rems(420. / 16.))
        .overflow_y_scroll()
        .p(rems(6. / 16.))
        .text_sm()
        .child(row(
            "browser-launcher-new-tab".into(),
            IconName::Plus,
            Choice::NewTab,
            t("New browser tab").into(),
            String::new(),
        ))
        .child(row(
            "browser-launcher-new-card".into(),
            IconName::Plus,
            Choice::NewCard,
            t("New browser card").into(),
            String::new(),
        ));
    if let Some(entity) = workspace.upgrade() {
        let workspace = entity.read(cx);
        let mut tabs = workspace.launcher_tabs(cx).peekable();
        if tabs.peek().is_some() {
            panel = panel
                .child(section_title(t("Browser tabs")))
                .children(tabs.enumerate().map(|(index, (choice, title, address))| {
                    row(
                        format!("browser-launcher-tab-{index}"),
                        IconName::Globe,
                        choice,
                        title,
                        address,
                    )
                }));
        }
        if !workspace.stages.is_empty() {
            panel = panel.child(section_title(t("Browser cards"))).children(
                workspace.stages.iter().enumerate().map(|(index, stage)| {
                    let (title, address) = stage.summary.clone();
                    row(
                        format!("browser-launcher-card-{index}"),
                        IconName::Globe,
                        Choice::Show(BrowserPage::Card(stage.id)),
                        title,
                        address,
                    )
                }),
            );
        }
    }
    div().child(panel)
}

fn section_title(label: &'static str) -> Div {
    div()
        .px_3()
        .pt_2()
        .pb_1()
        .text_xs()
        .text_color(ui::muted())
        .child(label)
}

#[cfg(test)]
mod tests {
    use super::Workspace;
    use gpui_kit::{
        Context, Entity, IntoElement, Modifiers, Render, TestAppContext, VisualTestContext, Window,
    };
    use serde_json::{Value, json};

    struct TitleButton(Entity<Workspace>);

    impl Render for TitleButton {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.0
                .update(cx, |workspace, cx| workspace.render_browser_button(cx))
        }
    }

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        cx.run_until_parked();
        let at = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("nothing drawn as {selector}"))
            .center();
        cx.simulate_click(at, Modifiers::none());
        cx.run_until_parked();
    }

    fn pages(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<Value> {
        let (reply, answer) = std::sync::mpsc::channel();
        workspace.update_in(cx, |workspace, window, cx| {
            workspace.browser_request(json!({"op": "tabs"}), reply, window, cx);
        });
        answer.try_recv().unwrap()["ok"]["tabs"]
            .as_array()
            .unwrap()
            .clone()
    }

    #[gpui::test]
    fn launcher_opens_lists_and_reveals_browser_pages(cx: &mut TestAppContext) {
        let mut workspace = None;
        crate::features::workspace::stages::tests::with_workspace(cx, |entity, _, cx| {
            crate::app::integration::register(cx);
            workspace = Some(entity.clone());
        });
        let workspace = workspace.unwrap();
        let (_, cx) = cx.add_window_view(|_, cx| {
            cx.observe(&workspace, |_, _, cx| cx.notify()).detach();
            TitleButton(workspace.clone())
        });

        click(cx, "browser-launcher-button");
        cx.update(|_, cx| assert!(crate::features::browser::popovers_open(cx)));
        click(cx, "browser-launcher-new-tab");
        cx.update(|_, cx| assert!(!crate::features::browser::popovers_open(cx)));
        let initial = pages(&workspace, cx);
        assert_eq!(initial.len(), 1);
        let tab = initial[0]["tab"].clone();
        assert!(tab.as_str().unwrap().starts_with("tab-"));
        assert_eq!(initial[0]["url"], "about:blank");
        assert_eq!(initial[0]["shown"], true);

        click(cx, "browser-launcher-button");
        click(cx, "browser-launcher-new-card");
        let opened = pages(&workspace, cx);
        assert_eq!(opened.len(), 2);
        assert_eq!(opened[0]["url"], "about:blank");
        assert_eq!(opened[0]["shown"], true);
        let card = opened[0]["tab"].clone();
        assert_ne!(card, tab);
        workspace.update(cx, |workspace, cx| workspace.hide_all_stages(cx));
        assert_eq!(pages(&workspace, cx)[0]["shown"], false);

        click(cx, "browser-launcher-button");
        assert!(cx.debug_bounds("browser-launcher-tab-0").is_some());
        assert!(cx.debug_bounds("browser-launcher-tab-1").is_none());
        assert!(cx.debug_bounds("browser-launcher-card-0").is_some());
        assert!(cx.debug_bounds("browser-launcher-card-1").is_none());
        click(cx, "browser-launcher-card-0");
        cx.update(|_, cx| assert!(!crate::features::browser::popovers_open(cx)));
        let shown = pages(&workspace, cx);
        assert_eq!(shown.len(), 2);
        assert_eq!(shown[0]["tab"], card);
        assert_eq!(shown[0]["shown"], true);
        assert_eq!(shown[1]["tab"], tab);
        assert_eq!(shown[1]["shown"], true);

        workspace.update_in(cx, |workspace, window, cx| {
            workspace.open_browser_tab(window, cx)
        });
        assert_eq!(pages(&workspace, cx)[1]["shown"], false);
        click(cx, "browser-launcher-button");
        click(cx, "browser-launcher-tab-0");
        let shown = pages(&workspace, cx);
        assert_eq!(shown.len(), 3);
        assert_eq!(shown[1]["tab"], tab);
        assert_eq!(shown[1]["shown"], true);
        assert_eq!(shown[2]["shown"], false);
    }
}
