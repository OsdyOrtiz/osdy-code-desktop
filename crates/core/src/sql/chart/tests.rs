use super::*;

const ES: Language = Language::Spanish;
const EN: Language = Language::English;

/// The columns with a `#` are numbers; `NULL` is one.
fn set(columns: &[&str], rows: &[&[&str]]) -> ResultSet {
    let names = columns
        .iter()
        .map(|name| name.trim_start_matches('#').to_owned());
    let mut set = ResultSet::new(names.collect());
    set.numbers = columns.iter().map(|name| name.starts_with('#')).collect();
    for row in rows {
        let cell = |cell: &&str| (*cell != "NULL").then(|| (*cell).to_owned());
        set.push(row.iter().map(cell).collect());
    }
    set
}

fn choice(kind: Kind, x: usize, y: &[Y], aggregate: Aggregate) -> Choice {
    Choice {
        kind,
        x,
        y: y.to_vec(),
        aggregate,
        all: false,
    }
}

/// Each point's X and values, as they are read.
fn read(chart: &Chart) -> Vec<String> {
    let value = |value: &Option<Amount>| value.map_or("-".into(), |value| value.full(EN));
    let point = |at: usize| {
        let values: Vec<_> = chart.points[at].y.iter().map(value).collect();
        format!("{}: {}", chart.label(at, EN), values.join(" "))
    };
    (0..chart.points.len()).map(point).collect()
}

/// As many days from the first of a month as asked, with a value each.
fn days(count: usize) -> ResultSet {
    let mut set = set(&["dia", "#total"], &[]);
    for at in 0..count {
        let day = format!("2026-{:02}-{:02}", at / 28 + 1, at % 28 + 1);
        set.push(vec![Some(day), Some(at.to_string())]);
    }
    set
}

/// `c0` is worth 1, `c1` 2...
fn clients(count: usize) -> ResultSet {
    let mut set = set(&["cliente", "#saldo"], &[]);
    for at in 0..count {
        set.push(vec![Some(format!("c{at}")), Some((at + 1).to_string())]);
    }
    set
}

#[test]
fn names_go_in_horizontal_bars_and_dates_in_bars_or_a_line() {
    let sales = set(
        &["mes", "sucursal", "#facturado", "#cobrado", "#facturas"],
        &[
            &["2025-12-01", "Centro", "10.50", "9.00", "3"],
            &["2026-01-01", "Centro", "20.00", "8.00", "4"],
        ],
    );
    let both = [Y::Column(2), Y::Column(3)];
    // The invoices are another kind of number.
    assert_eq!(
        Choice::automatic(&sales),
        Ok(choice(Kind::Bars, 0, &both, Aggregate::Sum))
    );
    let all = [Y::Column(2), Y::Column(3), Y::Column(4), Y::Rows];
    assert_eq!(measures(&sales), all);
    let kind = |set: &ResultSet| Choice::automatic(set).unwrap().kind;
    assert_eq!(kind(&days(12)), Kind::Bars);
    assert_eq!(kind(&days(13)), Kind::Line);
    assert_eq!(kind(&clients(13)), Kind::Horizontal);
    // At most three.
    let wide = set(
        &["a", "#b", "#c", "#d", "#e"],
        &[&["x", "1", "2", "3", "4"]],
    );
    assert_eq!(Choice::automatic(&wide).unwrap().y.len(), 3);
}

