//! Which database a query runs in: the button beside Run and the list it
//! opens, read as the explorer reads it, on the explorer's connection.

use gentle_core::i18n::{Language, tr};
use gentle_core::sql::catalog::{self, Children, Node};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::view::DatabaseView;
use crate::shared::i18n::{language, sync_placeholder, t};
use crate::shared::ui;

actions!(
    database_picker,
    [PrevDatabase, NextDatabase, UseDatabase, ClosePicker]
);

const CONTEXT: &str = "GentleDatabasePicker";
const SEARCH: &str = "Search databases";

pub(super) fn bind_keys(cx: &mut App) {
    // The search field has the keyboard, and its own meaning for these.
    let context = Some("GentleDatabasePicker > Input");
    cx.bind_keys([
        KeyBinding::new("up", PrevDatabase, context),
        KeyBinding::new("down", NextDatabase, context),
        KeyBinding::new("enter", UseDatabase, context),
        KeyBinding::new("escape", ClosePicker, context),
    ]);
}

#[derive(Clone, Default)]
struct Found {
    user: Vec<Node>,
    system: Vec<Node>,
}

pub(super) struct Databases {
    pub(super) open: bool,
    /// The last answer, shown while it is read again.
    found: Found,
    /// Why they couldn't be read.
    error: Option<String>,
    /// Dropping it ignores the answer.
    reading: Option<Task<()>>,
    search: Entity<InputState>,
    search_language: Language,
    /// Among the ones that can be chosen.
    cursor: usize,
    scroll: ScrollHandle,
    _typed: Subscription,
}

impl Databases {
    pub(super) fn new(window: &mut Window, cx: &mut Context<DatabaseView>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t(SEARCH)));
        Self {
            open: false,
            found: Found::default(),
            error: None,
            reading: None,
            search_language: language(),
            cursor: 0,
            scroll: ScrollHandle::new(),
            _typed: cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.databases.cursor = 0;
                    cx.notify();
                }
            }),
            search,
        }
    }

    pub(super) fn sync_language(&mut self, window: &mut Window, cx: &mut App) {
        let seen = &mut self.search_language;
        sync_placeholder(&self.search, SEARCH, seen, window, cx);
    }

    /// What the search leaves: the person's own, then the system's.
    fn matching(&self, cx: &App) -> Found {
        let typed = self.search.read(cx).value().trim().to_lowercase();
        let left = |nodes: &[Node]| {
            let nodes = nodes.iter().cloned();
            nodes
                .filter(|node| node.name.to_lowercase().contains(&typed))
                .collect()
        };
        Found {
            user: left(&self.found.user),
            system: left(&self.found.system),
        }
    }

    /// Of the ones that can be opened, as last read.
    pub(super) fn names(&self) -> Vec<String> {
        let all = self.found.user.iter().chain(&self.found.system);
        let open = all.filter(|node| node.use_script().is_some());
        open.map(|node| node.name.clone()).collect()
    }

    /// The ones that can be chosen, in the order they are listed.
    fn choices(&self, cx: &App) -> Vec<Node> {
        let Found { user, system } = self.matching(cx);
        let all = user.into_iter().chain(system);
        all.filter(|node| node.use_script().is_some()).collect()
    }
}

impl DatabaseView {
    fn open_databases(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.databases.open || !self.query().is_ready() {
            return;
        }
        self.databases.open = true;
        let search = self.databases.search.clone();
        search.update(cx, |search, cx| {
            search.set_value("", window, cx);
            search.focus(window, cx);
        });
        self.point_at_current(cx);
        self.read_databases(cx);
        cx.notify();
    }

