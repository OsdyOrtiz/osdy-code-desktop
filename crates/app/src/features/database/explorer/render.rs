//! The explorer's column: its filter, its rows and their menu.

use gentle_core::i18n::tr;
use gentle_core::sql::anonymize::run::has_real_data;
use gentle_core::sql::templates::{Template, for_folder};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;

use super::super::results::preview;
use super::super::view::{Divider, Link, Trouble, connecting_line, panel};
use super::*;
use crate::shared::ui;

pub(in super::super) fn icon(kind: Kind, open: bool) -> (IconName, Hsla) {
    match kind {
        Kind::Folder(_) if open => (IconName::FolderOpen, ui::muted()),
        Kind::Folder(_) => (IconName::Folder, ui::muted()),
        Kind::Database => (IconName::Database, ui::champagne()),
        Kind::Table => (IconName::Table, ui::info()),
        Kind::View => (IconName::Eye, ui::info()),
        Kind::Synonym => (IconName::Link, ui::muted()),
        Kind::Procedure => (IconName::SquareTerminal, ui::purple()),
        Kind::Function => (IconName::SquareFunction, ui::purple()),
        Kind::Trigger | Kind::DatabaseTrigger => (IconName::Zap, ui::warning()),
        Kind::Type => (IconName::Type, ui::muted()),
        Kind::Sequence => (IconName::Hash, ui::muted()),
        Kind::Login | Kind::User => (IconName::User, ui::teal()),
        Kind::ServerRole | Kind::Role => (IconName::Users, ui::teal()),
        Kind::Schema => (IconName::Layers, ui::muted()),
        Kind::Column => (IconName::Columns2, ui::muted()),
        Kind::Key => (IconName::KeyRound, ui::champagne()),
        Kind::Constraint => (IconName::ShieldCheck, ui::muted()),
        Kind::Index => (IconName::ListTree, ui::muted()),
        Kind::Parameter => (IconName::Braces, ui::muted()),
    }
}

/// Only where the whole detail is a word and never holds a name: "disabled",
/// or a database's "no access".
fn detail(node: &Node) -> &str {
    match node.kind() {
        Kind::Database | Kind::Login | Kind::Trigger | Kind::DatabaseTrigger => {
            tr(language(), &node.detail)
        }
        _ => &node.detail,
    }
}

fn label(what: ScriptAs) -> &'static str {
    match what {
        ScriptAs::Create => "CREATE",
        ScriptAs::Alter => "ALTER",
        ScriptAs::Drop => "DROP",
        ScriptAs::DropAndCreate => "DROP and CREATE",
        ScriptAs::Select => "SELECT",
        ScriptAs::Insert => "INSERT",
        ScriptAs::Update => "UPDATE",
        ScriptAs::Delete => "DELETE",
        ScriptAs::Execute => "EXECUTE",
    }
}

fn new(template: Template) -> &'static str {
    match template {
        Template::Table => "New table…",
        Template::View => "New view…",
        Template::Procedure => "New stored procedure…",
        Template::ScalarFunction => "New scalar function…",
        Template::TableFunction => "New table function…",
        Template::Trigger => "New trigger…",
        Template::Index => "New index…",
        Template::Schema => "New schema…",
        Template::Synonym => "New synonym…",
        Template::Sequence => "New sequence…",
    }
}

/// The frame every row shares, as the file tree's.
fn shell(id: SharedString, depth: usize, selected: bool) -> Stateful<Div> {
    h_flex()
        .id(id)
        .h(rems(26. / 16.))
        .w_full()
        .pl(rems((6. + depth as f32 * 14.) / 16.))
        .pr_2()
        .gap_1p5()
        .rounded_md()
        .text_size(rems(13. / 16.))
        .when(selected, |d| d.bg(ui::selected()))
        .when(!selected, |d| d.hover(|s| s.bg(ui::surface_hover())))
}

type Act = Box<dyn Fn(&mut DatabaseView, &mut Window, &mut Context<DatabaseView>)>;

