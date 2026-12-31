//! The import's steps, drawn.

use std::ops::Range;

use gentle_core::sql::import::{Blank, Delimiter, Encoding, LISTED, Table};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Editor, Input, InputState};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::dump::parts::{CONTROL, button, check, choice, close_button, menu, room};
use super::super::fields::{labelled, line};
use super::reading::{Choices, odd};
use super::sending::How;
use super::target::{Primary, TYPES, Which, place_of, size_of};
use super::{Checked, Importer, Run, Step, said, words};
use crate::features::database::design::grouped;
use crate::features::database::results::{heading, preview};
use crate::features::database::tabs::level_gutter;
use crate::shared::i18n::t;
use crate::shared::ui;

const STEPS: [(Step, &str); 4] = [
    (Step::File, "File"),
    (Step::Destination, "Destination"),
    (Step::Check, "Check"),
    (Step::Review, "Review and import"),
];
const ENCODINGS: [(Encoding, &str); 3] = [
    (Encoding::Utf8, "UTF-8"),
    (Encoding::Utf16, "UTF-16"),
    (Encoding::Windows1252, "Windows-1252"),
];
const DELIMITERS: [(Delimiter, &str); 4] = [
    (Delimiter::Comma, "Comma"),
    (Delimiter::Semicolon, "Semicolon"),
    (Delimiter::Tab, "Tab"),
    (Delimiter::Pipe, "Bar |"),
];
/// The first rows and columns the file's page shows.
const SHOWN_ROWS: usize = 8;
const SHOWN_COLUMNS: usize = 30;
/// The height of a row, in px at 100 %.
const ROW: f32 = 28.;
/// What `nvarchar(4000) NOT NULL` takes.
const KIND: Rems = rems(184. / 16.);
/// Of the destination's columns and their settings.
const PAGE: Rems = rems(330. / 16.);

fn page() -> Div {
    v_flex().gap_3()
}

fn waiting(text: &'static str) -> Div {
    h_flex()
        .gap_2()
        .text_sm()
        .text_color(ui::muted())
        .child(Spinner::new().small())
        .child(t(text))
}

fn typed(id: &'static str, label: &'static str, state: &Entity<InputState>) -> Div {
    labelled(
        t(label),
        ui::field()
            .debug_selector(move || id.into())
            .child(Input::new(state).appearance(false).small()),
    )
}

/// A list's row.
fn row(id: impl Into<ElementId>, selected: bool) -> Stateful<Div> {
    h_flex()
        .id(id)
        .flex_none()
        .w_full()
        .h(rems(ROW / 16.))
        .gap_2()
        .px_2()
        .rounded_md()
        .text_xs()
        .cursor_pointer()
        .hover(|row| row.bg(ui::surface_hover()))
        .when(selected, |row| row.bg(ui::raised()))
}

fn cut(text: impl Into<SharedString>) -> Div {
    div().min_w_0().truncate().child(text.into())
}

impl Importer {
    fn render_steps(&self, cx: &mut Context<Self>) -> Div {
        let steps = STEPS.iter().enumerate().map(|(at, (step, label))| {
            let (now, past) = (*step == self.step, *step < self.step);
            let open = past && self.run.is_none() && !self.is_spent();
            let tone = if now { ui::fg() } else { ui::muted() };
            h_flex()
                .id(("database-import-step", at))
                .debug_selector(move || format!("database-import-step-{at}"))
                .gap_2()
                .px_2()
                .py_1()
                .rounded_md()
                .text_xs()
                .text_color(tone)
                .when(now, |step| {
                    step.bg(ui::raised()).font_weight(FontWeight::SEMIBOLD)
                })
                .child(match past {
                    true => Icon::new(IconName::Check).xsmall().into_any_element(),
                    false => (at + 1).to_string().into_any_element(),
                })
                .child(t(label))
                .when(open, |row| {
                    let step = *step;
                    row.cursor_pointer()
                        .hover(|row| row.text_color(ui::fg()))
                        .on_click(cx.listener(move |this, _, _, cx| this.back_to(step, cx)))
                })
        });
        h_flex().gap_1().children(steps)
    }

