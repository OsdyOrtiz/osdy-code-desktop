//! The queries of a server: their tabs and those of the pages beside them, the
//! shown one's toolbar, its editor and its results.

use gpui_kit::assets::IconName;
use gpui_kit::base::input::InputEditorStyle;
use gpui_kit::component::button::{Button, ButtonVariants as _, DropdownButton};
use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::driver::Plans;
use super::editing;
use super::environment;
use super::query::Query;
use super::view::{DatabaseView, Divider, RunScript, SaveScript, ViewEvent, panel, trouble_card};
use crate::shared::i18n::t;
use crate::shared::ui;

/// Under this width, in px at 100 %, the tabs don't name their database.
const TIGHT: f32 = 620.;
/// Under these, the buttons of the toolbar and of the results are only icons.
const TIGHT_TOOLBAR: f32 = 780.;
const TIGHT_RESULTS: f32 = 1040.;

/// The kit draws the line numbers on a band of its own color. Placed after
/// `editor`, this gives the band the surface's color before it is painted: a
/// solid one, as the text goes under it when it scrolls sideways.
pub(super) fn level_gutter(editor: Entity<EditorState>, background: Hsla) -> impl IntoElement {
    canvas(
        move |_, _, cx| {
            let theme = cx.theme();
            let style = InputEditorStyle {
                foreground: theme.foreground,
                muted_foreground: theme.muted_foreground,
                background,
                border: theme.border,
                selection: theme.selection,
                caret: theme.caret,
                highlight_styles: theme.highlight_theme.clone(),
                editor_active_line: theme.highlight_theme.style.editor_active_line,
                ..InputEditorStyle::default()
            };
            editor.update(cx, |editor, _| editor.set_editor_style(style));
        },
        |_, (), _, _| {},
    )
    .absolute()
    .size_0()
}

/// A tab, as the workspace's own.
pub(super) fn tab_frame(id: ElementId, active: bool) -> Stateful<Div> {
    h_flex()
        .id(id)
        .group("database-query")
        .min_w_0()
        .h(rems(28. / 16.))
        .pl(rems(10. / 16.))
        .pr(rems(4. / 16.))
        .gap(rems(7. / 16.))
        .rounded(rems(8. / 16.))
        .text_size(rems(12.5 / 16.))
        .cursor_pointer()
        .when(active, |tab| {
            tab.bg(ui::selected())
                .text_color(ui::fg())
                .font_weight(FontWeight::MEDIUM)
        })
        .when(!active, |tab| {
            tab.text_color(ui::muted())
                .hover(|tab| tab.bg(ui::surface_hover()).text_color(ui::fg()))
        })
}

