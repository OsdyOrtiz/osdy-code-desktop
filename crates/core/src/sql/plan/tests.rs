use super::*;

fn doc(statements: &str) -> String {
    format!(
        "<ShowPlanXML xmlns=\"http://schemas.microsoft.com/sqlserver/2004/07/showplan\"><BatchSequence>\
         <Batch><Statements>{statements}</Statements></Batch></BatchSequence></ShowPlanXML>"
    )
}

fn simple(text: &str, cost: f64, plan: &str) -> String {
    format!(
        "<StmtSimple StatementText=\"{text}\" StatementType=\"SELECT\" StatementSubTreeCost=\"{cost}\" \
         StatementEstRows=\"10\"><QueryPlan>{plan}</QueryPlan></StmtSimple>"
    )
}

/// An operator: its names (`physical` or `physical|logical`), its rows, its
/// accumulated cost and what it holds.
fn op(names: &str, rows: f64, cost: f64, inside: &str) -> String {
    let (physical, logical) = names.split_once('|').unwrap_or((names, names));
    format!(
        "<RelOp PhysicalOp=\"{physical}\" LogicalOp=\"{logical}\" EstimateRows=\"{rows}\" EstimateIO=\"0.5\" \
         EstimateCPU=\"0.25\" EstimatedTotalSubtreeCost=\"{cost}\" EstimateRebinds=\"0\" \
         EstimateRewinds=\"0\">{inside}</RelOp>"
    )
}

/// What ran, one `(thread, rows, ms)` each.
fn ran(mode: &str, threads: &[(u32, u64, u64)]) -> String {
    let each = threads.iter().map(|(thread, rows, ms)| {
        format!(
            "<RunTimeCountersPerThread Thread=\"{thread}\" ActualRows=\"{rows}\" ActualElapsedms=\"{ms}\" \
             ActualExecutions=\"{}\" ActualExecutionMode=\"{mode}\"/>",
            u8::from(*rows > 0)
        )
    });
    let each: String = each.collect();
    format!("<RunTimeInformation>{each}</RunTimeInformation>")
}

fn one(plan: &str) -> Statement {
    let text = doc(&simple("SELECT 1", 10.0, plan));
    Plan::parse(&[text]).unwrap().statements.remove(0)
}

const FACTURAS: &str = "Database=\"[ventas]\" Schema=\"[dbo]\" Table=\"[Facturas]\"";

