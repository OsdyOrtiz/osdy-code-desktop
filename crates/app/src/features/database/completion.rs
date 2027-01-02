//! The names and words the script's editor offers while typing: what the
//! query's current database holds, and the language's own words.

use std::rc::Rc;
use std::sync::Arc;

use anyhow::Result;
use gentle_core::sql::complete::{Item, ItemKind, complete, is_whole};
use gentle_core::sql::schema::Schema;
use gpui_kit::component::input::{
    CompletionProvider, EditorState, Enter, Rope, RopeExt as _, ShowCompletions,
    highlight_characters, highlight_contains,
};
use gpui_kit::*;
use lsp_types::{
    CompletionContext, CompletionItem, CompletionResponse, CompletionTextEdit,
    CompletionTriggerKind, Range, TextEdit,
};

use super::names::Names;
use super::view::DatabaseView;
use crate::shared::i18n::t;

actions!(
    database_completion,
    [
        /// Enter and Tab, while the menu is open.
        AcceptCompletion
    ]
);

/// More than anyone reads; the rest comes by typing.
const LIMIT: usize = 200;
/// Room for a `schema.table` and what it is, in px at 100 %.
const WIDTH: f32 = 560.;

pub(super) fn bind_keys(cx: &mut App) {
    let context = Some("GentleDatabaseScript > Input");
    cx.bind_keys([
        KeyBinding::new("ctrl-space", ShowCompletions, context),
        // The menu takes Enter, but lets it go on to write its line too.
        KeyBinding::new("enter", AcceptCompletion, context),
        KeyBinding::new("tab", AcceptCompletion, context),
    ]);
}

struct Provider {
    view: WeakEntity<DatabaseView>,
    /// Its query.
    id: usize,
}

/// Offer them in the editor of the query `id`.
pub(super) fn attach(
    editor: &Entity<EditorState>,
    id: usize,
    window: &Window,
    cx: &mut Context<DatabaseView>,
) {
    let view = cx.weak_entity();
    let max_width = rems(WIDTH / 16.).to_pixels(window.rem_size());
    editor.update(cx, |editor, _| {
        let lsp = editor.lsp_mut();
        lsp.completion_provider = Some(Rc::new(Provider { view, id }));
        lsp.completion_menu.max_width = max_width;
        lsp.set_completion_highlighter(Rc::new(|typed, item| {
            // The menu's word goes back to where it opened: `dbo.cl`.
            let word = typed.rsplit(['.', '[', '"']).next().unwrap_or_default();
            let whole = highlight_contains(word, item);
            match whole.is_empty() {
                true => highlight_characters(word, item),
                false => whole,
            }
        }));
    });
}

impl Provider {
    fn schema(&self, cx: &App) -> Arc<Schema> {
        let names = self.view.upgrade().and_then(|view| {
            let view = view.read(cx);
            let query = view.queries.iter().find(|query| query.id == self.id)?;
            match view.names(query.database.as_deref()?)? {
                Names::Ready { schema, .. } => Some(schema.clone()),
                Names::Loading | Names::Failed => None,
            }
        });
        names.unwrap_or_default()
    }
}

impl CompletionProvider for Provider {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        trigger: CompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        let (schema, text) = (self.schema(cx), text.clone());
        let asked = trigger.trigger_kind == CompletionTriggerKind::INVOKED;
        // The editor drops the answers to what isn't there any more.
        cx.background_executor().spawn(async move {
            let script = text.to_string();
            let found = complete(&script, offset, &schema, LIMIT);
            let typed = &script[found.range.clone()];
            // Enter after a word already whole is a new line.
            if !asked && is_whole(typed, &found) {
                return Ok(CompletionResponse::Array(Vec::new()));
            }
            let range = Range {
                start: text.offset_to_position(found.range.start),
                end: text.offset_to_position(found.range.end),
            };
            let items = found.items.into_iter().map(|item| offer(item, range));
            Ok(CompletionResponse::Array(items.collect()))
        })
    }

    /// While a word is typed, not when text comes in at once.
    fn is_completion_trigger(&self, _: usize, new_text: &str, cx: &mut App) -> bool {
        let view = self.view.upgrade();
        if view.is_some_and(|view| view.read(cx).offers_words(self.id)) {
            return false;
        }
        let mut chars = new_text.chars();
        let (Some(c), None) = (chars.next(), chars.next()) else {
            return false;
        };
        c.is_alphanumeric() || matches!(c, '_' | '#' | '$' | '.' | '[' | '@')
    }
}

/// The menu draws no icons: the detail says what it is.
fn offer(item: Item, range: Range) -> CompletionItem {
    let kind = match item.kind {
        ItemKind::Keyword | ItemKind::Column | ItemKind::Variable => None,
        ItemKind::Function => Some("function"),
        ItemKind::Schema => Some("schema"),
        ItemKind::Table => Some("table"),
        ItemKind::View => Some("view"),
        ItemKind::Procedure => Some("procedure"),
        ItemKind::TableFunction => Some("table function"),
        ItemKind::ScalarFunction => Some("scalar function"),
    };
    let detail = match (kind, item.detail) {
        (None, detail) => detail,
        (Some(kind), detail) if detail.is_empty() => t(kind).to_owned(),
        (Some(kind), detail) => format!("{} · {detail}", t(kind)),
    };
    CompletionItem {
        label: item.label,
        detail: (!detail.is_empty()).then_some(detail),
        text_edit: Some(CompletionTextEdit::Edit(TextEdit {
            range,
            new_text: item.insert,
        })),
        ..CompletionItem::default()
    }
}

impl DatabaseView {
    pub(super) fn accept_completion(
        &mut self,
        _: &AcceptCompletion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = self.query().script.editor.clone();
        let accepted = editor.focus_handle(cx).is_focused(window)
            && editor.update(cx, |editor, cx| {
                let enter = Enter {
                    secondary: false,
                    shift: false,
                };
                editor.completion_menu_state().open
                    && editor.route_overlay_action(Box::new(enter), window, cx)
            });
        if accepted {
            // Or Tab would also indent, and Enter break the line.
            cx.stop_propagation();
        } else {
            cx.propagate();
        }
    }
}

#[cfg(test)]
mod tests;
