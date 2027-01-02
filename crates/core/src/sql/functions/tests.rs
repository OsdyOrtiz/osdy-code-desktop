use std::collections::HashSet;

use super::*;
use crate::sql::complete::{ItemKind, complete};
use crate::sql::schema::Schema;

fn all(language: Language) -> Vec<Rc<Card>> {
    cards(&[], language)
}

fn card(name: &str) -> Card {
    let mut all = all(Language::Spanish).into_iter();
    Card::clone(&all.find(|card| card.name == name).unwrap())
}

/// What is written, and the text in each of its gaps.
fn written_of(card: &Card) -> (String, Vec<String>) {
    let Written { text, gaps } = card.write(None, None);
    let gaps = gaps.into_iter().map(|gap| text[gap.range].to_owned());
    let gaps = gaps.collect();
    (text, gaps)
}

fn of_the_database() -> Vec<schema::Function> {
    let list = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
        let pairs = pairs.iter();
        pairs.map(|(a, b)| (a.to_string(), b.to_string())).collect()
    };
    vec![
        schema::Function {
            schema: "dbo".into(),
            name: "Cuota {0} mensual".into(),
            table: false,
            parameters: list(&[("@Monto", "decimal(18,2)"), ("@Plazo", "int")]),
            returns: list(&[("", "money")]),
            description: "Lo que se paga cada mes".into(),
        },
        schema::Function {
            schema: "ventas".into(),
            name: "facturas".into(),
            table: true,
            parameters: Vec::new(),
            returns: list(&[("Numero", "nvarchar(20)"), ("Fecha de pago", "date")]),
            description: String::new(),
        },
    ]
}

/// The names of what is found in Spanish, over the server's and a database's.
fn found(typed: &str) -> Vec<String> {
    let cards = cards(&of_the_database(), Language::Spanish);
    let found = search(&cards, typed).into_iter();
    found.map(|at| cards[at].name.clone()).collect()
}

#[test]
fn every_function_is_told_whole_in_both_languages() {
    let (english, spanish) = (all(Language::English), all(Language::Spanish));
    let names: HashSet<_> = english.iter().map(|card| &card.name).collect();
    assert_eq!(names.len(), english.len());
    for group in &Group::ALL[..9] {
        assert!(english.iter().any(|card| card.group == *group), "{group:?}");
        let title = tr(Language::Spanish, group.title());
        assert!(title != group.title() || *group == Group::Json, "{title}");
    }
    for ((function, en), es) in list::FUNCTIONS.iter().zip(&english).zip(&spanish) {
        let name = &en.name;
        for text in [function.what, function.words, function.note] {
            let told = tr(Language::Spanish, text);
            assert!(text.is_empty() || told != text, "{name}: {text}");
        }
        assert!(
            !function.what.is_empty() && !function.words.is_empty(),
            "{name}"
        );
        assert!(!en.returns.is_empty(), "{name}");
        let (script, result) = en.example.unwrap();
        assert!(script.contains(&**name) && !result.is_empty(), "{name}");
        for (parameter, told) in en.parameters.iter().zip(&es.parameters) {
            assert!(!parameter.kind.is_empty(), "{name}");
            assert!(
                !parameter.help.is_empty() && parameter.help != told.help,
                "{name}"
            );
            for (word, told) in parameter.words.iter().zip(&told.words) {
                let same = word.help == told.help && !word.help.ends_with("bytes");
                assert!(!same, "{name}: {}", word.word);
            }
        }
        for card in [en, es] {
            // Each one is in how it is called, and in what is written unless
            // it can be left out.
            let (signature, inks) = card.signature();
            let named = inks.iter().filter(|(_, ink)| *ink == Ink::Parameter);
            let mut named: Vec<_> = named.map(|(range, _)| &signature[range.clone()]).collect();
            let mut own: Vec<_> = card.parameters.iter().map(|p| &*p.name).collect();
            named.sort_unstable();
            own.sort_unstable();
            assert_eq!(named, own, "{signature}");
            let Written { text, gaps } = card.write(None, None);
            let mut filled: Vec<_> = gaps.iter().map(|gap| gap.parameter).collect();
            filled.sort_unstable();
            let needed =
                (0..card.parameters.len()).filter(|&at| card.parameters[at].need == Need::Always);
            assert_eq!(filled, needed.collect::<Vec<_>>(), "{text}");
            assert!(text.starts_with(&**name), "{text}");
            assert!(
                !text.contains(['{', '}', '[', ']', '|']) && !text.contains("  "),
                "{text}"
            );
            assert_eq!(
                text.matches('(').count(),
                text.matches(')').count(),
                "{text}"
            );
        }
    }
}

