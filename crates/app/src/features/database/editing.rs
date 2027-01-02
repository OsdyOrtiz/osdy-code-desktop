//! What the script's editor does beyond typing: commenting and formatting, and
//! showing in the toolbar and the context menu what the kit's editor already
//! has.

use gentle_core::sql::edit;
use gpui_kit::assets::IconName;
use gpui_kit::base::input::{
    Copy, Cut, Indent, Outdent, Paste, Redo, Replace, Search, SelectAll, Undo,
};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::EditorState;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Icon, Sizable as _, WindowExt as _, h_flex};
use gpui_kit::*;

use super::functions::ShowFunctions;
use super::view::{DatabaseView, RunScript};
use crate::shared::i18n::t;
use crate::shared::ui;

actions!(
    database_script,
    [
        ToggleComment,
        /// Lay out the selection's lines, or everything.
        FormatScript
    ]
);

/// Around the script's editor.
pub(super) const CONTEXT: &str = "GentleDatabaseScript";

pub(super) fn bind_keys(cx: &mut App) {
    let toggle = if cfg!(target_os = "macos") {
        "cmd-/"
    } else {
        "ctrl-/"
    };
    let context = Some("GentleDatabaseScript > Input");
    cx.bind_keys([
        KeyBinding::new(toggle, ToggleComment, context),
        KeyBinding::new("shift-alt-f", FormatScript, context),
    ]);
}

/// The toolbar's buttons.
#[derive(Clone, Copy)]
enum Tool {
    Undo,
    Redo,
    Comment,
    Format,
    Find,
}

impl Tool {
    const ALL: [Self; 5] = [
        Self::Undo,
        Self::Redo,
        Self::Comment,
        Self::Format,
        Self::Find,
    ];

    fn id(self) -> &'static str {
        match self {
            Self::Undo => "database-undo",
            Self::Redo => "database-redo",
            Self::Comment => "database-comment",
            Self::Format => "database-format",
            Self::Find => "database-find",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::Undo => IconName::Undo2,
            Self::Redo => IconName::Redo2,
            Self::Comment => IconName::MessageSquare,
            Self::Format => IconName::ListIndentIncrease,
            Self::Find => IconName::Search,
        }
    }

    fn label(self) -> &'static str {
        t(match self {
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::Comment => "Comment / uncomment",
            Self::Format => "Format",
            Self::Find => "Find and replace",
        })
    }

    fn shortcut(self) -> &'static str {
        match self {
            Self::Undo => ui::platform_shortcut("⌘Z", "Ctrl+Z"),
            Self::Redo => ui::platform_shortcut("⌘⇧Z", "Ctrl+Y"),
            Self::Comment => ui::platform_shortcut("⌘/", "Ctrl+/"),
            Self::Format => ui::platform_shortcut("⇧⌥F", "Shift+Alt+F"),
            Self::Find => ui::platform_shortcut("⌘F", "Ctrl+F"),
        }
    }
}

/// One replacement is one step of undo.
fn replace(
    editor: &mut EditorState,
    edit: edit::Edit,
    window: &mut Window,
    cx: &mut Context<EditorState>,
) {
    editor.set_selected_range(edit.range, cx);
    editor.replace(edit.text, window, cx);
    editor.set_selected_range(edit.selection, cx);
}

impl DatabaseView {
    /// The shortcut and the menu: not from the search panel's own fields.
    pub(super) fn on_toggle_comment(
        &mut self,
        _: &ToggleComment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = self.query().script.editor.clone();
        if editor.focus_handle(cx).is_focused(window) {
            self.toggle_comment(window, cx);
        } else {
            cx.propagate();
        }
    }