impl DatabaseView {
    /// Follows the screen's width, which decides whether the column starts
    /// shown and which buttons have a label.
    pub(in super::super) fn measure(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let (before, view) = (self.width, cx.weak_entity());
        canvas(
            move |bounds, window, cx| {
                let now = bounds.size.width / window.rem_size() * 16.;
                if (now - before).abs() > 0.5 {
                    window.defer(cx, move |_, cx| {
                        let _ = view.update(cx, |view, cx| {
                            view.width = now;
                            cx.notify();
                        });
                    });
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0()
    }

    pub(in super::super) fn is_column_shown(&self) -> bool {
        self.explorer.shown.unwrap_or(self.width >= NARROW)
    }

    pub(in super::super) fn toggle_column(&mut self, cx: &mut Context<Self>) {
        self.explorer.shown = Some(!self.is_column_shown());
        cx.notify();
    }

    /// Of the column, 0 while it is hidden.
    pub(in super::super) fn column_width(&self) -> f32 {
        if self.is_column_shown() {
            self.explorer.width.as_f32()
        } else {
            0.
        }
    }

    /// `queries` with the server's column on its left.
    pub(in super::super) fn beside_explorer(&self, queries: Div, cx: &mut Context<Self>) -> Div {
        let body = div().flex().size_full().min_h_0();
        if !self.is_column_shown() {
            return body.child(queries);
        }
        let view = cx.entity_id();
        let along = Axis::Horizontal;
        body.on_drag_move(
            cx.listener(move |this, event: &DragMoveEvent<Divider>, _, cx| {
                let drag = event.drag(cx);
                if drag.view == view && drag.along == along {
                    let most = event.bounds.size.width * MAX_SHARE;
                    let width = event.event.position.x - event.bounds.left();
                    this.explorer.width = width.min(most).max(px(MIN_WIDTH));
                    cx.notify();
                }
            }),
        )
        .child(self.render_column(cx))
        .child(Divider { view, along }.handle("database-explorer-divider"))
        .child(queries)
    }

    /// The server, and its objects while there is a connection.
    fn render_column(&self, cx: &mut Context<Self>) -> Div {
        panel()
            .bg(ui::leading())
            .debug_selector(|| "database-explorer".into())
            .flex_none()
            .flex()
            .flex_col()
            .w(self.explorer.width)
            .max_w(relative(MAX_SHARE))
            .pt_2()
            .children(self.picker.clone().map(|picker| div().px_2().child(picker)))
            .map(|column| {
                if self.link.is_on() {
                    column
                        .child(self.render_search(cx))
                        .children(self.render_explorer_trouble(cx))
                        .child(self.render_tree(cx))
                } else {
                    column.child(self.render_offline(cx))
                }
            })
    }

    /// Without a connection: how to have one.
    fn render_offline(&self, cx: &mut Context<Self>) -> Div {
        let column = v_flex().px_4().py_3().gap_2();
        if let Link::Connecting { connection, .. } = &self.link {
            return column
                .child(connecting_line(&connection.server))
                .child(h_flex().child(self.render_cancel(cx)));
        }
        let connect = match self.trouble {
            Some(Trouble::Lost(_)) => t("Reconnect"),
            _ => t("Connect"),
        };
        column
            .child(
                div()
                    .text_sm()
                    .text_color(ui::muted())
                    .child(t("Not connected")),
            )
            .child(
                h_flex()
                    .gap_2()
                    .children(self.connection.clone().map(|connection| {
                        Button::new("database-connect-server")
                            .debug_selector(|| "database-connect-server".into())
                            .primary()
                            .xsmall()
                            .label(connect)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.connect_saved(connection.clone(), window, cx);
                            }))
                    }))
                    .child(
                        Button::new("database-connections")
                            .debug_selector(|| "database-connections".into())
                            .ghost()
                            .xsmall()
                            .label(t("Connections…"))
                            .on_click(cx.listener(|this, _, _, cx| this.pick(cx))),
                    ),
            )
    }

    pub(in super::super) fn render_cancel(&self, cx: &mut Context<Self>) -> Button {
        Button::new("database-connect-cancel")
            .debug_selector(|| "database-connect-cancel".into())
            .ghost()
            .xsmall()
            .label(t("Cancel"))
            .on_click(cx.listener(|this, _, _, cx| this.cancel_link(cx)))
    }