#[test]
fn what_is_written_is_what_a_call_needs() {
    let check = |name: &str, text: &str, gaps: &[&str]| {
        let (written, filled) = written_of(&card(name));
        assert_eq!(written, text);
        assert_eq!(filled, gaps, "{text}");
    };
    check(
        "DATEADD",
        "DATEADD(parte, numero, fecha)",
        &["parte", "numero", "fecha"],
    );
    check("CAST", "CAST(valor AS tipo)", &["valor", "tipo"]);
    check("COUNT", "COUNT(*)", &["*"]);
    check("SUM", "SUM(valor)", &["valor"]);
    check("GETDATE", "GETDATE()", &[]);
    check("CURRENT_TIMESTAMP", "CURRENT_TIMESTAMP", &[]);
    check("RAND", "RAND()", &[]);
    check("TRIM", "TRIM(texto)", &["texto"]);
    check(
        "LAG",
        "LAG(valor) OVER (ORDER BY orden)",
        &["valor", "orden"],
    );
    check(
        "ROW_NUMBER",
        "ROW_NUMBER() OVER (ORDER BY orden)",
        &["orden"],
    );
    check(
        "PERCENTILE_CONT",
        "PERCENTILE_CONT(0.5) WITHIN GROUP (ORDER BY numero) OVER ()",
        &["0.5", "numero"],
    );
    check("STRING_AGG", "STRING_AGG(valor, ', ')", &["valor", "', '"]);
    check(
        "DATEFROMPARTS",
        "DATEFROMPARTS(anio, mes, dia)",
        &["anio", "mes", "dia"],
    );
    let english = all(Language::English);
    let dateadd = english.iter().find(|card| card.name == "DATEADD").unwrap();
    assert_eq!(written_of(dateadd).0, "DATEADD(part, number, date)");

    // Apart from the words it goes between, and only from them.
    let between = |before, after| card("GETDATE").write(before, after).text;
    assert_eq!(between(Some('T'), Some('f')), " GETDATE() ");
    assert_eq!(between(Some('('), Some(',')), "GETDATE()");
    let after_word = card("LEN").write(Some('T'), None);
    assert_eq!(&after_word.text[after_word.gaps[0].range.clone()], "texto");
}

#[test]
fn a_type_has_its_name_in_any_language() {
    let eomonth = card("EOMONTH");
    assert_eq!(
        (&*eomonth.returns, &*eomonth.parameters[0].kind),
        ("date", "date")
    );
    assert_eq!(eomonth.parameters[0].name, "fecha");
    assert_eq!(card("LEN").parameters[0].kind, "varchar o nvarchar");
}

#[test]
fn how_it_is_called_says_what_can_be_left_out() {
    let signature = |name| card(name).signature().0;
    assert_eq!(signature("CHARINDEX"), "CHARINDEX(busca, texto [, inicio])");
    assert_eq!(signature("RAND"), "RAND([semilla])");
    assert_eq!(signature("COUNT"), "COUNT(* | [DISTINCT] columna)");
    let (text, inks) = card("RAND").signature();
    let inks: Vec<_> = inks.into_iter().map(|(at, ink)| (&text[at], ink)).collect();
    use Ink::*;
    assert_eq!(
        inks,
        [
            ("RAND", Name),
            ("(", Text),
            ("[", Bracket),
            ("semilla", Parameter),
            ("]", Bracket),
            (")", Text)
        ]
    );
}

