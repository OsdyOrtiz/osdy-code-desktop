//! The filter over a result's grid: the rows that contain its text, looked for
//! off the window's thread, as there can be a hundred thousand.

use std::sync::Arc;
use std::time::Duration;

use gentle_core::i18n::Language;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::table::TableState;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::*;

use super::results::Grid;
use super::view::{DatabaseView, GRID};
use crate::shared::i18n::{language, sync_placeholder, t};
use crate::shared::ui;

actions!(database_filter, [FindRows, ClearFilter]);

const CONTEXT: &str = "GentleDatabaseFilter";
const HINT: &str = "Filter rows…";
/// How long typing rests before the rows are looked for.
const REST: Duration = Duration::from_millis(150);

pub(super) fn bind_keys(cx: &mut App) {
    let find = if cfg!(target_os = "macos") {
        "cmd-f"
    } else {
        "ctrl-f"
    };
    cx.bind_keys([
        KeyBinding::new(find, FindRows, Some(GRID)),
        KeyBinding::new("escape", ClearFilter, Some("GentleDatabaseFilter > Input")),
    ]);
}

/// The rows that are left, by their place in the result, and for what text.
#[derive(Clone)]
pub(super) struct Left {
    pub(super) text: String,
    pub(super) rows: Arc<Vec<usize>>,
}

pub(super) struct Filter {
    pub(super) field: Entity<InputState>,
    hint_language: Language,
    /// Counts the times its text, or the rows that are seen and their order,
    /// changed.
    pub(super) changes: usize,
    /// Dropping it ignores the answer.
    looking: Option<Task<()>>,
    _typed: Subscription,
}

impl Filter {
    /// Over the result `at` of the query `id`.
    pub(super) fn new(
        id: usize,
        at: usize,
        window: &mut Window,
        cx: &mut Context<DatabaseView>,
    ) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(t(HINT)));
        Self {
            hint_language: language(),
            changes: 0,
            looking: None,
            _typed: cx.subscribe(&field, move |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.look_for_rows(id, at, cx);
                }
            }),
            field,
        }
    }

    /// What it looks for.
    pub(super) fn text(&self, cx: &App) -> String {
        self.field.read(cx).value().trim().to_owned()
    }

    /// Ignore what it is finding.
    pub(super) fn stop_looking(&mut self) {
        self.looking = None;
    }

    pub(super) fn sync_language(&mut self, window: &mut Window, cx: &mut App) {
        let seen = &mut self.hint_language;
        sync_placeholder(&self.field, HINT, seen, window, cx);
    }
}

/// Show other rows in the grid, or in another order, from its start. Nothing
/// stays selected: its place is another's.
pub(super) fn rearrange(
    grid: &Entity<TableState<Grid>>,
    cx: &mut App,
    with: impl FnOnce(&mut Grid),
) {
    grid.update(cx, |grid, cx| {
        with(grid.delegate_mut());
        grid.clear_selection(cx);
        grid.scroll_to_row(0, cx);
        cx.notify();
    });
}

impl DatabaseView {
    pub(super) fn look_for_rows(&mut self, id: usize, at: usize, cx: &mut Context<Self>) {
        let Some(drawn) = (self.query_by_id(id)).and_then(|query| query.results.drawn(at)) else {
            return;
        };
        let (grid, filter) = (drawn.grid.clone(), &mut drawn.filter);
        let text = filter.text(cx);
        filter.changes += 1;
        cx.notify();
        if text.is_empty() {
            filter.stop_looking();
            return rearrange(&grid, cx, |grid| grid.leave(None));
        }
        let set = grid.read(cx).delegate().part().set;
        // The one before, still looking, is dropped with its answer.
        filter.looking = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REST).await;
            let found = cx.background_spawn(async move {
                let rows = Arc::new(set.matching(&text));
                Left { text, rows }
            });
            let left = found.await;
            let _ = this.update(cx, |this, cx| {
                let query = this.query_by_id(id);
                if let Some(drawn) = query.and_then(|query| query.results.drawn(at)) {
                    drawn.filter.changes += 1;
                }
                rearrange(&grid, cx, |grid| grid.leave(Some(left)));
                cx.notify();
            });
        }));
    }

    pub(super) fn clear_filter(
        &mut self,
        _: &ClearFilter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query = self.query();
        let (id, at) = (query.id, query.results.shown);
        let Some(field) = query.results.filter_field() else {
            return;
        };
        field.update(cx, |field, cx| field.set_value("", window, cx));
        self.look_for_rows(id, at, cx);
        if let Some(grid) = self.query().results.grid() {
            grid.focus_handle(cx).focus(window, cx);
        }
    }

    pub(super) fn find_rows(&mut self, _: &FindRows, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(field) = self.query().results.filter_field() {
            field.update(cx, |field, cx| field.focus(window, cx));
        }
    }

    pub(super) fn render_filter(&self, cx: &mut Context<Self>) -> Option<Div> {
        let field = self.query().results.filter_field()?;
        let width = if self.is_results_tight() { 120. } else { 180. };
        Some(
            ui::field()
                .debug_selector(|| "database-filter".into())
                .key_context(CONTEXT)
                .on_action(cx.listener(Self::clear_filter))
                .flex_shrink(1.)
                .min_w(rems(80. / 16.))
                .w(rems(width / 16.))
                .h(rems(26. / 16.))
                .px_2()
                .child(Icon::new(IconName::Search).xsmall().text_color(ui::faint()))
                .child(
                    Input::new(&field)
                        .appearance(false)
                        .xsmall()
                        .cleanable(true),
                ),
        )
    }
}