    fn render_search(&self, cx: &mut Context<Self>) -> Div {
        let explorer = &self.explorer;
        let filter = ui::field()
            .debug_selector(|| "database-explorer-filter".into())
            .flex_1()
            .min_w_0()
            .h(rems(30. / 16.))
            .px_2()
            .child(Icon::new(IconName::Search).xsmall().text_color(ui::faint()))
            .child(
                Input::new(&explorer.filter)
                    .appearance(false)
                    .xsmall()
                    .cleanable(true),
            );
        let refresh = Button::new("database-explorer-refresh")
            .debug_selector(|| "database-explorer-refresh".into())
            .ghost()
            .xsmall()
            .icon(Icon::new(IconName::RefreshCw))
            .tooltip(t("Refresh"))
            .disabled(explorer.link.is_none())
            .on_click(cx.listener(|this, _, _, cx| this.refresh_explorer(None, cx)));
        h_flex()
            .flex_none()
            .gap_1()
            .px_2()
            .py_2()
            .child(filter)
            .child(self.render_search_button(cx))
            .child(self.render_activity_button(cx))
            .child(refresh)
    }

    fn render_explorer_trouble(&self, cx: &mut Context<Self>) -> Option<Div> {
        let problem = self.explorer.trouble.as_ref()?;
        let reconnect = Button::new("database-explorer-reconnect")
            .debug_selector(|| "database-explorer-reconnect".into())
            .outline()
            .xsmall()
            .label(t("Reconnect"))
            .on_click(cx.listener(|this, _, _, cx| this.connect_explorer(cx)));
        Some(
            ui::card()
                .flex_none()
                .mx_2()
                .mb_1()
                .p_2()
                .gap_1()
                .text_xs()
                .border_color(ui::warning().opacity(0.35))
                .child(t(
                    "The explorer has no connection to the server. The script keeps its own.",
                ))
                .child(
                    div()
                        .id("database-explorer-problem")
                        .max_h(rems(6.))
                        .overflow_y_scroll()
                        .text_color(ui::muted())
                        .child(problem.detail.clone()),
                )
                .child(h_flex().child(reconnect)),
        )
    }