#[test]
fn numbers_that_name_something_are_not_measured() {
    for id in [
        "Id",
        "ID",
        "ClienteId",
        "ClienteID",
        "IDCliente",
        "id_cliente",
        "cliente id",
        "CodigoPostal",
        "código",
        "Folio",
        "Anio",
        "Año",
        "MES",
    ] {
        let set = set(
            &["nombre", &format!("#{id}"), "#total"],
            &[&["a", "7", "1"]],
        );
        assert_eq!(Choice::automatic(&set).unwrap().y, [Y::Column(2)], "{id}");
        // It is still there to choose.
        assert_eq!(measures(&set)[0], Y::Column(1));
    }
    for amount in [
        "paid",
        "Valid",
        "Idle",
        "unidades",
        "total_mes",
        "NumeroDeFacturas",
        "#",
    ] {
        let set = set(
            &["nombre", &format!("#{amount}"), "#total"],
            &[&["a", "7", "1"]],
        );
        let y = Choice::automatic(&set).unwrap().y;
        assert_eq!(y, [Y::Column(1), Y::Column(2)], "{amount}");
    }
    // With nothing but ids, the rows are counted.
    let set = set(
        &["#Id", "nombre", "ciudad"],
        &[
            &["1", "Ana", "Lima"],
            &["2", "Eva", "Lima"],
            &["3", "Leo", "Quito"],
        ],
    );
    let rows = choice(Kind::Horizontal, 2, &[Y::Rows], Aggregate::Sum);
    assert_eq!(Choice::automatic(&set), Ok(rows));
}

#[test]
fn with_nothing_but_numbers_the_year_or_the_first_is_x() {
    let years = set(
        &["#total", "#anio"],
        &[&["5", "2026"], &["7", "2024"], &["NULL", "2025"]],
    );
    let chosen = Choice::automatic(&years).unwrap();
    assert_eq!(
        chosen,
        choice(Kind::Bars, 1, &[Y::Column(0)], Aggregate::Sum)
    );
    // A year is in its order and isn't grouped; its `NULL` is a gap, not zero.
    let chart = Chart::new(&years, &chosen);
    assert_eq!(read(&chart), ["2024: 7", "2025: -", "2026: 5"]);
    assert_eq!((chart.tick(0, ES), chart.year(0)), ("2024".into(), None));

    let alone = set(&["#total"], &[&["5"], &["5"]]);
    let chosen = Choice::automatic(&alone).unwrap();
    assert_eq!((chosen.x, &*chosen.y), (0, &[Y::Rows][..]));
    // An id is a name: by size.
    let ids = set(&["#ClienteId", "#total"], &[&["1", "5"], &["2", "9"]]);
    let chosen = Choice::automatic(&ids).unwrap();
    assert_eq!(chosen.kind, Kind::Horizontal);
    assert_eq!(read(&Chart::new(&ids, &chosen)), ["2: 9", "1: 5"]);
}

#[test]
fn without_numbers_or_rows_it_says_why() {
    assert_eq!(Choice::automatic(&set(&["#a"], &[])), Err(Missing::Rows));
    assert_eq!(Choice::automatic(&set(&[], &[])), Err(Missing::Rows));
    let people = set(
        &["nombre", "pais", "ciudad"],
        &[
            &["Ana", "HN", "La Ceiba"],
            &["Eva", "HN", "Choluteca"],
            &["Leo", "HN", "La Ceiba"],
            &["Zoe", "HN", "NULL"],
            &["Ian", "HN", "NULL"],
            &["Noa", "HN", "NULL"],
        ],
    );
    // The names are all different and the country is always the same.
    let Err(Missing::Numbers(count)) = Choice::automatic(&people) else {
        panic!("it has no numbers");
    };
    assert_eq!(count.x, 2);
    let chart = Chart::new(&people, &count);
    assert_eq!(read(&chart), ["NULL: 3", "La Ceiba: 2", "Choluteca: 1"]);
    assert!(chart.repeats && !chart.capped && chart.without_x == 0);
}

