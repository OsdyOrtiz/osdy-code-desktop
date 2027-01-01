//! The Plan tab as it is drawn: what goes in the results' header, each of its
//! states, and a plan's sentence, diagram, details and suggested index.

use gentle_core::sql::ident;
use gentle_core::sql::plan::{Detail, Kind, Operator, Share};
use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::driver::{Message, Plans};
use super::super::results::heading;
use super::super::view::{DatabaseView, ViewEvent};
use super::canvas::{HEIGHT, place};
use super::{Shown, State, words};
use crate::shared::i18n::t;
use crate::shared::ui;

/// In px at 100 %: the details, and the width of the query's side under which
/// they go over the diagram.
pub(super) const DETAILS: f32 = 284.;
const NARROW: f32 = 820.;
/// Under this the legend keeps only its color.
const SHORT_LEGEND: f32 = 940.;
/// Each press of the zoom buttons.
pub(super) const STEP: f32 = 1.15;
/// Of a statement's text in the list of several.
const TITLE: usize = 90;

#[derive(Clone, Copy)]
pub(super) enum Zoom {
    /// 100 %.
    Whole,
    Fit,
    By(f32),
}

pub(super) fn icon(kind: Kind) -> IconName {
    match kind {
        Kind::Result => IconName::LogOut,
        Kind::Scan => IconName::Table,
        Kind::Seek => IconName::Search,
        Kind::Lookup => IconName::Key,
        Kind::Join => IconName::Link,
        Kind::Aggregate => IconName::Layers,
        Kind::Sort => IconName::ArrowDown,
        Kind::Insert => IconName::Plus,
        Kind::Change => IconName::Pencil,
        Kind::Other => IconName::Settings2,
    }
}

/// A button that leaves `what` in the clipboard.
fn copy(id: &'static str, text: String) -> Button {
    Button::new(id)
        .debug_selector(move || id.into())
        .outline()
        .xsmall()
        .icon(Icon::new(IconName::Copy))
        .label(t("Copy script"))
        .on_click(move |_, window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            window.push_notification(Notification::success(t("Copied")), cx);
        })
}

fn short(text: &str) -> String {
    let mut chars = text.chars();
    let mut cut: String = chars.by_ref().take(TITLE).collect();
    if chars.next().is_some() {
        cut.push('…');
    }
    cut
}

impl DatabaseView {
    /// Whether the details have no place beside the diagram.
    pub(super) fn covers_plan(&self) -> bool {
        self.width - self.column_width() < NARROW
    }