#[test]
fn a_databases_own_are_told_as_it_has_them() {
    let cards = cards(&of_the_database(), Language::Spanish);
    let [quota, invoices] = &cards[cards.len() - 2..] else {
        unreachable!()
    };
    assert_eq!((quota.group, invoices.group), (Group::Own, Group::Own));
    assert_eq!(
        written_of(quota),
        (
            "dbo.[Cuota {0} mensual](Monto, Plazo)".into(),
            vec!["Monto".into(), "Plazo".into()]
        )
    );
    assert_eq!(
        quota.signature().0,
        "dbo.[Cuota {0} mensual](@Monto decimal(18,2), @Plazo int)"
    );
    assert_eq!(quota.returns, "money");
    assert_eq!(quota.what, "Lo que se paga cada mes");
    assert!(!quota.table && invoices.table);
    assert_eq!(
        written_of(invoices),
        ("ventas.facturas()".into(), Vec::new())
    );
    assert_eq!(
        invoices.returns,
        "una tabla: Numero nvarchar(20), [Fecha de pago] date"
    );
    assert_eq!((invoices.example, &*invoices.what), (None, ""));
}

#[test]
fn a_search_finds_by_name_first_and_then_by_what_it_does() {
    assert_eq!(found("dateadd"), ["DATEADD"]);
    assert_eq!(found("DATED")[..2], ["DATEDIFF", "DATEDIFF_BIG"]);
    assert_eq!(found("LEN")[0], "LEN");
    // In the order of the groups, the most used first.
    assert_eq!(found("quitar espacios")[..3], ["TRIM", "LTRIM", "RTRIM"]);
    assert_eq!(found("remove spaces")[..3], ["TRIM", "LTRIM", "RTRIM"]);
    for (typed, name) in [
        ("redondear", "ROUND"),
        ("MAYUSCULAS", "UPPER"),
        ("mayúsculas", "UPPER"),
        ("raiz", "SQRT"),
        ("unir textos", "CONCAT"),
        ("sumar días a una fecha", "DATEADD"),
        ("average", "AVG"),
        ("cuota", "dbo.[Cuota {0} mensual]"),
        ("dbo.cuota", "dbo.[Cuota {0} mensual]"),
        ("paga mes", "dbo.[Cuota {0} mensual]"),
        ("ventas.fac", "ventas.facturas"),
    ] {
        assert!(found(typed).iter().any(|found| found == name), "{typed}");
    }
    assert_eq!(found("redondear")[0], "ROUND");
    assert_eq!(found("factorial"), [""; 0]);
    assert_eq!(found("quitar factorial"), [""; 0]);
    // Nothing said: all, by name.
    for nothing in ["", "  ", "de la"] {
        let all = found(nothing);
        assert_eq!(all.len(), list::FUNCTIONS.len() + 2);
        assert_eq!(all[..3], ["ABS", "APPROX_COUNT_DISTINCT", "ASCII"]);
    }
}

#[test]
fn the_part_of_a_name_that_was_typed_is_marked() {
    let matched = |name: &str, typed| {
        let card = Card {
            name: name.into(),
            ..card("LEN")
        };
        card.matched(typed).map(|range| name[range].to_owned())
    };
    assert_eq!(matched("DATEADD", "add ").as_deref(), Some("ADD"));
    assert_eq!(matched("dbo.Año", "ano").as_deref(), Some("Año"));
    assert_eq!(matched("dbo.Año", "año").as_deref(), Some("Año"));
    assert_eq!(matched("DATEADD", "sumar"), None);
    assert_eq!(matched("DATEADD", ""), None);
}

#[test]
fn a_word_is_offered_by_how_it_starts_what_it_means_or_its_short_form() {
    let part = &card("DATEADD").parameters[0];
    let words = |typed: &str| -> Vec<_> {
        let words = part.choices(typed).into_iter();
        words.map(|word| word.word).collect()
    };
    assert_eq!(words("parte").len(), 13);
    assert_eq!(words("").len(), 13);
    assert_eq!(words("mo"), ["month"]);
    assert_eq!(words("ano"), ["year", "dayofyear"]);
    assert_eq!(words("qq"), ["quarter"]);
    // Whole already, or unknown.
    assert_eq!(words("month"), [""; 0]);
    assert_eq!(words("x"), [""; 0]);
    assert!(!words("parte").contains(&"iso_week"));
    let hash = &card("HASHBYTES").parameters[0];
    assert_eq!(hash.choices("sha2_5")[0].word, "'SHA2_512'");
}