/// Trimmed from a real plan: a scan with its filter, joined, grouped, sorted.
fn overdue() -> String {
    let scan = op(
        "Clustered Index Scan",
        1850.0,
        8.0,
        &format!(
            "<OutputList><ColumnReference {FACTURAS} Alias=\"[f]\" Column=\"ClienteId\"/></OutputList>\
             <IndexScan><Object {FACTURAS} Index=\"[PK_Facturas]\" Alias=\"[f]\"/><Predicate><ScalarOperator \
             ScalarString=\"[ventas].[dbo].[Facturas].[Vence] as [f].[Vence]&lt;'2026-12-01' AND \
             [ventas].[dbo].[Facturas].[Saldo] as [f].[Saldo]&gt;(0.00)\"/></Predicate></IndexScan>"
        ),
    )
    .replace("EstimateIO", "EstimatedRowsRead=\"1240300\" EstimateIO");
    let seek = op(
        "Index Seek",
        100.0,
        0.5,
        "<IndexScan><Object Schema=\"[dbo]\" Table=\"[Contratos]\" Index=\"[IX_Contratos_Estado]\" Alias=\"[k]\"/>\
         <SeekPredicates><SeekPredicateNew><SeekKeys><Prefix ScanType=\"EQ\"><RangeColumns><ColumnReference \
         Table=\"[Contratos]\" Alias=\"[k]\" Column=\"Estado\"/></RangeColumns><RangeExpressions>\
         <ScalarOperator ScalarString=\"N'Activo'\"/></RangeExpressions></Prefix></SeekKeys></SeekPredicateNew>\
         </SeekPredicates></IndexScan>",
    );
    // The costly side is the second one.
    let join = op(
        "Hash Match|Inner Join",
        1195.0,
        9.0,
        &format!(
            "<Hash><HashKeysBuild><ColumnReference Alias=\"[c]\" Column=\"Id\"/></HashKeysBuild><HashKeysProbe>\
             <ColumnReference Alias=\"[f]\" Column=\"ClienteId\"/></HashKeysProbe>{seek}{scan}</Hash>"
        ),
    );
    let group = op(
        "Hash Match|Aggregate",
        1120.0,
        9.5,
        &format!(
            "<Hash><DefinedValues><DefinedValue><ColumnReference Column=\"Expr1002\"/><ScalarOperator \
             ScalarString=\"SUM([ventas].[dbo].[Facturas].[Saldo] as [f].[Saldo])\"/></DefinedValue>\
             </DefinedValues><HashKeysBuild><ColumnReference Alias=\"[c]\" Column=\"Nombre\"/></HashKeysBuild>\
             {join}</Hash>"
        ),
    );
    let sort = op(
        "Sort",
        1120.0,
        10.0,
        &format!(
            "<OutputList><ColumnReference Alias=\"[c]\" Column=\"Nombre\"/><ColumnReference \
             Column=\"Expr1002\"/></OutputList><Sort><OrderBy><OrderByColumn Ascending=\"0\"><ColumnReference \
             Column=\"Expr1002\"/></OrderByColumn></OrderBy>{group}</Sort>"
        ),
    );
    format!(
        "<MissingIndexes><MissingIndexGroup Impact=\"67.4\"><MissingIndex {FACTURAS}><ColumnGroup \
         Usage=\"INCLUDE\"><Column Name=\"[ClienteId]\"/></ColumnGroup><ColumnGroup Usage=\"INEQUALITY\">\
         <Column Name=\"[Vence]\"/></ColumnGroup><ColumnGroup Usage=\"EQUALITY\"><Column Name=\"[Mi ]]col]\"/>\
         </ColumnGroup></MissingIndex></MissingIndexGroup></MissingIndexes><OptimizerStatsUsage>\
         <StatisticsInfo LastUpdate=\"2026-05-02T10:00:00\" {FACTURAS}/><StatisticsInfo \
         LastUpdate=\"2026-01-02T10:00:00\" {FACTURAS}/></OptimizerStatsUsage>{sort}<ParameterList>\
         <ColumnReference Column=\"@n\" ParameterCompiledValue=\"(3)\" ParameterRuntimeValue=\"(5)\"/></ParameterList>"
    )
}

#[test]
fn a_script_is_its_statements_with_a_plan_and_their_share_of_the_cost() {
    let statements = format!(
        "<StmtSimple StatementText=\"DECLARE @n int = 5;\" StatementType=\"ASSIGN\"/>{}<StmtCond \
         StatementText=\"IF @n &gt; 3\"><Condition/><Then><Statements>{}</Statements></Then></StmtCond>",
        simple(
            "-- uno&#xa;SELECT  a&#xa;FROM t",
            1.0,
            &op("Sort", 1.0, 1.0, "")
        ),
        simple(";&#xa;SELECT 2", 3.0, &op("Sort", 1.0, 3.0, "")),
    );
    let plan = Plan::parse(&[doc(&statements)]).unwrap();
    assert!(!plan.actual());
    assert_eq!(plan.cost(), 4.0);
    let shares: Vec<_> = plan
        .statements
        .iter()
        .map(|s| (s.title(), s.share))
        .collect();
    assert_eq!(
        shares,
        [("SELECT a FROM t".into(), 0.25), ("SELECT 2".into(), 0.75)]
    );

    // A document for each statement, as the actual plans come, adds up alike.
    let each = [
        doc(&simple("SELECT 1", 1.0, &op("Sort", 1.0, 1.0, ""))),
        doc(&simple("SELECT 2", 3.0, &op("Sort", 1.0, 3.0, ""))),
    ];
    let plan = Plan::parse(&each).unwrap();
    assert_eq!(plan.statements[1].share, 0.75);

    let none = doc("<StmtSimple StatementText=\"DECLARE @n int\"/>");
    assert_eq!(Plan::parse(&[none]).unwrap().statements, []);
}

#[test]
fn each_statement_knows_its_lines_in_the_script() {
    let statements = [
        "SELECT 1&#xa;FROM t",
        ";&#xa;SELECT 2",
        "SELECT 2",
        "SELECT @1",
    ]
    .map(|text| simple(text, 1.0, &op("Sort", 1.0, 1.0, "")));
    let plan = Plan::parse(&[doc(&statements.concat())]).unwrap();
    let script = "-- hola\nSELECT 1\nFROM t;\nSELECT 2;\n";
    // A loop runs the same one twice; a parametrized one isn't in the script.
    assert_eq!(
        plan.lines(script),
        [Some(2..=3), Some(4..=4), Some(4..=4), None]
    );
}

