//! Plans of a server the test plays: what is asked, what shows and where what
//! it suggests goes.

use gentle_core::i18n::{Language, tr};
use gentle_core::sql::library::History;
use gentle_core::sql::plan::{Detail, Plan, phrases};
use gpui_kit::component::WindowExt as _;
// Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
use gpui_kit::{
    Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px, size,
};

use super::{State, words};
use crate::features::database::driver::{Event, Finished, Message, Plans};
use crate::features::database::query::tests::{Dialed, ended, lost, start};
use crate::features::database::results::Tab;
use crate::features::database::tests::{
    Server, Temp, asks, click, error, finished, run, set, text, write,
};
use crate::features::database::view::{DatabaseView, Work};

/// A plan's XML with a statement for each text and its steps.
fn document(statements: &[(&str, f64, String)]) -> String {
    let statements = statements.iter().map(|(text, cost, plan)| {
        format!(
            "<StmtSimple StatementText=\"{text}\" StatementType=\"SELECT\" \
             StatementSubTreeCost=\"{cost}\" StatementEstRows=\"10\"><QueryPlan>{plan}</QueryPlan>\
             </StmtSimple>"
        )
    });
    let statements: String = statements.collect();
    format!(
        "<ShowPlanXML xmlns=\"http://schemas.microsoft.com/sqlserver/2004/07/showplan\">\
         <BatchSequence><Batch><Statements>{statements}</Statements></Batch></BatchSequence>\
         </ShowPlanXML>"
    )
}

fn step(physical: &str, logical: &str, rows: f64, cost: f64, inside: &str) -> String {
    format!(
        "<RelOp PhysicalOp=\"{physical}\" LogicalOp=\"{logical}\" EstimateRows=\"{rows}\" \
         EstimatedRowsRead=\"{}\" EstimateIO=\"0.5\" EstimateCPU=\"0.25\" \
         EstimatedTotalSubtreeCost=\"{cost}\" EstimateRebinds=\"0\" EstimateRewinds=\"0\">\
         {inside}</RelOp>",
        rows * 10.
    )
}

const TABLE: &str = "Database=\"[ventas]\" Schema=\"[dbo]\" Table=\"[Facturas]\"";
const SELECT: &str = "SELECT c.Nombre FROM dbo.Facturas AS f";

/// A join of two scans, sorted; the second scan costs the most. When it ran,
/// forty times more rows came out of that one than expected.
fn joined(ran: bool) -> String {
    let counters = |rows: u64| match ran {
        true => format!(
            "<RunTimeInformation><RunTimeCountersPerThread Thread=\"0\" ActualRows=\"{rows}\" \
             ActualRowsRead=\"124000\" ActualElapsedms=\"900\" ActualExecutions=\"1\" \
             ActualExecutionMode=\"Row\"/></RunTimeInformation>"
        ),
        false => String::new(),
    };
    let scan = step(
        "Clustered Index Scan",
        "Clustered Index Scan",
        1850.,
        8.,
        &format!(
            "{}<IndexScan><Object {TABLE} Index=\"[PK_Facturas]\" Alias=\"[f]\"/><Predicate>\
             <ScalarOperator ScalarString=\"[f].[Vence]&lt;'2026-12-01'\"/></Predicate></IndexScan>",
            counters(74_000)
        ),
    );
    let seek = step(
        "Index Seek",
        "Index Seek",
        100.,
        0.5,
        &format!(
            "{}<IndexScan><Object Schema=\"[dbo]\" Table=\"[Clientes]\"/></IndexScan>",
            counters(100)
        ),
    );
    let join = step(
        "Hash Match",
        "Inner Join",
        100.,
        9.,
        &format!("{}<Hash>{seek}{scan}</Hash>", counters(100)),
    );
    let sort = step(
        "Sort",
        "Sort",
        100.,
        10.,
        &format!("{}<Sort>{join}</Sort>", counters(100)),
    );
    let time = match ran {
        true => "<QueryTimeStats ElapsedTime=\"1200\"/>",
        false => "",
    };
    format!(
        "{time}<MissingIndexes><MissingIndexGroup Impact=\"67.4\"><MissingIndex {TABLE}>\
         <ColumnGroup Usage=\"INEQUALITY\"><Column Name=\"[Vence]\"/></ColumnGroup></MissingIndex>\
         </MissingIndexGroup></MissingIndexes><OptimizerStatsUsage><StatisticsInfo \
         LastUpdate=\"2026-01-02T10:00:00\" {TABLE}/></OptimizerStatsUsage>{sort}"
    )
}