#[test]
fn a_repeated_x_is_added_up_as_asked() {
    let sales = set(
        &["sucursal", "#total"],
        &[
            &["Sur", "0.10"],
            &["Sur", "0.20"],
            &["Sur", "NULL"],
            &["Norte", "-5.25"],
            &["Norte", "9007199254740993.00"],
            &["Este", "NULL"],
        ],
    );
    let draw = |aggregate| {
        let choice = choice(Kind::Bars, 0, &[Y::Column(1), Y::Rows], aggregate);
        read(&Chart::new(&sales, &choice))
    };
    assert_eq!(
        draw(Aggregate::Sum),
        ["Norte: 9007199254740987.75 2", "Sur: 0.30 3", "Este: - 1"]
    );
    assert_eq!(draw(Aggregate::Average)[1..], ["Sur: 0.150 3", "Este: - 1"]);
    assert_eq!(
        draw(Aggregate::Min),
        ["Sur: 0.10 3", "Norte: -5.25 2", "Este: - 1"]
    );
    assert_eq!(
        draw(Aggregate::Max),
        ["Norte: 9007199254740993.00 2", "Sur: 0.20 3", "Este: - 1"]
    );
    assert_eq!(
        draw(Aggregate::Count),
        ["Sur: 2 3", "Norte: 2 2", "Este: 0 1"]
    );
}

#[test]
fn what_does_not_fit_in_an_exact_sum_is_a_float() {
    let most = "99999999999999999999999999999999999999";
    let sum = |values: &[&str]| {
        let rows: Vec<_> = values.iter().map(|value| ["a", *value]).collect();
        let rows: Vec<_> = rows.iter().map(|row| &row[..]).collect();
        let set = set(&["x", "#y"], &rows);
        let choice = choice(Kind::Bars, 0, &[Y::Column(1)], Aggregate::Sum);
        Chart::new(&set, &choice).points[0].y[0].unwrap()
    };
    assert_eq!(sum(&[most, "1"]).full(EN), format!("1{}", "0".repeat(38)));
    assert_eq!(sum(&[most, most]), Amount::Float(2e38));
    assert_eq!(sum(&["1E+300", "1"]), Amount::Float(1e300));
    assert_eq!(sum(&["1.7E+308", "1.7E+308"]), Amount::Float(f64::MAX));
}

#[test]
fn dates_are_in_their_order_and_names_by_size_or_as_they_came() {
    let dates = set(
        &["vence", "#saldo"],
        &[
            &["2026-02-10", "1"],
            &["NULL", "50"],
            &["2025-12-31", "2"],
            &["2026-02-10", "3"],
        ],
    );
    for kind in [Kind::Bars, Kind::Horizontal, Kind::Line] {
        let chart = Chart::new(&dates, &choice(kind, 0, &[Y::Column(1)], Aggregate::Sum));
        assert_eq!(read(&chart), ["Dec 31, 2025: 2", "Feb 10, 2026: 4"]);
        // No date isn't a date, and it is said.
        assert_eq!((chart.without_x, chart.categories), (1, 2));
        assert!(chart.repeats);
    }
    let names = set(&["a", "#b"], &[&["z", "1"], &["y", "1"], &["x", "2"]]);
    let order = |kind| {
        let chart = Chart::new(&names, &choice(kind, 0, &[Y::Column(1)], Aggregate::Sum));
        assert!(!chart.repeats);
        read(&chart)
    };
    assert_eq!(order(Kind::Bars), ["x: 2", "z: 1", "y: 1"]);
    assert_eq!(order(Kind::Line), ["z: 1", "y: 1", "x: 2"]);
}