    /// The button that asks for one kind, or for both in a menu.
    pub(in super::super) fn render_plan_buttons(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let ready = self.query().is_ready();
        let kinds = [
            (
                Plans::Estimated,
                "database-plan-estimate",
                "Estimated plan",
                "Work out the steps without running anything ({shortcut})",
                ui::platform_shortcut("⌘L", "Ctrl+L"),
                "It runs nothing",
            ),
            (
                Plans::Actual,
                "database-plan-run",
                "Run with its plan",
                "Run the script for real and measure each step ({shortcut})",
                ui::platform_shortcut("⇧⌘↩", "Ctrl+Shift+Enter"),
                "It runs the script for real",
            ),
        ];
        if !self.is_plan_menu() {
            let button = |(plans, id, label, tip, keys, _): (_, &'static str, _, _, &str, _)| {
                Button::new(id)
                    .debug_selector(move || id.into())
                    .outline()
                    .small()
                    .icon(Icon::new(IconName::Workflow))
                    .label(t(label))
                    .tooltip(t(tip).replace("{shortcut}", keys))
                    .disabled(!ready)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.start_script(Some(plans), window, cx);
                    }))
                    .into_any_element()
            };
            return kinds.map(button).into();
        }
        let view = cx.weak_entity();
        let menu = Button::new("database-plan-menu")
            .debug_selector(|| "database-plan-menu".into())
            .outline()
            .small()
            .icon(Icon::new(IconName::Workflow))
            .map(|button| match self.is_toolbar_tight() {
                true => button.tooltip(t("Execution plan")),
                false => button.label(t("Plan")).dropdown_caret(true),
            })
            .disabled(!ready)
            .dropdown_menu(move |menu, _, _| {
                kinds
                    .into_iter()
                    .fold(menu, |menu, (plans, id, label, _, keys, what)| {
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
                                let _ = view.update(cx, |this, cx| {
                                    this.start_script(Some(plans), window, cx);
                                });
                            }),
                        )
                    })
            });
        vec![menu.into_any_element()]
    }

    /// Beside the tabs: which kind of plan it is.
    pub(in super::super) fn render_plan_kind(&self) -> Option<Div> {
        let shown = self.query().plan.shown()?;
        let text = words::kind(&shown.plan);
        let selector = format!("database-plan-kind: {text}");
        let chip = match shown.plan.actual() {
            true => ui::chip(text, ui::success()),
            false => ui::chip(text, ui::muted()),
        };
        Some(
            chip.debug_selector(move || selector)
                .flex_none()
                .whitespace_nowrap(),
        )
    }

    /// At the right of the header: its cost, and the assistant's button.
    pub(in super::super) fn render_plan_actions(&self, cx: &mut Context<Self>) -> Option<Div> {
        let shown = self.query().plan.shown()?;
        let cost = t("Cost {cost}").replace("{cost}", &words::cost(shown.shown().cost));
        Some(
            h_flex()
                .flex_none()
                .gap_2()
                .when(!self.is_results_tight(), |row| {
                    row.child(
                        div()
                            .text_xs()
                            .whitespace_nowrap()
                            .text_color(ui::muted())
                            .child(cost),
                    )
                })
                .children(self.render_explain(shown, cx)),
        )
    }

    fn render_explain(&self, shown: &Shown, cx: &mut Context<Self>) -> Option<Popover> {
        self.agent.as_ref()?;
        let trigger = Button::new("database-plan-explain")
            .debug_selector(|| "database-plan-explain".into())
            .outline()
            .xsmall()
            .icon(Icon::new(IconName::Bot))
            .map(|button| match self.is_results_tight() {
                true => button.tooltip(t("Explain with the assistant")),
                false => button.label(t("Explain with the assistant")),
            });
        let (view, weak) = (cx.entity(), cx.weak_entity());
        Some(
            Popover::new("database-plan-ask")
                .anchor(Anchor::TopRight)
                .trigger(trigger)
                .open(shown.asking.is_some())
                .on_open_change(move |open, _, cx| {
                    let _ = weak.update(cx, |this, cx| this.ask_to_explain(*open, cx));
                })
                .appearance(false)
                .content(move |_, _, cx| view.update(cx, |this, cx| this.render_ask(cx))),
        )
    }

    fn ask_to_explain(&mut self, open: bool, cx: &mut Context<Self>) {
        if let Some(shown) = self.plan_mut() {
            shown.asking = open.then(|| shown.shown().to_share());
            cx.notify();
        }
    }

    /// The yes is for what the question lists, and only that is sent.
    fn explain(&mut self, cx: &mut Context<Self>) {
        let share = self.plan_mut().and_then(|shown| shown.asking.take());
        if let Some(Share { text, .. }) = share {
            cx.emit(ViewEvent::Explain(text.into()));
            cx.notify();
        }
    }

    fn render_ask(&self, cx: &mut Context<Self>) -> Div {
        let shown = self.query().plan.shown();
        let Some(share) = shown.and_then(|shown| shown.asking.as_ref()) else {
            return div();
        };
        let say = |text: &'static str| div().text_xs().text_color(ui::muted()).child(t(text));
        let values = share.literals.iter().enumerate().map(|(at, literal)| {
            let selector = format!("database-plan-value: {} {}", literal.context, literal.value);
            h_flex()
                .id(at)
                .debug_selector(move || selector)
                .w_full()
                .items_start()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(ui::muted())
                        .child(literal.context.clone()),
                )
                .child(div().max_w(relative(0.6)).child(literal.value.clone()))
        });
        let list = match share.literals.is_empty() {
            true => say("This plan carries no values of the script."),
            false => v_flex()
                .gap_1()
                .child(ui::section_label(t("Values this plan carries")))
                .child(
                    ui::well_box().child(
                        v_flex()
                            .id("database-plan-values")
                            .max_h(rems(180. / 16.))
                            .overflow_y_scroll()
                            .px_3()
                            .py_2()
                            .gap_1()
                            .children(values),
                    ),
                ),
        };
        ui::island(cx)
            .debug_selector(|| "database-plan-question".into())
            .w(rems(380. / 16.))
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t("Send this plan to the assistant?")),
            )
            .child(say(
                "It goes to your model's provider: the steps, their costs and rows, the names of tables and columns, and the values written in the script.",
            ))
            .child(list)
            .children(shown.is_some_and(|shown| shown.plan.actual()).then(|| {
                say("It ran: the values its parameters ran with go too, and may come from your data.")
                    .text_color(ui::warning())
                    .debug_selector(|| "database-plan-actual-values".into())
            }))
            .child(say(
                "It carries no rows of your tables. The assistant runs nothing.",
            ))
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("database-plan-ask-no")
                            .debug_selector(|| "database-plan-ask-no".into())
                            .small()
                            .label(t("Cancel"))
                            .on_click(
                                cx.listener(|this, _, _, cx| this.ask_to_explain(false, cx)),
                            ),
                    )
                    .child(
                        Button::new("database-plan-ask-yes")
                            .debug_selector(|| "database-plan-ask-yes".into())
                            .primary()
                            .small()
                            .label(t("Send and explain"))
                            .on_click(cx.listener(|this, _, _, cx| this.explain(cx))),
                    ),
            )
    }

    /// The tab's body.
    pub(in super::super) fn render_plan(&self, cx: &mut Context<Self>) -> AnyElement {
        let query = self.query();
        let body = match &query.plan.state {
            State::Shown(shown) => self.render_shown(shown, cx).into_any_element(),
            State::Waiting(_) => {
                let actual = !query.run.as_ref().is_some_and(|run| run.is_estimate());
                let since = query.run.as_ref().map(|run| run.started.elapsed());
                self.render_waiting(actual, since.map(|since| since.as_secs()))
            }
            State::Reading(_) => self.render_waiting(false, None),
            State::Denied(why) => self.render_denied(why, cx),
            State::None => self.render_none(None, cx),
            State::Nothing(why) => self.render_none(Some(why), cx),
        };
        // Denied says it itself.
        if query.plan.said.is_empty() || matches!(query.plan.state, State::Denied(_)) {
            return body;
        }
        let said = query.plan.said.iter().enumerate();
        let said = said.map(|(at, entry)| Self::render_entry("database-plan-said", at, entry, cx));
        v_flex()
            .size_full()
            .min_h_0()
            .child(
                v_flex()
                    .id("database-plan-said")
                    .flex_none()
                    .max_h(rems(120. / 16.))
                    .overflow_y_scroll()
                    .px_3()
                    .children(said),
            )
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }

    /// In the middle, and scrolled when it doesn't fit.
    fn plan_state(name: &'static str) -> Stateful<Div> {
        v_flex()
            .id("database-plan-state")
            .debug_selector(move || name.into())
            .size_full()
            .overflow_y_scroll()
            .items_center()
            .p_4()
    }

    fn render_waiting(&self, actual: bool, seconds: Option<u64>) -> AnyElement {
        let (title, about) = match actual {
            true => (
                "Running with its plan…",
                "The script is running for real. The plan shows when it ends; if you stop it, there is no plan.",
            ),
            false => ("Working out the plan…", "The script isn't running."),
        };
        Self::plan_state("database-plan-waiting")
            .justify_center()
            .child(
                v_flex()
                    .w_full()
                    .max_w(rems(620. / 16.))
                    .gap_3()
                    .child(
                        h_flex()
                            .gap_3()
                            .child(Spinner::new().small())
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(t(title)))
                            .children(seconds.map(|seconds| {
                                div()
                                    .text_color(ui::muted())
                                    .child(format!("{seconds} s"))
                                    .child(ui::each_second())
                            })),
                    )
                    .when(actual || seconds.is_some(), |state| {
                        state.child(div().text_sm().text_color(ui::muted()).child(t(about)))
                    }),
            )
            .into_any_element()
    }

    fn render_denied(&self, why: &Message, cx: &mut Context<Self>) -> AnyElement {
        let query = self.query();
        let database = query.database.clone().unwrap_or_default();
        let session = query.link.as_ref().and_then(|link| link.on.as_ref());
        let login = session.map_or(String::new(), |session| session.login.clone());
        let script = format!(
            "USE {};\nGRANT SHOWPLAN TO {};",
            ident(&database),
            ident(&login)
        );
        let server = format!("{}: {}", heading(why).unwrap_or_default(), why.text);
        let title = t("Your login can't see plans in {database}").replace("{database}", &database);
        let about = t("{login} lacks the SHOWPLAN permission, which the server asks for both plans. Nothing ran. Run, without a plan, works as always.")
            .replace("{login}", &login);
        let button = Button::new("database-plan-retry")
            .debug_selector(|| "database-plan-retry".into())
            .ghost()
            .xsmall()
            .icon(Icon::new(IconName::RefreshCw))
            .label(t("Try again"))
            .disabled(!query.is_ready())
            .on_click(cx.listener(|this, _, window, cx| {
                this.start_script(Some(Plans::Estimated), window, cx);
            }));
        Self::plan_state("database-plan-denied")
            .child(
                v_flex()
                    .w_full()
                    .max_w(rems(620. / 16.))
                    .gap_3()
                    .child(
                        h_flex()
                            .items_start()
                            .gap_2()
                            .child(
                                Icon::new(IconName::Lock)
                                    .small()
                                    .mt_0p5()
                                    .text_color(ui::danger()),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1()
                                    .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                                    .child(div().text_sm().text_color(ui::muted()).child(about)),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(ui::muted())
                            .child(t("What who manages the server can run")),
                    )
                    .child(ui::well_box().px_3().py_2().child(script.clone()))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(copy("database-plan-grant", script))
                            .child(button),
                    )
                    .child(
                        div()
                            .font_family(ui::mono())
                            .text_xs()
                            .text_color(ui::muted())
                            .child(server),
                    ),
            )
            .into_any_element()
    }

    fn render_none(&self, why: Option<&'static str>, cx: &mut Context<Self>) -> AnyElement {
        let ready = self.query().is_ready();
        let way = |id: &'static str, plans, label: &'static str, about: &'static str| {
            v_flex()
                .flex_1()
                .min_w(rems(230. / 16.))
                .gap_2()
                .items_start()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(t(label)),
                )
                .child(div().text_sm().text_color(ui::muted()).child(t(about)))
                .child(
                    Button::new(id)
                        .debug_selector(move || id.into())
                        .outline()
                        .small()
                        .icon(Icon::new(IconName::Workflow))
                        .label(t(label))
                        .disabled(!ready)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.start_script(Some(plans), window, cx);
                        })),
                )
        };
        Self::plan_state("database-plan-none")
            .justify_center()
            .child(
                v_flex()
                    .w_full()
                    .max_w(rems(620. / 16.))
                    .gap_3()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t(why.unwrap_or("No plan yet"))),
                    )
                    .child(div().text_sm().text_color(ui::muted()).child(t(
                        "The plan shows how SQL Server solves the query, step by step, and where the cost is.",
                    )))
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_start()
                            .gap_5()
                            .child(way(
                                "database-plan-none-estimate",
                                Plans::Estimated,
                                "Estimated plan",
                                "Works out the steps and their cost. It runs nothing.",
                            ))
                            .child(way(
                                "database-plan-none-run",
                                Plans::Actual,
                                "Run with its plan",
                                "Runs the script for real and measures the rows and the time of each step.",
                            )),
                    ),
            )
            .into_any_element()
    }

    fn render_shown(&self, shown: &Shown, cx: &mut Context<Self>) -> Div {
        let statement = shown.shown();
        let over = self.covers_plan();
        v_flex()
            .size_full()
            .min_h_0()
            .children(self.render_statements(shown, cx))
            .child(self.render_say(shown, cx))
            .child(
                h_flex()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .gap_2()
                    .px_3()
                    .pb_2()
                    .child(self.render_canvas(shown, cx))
                    .when(!over, |work| {
                        work.child(self.render_details(shown, false, cx))
                    })
                    .when(over && shown.open, |work| {
                        work.child(self.render_details(shown, true, cx))
                    }),
            )
            .children((!statement.missing_indexes.is_empty()).then(|| self.render_index(shown, cx)))
    }

    /// Which statement of several.
    fn render_statements(&self, shown: &Shown, cx: &mut Context<Self>) -> Option<Div> {
        let count = shown.plan.statements.len();
        if count < 2 && !shown.asked.cut {
            return None;
        }
        let now = shown.statement;
        let turn = |id: &'static str, icon, tip, to: Option<usize>| {
            Button::new(id)
                .debug_selector(move || id.into())
                .ghost()
                .small()
                .icon(Icon::new(icon))
                .tooltip(t(tip))
                .disabled(to.is_none())
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(to) = to {
                        this.turn_statement(to, window, cx);
                    }
                }))
        };
        let label = t("Statement {at} of {count}")
            .replace("{at}", &(now + 1).to_string())
            .replace("{count}", &count.to_string());
        let share =
            t("{share} of the script").replace("{share}", &words::percent(shown.shown().share));
        let (view, plan) = (cx.weak_entity(), shown.plan.clone());
        let list = Button::new("database-plan-statements")
            .debug_selector(|| "database-plan-statements".into())
            .outline()
            .small()
            .min_w_0()
            .child(
                h_flex()
                    .min_w_0()
                    .gap_2()
                    .text_xs()
                    .child(
                        div()
                            .flex_none()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(label),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .max_w(rems(330. / 16.))
                            .truncate()
                            .font_family(ui::mono())
                            .text_color(ui::muted())
                            .child(short(&shown.shown().title())),
                    )
                    .child(div().flex_none().child(share)),
            )
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let menu = menu.scrollable(true).max_h(px(320.));
                plan.statements
                    .iter()
                    .enumerate()
                    .fold(menu, |menu, (at, statement)| {
                        let view = view.clone();
                        let (title, cost, share) = (
                            short(&statement.title()),
                            words::cost(statement.cost),
                            words::percent(statement.share),
                        );
                        menu.item(
                            PopupMenuItem::element(move |_, _| {
                                h_flex()
                                    .debug_selector(move || format!("database-plan-statement-{at}"))
                                    .gap_3()
                                    .text_xs()
                                    .child(div().w(rems(1.5)).child((at + 1).to_string()))
                                    .child(
                                        div()
                                            .w(rems(360. / 16.))
                                            .truncate()
                                            .font_family(ui::mono())
                                            .child(title.clone()),
                                    )
                                    .child(div().w(rems(4.)).text_right().child(cost.clone()))
                                    .child(div().w(rems(3.)).text_right().child(share.clone()))
                            })
                            .checked(at == now)
                            .on_click(move |_, window, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.turn_statement(at, window, cx);
                                });
                            }),
                        )
                    })
            });
        Some(
            h_flex()
                .flex_none()
                .min_w_0()
                .px_3()
                .pb_1()
                .gap_1()
                .child(turn(
                    "database-plan-previous",
                    IconName::ChevronLeft,
                    "Previous statement",
                    now.checked_sub(1),
                ))
                .child(list)
                .child(turn(
                    "database-plan-next",
                    IconName::ChevronRight,
                    "Next statement",
                    Some(now + 1).filter(|to| *to < count),
                ))
                .when(shown.asked.cut, |row| {
                    row.child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(ui::warning())
                            .child(t("The script had more plans than what is kept.")),
                    )
                }),
        )
    }

    /// Where the cost is, and what was expected that didn't happen.
    fn render_say(&self, shown: &Shown, cx: &mut Context<Self>) -> Div {
        let statement = shown.shown();
        let top = statement.top;
        let lead = words::lead(statement).map(|lead| {
            div()
                .id("database-plan-lead")
                .debug_selector(|| "database-plan-lead".into())
                .cursor_pointer()
                .font_weight(FontWeight::SEMIBOLD)
                .border_b_1()
                .border_color(ui::danger().opacity(0.7))
                .hover(|lead| lead.border_color(ui::danger()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.select_step(top, true, window, cx);
                }))
                .child(lead + ".")
        });
        let missed = statement.worst_estimate().map(|at| {
            let script = words::statistics_script(statement, at, &shown.asked.database);
            h_flex()
                .debug_selector(|| "database-plan-missed".into())
                .items_start()
                .gap_2()
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .small()
                        .mt_0p5()
                        .text_color(ui::warning()),
                )
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .flex_wrap()
                        .gap_x_1p5()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ui::warning())
                                .child(t("The estimate failed.")),
                        )
                        .child(div().child(words::missed(statement, at))),
                )
                .children(script.map(|script| {
                    Button::new("database-plan-update-statistics")
                        .debug_selector(|| "database-plan-update-statistics".into())
                        .outline()
                        .xsmall()
                        .label(t("Update statistics…"))
                        .tooltip(t("Take UPDATE STATISTICS to a new query. It runs nothing."))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.take_to_query(script.clone(), window, cx);
                        }))
                }))
        });
        v_flex()
            .flex_none()
            .px_4()
            .pt_1()
            .pb_2()
            .gap_1p5()
            .text_sm()
            .child(
                h_flex().flex_wrap().gap_x_1p5().children(lead).child(
                    div()
                        .max_w_full()
                        .text_color(ui::muted())
                        .child(words::rest(statement)),
                ),
            )
            .children(missed)
    }

    fn render_canvas(&self, shown: &Shown, cx: &mut Context<Self>) -> Div {
        let statement = shown.shown();
        let canvas = &shown.canvas;
        let rem = canvas.rem;
        let steps: Vec<_> = canvas
            .steps(statement, rem)
            .into_iter()
            .map(|at| self.render_step(shown, at, rem, cx))
            .collect();
        let button = |id: &'static str, icon, tip: &'static str, zoom: Zoom| {
            Button::new(id)
                .debug_selector(move || id.into())
                .ghost()
                .xsmall()
                .icon(Icon::new(icon))
                .tooltip(t(tip))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.zoom_plan(zoom, window, cx);
                }))
        };
        let short_legend = self.width - self.column_width() < SHORT_LEGEND;
        v_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .rounded_lg()
            .overflow_hidden()
            .bg(ui::well())
            .child(
                div()
                    .id("database-plan-canvas")
                    .debug_selector(|| "database-plan-canvas".into())
                    .track_focus(&shown.focus)
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .cursor(match canvas.is_dragging() {
                        true => CursorStyle::ClosedHand,
                        false => CursorStyle::OpenHand,
                    })
                    .on_key_down(cx.listener(Self::plan_key))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            if let Some(shown) = this.plan_mut() {
                                shown.canvas.press(event.position);
                                window.focus(&shown.focus, cx);
                            }
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                        let rem = window.rem_size();
                        if let Some(shown) = this.plan_mut() {
                            let statement = &shown.plan.statements[shown.statement];
                            if shown.canvas.drag(event.position, statement, rem) {
                                cx.notify();
                            }
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| this.release_plan(cx)),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| this.release_plan(cx)),
                    )
                    .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                        let rem = window.rem_size();
                        let (delta, zooms) =
                            (event.delta.pixel_delta(rem), event.modifiers.secondary(cx));
                        if let Some(shown) = this.plan_mut() {
                            let statement = &shown.plan.statements[shown.statement];
                            let canvas = &mut shown.canvas;
                            if zooms {
                                let factor = (1. + f32::from(delta.y) / 300.).clamp(0.5, 2.);
                                let zoom = canvas.zoom * factor;
                                canvas.zoom_to(zoom, Some(event.position), statement, rem);
                            } else {
                                canvas.pan_by(delta, statement, rem);
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }))
                    .on_pinch(cx.listener(|this, event: &PinchEvent, window, cx| {
                        let rem = window.rem_size();
                        if let Some(shown) = this.plan_mut() {
                            let statement = &shown.plan.statements[shown.statement];
                            let zoom = shown.canvas.zoom * (1. + event.delta);
                            (shown.canvas).zoom_to(zoom, Some(event.position), statement, rem);
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }))
                    .child(canvas.painter(statement, rem))
                    .children(steps),
            )
            .child(
                h_flex()
                    .flex_none()
                    .h(rems(34. / 16.))
                    .px_3()
                    .gap_3()
                    .text_size(rems(10.5 / 16.))
                    .text_color(ui::muted())
                    .child(
                        h_flex()
                            .gap_1p5()
                            .whitespace_nowrap()
                            .child(
                                div()
                                    .w(rems(18. / 16.))
                                    .h(rems(4. / 16.))
                                    .rounded_sm()
                                    .bg(ui::danger()),
                            )
                            .child(t("Costliest path")),
                    )
                    .when(!short_legend, |legend| {
                        legend
                            .child(div().whitespace_nowrap().child(t("Thicker, more rows")))
                            .child(
                                div()
                                    .whitespace_nowrap()
                                    .child(t("← It is read from right to left")),
                            )
                    })
                    .child(div().flex_1())
                    .child(
                        h_flex()
                            .flex_none()
                            .child(button(
                                "database-plan-zoom-out",
                                IconName::Minus,
                                "Zoom out (−)",
                                Zoom::By(1. / STEP),
                            ))
                            .child(
                                Button::new("database-plan-zoom-whole")
                                    .debug_selector(|| "database-plan-zoom-whole".into())
                                    .ghost()
                                    .xsmall()
                                    .label(words::percent(f64::from(canvas.zoom)))
                                    .tooltip(t("Zoom to 100 % (⇧0)"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.zoom_plan(Zoom::Whole, window, cx);
                                    })),
                            )
                            .child(button(
                                "database-plan-zoom-in",
                                IconName::Plus,
                                "Zoom in (=)",
                                Zoom::By(STEP),
                            ))
                            .child(button(
                                "database-plan-fit",
                                IconName::Scan,
                                "Fit it in view (⇧1)",
                                Zoom::Fit,
                            )),
                    ),
            )
    }

    fn release_plan(&mut self, cx: &mut Context<Self>) {
        if let Some(shown) = self.plan_mut() {
            shown.canvas.release();
            cx.notify();
        }
    }

    /// A step: its cost, what it is called here and on the server, its table
    /// and its rows.
    fn render_step(
        &self,
        shown: &Shown,
        at: usize,
        rem: Pixels,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let statement = shown.shown();
        let step = &statement.operators[at];
        let place = place(step);
        let zoom = shown.canvas.zoom;
        let u = move |size: f32| rems(size * zoom / 16.);
        let (left, top) = shown.canvas.at(place, rem);
        let (costliest, selected) = (at == statement.top, at == shown.selected);
        let missed = step.estimate_miss().is_some();
        let warned = missed || !step.warnings.is_empty();
        let tone = if costliest { ui::danger() } else { ui::muted() };
        let expected = words::count(step.estimated_rows);
        let (rows, below) = match step.actual {
            Some(_) => (
                words::count(step.rows()),
                t("{count} expected").replace("{count}", &expected),
            ),
            None => (expected, t("expected").into()),
        };
        let card = v_flex()
            .size_full()
            .overflow_hidden()
            .px(u(10.))
            .py(u(9.))
            .rounded(u(12.))
            .text_size(u(12.))
            .line_height(relative(1.3))
            .map(|card| {
                if costliest {
                    card.bg(ui::well().blend(ui::danger().opacity(0.13)))
                        .border_2()
                        .border_color(ui::danger())
                } else {
                    card.bg(if selected {
                        ui::raised()
                    } else {
                        ui::surface()
                    })
                    .border_1()
                    .border_color(match step.hot {
                        true => ui::danger().opacity(0.55),
                        false => ui::border(),
                    })
                    .hover(|card| card.bg(ui::surface_hover()))
                }
            })
            .child(
                h_flex()
                    .flex_none()
                    .gap(u(6.))
                    .mb(u(5.))
                    .child(Icon::new(icon(step.kind)).size(u(15.)).text_color(tone))
                    .when(warned, |row| {
                        row.child(
                            Icon::new(IconName::TriangleAlert)
                                .size(u(13.))
                                .text_color(ui::warning()),
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(u(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if costliest { tone } else { ui::fg() })
                            .child(words::percent(step.share)),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .line_clamp(2)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(words::name(step)),
            )
            .child(
                div()
                    .flex_none()
                    // Its table goes in the line that it leaves.
                    .line_clamp(if step.object.is_some() { 1 } else { 2 })
                    .text_size(u(11.))
                    .text_color(ui::muted())
                    .child(step.technical()),
            )
            .children(step.object.as_ref().map(|object| {
                div()
                    .flex_none()
                    .truncate()
                    .font_family(ui::mono())
                    .text_size(u(10.5))
                    .child(object.table())
            }))
            .child(div().flex_1())
            .child(
                div()
                    .flex_none()
                    .child(t("{count} rows").replace("{count}", &rows)),
            )
            .child(
                div()
                    .flex_none()
                    // The result's is narrow, and has room under it.
                    .line_clamp(2)
                    .text_size(u(11.))
                    .map(|line| match missed {
                        true => line
                            .text_color(ui::warning())
                            .font_weight(FontWeight::SEMIBOLD),
                        false => line.text_color(ui::muted()),
                    })
                    .child(below),
            );
        div()
            .id(("database-plan-step", at))
            .debug_selector(move || format!("database-plan-step-{at}"))
            .absolute()
            .left(left)
            .top(top)
            .w(u(place.w))
            .h(u(HEIGHT))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                // The end of a drag is no click.
                let dragged = this.plan_mut().is_some_and(|shown| shown.canvas.dragged);
                if !dragged {
                    this.select_step(at, true, window, cx);
                }
            }))
            .when(selected, |step| {
                step.child(
                    div()
                        .absolute()
                        .inset(px(-4.))
                        .rounded(u(15.))
                        .border_2()
                        .border_color(ui::accent()),
                )
            })
            .when(costliest, |step| {
                step.child(
                    div()
                        .absolute()
                        .left_0()
                        .top(u(-21.))
                        .text_size(u(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ui::danger())
                        .whitespace_nowrap()
                        .child(t("The costliest")),
                )
            })
            .child(card)
    }

    fn render_details(&self, shown: &Shown, over: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let statement = shown.shown();
        let step = &statement.operators[shown.selected];
        let about = match &step.object {
            Some(object) => format!("{} · {}", step.technical(), object.table()),
            None => step.technical(),
        };
        let heading = |text: &'static str| {
            div()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .child(t(text))
        };
        let warnings = words::warnings(statement, step).into_iter().map(|text| {
            h_flex()
                .items_start()
                .gap_2()
                .text_xs()
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .xsmall()
                        .mt_0p5()
                        .text_color(ui::warning()),
                )
                .child(div().flex_1().min_w_0().child(text))
        });
        let details = step.details.iter().map(|(what, sql)| {
            v_flex()
                .gap_1()
                .child(heading(what.label()))
                .child(ui::well_box().px_2().py_1p5().child(sql.clone()))
        });
        v_flex()
            .id("database-plan-details")
            .debug_selector(|| "database-plan-details".into())
            .flex_none()
            .w(rems(DETAILS / 16.))
            .overflow_y_scroll()
            .p_2()
            .gap_3()
            .when(over, |panel| {
                panel
                    .occlude()
                    .absolute()
                    .top_0()
                    .right_3()
                    .bottom(rems(44. / 16.))
                    .p_3()
                    .rounded_xl()
                    .bg(ui::popover_bg())
                    .border_1()
                    .border_color(ui::border_strong())
            })
            .child(
                h_flex()
                    .items_start()
                    .gap_2()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(words::name(step)),
                            )
                            .child(div().text_xs().text_color(ui::muted()).child(about)),
                    )
                    .when(over, |title| {
                        title.child(
                            Button::new("database-plan-details-close")
                                .debug_selector(|| "database-plan-details-close".into())
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::X))
                                .tooltip(t("Close the details"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(shown) = this.plan_mut() {
                                        shown.open = false;
                                        cx.notify();
                                    }
                                })),
                        )
                    }),
            )
            .children(step.about.map(|about| div().text_xs().child(t(about))))
            .children(warnings)
            .child(numbers(step))
            .children(details)
            .when(!step.columns.is_empty(), |panel| {
                panel.child(
                    v_flex().gap_1().child(heading(Detail::COLUMNS)).child(
                        div()
                            .text_xs()
                            .font_family(ui::mono())
                            .child(step.columns.join(", ")),
                    ),
                )
            })
    }

    /// What index the server says it lacks.
    fn render_index(&self, shown: &Shown, cx: &mut Context<Self>) -> Div {
        let statement = shown.shown();
        let index = &statement.missing_indexes[0];
        let script = words::index_script(statement, &shown.asked.database);
        let on = format!(
            "{}.{} ({})",
            index.schema,
            index.table,
            index.keys.join(", ")
        );
        let more = statement.missing_indexes.len() - 1;
        let gain = t("{share} less cost, by SQL Server's estimate")
            .replace("{share}", &words::percent(index.impact / 100.));
        let taken = script.clone();
        v_flex()
            .debug_selector(|| "database-plan-index".into())
            .flex_none()
            .px_4()
            .pb_2()
            .gap_2()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .text_sm()
                    .child(
                        Icon::new(IconName::Lightbulb)
                            .small()
                            .text_color(ui::accent()),
                    )
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w(rems(260. / 16.))
                            .flex_wrap()
                            .gap_x_1p5()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(t("Suggested index")),
                            )
                            .child(div().font_family(ui::mono()).text_xs().child(on))
                            .child(div().text_color(ui::muted()).child(gain))
                            .when(more > 0, |line| {
                                let text = t("…and {count} more");
                                line.child(
                                    div()
                                        .text_color(ui::muted())
                                        .child(text.replace("{count}", &more.to_string())),
                                )
                            }),
                    )
                    .child(
                        Button::new("database-plan-index-see")
                            .debug_selector(|| "database-plan-index-see".into())
                            .ghost()
                            .xsmall()
                            .label(t(if shown.index {
                                "Hide script"
                            } else {
                                "See script"
                            }))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(shown) = this.plan_mut() {
                                    shown.index = !shown.index;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(copy("database-plan-index-copy", script.clone()))
                    .child(
                        Button::new("database-plan-index-take")
                            .debug_selector(|| "database-plan-index-take".into())
                            .outline()
                            .xsmall()
                            .icon(Icon::new(IconName::FileCode))
                            .label(t("Take it to the editor"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.take_to_query(taken.clone(), window, cx);
                            })),
                    ),
            )
            .when(shown.index, |bar| {
                bar.child(
                    ui::well_box()
                        .id("database-plan-index-script")
                        .debug_selector(|| "database-plan-index-script".into())
                        .max_h(rems(140. / 16.))
                        .overflow_y_scroll()
                        .px_3()
                        .py_2()
                        .child(script),
                )
            })
    }
}