pub(in crate::features::database) fn estimated() -> String {
    document(&[(SELECT, 10., joined(false))])
}

/// Of a script with [`SELECT`] on its second line and `SELECT 2` on the third.
pub(in crate::features::database) fn several() -> String {
    document(&[
        (SELECT, 10., joined(false)),
        (
            "SELECT 2",
            30.,
            step("Table Scan", "Table Scan", 5., 30., ""),
        ),
    ])
}

pub(super) fn overdue() -> Plan {
    Plan::parse(&[estimated()]).unwrap()
}

/// `steps` loops, one inside another, each with a leaf beside.
pub(super) fn deep(steps: usize) -> Plan {
    let leaf = step("Table Scan", "Table Scan", 1., 0., "");
    let open = "<RelOp PhysicalOp=\"Nested Loops\" LogicalOp=\"Inner Join\" EstimateRows=\"9\" \
                EstimatedTotalSubtreeCost=\"9\"><NestedLoops>";
    let close = format!("{leaf}</NestedLoops></RelOp>");
    let plan = format!("{}{leaf}{}", open.repeat(steps), close.repeat(steps));
    Plan::parse(&[document(&[("SELECT 1", 9., plan)])]).unwrap()
}

fn wide<'a>(
    cx: &'a mut TestAppContext,
    temp: &Temp,
) -> (
    Entity<DatabaseView>,
    &'a mut VisualTestContext,
    Server,
    Dialed,
) {
    let (view, cx, server, dialed) = start(cx, temp);
    cx.simulate_resize(size(px(1700.), px(1000.)));
    redraw(&view, cx);
    (view, cx, server, dialed)
}

/// Sizes are known after they are drawn once.
fn redraw(view: &Entity<DatabaseView>, cx: &mut VisualTestContext) {
    for _ in 0..3 {
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    }
}

/// Opens the arrow beside Run, which has the ways to run a script.
fn more(cx: &mut VisualTestContext) {
    let run = cx.debug_bounds("database-run-ways").unwrap();
    let arrow = point(run.right() - px(8.), run.center().y);
    cx.simulate_click(arrow, Modifiers::default());
    cx.run_until_parked();
}

fn choose(cx: &mut VisualTestContext, way: &'static str) {
    more(cx);
    click(cx, way);
}

fn shows(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.debug_bounds(selector).is_some()
}

fn work(view: &Entity<DatabaseView>, cx: &VisualTestContext) -> Work {
    view.read_with(cx, |view, cx| view.work(cx))
}

fn tab(view: &Entity<DatabaseView>, cx: &VisualTestContext) -> Tab {
    view.read_with(cx, |view, _| view.query().results.tab)
}

fn selected(view: &Entity<DatabaseView>, cx: &VisualTestContext) -> usize {
    view.read_with(cx, |view, _| view.query().plan.shown().unwrap().selected)
}

fn history(temp: &Temp) -> usize {
    let file = temp.connections().with_file_name("database-history.json");
    let json = std::fs::read_to_string(file).unwrap_or("[]".into());
    History::parse(&json).unwrap().entries().len()
}

fn denied() -> Message {
    Message {
        text: "SHOWPLAN permission denied in database 'ventas'.".into(),
        number: 262,
        severity: 14,
        state: 4,
        line: None,
        ..error(0)
    }
}