    pub(super) fn close_databases(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.databases.open) {
            return;
        }
        if self.databases.search.focus_handle(cx).is_focused(window) {
            self.focus_content(window, cx);
        }
        cx.notify();
    }

    fn point_at_current(&mut self, cx: &App) {
        let current = self.query().database.as_deref();
        let at = (self.databases.choices(cx).iter())
            .position(|node| current == Some(node.name.as_str()));
        self.databases.cursor = at.unwrap_or_default();
    }

    /// The explorer's two folders of databases, one after the other: the first
    /// answer has the second folder.
    pub(super) fn read_databases(&mut self, cx: &mut Context<Self>) {
        self.databases.error = None;
        self.databases.reading = Some(cx.spawn(async move |this, cx| {
            let [folder, ..] = &catalog::root()[..] else {
                return;
            };
            let read = async |folder: &Node, cx: &mut AsyncApp| {
                let Children::Query(sql) = folder.children() else {
                    return Err(None);
                };
                let answer = this.update(cx, |this, cx| this.ask_explorer(sql, cx));
                let Ok(Some(answer)) = answer else {
                    return Err(None);
                };
                match answer.recv().await {
                    Ok(Ok(rows)) => Ok(folder.parse(&rows)),
                    Ok(Err(message)) => Err(Some(message.text)),
                    // Its connection died, and the explorer says why.
                    Err(_) => Err(None),
                }
            };
            let found = async {
                let mut user = read(folder, cx).await?;
                if user.is_empty() {
                    return Err(None);
                }
                let system = user.remove(0);
                let system = read(&system, cx).await?;
                Ok(Found { user, system })
            }
            .await;
            let _ = this.update(cx, |this, cx| {
                this.databases.reading = None;
                match found {
                    Ok(found) => {
                        this.databases.found = found;
                        if this.databases.search.read(cx).value().is_empty() {
                            this.point_at_current(cx);
                        }
                    }
                    Err(why) => {
                        let unknown = "The databases couldn't be read.";
                        this.databases.error = Some(why.unwrap_or_else(|| t(unknown).into()));
                    }
                }
                cx.notify();
            });
        }));
    }

    fn move_cursor(&mut self, forward: bool, cx: &mut Context<Self>) {
        let choices = self.databases.choices(cx);
        if choices.is_empty() {
            return;
        }
        let step = if forward { 1 } else { choices.len() - 1 };
        self.databases.cursor = (self.databases.cursor + step) % choices.len();
        let Found { user, system } = self.databases.matching(cx);
        let chosen = &choices[self.databases.cursor];
        if let Some(at) = user.iter().chain(&system).position(|node| node == chosen) {
            // Each list has its heading.
            let headings = 1 + usize::from(at >= user.len() && !user.is_empty());
            self.databases.scroll.scroll_to_item(at + headings);
        }
        cx.notify();
    }

    fn choose_database(&mut self, node: &Node, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sql) = node.use_script() else {
            return;
        };
        let (id, current) = (self.query().id, self.query().database.clone());
        self.close_databases(window, cx);
        if current.as_ref() != Some(&node.name) {
            self.run_quietly(id, &sql, cx);
        }
    }

    pub(super) fn render_database_picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.query();
        let switching = query
            .run
            .as_ref()
            .is_some_and(super::query::Run::is_switching);
        let name = match &query.database {
            Some(name) => name.clone(),
            None => t("The login's own").into(),
        };
        let trigger = Button::new("database-picker")
            .debug_selector(|| "database-picker".into())
            .outline()
            .small()
            .icon(Icon::new(IconName::Database))
            .tooltip(t("The database this query runs in"))
            .loading(switching)
            .disabled(!query.is_ready() && !switching)
            .child(
                div()
                    .max_w(rems(self.picker_width() / 16.))
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(name),
            )
            .dropdown_caret(true);
        let view = cx.entity();
        let weak = cx.weak_entity();
        Popover::new("database-picker-popover")
            .trigger(trigger)
            .open(self.databases.open)
            .track_focus(&self.databases.search.focus_handle(cx))
            .on_open_change(move |open, window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if *open {
                        this.open_databases(window, cx);
                    } else {
                        this.close_databases(window, cx);
                    }
                });
            })
            .appearance(false)
            .content(move |_, _, cx| view.update(cx, |this, cx| this.render_databases(cx)))
    }

    fn render_databases(&self, cx: &mut Context<Self>) -> Div {
        let databases = &self.databases;
        let Found { user, system } = databases.matching(cx);
        let choices = databases.choices(cx);
        let cursor = choices.get(databases.cursor);
        let section = |title: &'static str| {
            div()
                .px_3()
                .pt_2()
                .pb_1()
                .child(ui::section_label(t(title)))
                .into_any_element()
        };
        let nothing = user.is_empty() && system.is_empty();
        let mut rows = Vec::new();
        for (title, nodes) in [("Databases", user), ("System", system)] {
            if !nodes.is_empty() {
                rows.push(section(title));
            }
            rows.extend(
                (nodes.iter()).map(|node| self.render_database(node, cursor == Some(node), cx)),
            );
        }
        let say = |text: String, tone: Hsla| {
            div()
                .px_3()
                .py_2()
                .text_xs()
                .text_color(tone)
                .child(text)
                .into_any_element()
        };
        let state = if let Some(error) = &databases.error {
            Some(say(error.clone(), ui::danger()))
        } else if nothing && databases.reading.is_some() {
            Some(
                h_flex()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .text_xs()
                    .text_color(ui::muted())
                    .child(Spinner::new().xsmall())
                    .child(t("Loading…"))
                    .into_any_element(),
            )
        } else if nothing {
            Some(say(t("No database matches.").into(), ui::muted()))
        } else {
            None
        };
        ui::island(cx)
            .debug_selector(|| "database-picker-list".into())
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &PrevDatabase, _, cx| this.move_cursor(false, cx)))
            .on_action(cx.listener(|this, _: &NextDatabase, _, cx| this.move_cursor(true, cx)))
            .on_action(cx.listener(|this, _: &UseDatabase, window, cx| {
                let choices = this.databases.choices(cx);
                if let Some(node) = choices.get(this.databases.cursor) {
                    this.choose_database(node, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ClosePicker, window, cx| {
                this.close_databases(window, cx);
            }))
            .w(rems(320. / 16.))
            .p(rems(6. / 16.))
            .child(
                ui::field()
                    .child(Icon::new(IconName::Search).xsmall().text_color(ui::faint()))
                    .child(
                        Input::new(&databases.search)
                            .appearance(false)
                            .small()
                            .cleanable(true),
                    ),
            )
            .child(
                v_flex()
                    .id("database-picker-rows")
                    .max_h(rems(320. / 16.))
                    .overflow_y_scroll()
                    .track_scroll(&databases.scroll)
                    .children(rows),
            )
            .children(state)
    }

    fn render_database(&self, node: &Node, pointed: bool, cx: &mut Context<Self>) -> AnyElement {
        let usable = node.use_script().is_some();
        let current = self.query().database.as_ref() == Some(&node.name);
        let (selector, chosen) = (format!("database-option-{}", node.name), node.clone());
        h_flex()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .flex_none()
            .w_full()
            .min_h(rems(32. / 16.))
            .px_3()
            .gap_2()
            .rounded(rems(ui::ISLAND_ROW / 16.))
            .text_size(rems(13. / 16.))
            .text_color(if usable { ui::fg() } else { ui::faint() })
            .when(pointed, |row| row.bg(ui::surface_hover()))
            .when(usable, |row| {
                row.cursor_pointer()
                    .hover(|row| row.bg(ui::surface_hover()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.choose_database(&chosen, window, cx);
                    }))
            })
            .child(
                Icon::new(IconName::Database)
                    .xsmall()
                    .text_color(if usable { ui::muted() } else { ui::faint() }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(current, |name| name.font_weight(FontWeight::SEMIBOLD))
                    .child(node.name.clone()),
            )
            .when(!usable, |row| {
                let state = tr(language(), &node.detail).to_owned();
                row.child(ui::chip(state, ui::muted()).flex_none())
            })
            .when(current, |row| {
                row.child(Icon::new(IconName::Check).xsmall().text_color(ui::accent()))
            })
            .into_any_element()
    }
}