    fn render_file(&self, cx: &mut Context<Self>) -> Div {
        let name = self.path.as_ref().and_then(|path| path.file_name());
        let name = name.map(|name| name.to_string_lossy().into_owned());
        let drop = v_flex()
            .id("database-import-drop")
            .debug_selector(|| "database-import-drop".into())
            .items_center()
            .gap_2()
            .px_4()
            .py_4()
            .rounded_xl()
            .bg(ui::surface())
            .drag_over::<ExternalPaths>(|style, _, _, _| style.bg(ui::surface_hover()))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                if let Some(path) = paths.paths().first() {
                    this.load(path.clone(), window, cx);
                }
            }))
            .child(match &name {
                Some(name) => div()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ui::fg())
                    .child(name.clone()),
                None => line(
                    t("Drop here an Excel, CSV or OpenDocument file"),
                    ui::muted(),
                ),
            })
            .child(
                button(
                    "database-import-pick",
                    if name.is_some() {
                        "Choose another…"
                    } else {
                        "Choose a file…"
                    },
                )
                .outline()
                .on_click(cx.listener(|this, _, window, cx| this.pick_file(window, cx))),
            );
        let page = page()
            .child(drop)
            .children((self.reading.is_some()).then(|| waiting("Reading the file and its types…")))
            .children(self.refused.as_ref().map(|why| {
                let text = t("The file can't be imported: {error}").replace("{error}", why);
                line(text, ui::danger()).debug_selector(|| "database-import-refused".into())
            }));
        let Some(read) = &self.read else {
            return page;
        };
        let count = t("{rows} rows and {columns} columns")
            .replace("{rows}", &grouped(read.table.rows.len() as u64))
            .replace("{columns}", &grouped(read.table.headers.len() as u64));
        let warnings = read.table.warnings.iter();
        page.child(self.render_choices(cx))
            .child(
                v_flex()
                    .gap_1()
                    .child(line(count, ui::muted()))
                    .child(self.render_rows(&read.table)),
            )
            .when(!read.table.warnings.is_empty(), |page| {
                page.child(
                    v_flex()
                        .debug_selector(|| "database-import-odd".into())
                        .gap_1()
                        .child(line(t("Found in the file:"), ui::warning()))
                        .children(warnings.map(|warning| {
                            line(format!("• {}", odd(warning, &read.table)), ui::fg())
                        })),
                )
            })
    }

    /// How the file is read, as it was found, to change it.
    fn render_choices(&self, cx: &mut Context<Self>) -> Div {
        let Some(read) = &self.read else {
            return div();
        };
        let row = h_flex().flex_wrap().items_end().gap_x_4().gap_y_2();
        let row = match read.delimited {
            Some(found) => {
                let names = |all: &mut dyn Iterator<Item = &'static str>| {
                    all.map(|name| t(name).into()).collect::<Vec<_>>()
                };
                let encoding = menu(
                    "database-import-encoding",
                    "",
                    names(&mut ENCODINGS.iter().map(|(_, name)| *name)),
                    ENCODINGS.iter().position(|(one, _)| *one == found.encoding),
                    false,
                    cx,
                    |this: &mut Self, at, window, cx| {
                        let choices = Choices {
                            encoding: Some(ENCODINGS[at].0),
                            ..this.choices
                        };
                        this.read_as(choices, window, cx);
                    },
                );
                let delimiter = menu(
                    "database-import-delimiter",
                    "",
                    names(&mut DELIMITERS.iter().map(|(_, name)| *name)),
                    (DELIMITERS.iter()).position(|(one, _)| *one == found.delimiter),
                    false,
                    cx,
                    |this: &mut Self, at, window, cx| {
                        let choices = Choices {
                            delimiter: Some(DELIMITERS[at].0),
                            ..this.choices
                        };
                        this.read_as(choices, window, cx);
                    },
                );
                row.child(labelled(t("Encoding"), encoding))
                    .child(labelled(t("Between columns"), delimiter))
            }
            None => {
                let sheets = read.sheets.iter().map(|sheet| {
                    if sheet.hidden {
                        t("{name} (hidden)").replace("{name}", &sheet.name).into()
                    } else {
                        sheet.name.clone().into()
                    }
                });
                let sheet = menu(
                    "database-import-sheet",
                    "",
                    sheets.collect(),
                    Some(self.choices.sheet),
                    false,
                    cx,
                    |this: &mut Self, at, window, cx| {
                        let choices = Choices {
                            sheet: at,
                            headers: None,
                            ..this.choices
                        };
                        this.read_as(choices, window, cx);
                    },
                );
                row.child(labelled(t("Sheet"), sheet))
            }
        };
        row.child(
            check(
                "database-import-headers",
                t("The first row has the columns' names"),
                read.table.has_headers(),
                cx,
                |this: &mut Self, on, window, cx| {
                    let choices = Choices {
                        headers: Some(on),
                        ..this.choices
                    };
                    this.read_as(choices, window, cx);
                },
            )
            .self_end()
            .h(CONTROL),
        )
    }

    fn render_rows(&self, table: &Table) -> Div {
        let columns = table.headers.len().min(SHOWN_COLUMNS);
        let cell = |text: String| {
            cut(preview(&text))
                .flex_none()
                .w(rems(130. / 16.))
                .px_2()
                .py_1()
        };
        let number = |text: String| {
            div()
                .flex_none()
                .w(rems(56. / 16.))
                .px_2()
                .py_1()
                .text_color(ui::faint())
                .child(text)
        };
        let head = h_flex()
            .bg(ui::surface())
            .text_color(ui::fg())
            .font_weight(FontWeight::SEMIBOLD)
            .child(number(String::new()))
            .children(table.headers[..columns].iter().cloned().map(cell));
        let rows = table.rows.iter().take(SHOWN_ROWS).map(|row| {
            h_flex()
                .child(number(row.line.to_string()))
                .children((0..columns).map(|at| cell(row.cell(at).text().into_owned())))
        });
        let more = table.headers.len() - columns;
        v_flex()
            .gap_1()
            .child(
                ui::well_box()
                    .id("database-import-rows")
                    .debug_selector(|| "database-import-rows".into())
                    .overflow_x_scroll()
                    .child(head)
                    .children(rows),
            )
            .when(more > 0, |list| {
                let text = t("…and {count} more columns").replace("{count}", &grouped(more as u64));
                list.child(line(text, ui::muted()))
            })
    }

    fn render_destination(&self, cx: &mut Context<Self>) -> Div {
        let existing = self.target.existing;
        let to = choice(
            "database-import-to",
            &[t("A new table"), t("A table that is there")],
            Some(usize::from(existing)),
            cx,
            |this: &mut Self, at, window, cx| {
                this.target.existing = at == 1;
                this.changed();
                this.show_column(0, window, cx);
            },
        );
        let head = h_flex()
            .flex_wrap()
            .items_end()
            .gap_x_4()
            .gap_y_2()
            .child(labelled(t("Into"), to));
        let page = if existing {
            let chosen = self.target.table.as_ref().map(|node| {
                labelled(
                    t("Table"),
                    h_flex()
                        .h(CONTROL)
                        .text_sm()
                        .text_color(ui::fg())
                        .child(node.label()),
                )
            });
            page()
                .child(head.children(chosen))
                .child(self.render_tables(cx))
        } else {
            page().child(self.render_new(head, cx))
        };
        let waits = existing && self.target.table.is_some() && self.target.to.is_none();
        page.children((waits && self.unread.is_none()).then(|| waiting("Reading its columns…")))
            .when(self.target.len() > 0, |page| {
                page.child(
                    h_flex()
                        .items_start()
                        .gap_3()
                        .child(self.render_columns(cx))
                        .child(self.render_column(cx)),
                )
                .children(self.render_left_out())
            })
    }

    /// A new table's name, numbering and key.
    fn render_new(&self, head: Div, cx: &mut Context<Self>) -> Div {
        let target = &self.target;
        let schemas = match target.schemas.is_empty() {
            true => vec![target.schema.clone()],
            false => target.schemas.clone(),
        };
        let schema = menu(
            "database-import-schema",
            target.schema.clone(),
            schemas.iter().map(SharedString::from).collect(),
            schemas.iter().position(|name| *name == target.schema),
            false,
            cx,
            move |this: &mut Self, at, _, _| {
                this.target.schema.clone_from(&schemas[at]);
                this.changed();
            },
        );
        let primary = choice(
            "database-import-primary",
            &[t("No key"), t("The numbering"), t("Columns")],
            Some(target.primary as usize),
            cx,
            |this: &mut Self, at, _, _| {
                this.target.primary = [Primary::None, Primary::Id, Primary::Columns][at];
                // It needs the column it is.
                this.target.id |= at == 1;
                this.changed();
            },
        );
        let named = self.tables.iter().flatten().any(|node| {
            node.schema.eq_ignore_ascii_case(&target.schema)
                && node
                    .name
                    .eq_ignore_ascii_case(target.name.read(cx).value().trim())
        });
        page()
            .child(
                head.child(labelled(t("Schema"), schema)).child(
                    typed("database-import-name", "Table name", &target.name)
                        .flex_1()
                        .min_w(rems(180. / 16.)),
                ),
            )
            .when(named, |page| {
                let text = "There is a table with this name: the server won't make another. Change the name, or import into that one.";
                page.child(line(t(text), ui::warning()))
            })
            .child(
                h_flex()
                    .flex_wrap()
                    .items_end()
                    .gap_x_4()
                    .gap_y_2()
                    .child(labelled(t("Primary key"), primary))
                    .child(
                        check(
                            "database-import-id",
                            t("Add a first column that numbers the rows"),
                            target.id,
                            cx,
                            |this: &mut Self, on, _, _| {
                                this.target.id = on;
                                if !on && this.target.primary == Primary::Id {
                                    this.target.primary = Primary::None;
                                }
                                this.changed();
                            },
                        )
                        .self_end()
                        .h(CONTROL),
                    )
                    .when(target.id, |row| {
                        row.child(
                            typed("database-import-id-name", "Its name", &target.id_name)
                                .w(rems(140. / 16.)),
                        )
                    }),
            )
    }

    /// The tables to choose from, with what was searched.
    fn render_tables(&self, cx: &mut Context<Self>) -> Div {
        let Some(tables) = &self.tables else {
            return match self.unread {
                Some(_) => div(),
                None => waiting("Reading the database's tables…"),
            };
        };
        let text = self.search.read(cx).value().trim().to_lowercase();
        let listed: Vec<_> = (tables.iter().enumerate())
            .filter(|(_, node)| node.label().to_lowercase().contains(&text))
            .map(|(at, _)| at)
            .collect();
        let count = listed.len();
        let rows = uniform_list(
            "database-import-tables",
            count,
            cx.processor(move |this, range: Range<usize>, _, cx| {
                range
                    .map(|at| this.render_table(at, listed[at], cx))
                    .collect::<Vec<_>>()
            }),
        );
        let height = rems(ROW * count.clamp(1, 4) as f32 / 16.);
        ui::well_box()
            .font_family(cx.theme().font_family.clone())
            .child(ui::search_well(&self.search))
            .child(if count == 0 {
                line(t("No table matches."), ui::muted())
                    .px_3()
                    .pb_2()
                    .into_any_element()
            } else {
                div()
                    .relative()
                    .h(height)
                    .mb_1()
                    .child(rows.size_full().px_2().track_scroll(&self.tables_scroll))
                    .vertical_scrollbar(&self.tables_scroll)
                    .into_any_element()
            })
    }

    fn render_table(&self, at: usize, place: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let node = self.tables.as_ref().and_then(|tables| tables.get(place));
        let chosen = node.is_some() && node == self.target.table.as_ref();
        row(("database-import-table", at), chosen)
            .debug_selector(move || format!("database-import-table-{at}"))
            .child(cut(node.map(|node| node.label()).unwrap_or_default()).flex_1())
            .when(chosen, |row| {
                row.child(Icon::new(IconName::Check).xsmall().text_color(ui::accent()))
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                let tables = this.tables.as_ref();
                if let Some(node) = tables.and_then(|tables| tables.get(place)).cloned() {
                    this.pick_table(node, window, cx);
                }
            }))
    }

    /// The destination's columns, with what fills each.
    fn render_columns(&self, cx: &mut Context<Self>) -> Div {
        let rows = uniform_list(
            "database-import-columns",
            self.target.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                range
                    .map(|at| this.render_target(at, cx))
                    .collect::<Vec<_>>()
            }),
        );
        ui::well_box()
            .font_family(cx.theme().font_family.clone())
            .flex_1()
            .min_w_0()
            .h(PAGE)
            .relative()
            .py_1()
            .child(rows.size_full().px_1().track_scroll(&self.columns_scroll))
            .vertical_scrollbar(&self.columns_scroll)
    }

    fn render_target(&self, at: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let target = &self.target;
        let source = target.source(at);
        let (name, kind, null) = match (&target.to, target.existing) {
            (Some(to), true) => {
                let column = &to.columns[at].column;
                (column.name.clone(), column.kind.clone(), column.nullable)
            }
            _ => {
                let draft = &target.drafts[at];
                (
                    draft.name.clone(),
                    draft.kind.to_string(),
                    target.takes_null(draft),
                )
            }
        };
        let asks = target.question(at).is_some_and(|question| question.must);
        let missing = target.is_missing(at);
        let from = match source.and_then(|column| target.headers.get(column)) {
            Some(header) => format!("← {header}"),
            None if missing => t("nothing fills it").into(),
            None if target.existing => "—".into(),
            None => t("left out").into(),
        };
        let tone = if missing { ui::danger() } else { ui::muted() };
        let include = (!target.existing).then(|| {
            Checkbox::new(("database-import-include", at))
                .small()
                .checked(source.is_some())
                .on_click(cx.listener(move |this, on: &bool, window, cx| {
                    cx.stop_propagation();
                    if let Some(draft) = this.target.drafts.get_mut(at) {
                        draft.include = *on;
                    }
                    this.changed();
                    this.show_column(at, window, cx);
                }))
        });
        let mark = (asks || missing).then(|| {
            Icon::new(IconName::CircleAlert)
                .xsmall()
                .flex_none()
                .text_color(if missing { ui::danger() } else { ui::warning() })
        });
        row(("database-import-column", at), target.at == at)
            .debug_selector(move || format!("database-import-column-{at}"))
            .children(include)
            .child(
                cut(preview(&name))
                    .flex_1()
                    .text_color(ui::fg())
                    .font_weight(FontWeight::MEDIUM),
            )
            .child(
                cut(format!("{kind}{}", if null { "" } else { " NOT NULL" }))
                    .flex_none()
                    .w(KIND)
                    .font_family(ui::mono())
                    .text_color(ui::muted()),
            )
            .child(cut(from).flex_1().text_color(tone))
            .child(div().flex_none().w(rems(1.)).children(mark))
            .on_click(cx.listener(move |this, _, window, cx| this.show_column(at, window, cx)))
    }

    /// The settings of the column that is chosen.
    fn render_column(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let target = &self.target;
        let at = target.at;
        let box_ = v_flex()
            .id("database-import-settings")
            .debug_selector(|| "database-import-settings".into())
            .flex_none()
            .w(rems(360. / 16.))
            .h(PAGE)
            .overflow_y_scroll()
            .gap_3()
            .p_3()
            .rounded_xl()
            .bg(ui::surface());
        let box_ = if target.existing {
            box_.child(self.render_fill(at, cx))
        } else {
            box_.child(self.render_draft(at, cx))
        };
        let draft = target
            .source(at)
            .and_then(|column| target.drafts.get(column));
        box_.children(self.render_blank(at, cx))
            .children(self.render_question(at, cx))
            .children(draft.map(|draft| {
                let values = draft.proposal.examples.iter();
                v_flex()
                    .gap_1()
                    .child(line(words::reason(draft.proposal.reason), ui::muted()))
                    .when(!draft.proposal.examples.is_empty(), |list| {
                        list.child(line(t("Examples"), ui::muted())).child(
                            ui::well_box()
                                .px_2()
                                .py_1()
                                .children(values.map(|value| cut(value.clone()))),
                        )
                    })
            }))
    }

    /// What fills a column of the table that is there.
    fn render_fill(&self, at: usize, cx: &mut Context<Self>) -> Div {
        let target = &self.target;
        let Some(column) = target.to.as_ref().and_then(|to| to.columns.get(at)) else {
            return div();
        };
        let own = if column.computed {
            Some("The server calculates it.")
        } else if column.identity {
            Some("It numbers itself: filling it writes the file's numbers instead.")
        } else if column.default {
            Some("It has a value of its own when nothing fills it.")
        } else if column.column.nullable {
            None
        } else {
            Some("It can't be empty.")
        };
        let headers = target.headers.iter().map(SharedString::from);
        let options = std::iter::once(t("Nothing").into()).chain(headers);
        let from = menu(
            "database-import-source",
            "",
            options.collect(),
            Some(target.source(at).map_or(0, |column| column + 1)),
            column.computed,
            cx,
            move |this: &mut Self, option, window, cx| {
                this.target.fill(at, option.checked_sub(1));
                this.changed();
                this.show_column(at, window, cx);
            },
        );
        v_flex()
            .gap_2()
            .child(
                cut(column.column.name.clone())
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .children(own.map(|text| line(t(text), ui::muted())))
            .child(labelled(t("Filled with"), from))
    }

    /// A new table's column.
    fn render_draft(&self, at: usize, cx: &mut Context<Self>) -> Div {
        let Some(draft) = self.target.drafts.get(at) else {
            return div();
        };
        let kind = menu(
            "database-import-kind",
            "",
            TYPES.iter().map(|(name, _)| (*name).into()).collect(),
            place_of(draft.kind),
            false,
            cx,
            move |this: &mut Self, option, window, cx| {
                if let Some(draft) = this.target.drafts.get_mut(at) {
                    draft.kind = TYPES[option].1;
                }
                this.changed();
                this.show_column(at, window, cx);
            },
        );
        let size = size_of(draft.kind).map(|(label, _)| {
            typed("database-import-size", label, &self.target.size).w(rems(170. / 16.))
        });
        let by_columns = self.target.primary == Primary::Columns;
        v_flex()
            .gap_2()
            .child(typed(
                "database-import-column-name",
                "Name",
                &self.target.column,
            ))
            .child(
                h_flex()
                    .items_end()
                    .gap_3()
                    .child(labelled(t("Type"), kind))
                    .children(size),
            )
            .when(by_columns, |settings| {
                settings.child(check(
                    "database-import-in-key",
                    t("In the primary key"),
                    draft.in_key,
                    cx,
                    move |this: &mut Self, on, _, _| {
                        if let Some(draft) = this.target.drafts.get_mut(at) {
                            draft.in_key = on;
                        }
                        this.changed();
                    },
                ))
            })
            .when(!(by_columns && draft.in_key), |settings| {
                settings.child(check(
                    "database-import-null",
                    t("It can be empty (NULL)"),
                    draft.nullable,
                    cx,
                    move |this: &mut Self, on, _, _| {
                        if let Some(draft) = this.target.drafts.get_mut(at) {
                            draft.nullable = on;
                        }
                        this.changed();
                    },
                ))
            })
    }

    /// What an empty cell is where `NULL` can't go.
    fn render_blank(&self, at: usize, cx: &mut Context<Self>) -> Option<Div> {
        let blank = self.target.blank(at)?;
        Some(check(
            "database-import-blank",
            t("Empty cells go in as an empty text"),
            blank == Blank::Text,
            cx,
            move |this: &mut Self, on, _, _| {
                let blank = if on { Blank::Text } else { Blank::Null };
                this.target.set_blank(at, blank);
                this.changed();
            },
        ))
    }

    /// How a column's numbers or dates read.
    fn render_question(&self, at: usize, cx: &mut Context<Self>) -> Option<Div> {
        let question = self.target.question(at)?;
        let (label, mut options) = match question.which {
            Which::Numbers => ("How its numbers are written", vec!["1,234.56", "1.234,56"]),
            Which::Dates => ("What goes first in its dates", vec![t("Day"), t("Month")]),
        };
        if question.or_text {
            options.push(t("Leave it as text"));
        }
        let ways = choice(
            "database-import-reading",
            &options,
            question.answer,
            cx,
            move |this: &mut Self, option, window, cx| this.answer(at, option, window, cx),
        );
        let typing = self.typing.contains_key(&at);
        let label = if question.must {
            line(t(label), ui::warning())
        } else {
            line(t(label), ui::muted())
        };
        Some(
            v_flex()
                .gap_1()
                .child(label)
                .child(ways)
                .children(typing.then(|| waiting("Finding its type…"))),
        )
    }

    fn render_left_out(&self) -> Option<Div> {
        const NAMED: usize = 8;
        let left = self.target.left_out();
        if left.is_empty() {
            return None;
        }
        let more = if left.len() > NAMED { "…" } else { "" };
        let names = left[..left.len().min(NAMED)].join(", ");
        let text = t("Columns of the file that don't go in ({count}): {names}")
            .replace("{count}", &grouped(left.len() as u64))
            .replace("{names}", &format!("{names}{more}"));
        Some(line(text, ui::warning()).debug_selector(|| "database-import-left-out".into()))
    }

    fn render_check(&self, cx: &mut Context<Self>) -> Div {
        let Some(checked) = &self.checked else {
            return page().child(waiting("Checking every value against its column…"));
        };
        let check = &checked.check;
        if checked.script.is_some() {
            let text = t("All of it fits: {count} rows.")
                .replace("{count}", &grouped(checked.table.rows.len() as u64));
            return page()
                .child(
                    h_flex()
                        .debug_selector(|| "database-import-fits".into())
                        .gap_2()
                        .text_sm()
                        .text_color(ui::success())
                        .child(Icon::new(IconName::CircleCheck).small())
                        .child(text),
                )
                .children(self.render_left_out());
        }
        let name = |target: usize| {
            let at = self.target.place(target);
            match (&self.target.to, self.target.existing) {
                (Some(to), true) => to.columns.get(at).map(|c| c.column.name.clone()),
                _ => self.target.drafts.get(at).map(|draft| draft.name.clone()),
            }
            .unwrap_or_default()
        };
        let blockers = check.blockers.iter().enumerate().map(|(at, blocker)| {
            let (text, column) = words::blocker(*blocker);
            let text = match column {
                Some(column) => format!("{}: {text}", name(column)),
                None => text.to_owned(),
            };
            row(("database-import-blocker", at), false)
                .debug_selector(move || format!("database-import-blocker-{at}"))
                .child(
                    Icon::new(IconName::CircleAlert)
                        .xsmall()
                        .text_color(ui::danger()),
                )
                .child(cut(text).flex_1().text_color(ui::fg()))
                .on_click(cx.listener(move |this, _, window, cx| match column {
                    Some(column) => this.correct(column, window, cx),
                    None => {
                        this.step = Step::Destination;
                        cx.notify();
                    }
                }))
        });
        let counts = check.counts.iter().map(|(why, count)| {
            h_flex()
                .gap_2()
                .text_xs()
                .child(
                    div()
                        .flex_none()
                        .text_color(ui::danger())
                        .child(grouped(*count as u64)),
                )
                .child(words::why(*why))
        });
        let issues = check.issues.iter().enumerate().map(|(at, issue)| {
            let header = self.target.headers.get(issue.column);
            let target = issue.target;
            row(("database-import-issue", at), false)
                .debug_selector(move || format!("database-import-issue-{at}"))
                .child(
                    div()
                        .flex_none()
                        .w(rems(76. / 16.))
                        .text_color(ui::muted())
                        .child(t("line {line}").replace("{line}", &issue.line.to_string())),
                )
                .child(
                    cut(format!(
                        "{} → {}",
                        header.cloned().unwrap_or_default(),
                        name(target)
                    ))
                    .w(rems(220. / 16.))
                    .flex_none(),
                )
                .child(
                    cut(format!("“{}”", issue.value))
                        .flex_1()
                        .font_family(ui::mono())
                        .text_color(ui::fg()),
                )
                .child(cut(words::why(issue.why)).flex_1().text_color(ui::muted()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.correct(target, window, cx);
                }))
        });
        let all: usize = check.counts.iter().map(|(_, count)| count).sum();
        page()
            .child(line(
                t("Nothing can be imported yet. Each line below goes to its column's settings."),
                ui::danger(),
            ))
            .when(!check.blockers.is_empty(), |page| {
                page.child(v_flex().children(blockers))
            })
            .when(all > 0, |page| {
                page.child(v_flex().gap_1().children(counts)).child(
                    v_flex()
                        .gap_1()
                        .when(all > check.issues.len(), |list| {
                            let text =
                                t("The first {count}:").replace("{count}", &grouped(LISTED as u64));
                            list.child(line(text, ui::muted()))
                        })
                        .child(
                            ui::well_box()
                                .font_family(cx.theme().font_family.clone())
                                .id("database-import-issues")
                                .max_h(rems(300. / 16.))
                                .overflow_y_scroll()
                                .p_1()
                                .children(issues),
                        ),
                )
            })
    }

    fn render_review(&self, checked: &Checked, cx: &App) -> Div {
        let origin = &self.link.origin.connection;
        let place = t("Server {server}, database {database}.")
            .replace("{server}", &origin.server)
            .replace("{database}", &self.link.database);
        let rows = t("{rows} rows go to {table}. All of it is written, or nothing.")
            .replace("{rows}", &grouped(checked.table.rows.len() as u64))
            .replace("{table}", &self.target.title(cx));
        page()
            .child(
                v_flex()
                    .gap_1()
                    .child(line(place, ui::fg()))
                    .child(line(rows, ui::fg())),
            )
            .children(self.render_left_out())
            .child(
                v_flex()
                    .gap_1()
                    .child(line(t("What will run, with its first rows"), ui::muted()))
                    .child(
                        ui::well_box()
                            .relative()
                            .h(rems(300. / 16.))
                            .overflow_hidden()
                            .child(
                                Editor::new(&self.preview)
                                    .readonly(true)
                                    .appearance(false)
                                    .font_family(ui::mono())
                                    .text_size(ui::code_rems(12.))
                                    .size_full(),
                            )
                            .child(level_gutter(
                                self.preview.clone(),
                                ui::popover_bg().blend(ui::well()),
                            )),
                    ),
            )
    }

    fn render_run(&self, run: &Run) -> Div {
        let state = t(if run.stopping {
            "Stopping…"
        } else {
            "Importing…"
        });
        let rows = t("{count} of {total} rows")
            .replace("{count}", &grouped(run.rows as u64))
            .replace("{total}", &grouped(run.total as u64));
        let percent = run.rows as f32 / run.total.max(1) as f32 * 100.;
        v_flex()
            .debug_selector(|| "database-import-progress".into())
            .gap_2()
            .child(Progress::new("database-import-bar").small().value(percent))
            .child(
                h_flex()
                    .gap_2()
                    .text_xs()
                    .text_color(ui::fg())
                    .child(Spinner::new().xsmall())
                    .child(state)
                    .child(rows)
                    .child(ui::format_duration(run.started.elapsed().as_secs() * 1000))
                    .child(ui::each_second()),
            )
    }

    fn render_ended(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (ended, elapsed) = self.ended.as_ref()?;
        let (icon, tone) = match ended.how {
            How::Written => (IconName::CircleCheck, ui::success()),
            How::Stopped => (IconName::Ban, ui::warning()),
            How::Failed => (IconName::CircleAlert, ui::danger()),
            How::Unknown => (IconName::CircleAlert, ui::warning()),
        };
        let took = ui::format_duration(elapsed.as_millis() as u64);
        let messages = ended.said.iter().map(|message| {
            v_flex()
                .text_xs()
                .text_color(ui::danger())
                .children(heading(message))
                .child(message.text.clone())
        });
        Some(
            v_flex()
                .debug_selector(|| "database-import-ended".into())
                .gap_2()
                .child(
                    h_flex()
                        .gap_2()
                        .text_sm()
                        .text_color(tone)
                        .child(Icon::new(icon).small().flex_none())
                        .child(format!("{} · {took}", said(ended.how))),
                )
                .children(messages)
                .when(self.is_spent(), |list| {
                    list.child(
                        h_flex().child(
                            button("database-import-look", "Look at the table")
                                .outline()
                                .on_click(cx.listener(|this, _, window, cx| this.look(window, cx))),
                        ),
                    )
                }),
        )
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> Div {
        let row = h_flex()
            .gap_2()
            .child(close_button(cx))
            .child(div().flex_1());
        if let Some(run) = &self.run {
            return row.child(
                button("database-import-stop", "Cancel")
                    .danger()
                    .outline()
                    .icon(Icon::new(IconName::Square))
                    .disabled(run.stopping)
                    .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
            );
        }
        if self.is_spent() {
            return row;
        }
        let back = STEPS.iter().rev().find(|(step, _)| *step < self.step);
        let row = row.children(back.map(|(step, _)| {
            let step = *step;
            button("database-import-back", "Back")
                .ghost()
                .on_click(cx.listener(move |this, _, _, cx| this.back_to(step, cx)))
        }));
        if self.step == Step::Review {
            row.child(
                button("database-import-run", "Import")
                    .danger()
                    .disabled(!self.can_import())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.ask_to_import(window, cx);
                    })),
            )
        } else {
            row.child(
                button("database-import-next", "Next")
                    .primary()
                    .disabled(self.missing().is_some())
                    .on_click(cx.listener(|this, _, window, cx| this.next(window, cx))),
            )
        }
    }
}

impl Render for Importer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let step = match self.step {
            Step::File => self.render_file(cx),
            Step::Destination => self.render_destination(cx),
            Step::Check => self.render_check(cx),
            Step::Review => match &self.checked {
                Some(checked) => self.render_review(checked, cx),
                None => div(),
            },
        };
        let missing = self.missing().filter(|text| !text.is_empty());
        v_flex()
            .w_full()
            .gap_3()
            .child(self.render_steps(cx))
            .child(
                v_flex()
                    .id("database-form")
                    .max_h(room(window) - rems(40. / 16.).to_pixels(window.rem_size()))
                    .overflow_y_scroll()
                    .gap_3()
                    .children(self.unread.as_ref().map(|error| {
                        let text = t("The server didn't give what this form needs: {error}");
                        line(text.replace("{error}", error), ui::danger())
                    }))
                    // How it ended goes first: it is what matters then.
                    .children(self.render_ended(cx))
                    .children(self.link.render())
                    .children(self.run.as_ref().map(|run| self.render_run(run)))
                    .child(step),
            )
            .children(missing.map(|text| line(t(text), ui::warning())))
            .child(self.render_footer(cx))
    }
}