#[gpui_kit::test]
fn an_estimated_plan_asks_nothing_and_leaves_what_the_last_script_answered(
    cx: &mut TestAppContext,
) {
    let temp = Temp::new();
    let (view, cx, mut server, _dialed) = wide(cx, &temp);
    view.update(cx, |view, _| {
        view.link_connection_for_test().production = true;
    });
    write(&view, cx, "SELECT name FROM a");
    run(&view, cx);
    server.ran().unwrap();
    server.answer(cx, [Event::Result(set(&["Ana"])), finished(false)]);
    let before = history(&temp);

    // On production, and it would delete everything.
    write(&view, cx, "DELETE dbo.Facturas\nGO\nDROP TABLE a");
    choose(cx, "database-plan-estimate");
    assert!(!asks(cx));
    assert_eq!(server.ran().unwrap().len(), 2);
    assert_eq!(server.sent.plans, Some(Plans::Estimated));
    assert!(shows(cx, "database-plan-waiting"));
    assert!(shows(cx, "database-bar-state: Working out the plan…"));
    assert_eq!(work(&view, cx).running, 0, "closing would stop nothing");
    // One at a time.
    run(&view, cx);
    assert!(server.ran().is_none());

    server.answer(cx, [Event::Plan(estimated()), finished(false)]);
    redraw(&view, cx);
    assert!(shows(cx, "database-plan-kind: Estimated · nothing ran"));
    assert!(shows(cx, "database-plan-step-0") && shows(cx, "database-plan-lead"));
    assert!(!shows(cx, "database-plan-statements") && !shows(cx, "database-plan-missed"));
    view.read_with(cx, |view, _| {
        let results = &view.query().results;
        assert_eq!((results.tab, results.sets.len()), (Tab::Plan, 1));
        assert!(results.messages.is_empty() && results.finished.is_some());
    });
    assert!(shows(cx, "database-bar-rows: 1 row"));
    assert_eq!(history(&temp), before);

    // A plain run is another story.
    write(&view, cx, "SELECT 1");
    run(&view, cx);
    server.answer(cx, [Event::Result(set(&["Eva"])), finished(false)]);
    assert_eq!(tab(&view, cx), Tab::Results);
    click(cx, "database-results-tabs-2");
    assert!(shows(cx, "database-plan-none"));
}

#[gpui_kit::test]
fn what_an_estimate_says_is_not_the_last_runs(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, server, _dialed) = wide(cx, &temp);
    write(&view, cx, "SELECT 1");
    run(&view, cx);
    let Event::Finished(end) = finished(false) else {
        unreachable!()
    };
    let end = Event::Finished(Finished {
        elapsed: std::time::Duration::from_secs(3_725),
        ..end
    });
    let said = Message {
        text: "MINE".into(),
        error: false,
        ..error(0)
    };
    server.answer(cx, [Event::Message(said), end]);
    choose(cx, "database-plan-estimate");
    assert!(shows(cx, "database-bar-time: 01:02:05"));
    server.answer(cx, [Event::Message(error(0)), finished(true)]);
    view.read_with(cx, |view, _| {
        let results = &view.query().results;
        assert_eq!((results.tab, results.messages.len()), (Tab::Plan, 1));
        assert!(!results.finished.as_ref().unwrap().failed);
    });
    assert!(shows(cx, "database-plan-said-0"));
    assert!(shows(cx, "database-bar-time: 01:02:05"));
    // They go with the plan they are of.
    choose(cx, "database-plan-estimate");
    assert!(!shows(cx, "database-plan-said-0"));
}

#[gpui_kit::test]
fn the_plans_shortcuts_do_nothing_under_the_connections(cx: &mut TestAppContext) {
    use crate::features::database::view::{EstimatePlan, RunWithPlan};
    let temp = Temp::new();
    let (view, cx, mut server, _dialed) = wide(cx, &temp);
    write(&view, cx, "SELECT 1");
    view.update(cx, |view, cx| view.pick(cx));
    view.update_in(cx, |view, window, cx| view.focus_content(window, cx));
    cx.run_until_parked();
    cx.dispatch_action(EstimatePlan);
    cx.dispatch_action(RunWithPlan);
    assert!(server.ran().is_none());
    view.update(cx, |view, _| view.picking = false);
    cx.dispatch_action(EstimatePlan);
    assert!(server.ran().is_some());
}

#[gpui_kit::test]
fn a_run_with_its_plan_is_a_run_with_its_questions_and_its_results(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, _dialed) = wide(cx, &temp);
    write(&view, cx, "DELETE dbo.Facturas");
    choose(cx, "database-plan-run");
    assert!(asks(cx) && server.ran().is_none());
    click(cx, "database-run-anyway");
    assert_eq!(server.ran().unwrap(), ["DELETE dbo.Facturas"]);
    assert_eq!(server.sent.plans, Some(Plans::Actual));
    assert!(shows(cx, "database-plan-waiting"));
    assert_eq!(work(&view, cx).running, 1);

    let answers = [
        Event::Batch {
            at: 0,
            database: "ventas".into(),
        },
        Event::Result(set(&["Ana", "Eva"])),
        Event::Plan(document(&[(SELECT, 10., joined(true))])),
        Event::Affected(3),
        finished(false),
    ];
    server.answer(cx, answers);
    redraw(&view, cx);
    assert!(shows(cx, "database-plan-kind: Actual · 1.20 s"));
    assert!(shows(cx, "database-plan-missed"));
    view.read_with(cx, |view, _| {
        let results = &view.query().results;
        assert_eq!((results.tab, results.rows()), (Tab::Plan, 2));
        assert_eq!((results.sets.len(), results.messages.len()), (1, 1));
        assert!(results.source().is_some());
    });
    assert!(shows(cx, "database-bar-rows: 2 rows"));
    assert_eq!(history(&temp), 1);

    // What came before an error is there, behind the error.
    write(&view, cx, "SELECT 1");
    choose(cx, "database-plan-run");
    let failed = [
        Event::Plan(estimated()),
        Event::Message(error(0)),
        finished(true),
    ];
    server.answer(cx, failed);
    assert_eq!(tab(&view, cx), Tab::Messages);
    view.read_with(cx, |view, _| assert!(view.query().plan.shown().is_some()));

    // Stopped, there is none.
    choose(cx, "database-plan-run");
    let Event::Finished(end) = finished(false) else {
        unreachable!()
    };
    let stopped = Event::Finished(Finished {
        cancelled: true,
        ..end
    });
    server.answer(cx, [Event::Plan(estimated()), stopped]);
    view.read_with(cx, |view, _| {
        assert!(matches!(view.query().plan.state, State::None));
    });
}