#[test]
fn past_twelve_names_the_rest_are_worked_out_from_their_rows() {
    let mut set = clients(14);
    // `c0` has 1, 2 and 6; `c1`, 2.
    for more in ["2", "6"] {
        set.push(vec![Some("c0".into()), Some(more.into())]);
    }
    let draw = |aggregate| {
        let choice = choice(Kind::Bars, 0, &[Y::Column(1), Y::Rows], aggregate);
        let chart = Chart::new(&set, &choice);
        assert_eq!((chart.points.len(), chart.categories), (CAP, 14));
        assert!(chart.capped);
        let rest: Vec<_> = chart
            .rest
            .iter()
            .map(|rest| rest.unwrap().full(EN))
            .collect();
        rest.join(" ")
    };
    // c1 and c2; then c0 (an average of 3) and c1, or c0 and c1.
    assert_eq!(draw(Aggregate::Sum), "5 2");
    // (1 + 2 + 6 + 2) / 4 and not (3 + 2) / 2.
    assert_eq!(draw(Aggregate::Average), "2.50 2");
    assert_eq!(draw(Aggregate::Min), "1 4");
    assert_eq!(draw(Aggregate::Max), "3 2");

    let mut every = Choice::automatic(&set).unwrap();
    every.all = true;
    let chart = Chart::new(&set, &every);
    assert_eq!(chart.points.len(), 14);
    assert!(chart.capped && chart.rest.is_empty());
    // Neither a line nor twelve are cut.
    every = Choice::automatic(&clients(12)).unwrap();
    let chart = Chart::new(&clients(12), &every);
    assert!(!chart.capped && chart.rest.is_empty());
    let line = choice(Kind::Line, 0, &[Y::Rows], Aggregate::Sum);
    assert_eq!(Chart::new(&set, &line).points.len(), 14);
}

#[test]
fn the_axis_has_zero_and_round_ticks() {
    let axis = |values: &[&str], count| {
        let rows: Vec<_> = values.iter().map(|value| [*value, *value]).collect();
        let rows: Vec<_> = rows.iter().map(|row| &row[..]).collect();
        let set = set(&["x", "#y"], &rows);
        let choice = choice(Kind::Line, 0, &[Y::Column(1)], Aggregate::Sum);
        Chart::new(&set, &choice).axis(count).ticks
    };
    assert_eq!(axis(&["90", "130"], 3), [0., 50., 100., 150.]);
    assert_eq!(axis(&["-40", "90"], 3), [-50., 0., 50., 100.]);
    assert_eq!(axis(&["-40"], 2), [-40., -20., 0.]);
    // No half invoices.
    assert_eq!(axis(&["1"], 5), [0., 1.]);
    assert_eq!(axis(&["1.0"], 2), [0., 0.5, 1.]);
    assert_eq!(axis(&["0", "NULL"], 5), [0., 1.]);
}

#[test]
fn a_y_lost_next_to_another_is_told() {
    let small = |big: &str, little: &str| {
        let set = set(
            &["x", "#a", "#b"],
            &[&["x", big, little], &["y", "NULL", "0"]],
        );
        let y = [Y::Column(1), Y::Column(2)];
        Chart::new(&set, &choice(Kind::Bars, 0, &y, Aggregate::Sum)).too_small()
    };
    assert_eq!(small("6100", "100"), Some(1));
    assert_eq!(small("6000", "100"), None);
    assert_eq!(small("1", "-61"), Some(0));
    // Alone it wouldn't be seen either.
    assert_eq!(small("6100", "0"), None);
}

#[test]
fn numbers_are_short_on_the_axis_and_full_when_read() {
    for (number, es, en) in [
        (0., "0", "0"),
        (-0., "0", "0"),
        (0.025, "0.025", "0.025"),
        (1.25, "1.25", "1.25"),
        (842.44, "842.4", "842.4"),
        // Half away from zero, by what is written and not by its float.
        (145.25, "145.3", "145.3"),
        (-145.25, "-145.3", "-145.3"),
        (1.005, "1.01", "1.01"),
        (84_250., "84.3 mil", "84.3k"),
        (-9_500., "-9,500", "-9500"),
        (12_500., "12.5 mil", "12.5k"),
        (200_000., "200 mil", "200k"),
        (1_250_000., "1.25 M", "1.25M"),
        (2_500_000_000., "2,500 M", "2.5B"),
        (1e300, "1.0e300", "1.0e300"),
    ] {
        assert_eq!(short(ES, number), es);
        assert_eq!(short(EN, number), en);
    }
    for (text, es) in [
        ("1234567", "1,234,567"),
        ("-842000.5000", "-842,000.50"),
        ("1234.5678", "1,234.5678"),
        ("-0.0001", "-0.0001"),
        ("7.5", "7.5"),
        ("9223372036854775807", "9,223,372,036,854,775,807"),
    ] {
        assert_eq!(Amount::parse(text).unwrap().full(ES), es);
        assert_eq!(Amount::parse(text).unwrap().full(EN), es.replace(',', ""));
    }
    assert_eq!(Amount::Float(1_234.567).full(ES), "1,234.57");
    assert_eq!(Amount::Float(0.).full(ES), "0.00");
    assert_eq!(Amount::Float(0.125).full(ES), "0.125");
    assert_eq!(Amount::Float(300.125).full(ES), "300.13");
}