#[test]
fn operators_come_with_their_costs_words_and_details() {
    let plan = one(&overdue());
    let names: Vec<_> = plan.operators.iter().map(Operator::technical).collect();
    assert_eq!(
        names,
        [
            "SELECT",
            "Sort",
            "Hash Match (Aggregate)",
            "Hash Match (Inner Join)",
            "Index Seek",
            "Clustered Index Scan"
        ]
    );
    let [result, sort, group, join, seek, scan] = &plan.operators[..] else {
        panic!()
    };
    assert_eq!((result.kind, result.name), (Kind::Result, Some("Result")));
    assert_eq!(result.estimated_rows, 10.0);
    assert_eq!(join.name, Some("Join with a hash table"));
    assert_eq!(join.cost, 0.5);
    assert_eq!((scan.cost, scan.share), (8.0, 0.8));
    assert_eq!((scan.subtree_cost, group.subtree_share), (8.0, 0.95));
    assert_eq!((scan.io, scan.cpu), (0.5, 0.25));
    assert_eq!(scan.estimated_rows_read, Some(1_240_300.0));
    let object = scan.object.as_ref().unwrap();
    assert_eq!(object.table(), "dbo.Facturas");
    assert_eq!(object.index.as_deref(), Some("PK_Facturas"));
    assert_eq!(
        scan.details,
        [(
            Detail::Filter,
            "f.Vence < '2026-12-01' AND f.Saldo > 0.00".into()
        )]
    );
    assert_eq!(
        seek.details,
        [(Detail::Seek, "k.Estado = N'Activo'".into())]
    );
    assert_eq!(join.details, [(Detail::Join, "c.Id = f.ClienteId".into())]);
    assert_eq!(group.details, [(Detail::Group, "c.Nombre".into())]);
    assert_eq!(sort.details, [(Detail::Sort, "SUM(f.Saldo) DESC".into())]);
    assert_eq!(sort.columns, ["c.Nombre", "SUM(f.Saldo)"]);

    let odd = one(&op("Quantum Join|Maybe Join", 1.0, 1.0, ""));
    let odd = &odd.operators[1];
    assert_eq!((odd.kind, odd.name), (Kind::Other, None));
    assert_eq!(odd.technical(), "Quantum Join (Maybe Join)");
}

#[test]
fn a_lookup_and_a_row_goal_scan_are_told_apart() {
    let lookup = one(&op(
        "Clustered Index Seek",
        1.0,
        1.0,
        "<IndexScan Lookup=\"1\"/>",
    ));
    assert_eq!(lookup.operators[1].technical(), "Key Lookup");
    assert_eq!(lookup.operators[1].kind, Kind::Lookup);
    let scan = one(&op("Table Scan", 1.0, 1.0, ""));
    assert_ne!(scan.operators[1].about, one(&overdue()).operators[5].about);
}

#[test]
fn the_costliest_path_goes_straight_on_the_top_row() {
    let plan = one(&overdue());
    assert_eq!(plan.top, 5);
    let places: Vec<_> = plan
        .operators
        .iter()
        .map(|o| (o.column, o.row, o.slot, o.hot))
        .collect();
    assert_eq!(
        places,
        [
            (0, 0, 0, true),
            (1, 0, 0, true),
            (2, 0, 0, true),
            (3, 0, 0, true),
            (4, 1, 1, false),
            (4, 0, 0, true)
        ]
    );
    assert!(plan.operators[5].thickness > plan.operators[4].thickness);
}

#[test]
fn the_summary_and_the_index_it_lacks_are_facts() {
    let plan = one(&overdue());
    let summary = plan.summary();
    assert_eq!((summary.operator, summary.share), (5, 0.8));
    assert_eq!(
        (summary.rows_read, summary.rows_kept),
        (Some(1_240_300.0), 1850.0)
    );
    let index = summary.missing_index.unwrap();
    assert_eq!(index.impact, 67.4);
    assert_eq!(index.keys, ["Mi ]col", "Vence"]);
    assert_eq!(
        index.script("VENTAS"),
        "CREATE NONCLUSTERED INDEX [IX_Facturas_Mi_col_Vence]\nON [dbo].[Facturas] ([Mi ]]col], [Vence])\n\
         INCLUDE ([ClienteId]);"
    );
    assert!(
        index
            .script("otra")
            .contains("ON [ventas].[dbo].[Facturas] (")
    );
    let [old] = &plan.statistics[..] else {
        panic!()
    };
    assert_eq!(old.updated, "2026-01-02T10:00:00");
    assert_eq!(old.script("ventas"), "UPDATE STATISTICS [dbo].[Facturas];");
    assert_eq!(
        plan.parameters,
        [Parameter {
            name: "@n".into(),
            compiled: Some("3".into()),
            runtime: Some("5".into())
        }]
    );
}