#[gpui_kit::test]
fn without_the_permission_it_says_who_can_give_it_and_that_nothing_ran(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, _dialed) = wide(cx, &temp);
    write(&view, cx, "SELECT 1");
    for (button, said) in [("database-plan-estimate", 0), ("database-plan-run", 1)] {
        choose(cx, button);
        server.ran().unwrap();
        server.answer(cx, [Event::NoPlans(denied()), finished(true)]);
        assert!(shows(cx, "database-plan-denied"), "{button}");
        view.read_with(cx, |view, _| {
            assert_eq!(view.query().results.messages.len(), said, "{button}");
        });
    }
    assert_eq!(history(&temp), 0, "nothing was sent");
    click(cx, "database-plan-grant");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(
        copied.as_deref(),
        Some("USE [ventas];\nGRANT SHOWPLAN TO [sa];")
    );
    click(cx, "database-plan-retry");
    server.ran().unwrap();
    assert_eq!(server.sent.plans, Some(Plans::Estimated));
    // In the script, in another database, it is the same.
    server.answer(cx, [Event::Message(denied()), finished(true)]);
    assert!(shows(cx, "database-plan-denied"));

    // Any other error is there too, with its line.
    click(cx, "database-plan-retry");
    server.answer(cx, [Event::Message(error(0)), finished(true)]);
    assert!(shows(cx, "database-plan-none") && shows(cx, "database-plan-said-0"));
    // And what isn't a plan, or has none, is said.
    for (sent, why) in [
        (vec![], super::WITHOUT),
        (vec![Event::PlansCut], super::TOO_LARGE),
        (
            vec![Event::Plan("<a/>".into())],
            "The plan the server sent can't be read.",
        ),
    ] {
        click(cx, "database-plan-none-estimate");
        server.answer(cx, sent.into_iter().chain([finished(false)]));
        view.read_with(cx, |view, _| {
            let state = &view.query().plan.state;
            assert!(matches!(state, State::Nothing(text) if *text == why));
        });
    }
    // Nothing is left waiting for a connection that is gone.
    click(cx, "database-plan-none-estimate");
    assert!(shows(cx, "database-plan-waiting"));
    server.answer(cx, [lost()]);
    assert!(shows(cx, "database-plan-none"));
}

#[gpui_kit::test]
fn several_statements_are_turned_and_marked_in_the_editor(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, server, _dialed) = wide(cx, &temp);
    let script = format!("-- uno\n{SELECT}\nSELECT 2");
    // Only a part of the editor was sent.
    write(&view, cx, &format!("PRINT 1\n{script}\nPRINT 2"));
    view.update(cx, |view, cx| {
        let editor = view.query().script.editor.clone();
        editor.update(cx, |editor, cx| {
            editor.set_selected_range(8..8 + script.len(), cx);
        });
    });
    choose(cx, "database-plan-estimate");
    server.answer(cx, [Event::Plan(several()), finished(false)]);
    redraw(&view, cx);
    let marked = |cx: &VisualTestContext| {
        let whole = text(&view, cx);
        view.read_with(cx, |view, cx| {
            let ranges = view.query().marked.ranges(cx);
            let texts = ranges.into_iter().map(|range| whole[range].to_owned());
            texts.collect::<Vec<_>>()
        })
    };
    assert_eq!(marked(cx), [SELECT]);
    click(cx, "database-plan-next");
    redraw(&view, cx);
    assert_eq!(marked(cx), ["SELECT 2"]);
    view.read_with(cx, |view, cx| {
        let shown = view.query().plan.shown().unwrap();
        assert_eq!((shown.statement, shown.selected), (1, shown.shown().top));
        // What was selected to run still is.
        let editor = view.query().script.editor.read(cx);
        assert_eq!(editor.selected_range(), 8..8 + script.len());
    });
    // The last one.
    click(cx, "database-plan-next");
    assert_eq!(marked(cx), ["SELECT 2"]);
    click(cx, "database-plan-previous");
    redraw(&view, cx);
    assert_eq!(marked(cx), [SELECT]);
    // Out of sight, and once another script runs, nothing is marked.
    click(cx, "database-results-tabs-1");
    redraw(&view, cx);
    assert!(marked(cx).is_empty());
    click(cx, "database-results-tabs-2");
    // The script isn't there any more.
    write(&view, cx, "SELECT 3");
    click(cx, "database-plan-next");
    redraw(&view, cx);
    assert!(marked(cx).is_empty());
}