    fn toggle_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.query().script.editor.clone();
        editor.update(cx, |editor, cx| {
            let script = editor.text().to_string();
            let Some(edit) = edit::toggle_comment(&script, editor.selected_range()) else {
                return;
            };
            replace(editor, edit, window, cx);
        });
    }

    pub(super) fn on_format_script(
        &mut self,
        _: &FormatScript,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = self.query().script.editor.clone();
        if editor.focus_handle(cx).is_focused(window) {
            self.format_script(window, cx);
        } else {
            cx.propagate();
        }
    }

    fn format_script(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.query().script.editor.clone();
        let read = editor.update(cx, |editor, cx| {
            let script = editor.text().to_string();
            let Some(edit) = edit::format(&script, editor.selected_range()) else {
                return false;
            };
            if script[edit.range.clone()] != edit.text {
                replace(editor, edit, window, cx);
            }
            true
        });
        if !read {
            let text = "The script stays as it was: a quote, a comment or a parenthesis without its other end can't be formatted safely.";
            window.push_notification(Notification::info(t(text)), cx);
        }
    }

    fn use_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.query().script.editor.clone();
        editor.update(cx, |editor, cx| editor.focus(window, cx));
        let focus = editor.focus_handle(cx);
        match tool {
            Tool::Undo => focus.dispatch_action(&Undo, window, cx),
            Tool::Redo => focus.dispatch_action(&Redo, window, cx),
            Tool::Comment => self.toggle_comment(window, cx),
            Tool::Format => self.format_script(window, cx),
            Tool::Find => editor.update(cx, |editor, cx| editor.open_search(false, cx)),
        }
    }

    pub(super) fn render_tools(&self, cx: &mut Context<Self>) -> Div {
        let tools = h_flex().flex_none().ml_2().gap_0p5();
        if !self.is_toolbar_tight() {
            return tools.children(Tool::ALL.map(|tool| {
                Button::new(tool.id())
                    .debug_selector(move || tool.id().into())
                    .ghost()
                    .small()
                    .icon(Icon::new(tool.icon()))
                    .tooltip(format!("{} ({})", tool.label(), tool.shortcut()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.use_tool(tool, window, cx);
                    }))
            }));
        }
        let blank = self.query().script.is_blank(cx);
        let view = cx.weak_entity();
        tools.child(
            Button::new("database-tools")
                .debug_selector(|| "database-tools".into())
                .ghost()
                .small()
                .icon(Icon::new(IconName::Ellipsis))
                .tooltip(t("Edit the script"))
                .dropdown_menu(move |menu, _, _| {
                    let favorite = view.clone();
                    let menu = Tool::ALL.into_iter().fold(menu, |menu, tool| {
                        let view = view.clone();
                        menu.item(
                            PopupMenuItem::element(move |_, _| {
                                h_flex()
                                    .w_full()
                                    .gap_4()
                                    .child(div().flex_1().child(tool.label()))
                                    .child(ui::kbd(tool.shortcut()))
                            })
                            .icon(Icon::new(tool.icon()))
                            .on_click(move |_, window, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.use_tool(tool, window, cx);
                                });
                            }),
                        )
                    });
                    menu.separator().item(
                        PopupMenuItem::new(t("Save as favorite…"))
                            .icon(Icon::new(IconName::Star))
                            .disabled(blank)
                            .on_click(move |_, window, cx| {
                                let _ =
                                    favorite.update(cx, |this, cx| this.save_favorite(window, cx));
                            }),
                    )
                }),
        )
    }
}

/// What a script's menu begins with: in words, whether it is off, and what it
/// does.
pub(super) fn script_rows(
    ready: bool,
    selected: bool,
) -> [(&'static str, bool, Box<dyn Action>); 4] {
    let run = if selected {
        "Run the selection"
    } else {
        "Run everything"
    };
    [
        (run, !ready, Box::new(RunScript)),
        ("Comment / uncomment", false, Box::new(ToggleComment)),
        ("Format", false, Box::new(FormatScript)),
        ("Functions…", false, Box::new(ShowFunctions)),
    ]
}

/// The editor's context menu, in place of the kit's, whose definitions and code
/// actions a SQL script has none of.
pub(super) fn script_menu(menu: NativeMenu, ready: bool, selected: bool) -> NativeMenu {
    let rows = script_rows(ready, selected).into_iter();
    rows.fold(menu, |menu, (label, off, action)| {
        menu.menu_with_disabled(t(label), off, action)
    })
    .separator()
    .menu(t("Undo"), Box::new(Undo))
    .menu(t("Redo"), Box::new(Redo))
    .separator()
    .menu_with_disabled(t("Cut"), !selected, Box::new(Cut))
    .menu_with_disabled(t("Copy"), !selected, Box::new(Copy))
    .menu(t("Paste"), Box::new(Paste))
    .menu(t("Select all"), Box::new(SelectAll))
    .separator()
    .menu(t("Indent"), Box::new(Indent))
    .menu(t("Outdent"), Box::new(Outdent))
    .separator()
    .menu(t("Find…"), Box::new(Search))
    .menu(t("Replace…"), Box::new(Replace))
}