    fn render_tree(&self, cx: &mut Context<Self>) -> AnyElement {
        let explorer = &self.explorer;
        let view = cx.weak_entity();
        let body = if explorer.rows.is_empty() {
            div()
                .debug_selector(|| "database-tree-unmatched".into())
                .p_4()
                .text_xs()
                .text_color(ui::muted())
                .child(t("Nothing open here matches the filter."))
                .into_any_element()
        } else {
            uniform_list(
                "database-tree-rows",
                explorer.rows.len(),
                cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                    let rows = this.explorer.rows.clone();
                    range
                        .map(|at| this.render_tree_row(at, &rows[at], cx))
                        .collect::<Vec<_>>()
                }),
            )
            .size_full()
            .px_2()
            .pb_2()
            .track_scroll(&explorer.scroll)
            .into_any_element()
        };
        div()
            .id("database-tree")
            .track_focus(&explorer.focus)
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::select_prev))
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::fold))
            .on_action(cx.listener(Self::unfold))
            .on_action(cx.listener(Self::open_selected))
            .relative()
            .flex_1()
            .min_h_0()
            // Off the nodes there is no menu; a node's own handler, later in
            // the bubble phase, takes it back.
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                if event.button == MouseButton::Right {
                    this.explorer.selected = None;
                    cx.notify();
                }
            }))
            .child(body)
            .vertical_scrollbar(&explorer.scroll)
            .context_menu(move |menu, window, cx| match view.upgrade() {
                Some(pane) => {
                    let Some((entry, system)) = pane.read(cx).pointed_node() else {
                        return menu;
                    };
                    let opened = cx.entity();
                    pane.update(cx, |pane, cx| pane.menu_opened(&opened, cx));
                    let can = Can {
                        read: pane.read(cx).has_explorer(),
                        switch: pane.read(cx).query().is_ready(),
                    };
                    node_menu(menu, &view, &entry, system, can, window, cx)
                }
                None => menu,
            })
            .into_any_element()
    }

    fn render_tree_row(&self, at: usize, row: &Row, cx: &mut Context<Self>) -> AnyElement {
        let say = |name: &'static str| {
            shell(format!("{name}-{at}").into(), row.depth, false)
                .debug_selector(move || name.into())
                .text_color(ui::muted())
        };
        let entry = match &row.item {
            Item::Node(entry) => entry,
            Item::Loading => {
                return say("database-tree-loading")
                    .child(Spinner::new().xsmall())
                    .child(t("Loading…"))
                    .into_any_element();
            }
            Item::Empty => {
                return say("database-tree-empty")
                    .text_color(ui::faint())
                    .child(t("Nothing here"))
                    .into_any_element();
            }
            Item::Failed(error) => {
                let folder = row.parent.clone();
                let tip = format!("{error}\n{}", t("Click to retry"));
                return say("database-tree-failed")
                    .text_color(ui::danger())
                    .cursor_pointer()
                    .child(Icon::new(IconName::RefreshCw).xsmall())
                    .child(div().flex_1().min_w_0().truncate().child(preview(error)))
                    .when(self.open_menu.is_none(), |row| {
                        row.tooltip(move |window, cx| Tip::of(tip.clone(), window, cx))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(folder) = &folder {
                            this.retry(folder, cx);
                        }
                    }))
                    .into_any_element();
            }
        };
        let opens = entry.opens();
        let open = opens && self.explorer.expanded.contains(&entry.key);
        let selected = self.explorer.selected.as_ref() == Some(&entry.key);
        let (icon, tint) = icon(entry.node.kind(), open);
        let real = entry.node.kind() == Kind::Database && has_real_data(&entry.node.name);
        let is_down = entry.node.is_down();
        let (icon, tint, ink, look) = if real {
            (
                IconName::TriangleAlert,
                ui::warning(),
                ui::warning(),
                "warned",
            )
        } else if is_down {
            (icon, ui::faint(), ui::faint(), "dimmed")
        } else {
            (icon, tint, ui::fg(), "plain")
        };
        let (text, detail) = (preview(&entry.text()), preview(detail(&entry.node)));
        let tip = if detail.is_empty() {
            text.clone()
        } else {
            format!("{text}\n{detail}")
        };
        let tip = match real {
            true => format!("{tip}\n{}", t("A temporary copy with the real data")),
            false => tip,
        };
        let selector = |part: &str| {
            let selector = format!("database-{part}-{}", entry.node.label());
            move || selector
        };
        let (chevron, click, menu) = (entry.clone(), entry.clone(), entry.key.clone());
        shell(entry.key.clone().into(), row.depth, selected)
            .debug_selector(selector("node"))
            .cursor_pointer()
            .child(
                div()
                    .id("chevron")
                    .debug_selector(selector("chevron"))
                    .flex_none()
                    .w(rems(14. / 16.))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(opens, |d| {
                        d.child(
                            Icon::new(if open {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .xsmall()
                            .text_color(ui::faint()),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.explorer.selected = Some(chevron.key.clone());
                            this.toggle(&chevron, cx);
                        }))
                    }),
            )
            .child(Icon::new(icon).small().text_color(tint))
            .child(
                div()
                    .debug_selector(selector(look))
                    .min_w_0()
                    .truncate()
                    .text_color(ink)
                    .when(selected, |d| d.font_weight(FontWeight::MEDIUM))
                    .child(text),
            )
            .child(
                div()
                    // A long name leaves a state its place, and no state takes
                    // the name's.
                    .when(is_down, |state| state.flex_none().max_w(relative(0.45)))
                    .when(!is_down, |detail| detail.flex_1().min_w_0())
                    .truncate()
                    .text_xs()
                    .text_color(ui::muted())
                    .child(detail),
            )
            .when(self.open_menu.is_none(), |row| {
                row.tooltip(move |window, cx| Tip::of(tip.clone(), window, cx))
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, window, cx| {
                    this.explorer.selected = Some(menu.clone());
                    this.explorer.focus.focus(window, cx);
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.click_row(&click, event.click_count(), window, cx);
            }))
            .into_any_element()
    }

    /// The one selected, and whether it is a system database.
    fn pointed_node(&self) -> Option<(Rc<Entry>, bool)> {
        let row = &self.explorer.rows[self.explorer.selected_row()?];
        Some((row.entry()?.clone(), row.is_system()))
    }
}