/// A step's rows, times and costs: beside what was expected, once it ran.
fn numbers(step: &Operator) -> Div {
    let line = |label: &'static str, expected: Option<String>, value: Div| {
        h_flex()
            .items_start()
            .gap_2()
            .text_xs()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(ui::muted())
                    .child(t(label)),
            )
            .children(expected.map(|text| div().w(rems(5.)).text_right().child(text)))
            .child(value.min_w(rems(5.)).text_right())
    };
    let plain = |label, text: String| line(label, None, div().child(text));
    let strong = || div().font_weight(FontWeight::SEMIBOLD);
    let with_share =
        |cost: f64, share: f64| format!("{} ({})", words::cost(cost), words::percent(share));
    let expected = words::count(step.estimated_rows);
    let read = match &step.actual {
        Some(actual) => actual.rows_read.map(|rows| rows as f64),
        None => step.estimated_rows_read,
    };
    let index = step.object.as_ref().and_then(|object| object.index.clone());
    v_flex()
        .gap_1p5()
        .map(|numbers| match &step.actual {
            Some(actual) => numbers
                .child(
                    line("", Some(t("Expected").into()), div().child(t("Actual")))
                        .text_color(ui::muted()),
                )
                .child(line(
                    "Rows out",
                    Some(expected),
                    strong()
                        .when(step.estimate_miss().is_some(), |rows| {
                            rows.text_color(ui::warning())
                        })
                        .child(words::count(actual.rows as f64)),
                )),
            None => numbers.child(line("Rows expected", None, strong().child(expected))),
        })
        .children(read.map(|rows| {
            let label = match step.actual {
                Some(_) => "Rows it read",
                None => "Rows it would read",
            };
            plain(label, words::count(rows))
        }))
        .children(
            (step.actual.as_ref())
                .and_then(|actual| actual.elapsed_ms)
                .map(|ms| plain("Own time", super::super::results::seconds(ms))),
        )
        .child(line(
            "Own cost",
            None,
            strong().child(with_share(step.cost, step.share)),
        ))
        .child(plain(
            "Disk + processor",
            format!("{} + {}", words::cost(step.io), words::cost(step.cpu)),
        ))
        // Else the two above wouldn't add up to its cost.
        .when(step.estimated_executions > 1., |numbers| {
            numbers.child(plain(
                "Times it was expected to run",
                words::count(step.estimated_executions),
            ))
        })
        .child(plain(
            "Accumulated cost",
            with_share(step.subtree_cost, step.subtree_share),
        ))
        .children(index.map(|index| {
            line(
                "Index",
                None,
                div().min_w_0().font_family(ui::mono()).child(index),
            )
        }))
}