/// Its ×, seen on the shown one and under the pointer.
fn tab_close(id: ElementId, active: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .size(rems(18. / 16.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(rems(5. / 16.))
        .text_color(ui::faint())
        .invisible()
        .when(active, |close| close.visible())
        .group_hover("database-query", |close| close.visible())
        .hover(|close| close.bg(ui::surface_hover()).text_color(ui::fg()))
        .child(Icon::new(IconName::X).xsmall())
}

fn unsaved_dot() -> Div {
    div()
        .flex_none()
        .size(rems(7. / 16.))
        .rounded_full()
        .bg(ui::accent())
}

struct PageTab {
    /// Names it in the tests.
    kind: &'static str,
    at: usize,
    id: usize,
    name: String,
    icon: IconName,
    changed: bool,
}

impl DatabaseView {
    /// Whether the query's side has no room for its buttons' labels.
    fn is_tight(&self) -> bool {
        self.width - self.column_width() < TIGHT
    }

    pub(super) fn is_results_tight(&self) -> bool {
        // An open transaction has its buttons there too.
        let more = if self.query().open_transaction {
            280.
        } else {
            0.
        };
        self.width - self.column_width() < TIGHT_RESULTS + more
    }

    pub(super) fn is_toolbar_tight(&self) -> bool {
        self.width - self.column_width() < TIGHT_TOOLBAR
    }

    /// What the toolbar's buttons leave to the database's name, in px at 100 %.
    pub(super) fn picker_width(&self) -> f32 {
        let buttons = if self.is_toolbar_tight() { 456. } else { 640. };
        (self.width - self.column_width() - buttons).clamp(48., 200.)
    }

    pub(super) fn render_query(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        if let Some(diagram) = self.diagram() {
            let page = panel().flex_1().flex().flex_col();
            return page
                .child(self.render_tabs(cx))
                .child(self.under_search(self.render_diagram(diagram, cx), cx));
        }
        if let Some(design) = self.design() {
            let page = panel().flex_1().flex().flex_col();
            return page
                .child(self.render_tabs(cx))
                .child(self.under_search(self.render_design(design, cx), cx));
        }
        if let Some(anonymizer) = self.shown_anonymizer() {
            let page = panel().flex_1().flex().flex_col();
            let shown = div().flex_1().min_h_0().child(anonymizer.clone());
            return page
                .child(self.render_tabs(cx))
                .child(self.under_search(shown, cx));
        }
        if let Some(properties) = self.shown_properties() {
            let page = panel().flex_1().flex().flex_col();
            return page
                .child(self.render_tabs(cx))
                .child(self.under_search(self.render_properties(properties, cx), cx));
        }
        if let Some(activity) = self.shown_activity() {
            let page = panel().flex_1().flex().flex_col();
            return page
                .child(self.render_tabs(cx))
                .child(self.under_search(self.render_activity(activity, cx), cx));
        }
        let query = self.query();
        let view = cx.entity_id();
        let along = Axis::Vertical;
        let part = |share: f32, child: AnyElement| {
            div()
                .flex()
                .flex_basis(px(0.))
                .flex_grow(share)
                .flex_shrink(1.)
                .min_h_0()
                .w_full()
                .child(child)
        };
        let (selection, ready) = (query.script.editor.clone(), query.is_ready());
        let editor = div()
            .key_context(self.script_context(editing::CONTEXT, cx))
            .on_action(cx.listener(Self::on_toggle_comment))
            .on_action(cx.listener(Self::on_format_script))
            .on_action(cx.listener(Self::accept_completion))
            .on_action(cx.listener(Self::show_functions))
            .on_action(cx.listener(Self::next_gap))
            .on_action(cx.listener(Self::prev_gap))
            .on_action(cx.listener(Self::escape_gaps))
            .on_action(cx.listener(Self::next_word))
            .on_action(cx.listener(Self::prev_word))
            .on_action(cx.listener(Self::use_word))
            .debug_selector(|| "database-editor".into())
            .relative()
            .size_full()
            .mx_3()
            .rounded_lg()
            .overflow_hidden()
            .bg(ui::popover_bg())
            .map(|editor| environment::edged(editor, self.shown_connection()))
            .child(
                Editor::new(&query.script.editor)
                    .appearance(false)
                    .font_family(ui::mono())
                    .text_size(ui::code_rems(12.5))
                    .context_menu(move |menu, _, cx| {
                        let selected = !selection.read(cx).selected_range().is_empty();
                        editing::script_menu(menu, ready, selected)
                    })
                    .size_full(),
            )
            .child(level_gutter(query.script.editor.clone(), ui::popover_bg()))
            .children(self.follow_spot(cx));
        let body = v_flex()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<Divider>, _, cx| {
                    let drag = event.drag(cx);
                    if drag.view == view && drag.along == along {
                        let at = event.event.position.y - event.bounds.top();
                        let share = at / event.bounds.size.height;
                        this.share = share.clamp(0.1, 0.9);
                        cx.notify();
                    }
                }),
            )
            .map(|body| match query.results_hidden {
                true => body.pb_2().child(part(1., editor.into_any_element())),
                false => body
                    .child(part(self.share, editor.into_any_element()))
                    .child(Divider { view, along }.handle("database-divider"))
                    .child(part(
                        1. - self.share,
                        self.render_results(window, cx).into_any_element(),
                    )),
            })
            .children(self.render_library(cx))
            .children(self.render_search_panel(cx));
        panel()
            .flex_1()
            .flex()
            .flex_col()
            .child(self.render_tabs(cx))
            .children(self.trouble.as_ref().map(|trouble| {
                let card = trouble_card(trouble);
                card.mx_3().mt_2()
            }))
            .children(query.trouble.as_ref().map(|trouble| {
                let id = query.id;
                trouble_card(trouble).mx_3().mt_2().child(
                    h_flex().child(
                        Button::new("database-reconnect")
                            .debug_selector(|| "database-reconnect".into())
                            .outline()
                            .xsmall()
                            .label(t("Reconnect"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.reconnect(id, window, cx);
                            })),
                    ),
                )
            }))
            .child(self.render_toolbar(cx))
            .child(body)
            .child(self.render_status_bar(cx))
    }

    fn under_search(&self, page: Div, cx: &mut Context<Self>) -> Div {
        let body = v_flex().relative().flex_1().min_w_0().min_h_0();
        body.child(page).children(self.render_search_panel(cx))
    }

    fn render_tabs(&self, cx: &mut Context<Self>) -> Div {
        let own_window = (!self.detached).then(|| {
            Button::new("database-own-window")
                .debug_selector(|| "database-own-window".into())
                .ghost()
                .small()
                .icon(Icon::new(IconName::ExternalLink))
                .tooltip(t("Open in its own window"))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(ViewEvent::OwnWindow)))
        });
        h_flex()
            .flex_none()
            .px_3()
            .py_1()
            .gap_1()
            .rounded_t_xl()
            .bg(ui::header())
            .child(self.render_query_tabs(cx))
            .children(self.render_assistant_button(cx))
            .children(own_window)
    }

    /// Its light is on while the assistant works, seen or hidden.
    fn render_assistant_button(&self, cx: &mut Context<Self>) -> Option<Button> {
        let agent = self.agent.as_ref()?.read(cx);
        let working = agent.is_running(cx);
        let tip = t(if working {
            "The assistant is working"
        } else {
            "Ask the assistant"
        });
        let button = Button::new("database-assistant")
            .debug_selector(|| "database-assistant".into())
            .ghost()
            .small()
            .icon(Icon::new(IconName::Bot))
            .selected(agent.is_shown())
            .tooltip(tip)
            .when(working, |button| {
                button.child(
                    div()
                        .debug_selector(|| "database-assistant-working".into())
                        .size(rems(6. / 16.))
                        .rounded_full()
                        .bg(ui::accent()),
                )
            })
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ViewEvent::Agent)));
        Some(button)
    }

    fn render_query_tabs(&self, cx: &mut Context<Self>) -> Div {
        h_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .overflow_hidden()
            .children(
                (self.queries.iter().enumerate()).map(|(at, query)| self.render_tab(at, query, cx)),
            )
            .children(self.diagrams.iter().enumerate().map(|(at, diagram)| {
                let page = PageTab {
                    kind: "database-diagram",
                    at,
                    id: diagram.id,
                    name: t("Diagram · {database}").replace("{database}", &diagram.database),
                    icon: IconName::Workflow,
                    changed: false,
                };
                self.render_page_tab(page, cx)
            }))
            .children(self.designs.iter().enumerate().map(|(at, design)| {
                let page = PageTab {
                    kind: "database-design",
                    at,
                    id: design.id,
                    name: t("Design · {table}").replace("{table}", &design.table),
                    icon: IconName::Table,
                    changed: design.is_changed(),
                };
                self.render_page_tab(page, cx)
            }))
            .children(
                (self.anonymizer_tabs(cx).into_iter().enumerate()).map(|(at, id)| {
                    let page = PageTab {
                        kind: "database-anonymize",
                        at,
                        id,
                        name: t("Anonymize a copy").into(),
                        icon: IconName::EyeOff,
                        changed: false,
                    };
                    self.render_page_tab(page, cx)
                }),
            )
            .children(self.properties.iter().enumerate().map(|(at, properties)| {
                let page = PageTab {
                    kind: "database-properties",
                    at,
                    id: properties.id,
                    name: t("Properties · {database}").replace("{database}", &properties.database),
                    icon: IconName::Database,
                    changed: false,
                };
                self.render_page_tab(page, cx)
            }))
            .children(self.activity.iter().map(|activity| {
                let page = PageTab {
                    kind: "database-activity",
                    at: 0,
                    id: activity.id,
                    name: t("Activity").into(),
                    icon: IconName::Activity,
                    changed: false,
                };
                self.render_page_tab(page, cx)
            }))
            .child(
                Button::new("database-new-query")
                    .debug_selector(|| "database-new-query".into())
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::Plus))
                    .tooltip(t("New query ({shortcut})").replace("{shortcut}", &ui::shortcut("T")))
                    .on_click(cx.listener(|this, _, window, cx| this.new_query(window, cx))),
            )
    }

    fn render_tab(&self, at: usize, query: &Query, cx: &mut Context<Self>) -> Stateful<Div> {
        let active = at == self.active && self.shown_page.is_none();
        let (id, name) = (query.id, query.name());
        let database = query.database.clone();
        let tip = match &database {
            Some(database) => format!("{name} · {database}"),
            None => name.clone(),
        };
        let mark = if query.run.is_some() {
            Spinner::new().xsmall().into_any_element()
        } else {
            Icon::new(IconName::FileCode)
                .xsmall()
                .text_color(if active { ui::petal() } else { ui::faint() })
                .into_any_element()
        };
        tab_frame(("database-query", id).into(), active)
            .debug_selector(move || format!("database-query-{at}"))
            .tooltip(move |window, cx| ui::tooltip(tip.clone()).build(window, cx))
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.active != at || this.shown_page.is_some() {
                    this.show_query(at, window, cx);
                }
            }))
            .child(div().flex_none().child(mark))
            .child(
                div()
                    .min_w_0()
                    .max_w(rems(180. / 16.))
                    .truncate()
                    .child(name),
            )
            .when_some(database.filter(|_| !self.is_tight()), |tab, database| {
                tab.child(
                    div()
                        .min_w_0()
                        .max_w(rems(120. / 16.))
                        .truncate()
                        .font_weight(FontWeight::NORMAL)
                        .text_color(ui::muted())
                        .child(database),
                )
            })
            .when(query.script.unsaved, |tab| {
                let selector = move || format!("database-unsaved-{at}");
                tab.child(unsaved_dot().debug_selector(selector))
            })
            .child(
                tab_close(("database-query-close", id).into(), active)
                    .debug_selector(move || format!("database-query-close-{at}"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.close_query(id, window, cx);
                    })),
            )
    }

    /// The tab of one of the other pages, which is `at` among its own.
    fn render_page_tab(&self, page: PageTab, cx: &mut Context<Self>) -> Stateful<Div> {
        let PageTab {
            kind,
            at,
            id,
            name,
            icon,
            changed,
        } = page;
        let active = self.shown_page == Some(id);
        let tip = name.clone();
        tab_frame((kind, id).into(), active)
            .debug_selector(move || format!("{kind}-{at}"))
            .tooltip(move |window, cx| ui::tooltip(tip.clone()).build(window, cx))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.show_page(id, window, cx);
            }))
            .child(Icon::new(icon).xsmall().text_color(if active {
                ui::petal()
            } else {
                ui::faint()
            }))
            .child(
                div()
                    .min_w_0()
                    .max_w(rems(220. / 16.))
                    .truncate()
                    .child(name),
            )
            .when(changed, |tab| tab.child(unsaved_dot()))
            .child(
                tab_close(
                    SharedString::from(format!("{kind}-close-{id}")).into(),
                    active,
                )
                .debug_selector(move || format!("{kind}-close-{at}"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.close_page(id, window, cx);
                })),
            )
    }

    /// Run, and beside it the other ways to do it: with its plan, or only the
    /// plan.
    fn render_run(&self, connecting: bool, cx: &mut Context<Self>) -> Div {
        let keys = ui::platform_shortcut("⌘↩", "Ctrl+Enter");
        let ways = [
            (
                None,
                "database-run-only",
                "Run",
                "As always, the selection or everything",
                keys,
            ),
            (
                Some(Plans::Actual),
                "database-plan-run",
                "Run and see the plan",
                "It runs the script for real and measures each step",
                ui::platform_shortcut("⇧⌘↩", "Ctrl+Shift+Enter"),
            ),
            (
                Some(Plans::Estimated),
                "database-plan-estimate",
                "See the plan without running",
                "It changes nothing in the database",
                ui::platform_shortcut("⌘L", "Ctrl+L"),
            ),
        ];
        let run = Button::new("database-run")
            .debug_selector(|| "database-run".into())
            .icon(Icon::new(IconName::Play))
            .label(t("Run"))
            .tooltip(
                t("Run the selection, or everything ({shortcut} or F5)")
                    .replace("{shortcut}", keys),
            )
            .loading(connecting)
            .on_click(cx.listener(|this, _, window, cx| {
                this.run_script(&RunScript, window, cx);
            }));
        let view = cx.weak_entity();
        let button = DropdownButton::new("database-run-ways")
            .primary()
            .small()
            .disabled(!self.query().is_ready())
            .menu_accessibility_label(t("Other ways to run"))
            .button(run)
            .dropdown_menu(move |menu, _, _| {
                ways.into_iter()
                    .fold(menu, |menu, (plans, id, label, what, keys)| {
                        let view = view.clone();
                        menu.item(
                            PopupMenuItem::element(move |_, _| {
                                h_flex()
                                    .debug_selector(move || id.into())
                                    .w_full()
                                    .gap_4()
                                    .child(v_flex().flex_1().child(t(label)).child(
                                        div().text_xs().text_color(ui::muted()).child(t(what)),
                                    ))
                                    .child(ui::kbd(keys))
                            })
                            .on_click(move |_, window, cx| {
                                let _ = view.update(cx, |this, cx| match plans {
                                    None => this.run_script(&RunScript, window, cx),
                                    plans => this.start_script(plans, window, cx),
                                });
                            }),
                        )
                    })
            });
        div()
            .flex_none()
            .debug_selector(|| "database-run-ways".into())
            .child(button)
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> Div {
        let query = self.query();
        let running = query.run.is_some();
        let stopping = query.run.as_ref().is_some_and(|run| run.stopping);
        let connecting = query.link.as_ref().is_some_and(|link| !link.connected);
        let shown = self.is_column_shown();
        h_flex()
            .flex_none()
            .px_3()
            .py_2()
            .gap_1p5()
            .overflow_hidden()
            .child(self.render_run(connecting, cx))
            .child(
                Button::new("database-stop")
                    .outline()
                    .small()
                    .icon(Icon::new(IconName::Square))
                    .when(running, |stop| stop.danger())
                    .map(|stop| match self.is_toolbar_tight() {
                        true => stop.tooltip(t("Stop")),
                        false => stop.label(t("Stop")),
                    })
                    .disabled(!running || stopping)
                    .on_click(cx.listener(|this, _, _, cx| this.stop_script(cx))),
            )
            .child(self.render_database_picker(cx))
            .child(self.render_tools(cx))
            .child(div().flex_1())
            .child(
                Button::new("database-explorer-toggle")
                    .debug_selector(|| "database-explorer-toggle".into())
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::PanelLeft))
                    .selected(shown)
                    .tooltip(if shown {
                        t("Hide the object explorer")
                    } else {
                        t("Show the object explorer")
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_column(cx))),
            )
            .child(
                Button::new("database-results-toggle")
                    .debug_selector(|| "database-results-toggle".into())
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::PanelBottom))
                    .selected(!query.results_hidden)
                    .tooltip(
                        t(if query.results_hidden {
                            "Show the results ({shortcut})"
                        } else {
                            "Hide the results ({shortcut})"
                        })
                        .replace("{shortcut}", &ui::shortcut("R")),
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_results(window, cx))),
            )
            .child(self.render_library_button(cx))
            // Else among the script's tools.
            .when(!self.is_toolbar_tight(), |bar| {
                bar.child(
                    Button::new("database-favorite")
                        .debug_selector(|| "database-favorite".into())
                        .ghost()
                        .small()
                        .icon(Icon::new(IconName::Star))
                        .tooltip(t("Save as favorite"))
                        .disabled(query.script.is_blank(cx))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.save_favorite(window, cx)),
                        ),
                )
            })
            .child(
                Button::new("database-open")
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::FolderOpen))
                    .tooltip(t("Open a SQL script"))
                    .on_click(cx.listener(|this, _, window, cx| this.open_script(window, cx))),
            )
            .child(
                Button::new("database-save")
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::Save))
                    .tooltip(
                        t("Save ({shortcut})")
                            .replace("{shortcut}", ui::platform_shortcut("⌘S", "Ctrl+S")),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.save_script(&SaveScript, window, cx);
                    })),
            )
    }
}