#[test]
fn dates_are_written_as_they_are_said() {
    let labels = |dates: &[&str], language| {
        let rows: Vec<_> = dates.iter().map(|date| [*date, "1"]).collect();
        let rows: Vec<_> = rows.iter().map(|row| &row[..]).collect();
        let set = set(&["x", "#y"], &rows);
        let chart = Chart::new(&set, &Choice::automatic(&set).unwrap());
        (
            chart.tick(0, language),
            chart.label(0, language),
            chart.year(0),
        )
    };
    let said = |tick: &str, label: &str, year| (tick.to_owned(), label.to_owned(), year);
    let months = ["2026-01-01 00:00:00.000", "2026-02-01 00:00:00.000"];
    assert_eq!(labels(&months, ES), said("ene", "ene 2026", Some(2026)));
    assert_eq!(labels(&months, EN), said("Jan", "Jan 2026", Some(2026)));
    // With other days, the first is a day too.
    let days = ["2026-01-01", "2026-01-02"];
    assert_eq!(labels(&days, ES), said("1 ene", "1 ene 2026", Some(2026)));
    assert_eq!(labels(&days, EN), said("Jan 1", "Jan 1, 2026", Some(2026)));
    let times = ["2026-01-04 10:20:00.000", "2026-01-04 10:20:30.500"];
    assert_eq!(
        labels(&times, ES),
        said("4 ene 10:20", "4 ene 2026 10:20", Some(2026))
    );
    assert_eq!(labels(&times[1..], ES).1, "4 ene 2026 10:20:30.5");
    let offset = labels(&["2026-01-04 10:20:30 -06:00"], ES).1;
    assert_eq!(offset, "4 ene 2026 10:20:30 -06:00");
    // One text among them and they are names, `NULL` included.
    let mixed = ["2026-01-04", "sin fecha", "2026-13-04"];
    assert_eq!(labels(&mixed, ES), said("2026-01-04", "2026-01-04", None));
}

#[test]
fn a_y_is_added_and_taken_out_within_its_limits() {
    let mut chosen = choice(Kind::Bars, 0, &[Y::Rows], Aggregate::Sum);
    assert!(!chosen.toggle(Y::Rows));
    assert!((1..4).all(|at| chosen.toggle(Y::Column(at))));
    assert!(!chosen.toggle(Y::Column(4)));
    assert!(chosen.toggle(Y::Rows));
    assert_eq!(chosen.y, [Y::Column(1), Y::Column(2), Y::Column(3)]);
}

#[test]
fn a_long_line_keeps_its_peaks_in_few_points() {
    let mut set = set(&["#n", "#y"], &[]);
    for at in 0..100_000 {
        let y = match at {
            70_001 => Some("900".into()),
            70_002 => Some("-900".into()),
            _ => (at < 90_000).then(|| (at % 7).to_string()),
        };
        set.push(vec![Some(at.to_string()), y]);
    }
    let line = choice(Kind::Line, 0, &[Y::Column(1)], Aggregate::Sum);
    let chart = Chart::new(&set, &line);
    let kept = chart.outline(0, 1_000);
    assert!(kept.len() <= 1_000 && kept.is_sorted());
    assert!(kept.contains(&70_001) && kept.contains(&70_002));
    assert!(kept.iter().any(|at| chart.points[*at].y[0].is_none()));
    assert_eq!(chart.outline(0, 100_000).len(), 100_000);
}