#[test]
fn row_mode_time_loses_its_children_and_batch_mode_time_does_not() {
    let nest = |mode: &str, compute: &str| {
        let scan = op("Table Scan", 5.0, 1.0, &ran(mode, &[(0, 5, 70)]));
        let compute = op(
            "Compute Scalar",
            5.0,
            1.0,
            &format!("{compute}<ComputeScalar>{scan}</ComputeScalar>"),
        );
        let sort = op(
            "Sort",
            5.0,
            2.0,
            &format!("{}<Sort>{compute}</Sort>", ran(mode, &[(0, 5, 100)])),
        );
        one(&format!("<QueryTimeStats ElapsedTime=\"250\"/>{sort}"))
    };
    let own = |plan: &Statement| -> Vec<_> {
        plan.operators
            .iter()
            .map(|o| o.actual.as_ref().unwrap().elapsed_ms)
            .collect()
    };
    let rows = nest("Row", "");
    assert!(rows.actual);
    assert_eq!(rows.elapsed_ms, Some(250));
    // The compute scalar has no counters: its child's time and rows go through.
    assert_eq!(own(&rows), [Some(150), Some(30), None, Some(70)]);
    assert_eq!(rows.operators[2].actual.as_ref().unwrap().rows, 5);
    assert_eq!(
        own(&nest("Batch", "")),
        [Some(80), Some(100), None, Some(70)]
    );
}

#[test]
fn parallel_threads_add_their_rows_and_the_slowest_gives_the_time() {
    let scan = op(
        "Table Scan",
        90.0,
        1.0,
        &ran("Row", &[(0, 0, 0), (1, 30, 40), (2, 60, 10)]),
    );
    let sort = op(
        "Sort",
        90.0,
        2.0,
        &format!(
            "{}<Sort>{scan}</Sort>",
            ran("Row", &[(0, 0, 0), (1, 30, 50), (2, 60, 45)])
        ),
    );
    let gather = op(
        "Parallelism|Gather Streams",
        90.0,
        3.0,
        &format!(
            "{}<Parallelism>{sort}</Parallelism>",
            ran("Row", &[(0, 90, 65)])
        ),
    );
    let plan = one(&gather);
    let sort = plan.operators[2].actual.as_ref().unwrap();
    assert_eq!((sort.rows, sort.executions, sort.threads), (90, 2, 2));
    // Thread by thread: 50-40 and 45-10, not 50-40.
    assert_eq!(sort.elapsed_ms, Some(35));
    // Its own thread isn't any of its children's.
    assert_eq!(
        plan.operators[1].actual.as_ref().unwrap().elapsed_ms,
        Some(15)
    );
}

#[test]
fn an_estimate_misses_when_ten_times_more_rows_arrive_over_every_execution() {
    let scan = |rows: u64, rebinds: u32| {
        let scan = op("Table Scan", 10.0, 1.0, &ran("Row", &[(0, rows, 1)]));
        one(&scan.replace(
            "EstimateRebinds=\"0\"",
            &format!("EstimateRebinds=\"{rebinds}\""),
        ))
    };
    assert_eq!(scan(100, 0).worst_estimate(), None);
    assert_eq!(scan(520, 0).operators[1].estimate_miss(), Some(52.0));
    assert_eq!(scan(520, 0).worst_estimate(), Some(1));
    let looped = scan(520, 99);
    assert_eq!(looped.operators[1].estimated_rows, 1000.0);
    assert_eq!(looped.worst_estimate(), None);
    assert_eq!(one(&overdue()).worst_estimate(), None);

    // The step where it began, not those it drags along.
    let under = op("Table Scan", 10.0, 1.0, &ran("Row", &[(0, 200, 1)]));
    let over = op(
        "Sort",
        1.0,
        2.0,
        &format!("{}<Sort>{under}</Sort>", ran("Row", &[(0, 200, 1)])),
    );
    assert_eq!(one(&over).worst_estimate(), Some(2));
}