#[test]
fn the_gaps_follow_what_is_typed_in_them() {
    let written = card("DATEADD").write(None, None);
    let mut gaps = Gaps::new(&written, 7).unwrap();
    let ranges = |gaps: &Gaps| gaps.ranges().collect::<Vec<_>>();
    assert_eq!(ranges(&gaps), [15..20, 22..28, 30..35]);
    assert_eq!(gaps.end(), 36);
    // `parte` for `month`, and a letter more.
    assert!(gaps.edited(15..20, 5) && gaps.edited(20..20, 1));
    assert_eq!(ranges(&gaps), [15..21, 23..29, 31..36]);
    assert!(gaps.go(true));
    assert_eq!((gaps.current().parameter, gaps.place()), (1, (1, 3)));
    // All of it gone, and something again.
    assert!(gaps.edited(23..29, 0) && gaps.edited(23..23, 2));
    assert_eq!(ranges(&gaps), [15..21, 23..25, 27..32]);
    // Back, twice: the first is the first.
    assert!(gaps.go(false) && gaps.go(false));
    assert_eq!(gaps.place(), (0, 3));
    // A click in another goes to it, one between two stays.
    assert!(gaps.selected(28..28));
    assert_eq!(gaps.place(), (2, 3));
    assert!(gaps.selected(22..22));
    assert_eq!(gaps.place(), (2, 3));
    assert!(!gaps.go(true), "it was the last");
    assert!(!gaps.clone().selected(3..3) && !gaps.clone().selected(34..34));
    // What changes out of it loses them.
    assert!(!gaps.clone().edited(0..0, 1));
    assert!(!gaps.edited(26..28, 0));
    assert_eq!(Gaps::new(&card("GETDATE").write(None, None), 0), None);
}

/// What the editor offered before the cards.
const OFFERED: &str = "\
    ABS AVG CAST CEILING CHARINDEX CHOOSE COALESCE CONCAT CONCAT_WS CONVERT COUNT COUNT_BIG \
    CURRENT_TIMESTAMP DATALENGTH DATEADD DATEDIFF DATEFROMPARTS DATENAME DATEPART DAY DB_NAME \
    DENSE_RANK EOMONTH ERROR_LINE ERROR_MESSAGE ERROR_NUMBER ERROR_SEVERITY ERROR_STATE \
    FIRST_VALUE FLOOR FORMAT GETDATE GETUTCDATE IIF ISDATE ISJSON ISNULL ISNUMERIC JSON_QUERY \
    JSON_VALUE LAG LAST_VALUE LEAD LEFT LEN LOWER LTRIM MAX MIN MONTH NEWID NTILE NULLIF \
    OBJECT_ID OPENJSON PATINDEX POWER QUOTENAME RANK REPLACE REPLICATE REVERSE RIGHT ROUND \
    ROW_NUMBER RTRIM SCOPE_IDENTITY SIGN SPACE SQRT STRING_AGG STRING_SPLIT STUFF SUBSTRING \
    SUM SUSER_SNAME SYSDATETIME TRANSLATE TRIM TRY_CAST TRY_CONVERT UPPER XACT_STATE YEAR";

#[test]
fn every_function_the_editor_offered_still_is() {
    let offered = |typed: &str| {
        let script = format!("SELECT {}", typed.to_lowercase());
        let found = complete(&script, script.len(), &Schema::default(), 400);
        let functions = found
            .items
            .into_iter()
            .filter(|i| i.kind == ItemKind::Function);
        functions.collect::<Vec<_>>()
    };
    for name in OFFERED.split(' ') {
        assert_eq!(offered(name)[0].insert, name);
    }
    let detail = |typed| offered(typed)[0].detail.clone();
    assert_eq!(detail("dateadd"), "part, number, date");
    assert_eq!(detail("charindex"), "find, text [, start]");
    assert_eq!(detail("row_number"), "");
    assert_eq!(detail("json_modify"), "json, path, value");
    // The new ones don't go before the words that were offered.
    let script = "SELECT SUM(a) OVER (par";
    let found = complete(script, script.len(), &Schema::default(), 9);
    assert_eq!(found.items[0].insert, "PARTITION BY");
    let script = "DECLARE @a char";
    let found = complete(script, script.len(), &Schema::default(), 400);
    let chars = found.items.iter().filter(|item| item.label == "CHAR");
    assert_eq!(chars.count(), 1);
}