#[gpui_kit::test]
fn a_step_is_chosen_with_the_mouse_and_the_arrows(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, server, _dialed) = wide(cx, &temp);
    write(&view, cx, SELECT);
    choose(cx, "database-plan-estimate");
    server.answer(cx, [Event::Plan(estimated()), finished(false)]);
    redraw(&view, cx);
    // 0 result, 1 sort, 2 join, 3 seek and 4 the scan, the costliest.
    assert_eq!(selected(&view, cx), 4);
    assert!(shows(cx, "database-plan-details"));
    click(cx, "database-plan-step-2");
    assert_eq!(selected(&view, cx), 2);
    for (keys, expected) in [
        ("left", 1),
        ("left", 0),
        ("left", 0),
        ("right right right", 4),
        ("down", 3),
        ("up", 4),
        ("left down", 3),
        ("right", 3),
    ] {
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        assert_eq!(selected(&view, cx), expected, "{keys}");
    }
    click(cx, "database-plan-lead");
    assert_eq!(selected(&view, cx), 4);

    let zoom = |cx: &VisualTestContext| {
        view.read_with(cx, |view, _| view.query().plan.shown().unwrap().canvas.zoom)
    };
    let fitted = zoom(cx);
    assert!((0.84..=1.).contains(&fitted));
    click(cx, "database-plan-zoom-in");
    assert!(zoom(cx) > fitted);
    cx.simulate_keystrokes("shift-0");
    assert_eq!(zoom(cx), 1.);
    cx.simulate_keystrokes("- -");
    assert!(zoom(cx) < 0.8);
    cx.simulate_keystrokes("shift-1");
    assert_eq!(zoom(cx), fitted);

    // Dragging from a step pans, and its end doesn't choose it.
    cx.simulate_resize(size(px(1000.), px(800.)));
    redraw(&view, cx);
    let from = cx.debug_bounds("database-plan-step-2").unwrap().center();
    let to = from + point(px(60.), px(0.));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(selected(&view, cx), 4);
}

#[gpui_kit::test]
fn what_it_suggests_goes_to_a_new_query_and_does_not_run(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = wide(cx, &temp);
    write(&view, cx, SELECT);
    server.answer(cx, [ended("ventas", false)]);
    choose(cx, "database-plan-run");
    server.ran().unwrap();
    let plan = document(&[(SELECT, 10., joined(true))]);
    server.answer(cx, [Event::Plan(plan), ended("ventas", false)]);
    redraw(&view, cx);
    click(cx, "database-plan-index-see");
    assert!(shows(cx, "database-plan-index-script"));
    for (button, script) in [
        (
            "database-plan-index-take",
            "-- It takes up space, and each write to the table takes a little longer.\n\
             -- Creating it can block the table while it lasts.\n\
             CREATE NONCLUSTERED INDEX [IX_Facturas_Vence]\nON [dbo].[Facturas] ([Vence]);",
        ),
        (
            "database-plan-update-statistics",
            "UPDATE STATISTICS [dbo].[Facturas];",
        ),
    ] {
        click(cx, "database-query-0");
        redraw(&view, cx);
        click(cx, button);
        assert_eq!(text(&view, cx), script);
        let mut new = dialed.take_last();
        new.answer(
            cx,
            [Event::Connected(crate::features::database::tests::session())],
        );
        // It goes to the plan's database, and there it waits.
        assert_eq!(new.ran().unwrap(), ["USE [ventas]\n"]);
        new.answer(cx, [ended("ventas", false)]);
        assert!(new.ran().is_none() && server.ran().is_none());
        assert!(cx.update(|window, cx| !window.notifications(cx).is_empty()));
    }
    click(cx, "database-query-0");
    assert_eq!(text(&view, cx), SELECT, "its own stays");
}