#[test]
fn warnings_say_what_the_server_saw() {
    let sort = op(
        "Sort",
        1.0,
        1.0,
        "<Warnings NoJoinPredicate=\"1\"><SpillToTempDb SpillLevel=\"2\" SpilledThreadCount=\"4\"/>\
         <SortSpillDetails GrantedMemoryKb=\"2048\" WritesToTempDb=\"2252\"/><ColumnsWithNoStatistics>\
         <ColumnReference Alias=\"[f]\" Column=\"Vence\"/></ColumnsWithNoStatistics><Wait/></Warnings>",
    );
    let plan = one(&format!(
        "<Warnings><PlanAffectingConvert ConvertIssue=\"Seek Plan\" Expression=\"CONVERT_IMPLICIT(int,[f].[Codigo],0)=(7)\"/><PlanAffectingConvert ConvertIssue=\"Seek Plan\" \
         Expression=\"CONVERT_IMPLICIT(int,[f].[Codigo],0)=(7)\"/><MemoryGrantWarning \
         GrantWarningKind=\"Excessive Grant\" GrantedMemory=\"900\" MaxUsedMemory=\"10\"/></Warnings>{sort}"
    ));
    assert_eq!(
        plan.operators[1].warnings,
        [
            Warning::NoJoinPredicate,
            Warning::Spill {
                level: Some(2),
                pages: Some(2252),
                granted_kb: Some(2048)
            },
            Warning::NoStatistics(vec!["f.Vence".into()]),
            Warning::Other("Wait".into()),
        ]
    );
    assert_eq!(
        plan.operators[0].warnings,
        [
            Warning::Conversion {
                seek: true,
                expression: "CONVERT_IMPLICIT(int,f.Codigo,0) = (7)".replace("(7)", "7")
            },
            Warning::MemoryGrant {
                kind: "Excessive Grant".into(),
                granted_kb: 900,
                used_kb: 10
            },
        ]
    );
}

#[test]
fn what_is_shared_lists_every_value_it_carries() {
    let text = "SELECT TOP 3 CONVERT(varchar(20), f.Id, 103) -- clave 9988&#xa;FROM dbo.Facturas AS f \
                WHERE f.Vence &lt; '2026-12-01' AND f.Saldo &gt; 0 AND k.Estado = N'it''s' AND x IN (1, -2)";
    let plan = Plan::parse(&[doc(&simple(text, 10.0, &overdue()))]).unwrap();
    let shared = plan.statements[0].to_share();
    let values: Vec<_> = shared
        .literals
        .iter()
        .map(|l| (l.context.as_str(), l.value.as_str()))
        .collect();
    assert_eq!(
        values,
        [
            ("TOP", "3"),
            ("f.Vence <", "'2026-12-01'"),
            ("f.Saldo >", "0"),
            ("k.Estado =", "'it''s'"),
            ("x IN", "1"),
            ("x IN", "-2"),
            ("@n =", "5"),
            // Only in the plan: the script's own are not said twice.
            ("k.Estado =", "'Activo'"),
            ("f.Saldo >", "0.00"),
        ]
    );
    for said in [
        "Estimated plan",
        "dbo.Facturas",
        "Clustered Index Scan",
        "1240300 rows read",
        "80%",
        "CREATE NONCLUSTERED INDEX",
    ] {
        assert!(shared.text.contains(said), "{said}: {}", shared.text);
    }
    assert!(!shared.text.contains("9988"), "comments stay here");
}

/// Past 2^53 a float takes them for the same.
#[test]
fn two_large_numbers_are_two_values() {
    let text = "SELECT 1 FROM t WHERE Saldo &gt; 9007199254740992";
    let steps = overdue().replace("(0.00)", "(9007199254740993)");
    let plan = Plan::parse(&[doc(&simple(text, 10.0, &steps))]).unwrap();
    let shared = plan.statements[0].to_share();
    let large = shared.literals.iter().map(|l| l.value.as_str());
    let large: Vec<_> = large.filter(|value| value.starts_with("9007")).collect();
    assert_eq!(large, ["9007199254740992", "9007199254740993"]);
}