/// A row's tooltip, which the tests find.
struct Tip(AnyView);

impl Tip {
    fn of(text: String, window: &mut Window, cx: &mut App) -> AnyView {
        let tip = ui::tooltip(text).build(window, cx);
        cx.new(|_| Self(tip)).into()
    }
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .debug_selector(|| "database-tip".into())
            .child(self.0.clone())
    }
}

/// What the explorer and the shown query can do now.
#[derive(Clone, Copy)]
struct Can {
    /// Ask the server.
    read: bool,
    /// Go to another database.
    switch: bool,
}

/// What can be done with a node.
fn node_menu(
    menu: PopupMenu,
    view: &WeakEntity<DatabaseView>,
    entry: &Rc<Entry>,
    system: bool,
    can: Can,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let node = &entry.node;
    let unread = !can.read;
    let item = {
        let view = view.clone();
        move |label: &'static str, act: Act| {
            let view = view.clone();
            PopupMenuItem::new(t(label)).on_click(move |_, window, cx| {
                let _ = view.update(cx, |view, cx| act(view, window, cx));
            })
        }
    };
    let mut menu = menu.min_w(rems(220. / 16.).to_pixels(window.rem_size()));
    if let Some(view) = view.upgrade() {
        menu = menu.action_context(view.read(cx).explorer.focus.clone());
    }
    if node.kind() == Kind::Database {
        return database_menu(menu, item, entry, system, can, window, cx);
    }
    for template in for_folder(node) {
        let sql = template.text(node);
        let act: Act =
            Box::new(move |this, window, cx| this.insert_script(sql.clone(), window, cx));
        menu = menu.item(item(new(*template), act));
    }
    if entry.has_rows() {
        let top = node.clone();
        let act: Act = Box::new(move |this, window, cx| this.select_top(&top, window, cx));
        menu = menu.item(item("Select top 1000 rows", act));
    }
    if let (Kind::Table, Some(sql), Some(database)) =
        (node.kind(), node.select_top(EDITED), node.database.clone())
    {
        let act: Act = Box::new(move |this, window, cx| {
            this.edit_rows(sql.clone(), database.clone(), window, cx);
        });
        menu = menu.item(item("Edit top 200 rows", act).disabled(unread));
    }
    if let (Kind::Table, Some(database)) = (node.kind(), &node.database) {
        let (database, table) = (database.clone(), node.clone());
        let act: Act = Box::new(move |this, window, cx| {
            let (schema, name) = (table.schema.clone(), table.name.clone());
            this.open_design(database.clone(), schema, name, window, cx);
        });
        menu = menu.item(item("Design…", act));
    }
    if !node.script_as().is_empty() {
        menu = script_menu(menu, item.clone(), node, unread, window, cx);
    }
    if !node.sql_name().is_empty() {
        menu = menu.separator().item(item("Copy name", copy_name(node)));
    }
    if let (Kind::Table, Some(database)) = (node.kind(), &node.database) {
        let (database, table) = (database.clone(), (node.schema.clone(), node.name.clone()));
        let act: Act = Box::new(move |this, window, cx| {
            this.open_diagram(database.clone(), Some(table.clone()), window, cx);
        });
        menu = menu.item(item("Diagram of its relations", act).disabled(unread));
    }
    for (at, (label, form)) in forms(node).into_iter().enumerate() {
        if at == 0 {
            menu = menu.separator();
        }
        menu = menu.item(item(label, open_form(form)));
    }
    if node.kind() == Kind::Folder(Folder::Databases) {
        let act: Act = Box::new(|this, window, cx| this.open_anonymizer(None, window, cx));
        menu = menu.item(item("Anonymize a copy…", act));
    }
    if matches!(node.kind(), Kind::Folder(_)) {
        menu = menu
            .separator()
            .item(item("Refresh", refresh(entry)).disabled(unread));
    }
    menu
}