#[gpui_kit::test]
fn the_ways_to_run_are_beside_run_at_any_width(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, _dialed) = wide(cx, &temp);
    write(&view, cx, SELECT);
    for width in [1700., 900., 700.] {
        cx.simulate_resize(size(px(width), px(800.)));
        redraw(&view, cx);
        // Nothing of the plan is in the toolbar until it is asked for.
        assert!(!shows(cx, "database-plan-estimate") && !shows(cx, "database-plan-run"));
        for (way, plans) in [
            ("database-run-only", None),
            ("database-plan-run", Some(Plans::Actual)),
            ("database-plan-estimate", Some(Plans::Estimated)),
        ] {
            choose(cx, way);
            assert!(server.ran().is_some(), "{way} at {width}");
            assert_eq!(server.sent.plans, plans, "{way} at {width}");
            server.answer(cx, [finished(false)]);
            redraw(&view, cx);
        }
    }
}

#[gpui_kit::test]
fn a_narrow_query_has_the_details_over_the_diagram(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, _dialed) = start(cx, &temp);
    cx.simulate_resize(size(px(900.), px(800.)));
    redraw(&view, cx);
    write(&view, cx, SELECT);
    choose(cx, "database-plan-estimate");
    server.ran().unwrap();
    assert_eq!(server.sent.plans, Some(Plans::Estimated));
    server.answer(cx, [Event::Plan(estimated()), finished(false)]);
    redraw(&view, cx);
    assert!(!shows(cx, "database-plan-details"));
    click(cx, "database-plan-step-4");
    redraw(&view, cx);
    // They leave what they are of in sight.
    let (details, step) = (
        cx.debug_bounds("database-plan-details").unwrap(),
        cx.debug_bounds("database-plan-step-4").unwrap(),
    );
    assert!(step.right() <= details.left(), "{step:?} {details:?}");
    click(cx, "database-plan-details-close");
    assert!(!shows(cx, "database-plan-details"));
}

#[test]
fn its_sentences_say_where_the_cost_is_and_what_was_wrong() {
    let plan = overdue();
    let statement = &plan.statements[0];
    assert_eq!(
        words::lead(statement).unwrap(),
        "80 % of the cost is in reading the whole of dbo.Facturas"
    );
    assert_eq!(
        words::rest(statement),
        "It reads its 18,500 rows to keep about 1,850. There is no index by Vence."
    );
    let plan = Plan::parse(&[document(&[(SELECT, 10., joined(true))])]).unwrap();
    let statement = &plan.statements[0];
    let missed = statement.worst_estimate().unwrap();
    assert_eq!(missed, 4);
    assert_eq!(
        words::missed(statement, missed),
        "In “Scan the clustered index”, 1,850 rows were expected and 74,000 came."
    );
    assert_eq!(
        words::warnings(statement, &statement.operators[missed]),
        [
            "40 times more rows came than expected. The statistics of dbo.Facturas are from 2026-01-02."
        ]
    );
    for (value, shown) in [
        (0., "0.0000"),
        (0.00333, "0.0033"),
        (28.416, "28.41"),
        (1234.5, "1,234.50"),
    ] {
        assert_eq!(words::cost(value), shown);
    }
}

#[test]
fn every_step_has_its_icon() {
    use gentle_core::sql::plan::Kind::*;
    use gpui_kit::AssetSource as _;
    for kind in [
        Result, Scan, Seek, Lookup, Join, Aggregate, Sort, Insert, Change, Other,
    ] {
        let path = super::view::icon(kind).path();
        let icon = crate::shared::assets::AppAssets.load(&path);
        assert!(matches!(icon, Ok(Some(_))), "{path}");
    }
}

#[test]
fn every_word_of_a_plan_is_in_spanish() {
    use Detail::*;
    let details = [Seek, Filter, Keep, Join, Residual, Group, Sort, Set].map(Detail::label);
    let all = phrases().chain(details).chain([Detail::COLUMNS]);
    let same: Vec<_> = all
        .filter(|phrase| tr(Language::Spanish, phrase) == *phrase)
        .collect();
    assert!(same.is_empty(), "{same:#?}");
}