#[test]
fn what_is_not_a_plan_or_is_too_big_is_refused() {
    for text in [
        "",
        "hola",
        "<a/>",
        "<ShowPlanXML>",
        "<!DOCTYPE a [<!ENTITY b \"c\">]><ShowPlanXML/>",
    ] {
        assert_eq!(Plan::parse(&[text]), Err(Error::NotAPlan), "{text}");
    }
    let marked = format!(
        "\u{feff}<?xml version=\"1.0\" encoding=\"utf-16\"?>{}",
        doc("")
    );
    assert_eq!(Plan::parse(&[marked]).unwrap().statements, []);
    assert_eq!(
        Plan::parse(&[" ".repeat(MAX_BYTES + 1)]),
        Err(Error::TooBig)
    );
    assert_eq!(
        Plan::parse(&[doc(&"<a/>".repeat(1_100_000))]),
        Err(Error::TooBig)
    );
    // Both would take the reader forever.
    let attributes: String = (0..50_000).map(|n| format!(" a{n}=\"\"")).collect();
    assert_eq!(
        Plan::parse(&[doc(&format!("<a{attributes}/>"))]),
        Err(Error::NotAPlan)
    );
    let spaces: String = (0..50_000)
        .map(|n| format!("<a xmlns:a{n}=\"{n}\">"))
        .collect();
    assert_eq!(Plan::parse(&[spaces]), Err(Error::NotAPlan));
}

#[test]
fn a_deep_plan_neither_overflows_nor_overlaps() {
    let depth = 20_000;
    let open = "<RelOp PhysicalOp=\"Nested Loops\" LogicalOp=\"Inner Join\" EstimateRows=\"9\" \
                EstimatedTotalSubtreeCost=\"9\"><NestedLoops>";
    let leaf = op("Table Scan", 1.0, 0.0, "");
    let deep = format!(
        "{}{leaf}{}",
        open.repeat(depth),
        "</NestedLoops></RelOp>".repeat(depth)
    );
    assert_eq!(one(&deep).operators.len(), depth + 2);

    // Five hundred joins, a leaf at each.
    let wide = format!(
        "{}{leaf}{}",
        open.repeat(500),
        format!("{leaf}</NestedLoops></RelOp>").repeat(500)
    );
    let plan = one(&wide);
    let places: std::collections::HashSet<_> =
        plan.operators.iter().map(|o| (o.column, o.row)).collect();
    assert_eq!(places.len(), plan.operators.len());
    for at in &plan.operators[1..] {
        let parent = &plan.operators[at.parent.unwrap()];
        assert!(at.column == parent.column + 1 && at.row >= parent.row);
    }
    assert!(plan.to_share().text.contains("902 cheaper steps left out"));
}

#[test]
fn wild_numbers_stay_numbers() {
    let plan = one(
        &op("Sort", f64::MAX, f64::MAX, "").replace("EstimateIO=\"0.5\"", "EstimateIO=\"NaN\"")
    );
    let sort = &plan.operators[1];
    assert!(sort.share.is_finite() && sort.estimated_rows.is_finite());
    assert_eq!(sort.io, 0.0);
}

#[test]
fn a_shared_plan_has_no_password() {
    let plan = doc(&simple(
        "SELECT a FROM t WHERE Password = 's3cret-word' AND b = 'x'",
        1.0,
        "<ParameterList><ColumnReference Column=\"@password\" \
         ParameterCompiledValue=\"'s3cret-word'\"/></ParameterList>\
         <RelOp PhysicalOp=\"Filter\" LogicalOp=\"Filter\" EstimateRows=\"1\" \
         EstimatedTotalSubtreeCost=\"1\"><Filter><Predicate><ScalarOperator \
         ScalarString=\"[t].[Password]='s3cret-word'\"/></Predicate></Filter></RelOp>",
    ));
    let share = Plan::parse(&[plan]).unwrap().statements[0].to_share();
    assert!(!share.text.contains("s3cret-word"), "{}", share.text);
    assert!(
        !share
            .literals
            .iter()
            .any(|l| l.value.contains("s3cret-word"))
    );
    assert!(share.literals.iter().any(|l| l.value == "'x'"));
}

#[test]
fn every_phrase_is_offered_for_translation() {
    let all: Vec<_> = phrases().collect();
    for operator in one(&overdue()).operators {
        assert!(all.contains(&operator.name.unwrap()) && all.contains(&operator.about.unwrap()));
    }
}