/// What can be done with a database.
fn database_menu(
    mut menu: PopupMenu,
    item: impl Fn(&'static str, Act) -> PopupMenuItem + Clone + 'static,
    entry: &Rc<Entry>,
    system: bool,
    can: Can,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let node = &entry.node;
    let unread = !can.read;
    for group in choices(node, system) {
        // First of all, or after another, it adds nothing.
        menu = menu.separator();
        for choice in group {
            let (of, database) = (node.clone(), node.name.clone());
            menu = match choice {
                Choice::Open(label, form) => menu.item(item(label, open_form(form))),
                Choice::NewQuery => {
                    let act: Act = Box::new(move |this, window, cx| {
                        let blank = String::new();
                        this.open_in_new_query(blank, Some(database.clone()), window, cx);
                    });
                    menu.item(item("New query", act))
                }
                Choice::Use => {
                    let act: Act = Box::new(move |this, _, cx| this.use_database(&of, cx));
                    menu.item(item("Use this database", act).disabled(!can.switch))
                }
                Choice::ScriptAs => script_menu(menu, item.clone(), node, unread, window, cx),
                Choice::Tasks => {
                    let item = item.clone();
                    menu.submenu(t("Tasks"), window, cx, move |mut menu, _, _| {
                        for group in tasks(&of, system) {
                            menu = menu.separator();
                            for (label, form, ready) in group {
                                menu = menu.item(item(label, open_form(form)).disabled(!ready));
                            }
                        }
                        menu
                    })
                }
                Choice::Anonymize => {
                    let act: Act = Box::new(move |this, window, cx| {
                        this.open_anonymizer(Some(database.clone()), window, cx);
                    });
                    menu.item(item("Anonymize a copy…", act))
                }
                Choice::Diagram => {
                    let act: Act = Box::new(move |this, window, cx| {
                        this.open_diagram(database.clone(), None, window, cx);
                    });
                    menu.item(item("Diagram…", act).disabled(unread))
                }
                Choice::Search => {
                    let act: Act = Box::new(move |this, window, cx| {
                        this.open_search(Some(database.clone()), None, window, cx);
                    });
                    menu.item(item("Search in the code…", act))
                }
                Choice::Copy => menu.item(item("Copy name", copy_name(node))),
                Choice::Refresh => menu.item(item("Refresh", refresh(entry)).disabled(unread)),
                Choice::Properties => {
                    let act: Act = Box::new(move |this, window, cx| {
                        this.open_properties(database.clone(), window, cx);
                    });
                    menu.item(item("Properties…", act))
                }
            };
        }
    }
    menu
}

/// The "Script as" of a node.
fn script_menu(
    menu: PopupMenu,
    item: impl Fn(&'static str, Act) -> PopupMenuItem + 'static,
    node: &Node,
    unread: bool,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let node = node.clone();
    menu.submenu(t("Script as"), window, cx, move |menu, _, _| {
        node.script_as().iter().fold(menu, |menu, what| {
            let ready = matches!(node.script_for(*what), Script::Ready(_));
            let (of, what) = (node.clone(), *what);
            let act: Act = Box::new(move |this, window, cx| {
                this.script_node(&of, what, window, cx);
            });
            menu.item(item(label(what), act).disabled(!ready && unread))
        })
    })
}

fn copy_name(node: &Node) -> Act {
    let name = node.sql_name();
    Box::new(move |_, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(name.clone()));
    })
}

fn open_form(form: Form) -> Act {
    Box::new(move |this, window, cx| this.open_form(form.clone(), window, cx))
}

/// Read again what is open from `entry` down, and how a database is.
fn refresh(entry: &Rc<Entry>) -> Act {
    let entry = entry.clone();
    Box::new(move |this, _, cx| this.refresh_explorer(Some(&entry.key), cx))
}
