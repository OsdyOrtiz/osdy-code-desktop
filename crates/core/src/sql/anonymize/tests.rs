use std::collections::HashSet;

use super::rules::{self, Collation, List};
use super::*;
use crate::sql::tokens::tokens;

const YEAR: u32 = 2027;
const INT: DataType = DataType::Integer(i32::MAX as u64);
const BIGINT: DataType = DataType::Integer(i64::MAX as u64);

fn text(length: u32) -> DataType {
    DataType::Text(Some(length))
}

fn column(name: &str, data: DataType, values: &[&str]) -> Column {
    Column {
        name: name.into(),
        data,
        nullable: true,
        computed: false,
        encrypted: false,
        empty: false,
        sample: Sample::new(values.iter().map(|value| Some(value.to_string()))),
    }
}

fn table(name: &str, columns: Vec<Column>) -> Table {
    Table {
        schema: "dbo".into(),
        name: name.into(),
        rows: 50_000,
        columns,
        unique: Vec::new(),
    }
}

fn many(values: &[&'static str], count: usize) -> Vec<&'static str> {
    values.iter().copied().cycle().take(count).collect()
}

fn one(column: Column) -> Finding {
    classify(&[table("T", vec![column])], &[], YEAR)
        .remove(0)
        .remove(0)
}

/// 40 values of `values`.
fn sampled(name: &str, data: DataType, values: &[&'static str]) -> Finding {
    one(column(name, data, &many(values, 40)))
}

const PEOPLE: &[&str] = &[
    "Ana Lucía Mejía Paz",
    "ROBERTO PINEDA CRUZ",
    "Karla Banegas",
];
const PHONES: &[&str] = &["+504 9987-1204", "2232-4415", "33180972", "9987 1204"];
const IDS: &[&str] = &[
    "0801-1985-02341",
    "0501199011827",
    "18041978005631",
    "08019995123456",
];
const EMAILS: &[&str] = &["ana.mejia@gmail.com", "rpineda@talleres.hn"];
const PLACES: &[&str] = &[
    "Col. Palmira, 3.ª calle, casa 1204",
    "Bo. Los Andes, 8 av., n.º 14",
];
const THINGS: &[&str] = &["Laptop 14\" i5", "Toner negro 85A", "Silla ejecutiva"];

#[test]
fn a_name_and_a_sample_that_agree_propose_their_rule() {
    use Kind::*;
    let cases: &[(&str, DataType, &[&'static str], Kind)] = &[
        ("NombreCliente", text(120), PEOPLE, Person),
        ("tbl_cli_nom", text(60), PEOPLE, Person),
        ("vcNOMBRE", text(60), PEOPLE, Person),
        ("Arrendatario", text(120), PEOPLE, Person),
        ("AVAL1", text(120), PEOPLE, Person),
        ("beneficiario_2", text(120), PEOPLE, Person),
        ("full_name", DataType::Text(None), PEOPLE, Person),
        ("LastName", text(60), &["Mejía", "Banegas Paz"], Surname),
        ("FirstName", text(60), &["Ana", "Marta Elena"], Given),
        (
            "RazonSocial",
            text(120),
            &["Comercial Aurora, S. de R.L.", "Talleres Rivas"],
            Company,
        ),
        ("CorreoElectronico", text(160), EMAILS, Email),
        ("dir_correo", text(160), EMAILS, Email),
        ("e-mail", text(160), EMAILS, Email),
        ("Tel1", text(20), PHONES, Phone),
        ("nro_cel", text(20), PHONES, Phone),
        ("TELEFONOCASA", text(20), PHONES, Phone),
        ("Celular", INT, &["99871204", "33180972"], Phone),
        ("RTNCliente", text(20), IDS, Identity),
        ("num_dni", text(20), IDS, Identity),
        ("Cédula", text(20), &["001-010190-0001A"], Identity),
        (
            "Identidad",
            BIGINT,
            &["801198502341", "501199011827"],
            Identity,
        ),
        (
            "CtaBancaria",
            text(24),
            &["2100-348812-7", "014-552-0098713"],
            Account,
        ),
        ("NumeroTarjeta", text(20), &["4111 1111 1111 1111"], Account),
        ("Placa", text(10), &["HAB 4821", "PDE1190"], Plate),
        ("Direccion", text(300), PLACES, Address),
        (
            "address_line_1",
            text(100),
            &["12 Main Street", "40 Elm Road"],
            Address,
        ),
        ("DireccionIP", text(45), &["190.53.12.87", "fe80::1"], Ip),
        (
            "FecNac",
            DataType::Date,
            &["1985-03-14", "1990-11-02"],
            Birth,
        ),
    ];
    for (name, data, values, kind) in cases {
        let found = sampled(name, *data, values);
        assert_eq!(
            (found.kind, found.group, found.reason),
            (
                *kind,
                Group::Change(kind.rule().unwrap()),
                Reason::NameAndSample
            ),
            "{name}"
        );
        assert_eq!((found.matched, found.values), (40, 40), "{name}");
    }
}

#[test]
fn a_name_the_sample_does_not_confirm_is_asked() {
    use Reason::*;
    let cases: &[(&str, DataType, &[&'static str], Kind, Reason)] = &[
        ("Nombre", text(120), THINGS, Kind::Person, OnlyName),
        (
            "name",
            text(120),
            &["Blue widget", "Red widget"],
            Kind::Person,
            OnlyName,
        ),
        (
            "CodigoCliente",
            text(20),
            &["C-001", "C-002"],
            Kind::Person,
            OnlyName,
        ),
        // The name says one thing and the data another.
        ("Telefono", text(40), EMAILS, Kind::Phone, Contradiction),
        ("CodCliente", text(20), IDS, Kind::Person, Contradiction),
        ("Correo", text(40), PHONES, Kind::Email, OnlyName),
        // Its type can't take the rule.
        (
            "Cuenta",
            DataType::Float,
            &["2100348812"],
            Kind::Account,
            DoesNotFit,
        ),
        (
            "Telefono",
            text(20),
            &["2232-4415", "no tiene"],
            Kind::Phone,
            OnlyName,
        ),
        (
            "FechaNacimiento",
            text(10),
            &["14/03/1985"],
            Kind::Birth,
            DoesNotFit,
        ),
    ];
    for (name, data, values, kind, reason) in cases {
        let found = sampled(name, *data, values);
        assert_eq!(
            (found.kind, found.group, found.reason),
            (*kind, Group::Undecided, *reason),
            "{name}"
        );
    }
    // 80 % is enough; under it, or under 20 values, it isn't.
    let with = |good: usize, bad: usize| {
        let mut values = many(EMAILS, good);
        values.extend(many(&["x"], bad));
        one(column("Correo", text(160), &values)).group
    };
    assert_eq!(with(16, 4), Group::Change(Rule::Email));
    assert_eq!(with(15, 5), Group::Undecided);
    assert_eq!(with(19, 0), Group::Undecided);
}

#[test]
fn a_sample_speaks_though_the_name_does_not() {
    use Group::*;
    use Reason::*;
    let card = &["4111111111111111"];
    let iban = &["GB82WEST12345698765432"];
    type Case = (
        &'static str,
        DataType,
        &'static [&'static str],
        Kind,
        Group,
        Reason,
    );
    let cases: &[Case] = &[
        (
            "Valor",
            text(80),
            EMAILS,
            Kind::Email,
            Change(Rule::Email),
            Sample,
        ),
        (
            "Codigo",
            text(20),
            IDS,
            Kind::Identity,
            Change(Rule::Number),
            Sample,
        ),
        (
            "Codigo",
            BIGINT,
            &["801198502341"],
            Kind::Identity,
            Change(Rule::Number),
            Sample,
        ),
        (
            "Codigo",
            DataType::Float,
            &["801198502341"],
            Kind::Identity,
            Undecided,
            DoesNotFit,
        ),
        (
            "Dato",
            text(20),
            card,
            Kind::Account,
            Change(Rule::Number),
            Sample,
        ),
        (
            "Dato",
            text(34),
            iban,
            Kind::Account,
            Change(Rule::Number),
            Sample,
        ),
        (
            "Origen",
            text(45),
            &["10.8.0.14"],
            Kind::Ip,
            Change(Rule::Empty),
            Sample,
        ),
        (
            "Usuario",
            text(80),
            EMAILS,
            Kind::Email,
            Change(Rule::Email),
            Sample,
        ),
        (
            "Campo1",
            text(80),
            PEOPLE,
            Kind::Person,
            Undecided,
            SomeValues,
        ),
        (
            "Campo2",
            text(20),
            PHONES,
            Kind::Phone,
            Undecided,
            SomeValues,
        ),
        (
            "Campo3",
            INT,
            &["99871204"],
            Kind::Phone,
            Undecided,
            SomeValues,
        ),
        (
            "Campo4",
            text(100),
            PLACES,
            Kind::Address,
            Undecided,
            SomeValues,
        ),
        (
            "Campo5",
            text(20),
            &["01234567-8"],
            Kind::Identity,
            Undecided,
            SomeValues,
        ),
        (
            "Campo6",
            text(40),
            &["Ana 9987-1204"],
            Kind::Phone,
            Undecided,
            SomeValues,
        ),
    ];
    for (name, data, values, kind, group, reason) in cases {
        let found = sampled(name, *data, values);
        assert_eq!(
            (found.kind, found.group, found.reason),
            (*kind, *group, *reason),
            "{name}"
        );
    }
    // One strong value among many is enough to ask.
    let mut values = many(&["A-1"], 999);
    values.push("ver rpineda@talleres.hn");
    let found = one(column("Codigo", text(80), &values));
    assert_eq!(
        (found.kind, found.group, found.matched),
        (Kind::Email, Undecided, 1)
    );
    // A weak shape in a number, from 30 %.
    let with = |good: usize| {
        let mut values = many(&["99871204"], good);
        values.extend(many(&["17"], 100 - good));
        one(column("Campo", INT, &values)).group
    };
    assert_eq!((with(30), with(29)), (Undecided, Stays));
}

#[test]
fn a_single_name_phone_or_number_in_a_text_is_asked() {
    for (value, kind) in [
        ("Entregado ayer a Karla Banegas", Kind::Person),
        ("KARLA BANEGAS", Kind::Person),
        ("llamar al 9987-1204", Kind::Phone),
        ("01234567-8", Kind::Identity),
        ("ver 0801-1985-02341", Kind::Identity),
        ("a ana@x.hn", Kind::Email),
    ] {
        let mut values = many(&["Pendiente", "En ruta", "Listo"], 200);
        values.push(value);
        let found = one(column("Estado", text(60), &values));
        assert_eq!(
            (found.kind, found.group, found.reason, found.matched),
            (kind, Group::Undecided, Reason::SomeValues, 1),
            "{value}"
        );
    }
}

#[test]
fn a_text_in_another_script_is_asked() {
    for value in ["Ελένη Παππά", "Иван Петров", "王小明", "محمد"] {
        let mut values = many(&["A-1"], 200);
        values.push(value);
        let found = one(column("Campo", text(60), &values));
        assert_eq!(
            (found.group, found.reason),
            (Group::Undecided, Reason::OtherScript),
            "{value}"
        );
    }
    let found = sampled("Campo", text(60), &["Ñandú ªº ß", "señal 5 µm"]);
    assert_eq!(found.group, Group::Stays);
}

#[test]
fn dates_that_look_like_births_are_asked() {
    let births = &["1985-03-14", "1990-01-01", "1972-11-30", "2001-06-02"];
    let found = sampled("Fecha1", DataType::Date, births);
    assert_eq!(
        (found.kind, found.group, found.reason),
        (Kind::Birth, Group::Undecided, Reason::LooksLikeBirths)
    );
    for others in [
        // Of now, the day that means none, and all of one year.
        &["2024-01-05 10:00:00", "2026-02-01", "2025-12-31"][..],
        &["1900-01-01", "1900-01-01", "2024-01-05"],
        &["2003-01-05", "2003-02-05", "2003-03-05"],
    ] {
        let found = sampled("Fecha1", DataType::Date, others);
        assert_eq!(found.group, Group::Stays, "{others:?}");
    }
}

#[test]
fn what_has_no_signs_stays() {
    let cases: &[(&str, DataType, &[&'static str])] = &[
        ("Id", INT, &["1", "2"]),
        ("ClienteId", INT, &["1", "84312"]),
        ("CuentaId", INT, &["17"]),
        ("FechaAlta", DataType::Date, &["2024-01-05 10:00:00"]),
        ("LimiteCredito", DataType::Money, &["18500.00"]),
        (
            "SaldoCuenta",
            DataType::Decimal {
                precision: 18,
                scale: 2,
            },
            &["12345678.25"],
        ),
        ("CorreoEnviado", DataType::Bit, &["1"]),
        (
            "Serie",
            text(20),
            &["A-1", "000-001-01-00012345", "2024-01-05", "20240105"],
        ),
        ("Color", text(20), &["Azul marino"]),
    ];
    for (name, data, values) in cases {
        let found = sampled(name, *data, values);
        assert_eq!(
            (found.group, found.reason),
            (Group::Stays, Reason::NoSigns),
            "{name}"
        );
    }
}

#[test]
fn some_things_are_always_asked() {
    use Kind::*;
    let long = "a".repeat(300);
    let long: &'static str = long.leak();
    let cases: &[(&str, DataType, &[&'static str], Kind)] = &[
        ("Observaciones", text(50), &["ninguna"], FreeText),
        ("notas_cliente", text(50), &["VIP"], FreeText),
        ("Campo", DataType::Text(None), &["A-1"], FreeText),
        ("Campo", text(256), &["A-1"], FreeText),
        (
            "Campo",
            text(200),
            &["llamar después de las 5", "a", "b", "c", "d"],
            FreeText,
        ),
        ("Campo", text(255), &[long], FreeText),
        ("Campo", text(200), &["{\"Nombre\":\"Ana\"}"], Json),
        ("Campo", text(200), &[" [1]", "a", "b", "c", "d", "e"], Json),
        ("Campo", text(200), &["<firmante/>"], Xml),
        ("Campo", DataType::Json, &["1"], Json),
        ("Campo", DataType::Xml, &["<a/>"], Xml),
        ("Activo", DataType::Binary, &["0x00"], Binary),
        ("Campo", DataType::Opaque, &["1"], Opaque),
        ("Sueldo", DataType::Money, &["18500.00"], Sensitive),
        ("latitud", DataType::Float, &["14.08"], Sensitive),
        ("ClaveAcceso", text(20), &["A-1"], Sensitive),
        ("token", DataType::Guid, &["6F9619FF"], Sensitive),
        ("UsuarioAlta", text(20), &["rpineda"], Username),
        ("NombreArchivo", text(200), &["Contrato.pdf"], FileName),
    ];
    for (name, data, values, kind) in cases {
        let found = sampled(name, *data, values);
        assert_eq!(
            (found.kind, found.group),
            (*kind, Group::Undecided),
            "{name}"
        );
    }
    let mut encrypted = column("Campo", text(20), &["0x01"]);
    encrypted.encrypted = true;
    let found = one(encrypted);
    assert_eq!(
        (found.reason, found.rules),
        (Reason::Encrypted, vec![Rule::Empty])
    );
}

#[test]
fn a_sample_without_values_is_never_proof() {
    for data in [text(20), INT, BIGINT] {
        let found = one(column("Campo", data, &[]));
        assert_eq!(
            (found.group, found.reason),
            (Group::Undecided, Reason::NoValues)
        );
    }
    let blank = sampled("Correo", text(80), &["", "  "]);
    assert_eq!((blank.kind, blank.reason), (Kind::Email, Reason::NoValues));
    let birth = one(column("FechaNacimiento", DataType::Date, &[]));
    assert_eq!((birth.kind, birth.group), (Kind::Birth, Group::Undecided));
    // Only the whole table is.
    let mut empty = column("Notas", DataType::Text(None), &[]);
    empty.empty = true;
    let found = one(empty);
    assert_eq!(
        (found.group, found.reason),
        (Group::Stays, Reason::EmptyTable)
    );
    // A few values are, when there are no more rows.
    let few = column("Campo", text(20), &["A", "B"]);
    assert_eq!(one(few.clone()).reason, Reason::FewValues);
    let mut whole = table("T", vec![few]);
    whole.rows = 2;
    assert_eq!(classify(&[whole], &[], YEAR)[0][0].group, Group::Stays);
}

#[test]
fn a_given_name_is_told_by_its_surname() {
    let columns = || {
        vec![
            column("Nombre", text(60), &many(PEOPLE, 40)),
            column("Apellido", text(60), &many(&["Mejía"], 40)),
            column("NombreCompleto", text(60), &many(PEOPLE, 40)),
        ]
    };
    let found = &classify(&[table("T", columns())], &[], YEAR)[0];
    let kinds = [found[0].kind, found[1].kind, found[2].kind];
    assert_eq!(kinds, [Kind::Given, Kind::Surname, Kind::Person]);
    assert_eq!(one(columns().remove(0)).kind, Kind::Person);
}

#[test]
fn what_the_server_writes_is_not_decided() {
    let mut computed = column("Nombre", text(60), &many(PEOPLE, 40));
    computed.computed = true;
    for column in [computed, column("Version", DataType::RowVersion, &[])] {
        let found = one(column);
        assert_eq!(
            (found.group, found.reason),
            (Group::Stays, Reason::ServerWrites)
        );
        assert_eq!(found.rules, [Rule::Keep]);
    }
}

fn id(table: usize, column: usize) -> ColumnId {
    ColumnId { table, column }
}

fn code(name: &str, values: &[&'static str]) -> Column {
    column(name, text(20), &many(values, 40))
}

#[test]
fn a_foreign_key_follows_its_key() {
    // Clientes(RTN) <- Contratos(ClienteRTN) <- Pagos(Ref): a chain, whose last
    // one doesn't say what it is.
    let mut clients = table("Clientes", vec![code("RTN", IDS)]);
    clients.unique = vec![vec![0]];
    let tables = [
        table("Pagos", vec![code("Dato", IDS), code("Serie", &["A-1"])]),
        table(
            "Contratos",
            vec![column("ClienteRTN", text(20), &["0801-1985-02341"])],
        ),
        clients,
    ];
    let keys = [
        ForeignKey(vec![(id(0, 0), id(1, 0))]),
        ForeignKey(vec![(id(1, 0), id(2, 0))]),
    ];
    let found = classify(&tables, &keys, YEAR);
    for follower in [&found[0][0], &found[1][0]] {
        assert_eq!(follower.follows, Some(id(2, 0)));
        assert_eq!(follower.group, Group::Change(Rule::Number));
        assert_eq!(follower.kind, Kind::Identity);
        // The key is unique: so are they, for the rules.
        assert_eq!(follower.rules, [Rule::Phone, Rule::Number, Rule::Keep]);
    }
    assert_eq!(
        (found[2][0].follows, found[2][0].group),
        (None, Group::Change(Rule::Number))
    );
    assert_eq!(
        (found[0][1].follows, found[0][1].group),
        (None, Group::Stays)
    );
}

#[test]
fn cycles_composites_and_keys_to_the_same_table_are_one_group_each() {
    // A(x, y) -> B(x, y) -> A(x, y), and A.z -> A.x.
    let columns = || vec![code("Dato", IDS), code("Serie", &["A-1"])];
    let mut first = table("A", columns());
    first.columns.push(code("Padre", IDS));
    let tables = [first, table("B", columns())];
    let both = |from: usize, to: usize| {
        ForeignKey(vec![(id(from, 0), id(to, 0)), (id(from, 1), id(to, 1))])
    };
    let keys = [
        both(0, 1),
        both(1, 0),
        ForeignKey(vec![(id(0, 2), id(0, 0))]),
    ];
    let found = classify(&tables, &keys, YEAR);
    let follows = [
        &found[0][0],
        &found[0][1],
        &found[0][2],
        &found[1][0],
        &found[1][1],
    ];
    assert_eq!(
        follows.map(|found| found.follows),
        [None, None, Some(id(0, 0)), Some(id(0, 0)), Some(id(0, 1))]
    );
    assert_eq!(found[1][0].group, Group::Change(Rule::Number));
    assert_eq!(found[1][1].group, Group::Stays);
}

#[test]
fn a_group_that_disagrees_is_asked_and_offers_what_all_can_take() {
    let key = [ForeignKey(vec![(id(1, 0), id(0, 0))])];
    let pair = |key: Column, from: Column| [table("A", vec![key]), table("B", vec![from])];
    // The key has no signs; who points to it does.
    let found = classify(
        &pair(code("Codigo", &["A-1"]), code("Identidad", &["A-1"])),
        &key,
        YEAR,
    );
    assert_eq!(
        (found[0][0].group, found[0][0].kind),
        (Group::Undecided, Kind::Identity)
    );
    assert_eq!(found[0][0].reason, Reason::OnlyName);
    let found = classify(
        &pair(code("Codigo", &["A-1"]), code("Dato", IDS)),
        &key,
        YEAR,
    );
    assert_eq!(found[1][0].group, Group::Undecided);
    assert_eq!(found[1][0].reason, Reason::KeyDisagrees);
    // One of them has no room for a whole name and the key can't repeat.
    let name = |room| column("Nombre", text(room), &many(PEOPLE, 40));
    let mut tables = pair(name(120), name(20));
    tables[0].unique = vec![vec![0]];
    let found = classify(&tables, &key, YEAR);
    assert!(!found[0][0].rules.contains(&Rule::Name));
    assert_eq!(
        (found[0][0].group, found[0][0].reason),
        (Group::Undecided, Reason::DoesNotFit)
    );
    // Nobody can be told apart by what the server didn't say.
    assert_eq!(
        classify(&pair(code("A", &["A-1"]), code("B", &["A-1"])), &key, YEAR)[1][0].group,
        Group::Stays
    );
}

#[test]
fn a_name_found_personal_in_a_table_is_asked_in_the_others() {
    let tables = [
        table("A", vec![code("NumAfiliado", IDS), code("Codigo", IDS)]),
        table(
            "B",
            vec![code("numafiliado", &["A-1"]), code("Codigo", &["A-1"])],
        ),
    ];
    let found = classify(&tables, &[], YEAR);
    assert_eq!(
        (found[1][0].group, found[1][0].reason),
        (Group::Undecided, Reason::SameName)
    );
    assert_eq!(
        found[1][1].group,
        Group::Stays,
        "half of the tables have a Codigo"
    );
}

#[test]
fn a_choice_is_offered_to_the_others_with_its_name() {
    let name = |name: &str, room| column(name, text(room), &many(PEOPLE, 40));
    let tables = [
        table("A", vec![name("Nombre", 120)]),
        table("B", vec![name("NOMBRE", 60), name("Titular", 60)]),
        table("C", vec![code("Nombre", &["Silla 1"])]),
        table("D", vec![name("Nombre", 60)]),
    ];
    let key = [ForeignKey(vec![(id(3, 0), id(0, 0))])];
    let found = classify(&tables, &key, YEAR);
    assert_eq!(alike(&tables, &found, id(0, 0)), [id(1, 0), id(2, 0)]);
}

#[test]
fn each_type_offers_what_it_can_take() {
    use Rule::*;
    let rules = |data, nullable, unique| {
        let mut column = column("x", data, &[]);
        column.nullable = nullable;
        offered(&column, unique)
    };
    let all = [
        Name, Given, Surname, Company, Email, Phone, Number, Address, Fixed, Empty, Keep,
    ];
    assert_eq!(rules(text(120), false, false), all);
    assert_eq!(rules(DataType::Text(None), true, false), all);
    assert_eq!(
        rules(text(120), true, true),
        [Name, Company, Email, Phone, Number, Address, Keep]
    );
    assert_eq!(rules(text(33), true, true), [Email, Phone, Number, Keep]);
    assert_eq!(
        rules(text(9), true, false),
        [Phone, Number, Fixed, Empty, Keep]
    );
    assert_eq!(
        rules(text(23), false, false),
        [
            Name, Given, Surname, Company, Phone, Number, Fixed, Empty, Keep
        ]
    );
    assert_eq!(rules(INT, true, false), [Phone, Number, Empty, Keep]);
    assert_eq!(rules(DataType::Integer(255), false, false), [Number, Keep]);
    assert_eq!(rules(DataType::Money, false, true), [Number, Keep]);
    assert_eq!(
        rules(
            DataType::Decimal {
                precision: 18,
                scale: 2
            },
            true,
            false
        ),
        [Number, Empty, Keep]
    );
    assert_eq!(rules(DataType::Float, true, false), [Empty, Keep]);
    assert_eq!(rules(DataType::Date, true, false), [Date, Empty, Keep]);
    assert_eq!(rules(DataType::Date, true, true), [Keep]);
    assert_eq!(rules(DataType::Binary, false, false), [Empty, Keep]);
    assert_eq!(rules(DataType::Bit, false, false), [Keep]);
}

#[test]
fn a_type_is_read_from_the_server() {
    let cases = [
        (("varchar", 20, 0, 0), text(20)),
        (("nvarchar", 240, 0, 0), text(120)),
        (("nvarchar", -1, 0, 0), DataType::Text(None)),
        (("ntext", 16, 0, 0), DataType::Text(None)),
        (("int", 4, 10, 0), INT),
        (
            ("decimal", 9, 13, 0),
            DataType::Decimal {
                precision: 13,
                scale: 0,
            },
        ),
        (("timestamp", 8, 0, 0), DataType::RowVersion),
        (("geography", -1, 0, 0), DataType::Opaque),
        (("vector", 20, 0, 0), DataType::Opaque),
    ];
    for ((name, length, precision, scale), data) in cases {
        assert_eq!(
            DataType::new(name, length, precision, scale),
            data,
            "{name}"
        );
    }
}

#[test]
fn no_real_value_reaches_a_debug_text() {
    let secret = "OSDYMARCA Mejía";
    let mut values = many(EMAILS, 30);
    values.push(secret);
    let tables = [table(
        "T",
        vec![
            column("Nombre", text(60), &values),
            column("Campo", text(60), &[secret]),
        ],
    )];
    let found = classify(&tables, &[], YEAR);
    for written in [
        format!("{tables:?}"),
        format!("{tables:#?}"),
        format!("{found:?}"),
    ] {
        assert!(
            !written.contains("OSDYMARCA") && !written.contains("gmail"),
            "{written}"
        );
    }
    assert_eq!(
        format!("{:?}", tables[0].columns[1].sample),
        "Sample(1 rows)"
    );
}

#[test]
fn odd_values_do_not_break_it() {
    let odd = [
        "@",
        "a@",
        "@.",
        "+",
        "-",
        "ñ@ñ.ñ",
        "٣٤٥",
        "👩‍👩‍👧",
        "....",
        "{",
        "0",
        "é",
        "\u{0}",
    ];
    for data in [text(20), INT, DataType::Float, DataType::Date] {
        for name in ["", "___", "Ñ", "Correo", "RTN", "Fecha Nacimiento", "]"] {
            one(column(name, data, &odd));
        }
    }
}

// Words and rules.

fn longest(words: &[&str]) -> u32 {
    words.iter().map(|word| word.chars().count()).max().unwrap() as u32
}

#[test]
fn the_words_fit_and_do_not_repeat() {
    for (list, room, count) in [
        (&words::GIVEN[..], words::GIVEN_ROOM, 120),
        (&words::SURNAMES[..], words::SURNAME_ROOM, 150),
        (&words::OPENINGS[..], 13, 30),
        (&words::TRADES[..], words::TRADE_ROOM, 200),
        (&words::PLACES[..], 18, 80),
    ] {
        assert_eq!(list.len(), count);
        assert!(longest(list) <= room);
        let plain: HashSet<_> = list.iter().map(|word| names::plain(word)).collect();
        assert_eq!(plain.len(), count, "two that an accent tells apart");
    }
    // Each is a single word, which the forms count on.
    let single = [&words::GIVEN[..], &words::SURNAMES[..], &words::TRADES[..]].concat();
    assert!(
        single
            .iter()
            .all(|word| word.chars().all(char::is_alphabetic))
    );
}

#[test]
fn no_form_passes_its_room() {
    let [given, surname] = [&words::GIVEN[..], &words::SURNAMES[..]].map(longest);
    let [opening, trade] = [&words::OPENINGS[..], &words::TRADES[..]].map(longest);
    let place = longest(&words::PLACES);
    assert!(given + 1 + surname < rules::NAME_ROOM);
    assert!(given + 1 + surname <= rules::SHORT_NAME_ROOM);
    assert!(given + 2 * (1 + surname) <= rules::NAME_ROOM);
    assert!(2 * (given + 1) + surname + 1 + surname <= rules::WIDE_NAME_ROOM);
    assert!(opening + 1 + trade <= rules::SHORT_COMPANY_ROOM);
    assert!(opening + 1 + trade + 3 + trade <= rules::COMPANY_ROOM);
    assert!(opening + 1 + trade + 2 + trade + 3 + trade <= rules::WIDE_COMPANY_ROOM);
    let chars = |text: &str| text.chars().count() as u32;
    assert!(place + chars(", casa 9999") <= rules::SHORT_ADDRESS_ROOM);
    assert!(place + chars(", 30.ª calle, 25 avenida, casa 9999") <= rules::ADDRESS_ROOM);
    assert!(chars("u.9998999@correo.invalid") <= rules::EMAIL_ROOM);
}

#[test]
fn no_invented_name_is_a_well_known_person() {
    let known = [
        "Juan Hernández",
        "Xiomara Castro",
        "Manuel Zelaya",
        "Porfirio Lobo",
        "Nasry Asfura",
        "Rixi Moncada",
        "Carlos Flores",
        "Ricardo Maduro",
        "Rafael Callejas",
        "José Azcona",
        "Roberto Suazo",
        "Carlos Reina",
        "Francisco Morazán",
        "Berta Cáceres",
        "Ramón Villeda",
        "Nayib Bukele",
        "Mauricio Funes",
        "Salvador Sánchez",
        "Alfredo Cristiani",
        "Óscar Romero",
        "Daniel Ortega",
        "Rosario Murillo",
        "Violeta Chamorro",
        "Rubén Darío",
        "Sergio Ramírez",
        "Óscar Arias",
        "Laura Chinchilla",
        "Rodrigo Chaves",
        "Keylor Navas",
        "Jimmy Morales",
        "Alejandro Giammattei",
        "Bernardo Arévalo",
        "Otto Pérez",
        "Alfonso Portillo",
        "Rigoberta Menchú",
        "Miguel Asturias",
        "Mireya Moscoso",
        "Martín Torrijos",
        "Beatriz Valle",
        "Jorge Cálix",
        "Gabriela Castellanos",
        "Óscar Nájera",
        "Emilio Izaguirre",
        "Carlos Pavón",
        "David Suazo",
        "Claudia Paz",
        "Sandra Torres",
        "Hugo Chávez",
        "Diego Rivera",
        "Diego Luna",
        "Andrés Guardado",
        "Lorena Ochoa",
        "Carolina Herrera",
        "Mercedes Sosa",
        "Mario Vargas",
        "Gabriel García",
        "Javier Solís",
        "Jorge Ramos",
        "Silvia Navarro",
        "Agustín Lara",
        "Alfonso Reyes",
        "Lucía Méndez",
        "Fernando Torres",
        "Félix Salgado",
        "Natalia Jiménez",
        "Esperanza Gómez",
    ];
    for name in known {
        let (given, surname) = name.split_once(' ').unwrap();
        assert!(
            !(words::GIVEN.contains(&given) && words::SURNAMES.contains(&surname)),
            "{name}"
        );
    }
}

fn all_sql() -> Vec<String> {
    let collation = Collation::new("Modern_Spanish_CI_AS").unwrap();
    let mut sql = rules::setup();
    for list in List::ALL {
        sql.push(rules::create(list, &collation));
        sql.extend([rules::draw(list, false), rules::draw(list, true)]);
    }
    sql
}

#[test]
fn the_rules_are_2012_sql_and_well_formed() {
    let sql = all_sql();
    assert!(sql.len() > 10);
    for text in &sql {
        assert!(!text.is_empty());
        let words: Vec<_> = tokens(text)
            .iter()
            .map(|token| token.text.to_uppercase())
            .collect();
        for newer in [
            "STRING_AGG",
            "TRANSLATE",
            "TRIM",
            "CONCAT_WS",
            "SESSION_CONTEXT",
            "STRING_SPLIT",
            "GREATEST",
            "LEAST",
            "GENERATE_SERIES",
            "GO",
            "TRAN",
            "TRANSACTION",
        ] {
            assert!(!words.iter().any(|word| word == newer), "{newer}");
        }
        assert!(!text.contains("IF EXISTS osdy"));
        let count = |of: &str| words.iter().filter(|word| *word == of).count();
        assert_eq!(count("("), count(")"), "{text}");
        assert_eq!(count("BEGIN") + count("CASE"), count("END"), "{text}");
        // Nothing that `format!` didn't fill.
        let text = text.replace("N'{'", "").replace("N'}'", "");
        assert!(!text.contains('{') && !text.contains('}'), "{text}");
    }
}

#[test]
fn every_list_stops_when_a_value_was_left_as_it_was() {
    for list in List::ALL {
        let sql = rules::draw(list, false);
        let last = sql.rsplit_once("IF EXISTS").unwrap().1;
        assert!(last.contains("RAISERROR(N'"), "{last}");
        if list != List::Day {
            assert!(
                last.contains("fresh IS NULL OR how <> 2 AND fresh = original"),
                "{last}"
            );
        }
        // Never the real value as the way out, and no secret to keep.
        for bad in [
            "COALESCE(m.fresh",
            "ISNULL(m.fresh",
            "HASHBYTES",
            "NEWID",
            "RAND(",
        ] {
            assert!(!sql.contains(bad), "{bad}");
        }
    }
}

#[test]
fn letters_of_any_alphabet_change_and_only_signs_stay() {
    for list in [List::Number, List::Phone] {
        let sql = rules::draw(list, false);
        // What goes back as it was: signs, and not what isn't known.
        assert!(sql.contains("q.ch LIKE N'[ -~]' AND q.ch NOT LIKE N'[0-9A-Za-z]' THEN q.ch"));
        // Kept whole only without a letter or a digit that isn't 0.
        assert!(sql.contains("WHERE canon COLLATE Latin1_General_100_BIN2 NOT LIKE N'%[^0]%';"));
        // No letter goes through XML before it is changed: half an emoji
        // isn't valid in it.
        let (canon, _) = sql.split_once("SET zeros =").unwrap();
        assert!(!canon.contains("FOR XML"));
        for sign in ["-", " ", "~"] {
            assert!(canon.contains(&format!("N'{sign}', N'')")), "{sign}");
        }
    }
}

#[test]
fn what_a_collation_takes_for_the_same_gets_the_same() {
    let collation = Collation::new("Modern_Spanish_CI_AI").unwrap();
    for list in List::ALL.into_iter().filter(|list| *list != List::Day) {
        let sql = rules::create(list, &collation);
        let canon: Vec<_> = sql
            .lines()
            .filter(|line| line.contains(" canon "))
            .collect();
        assert_eq!(canon.len(), 2, "{sql}");
        for line in canon {
            assert!(line.contains("nvarchar") && line.contains("COLLATE Modern_Spanish_CI_AI"));
        }
    }
}

#[test]
fn an_address_is_never_used_twice() {
    let sql = rules::draw(List::Address, false);
    assert!(!sql.contains("THEN 53 ELSE"), "none may repeat: {sql}");
}

#[test]
fn an_invented_phone_starts_as_none_does() {
    let first = |sql: String, digit: char| sql.contains(&format!("THEN '{digit}'"));
    assert!(first(rules::draw(List::Phone, false), '0'));
    // A number would lose its zero.
    assert!(first(rules::draw(List::Phone, true), '1'));
    assert!(!first(rules::draw(List::Phone, true), '0'));
    assert!(!first(rules::draw(List::Number, false), '0'));
}

#[test]
fn a_phone_keeps_the_code_of_its_country_however_it_is_written() {
    let sql = rules::draw(List::Phone, false);
    let digits = |count| "%[0-9]".repeat(count);
    for (start, size) in [
        ("+50[2-7]%".into(), 4),
        ("(+50[2-7])%".into(), 6),
        // Without the sign it could be the code of a city: the rest has to be
        // a whole number of that country.
        (format!("(50[2-7]){}%", digits(8)), 5),
        (format!("(34){}%", digits(9)), 4),
        (format!("(1){}%", digits(10)), 3),
    ] {
        // Not one more: then what is in parentheses is part of the number.
        let one_more = match start.strip_suffix('%').filter(|_| !start.contains('+')) {
            Some(start) => format!(" AND m.original NOT LIKE N'{start}%[0-9]%'"),
            None => String::new(),
        };
        let wanted = format!("WHEN m.original LIKE N'{start}'{one_more} THEN {size}");
        // Left out of what makes two the same, and back in the invented one.
        assert!(sql.matches(&wanted).count() >= 3, "{wanted}");
    }
}

#[test]
fn a_collation_is_only_a_name() {
    assert!(Collation::new("Latin1_General_100_CI_AS_SC").is_some());
    for bad in ["", "x; DROP DATABASE y", "a b", "a]", "a'"] {
        assert!(Collation::new(bad).is_none(), "{bad}");
    }
}

/// The whole of it over invented values, to run by hand on a server in an
/// empty database:
/// `cargo test -p gentle-core print_the_rules -- --ignored --nocapture`.
#[test]
#[ignore = "prints a script"]
fn print_the_rules() {
    let collation = Collation::new("Modern_Spanish_CI_AS").unwrap();
    let mut batches = rules::setup();
    for list in List::ALL {
        batches.push(rules::create(list, &collation));
        let (columns, values) = match list {
            List::Number => (
                "original, cap",
                "(N'0801-1985-02341', NULL), (N'0801198502341', NULL), (N'801198502341', 9223372036854775807), \
                 (N'001', NULL), (N'1', 255), (N'200', 255), (N'2147483000', 2147483647), (N'000', NULL), (N'-', NULL), \
                 (N'HAB 4821', NULL), (N'hab4821', NULL), (N'-31750.00', NULL), (N'a&b<9 7>', NULL)",
            ),
            List::Phone => (
                "original, cap",
                "(N'+504 9987-1204', NULL), (N'9987-1204', NULL), (N'99871204', 2147483647), (N'(504) 2232-4415', NULL), \
                 (N'2232-4415', NULL), (N'+504 2232 4415', NULL), (N'(504) 555-0100', NULL), \
                 (N'0123-4567', NULL), (N'0000-0000', NULL), (N'911', NULL), (N'+1 305 555 0100', NULL)",
            ),
            List::Day => (
                "original",
                "('19850314'), ('19000101'), ('19000201'), ('17530102'), ('00010102'), ('99991230'), ('20790605'), \
                 (DATEADD(day, -1, SYSDATETIME())), (SYSDATETIME())",
            ),
            _ => (
                "original, room",
                "(N'Ana Lucía Mejía', 120), (N'ANA LUCÍA MEJÍA', 60), (N'Karla Banegas', 40), (N'Óscar', 29), \
                 (N'ana@x.hn', 24), (N'u.1001@correo.invalid', 32), (N'N/A', 53)",
            ),
        };
        let name = list.table();
        batches.push(format!(
            "INSERT INTO osdy_anon.{name} ({columns}) VALUES {values};"
        ));
        batches.push(rules::draw(list, false));
        batches.push(format!(
            "SELECT N'{name}' AS list, * FROM osdy_anon.{name};"
        ));
    }
    println!("{}", batches.join("\nGO\n"));
}

/// The texts that a function of `source` gives, whichever it chooses.
fn given(source: &'static str, function: &str) -> Vec<&'static str> {
    let mut found = Vec::new();
    for body in source.split(function).skip(1) {
        let body = body.split("\n    }\n").next().unwrap();
        found.extend(body.split('"').skip(1).step_by(2));
    }
    found
}

#[test]
fn every_text_for_the_screens_is_in_spanish() {
    use crate::i18n::{Language, tr};
    use crate::sql::dump::structure::facts_query;
    let (own, script) = (include_str!("mod.rs"), include_str!("script.rs"));
    let mut all = given(own, "fn label(self)");
    all.extend(given(own, "fn text(self)"));
    all.extend(given(script, "fn label(self)"));
    all.extend(given(script, "fn text(self)"));
    all.extend(given(include_str!("run/asked.rs"), "fn text(&self)"));
    all.push(super::script::NO_MATCHES);
    for text in [
        Kind::Nothing.label(),
        Rule::Keep.label(),
        Reason::NoSigns.text(),
        super::script::Phase::Drop.label(),
        super::script::Trouble::StillThere.text(),
        super::run::Reject::Policies.text(),
    ] {
        assert!(all.contains(&text), "{text}");
    }
    // What the server is asked of what isn't copied, and what is known without it.
    let facts = facts_query("ventas");
    let facts = facts.split('\'').skip(1).step_by(2);
    let facts = facts.filter(|name| {
        name.len() > 2
            && name.starts_with(|c: char| c.is_ascii_uppercase())
            && **name == name.to_uppercase()
    });
    let mut whats: Vec<_> = facts.collect();
    assert!(
        whats.contains(&"CDC") && whats.contains(&"VIEW INDEX"),
        "{whats:?}"
    );
    whats.extend([
        "SYNONYM",
        "DYNAMIC SQL",
        "OPENROWSET",
        "OPENQUERY",
        "OPENDATASOURCE",
        "BULK INSERT",
        "ENCRYPTED OR HIDDEN",
        "TRIGGER, DISABLED",
        "USES [dbo].[a]",
        "CREATED AS [dbo].[a]",
        "[FK_a] (FOREIGN KEY)",
        "[CK_a] (CHECK)",
        "[a] (DEFAULT)",
        "[IX_a] (XML index)",
        "FULLTEXT index",
    ]);
    for what in whats {
        all.push(told(what).unwrap_or_else(|| panic!("{what}")).text);
    }
    let english: Vec<_> = all
        .into_iter()
        .filter(|text| tr(Language::Spanish, text) == *text && *text != "JSON" && *text != "XML")
        .collect();
    assert!(english.is_empty(), "{english:#?}");
}

#[test]
fn an_example_has_the_form_of_its_rule() {
    use super::script::Decision;
    let show = |rule, data, value: &str| match example(
        &Decision::Rule(rule),
        &column("x", data, &[]),
        value,
        7,
    ) {
        Example::Text(text) => text,
        Example::Null => "NULL".into(),
        Example::Same => "same".into(),
    };
    let shape = |text: &str| -> String {
        let one = |c: char| match c {
            '0'..='9' => '9',
            'A'..='Z' => 'A',
            'a'..='z' => 'a',
            c => c,
        };
        text.chars().map(one).collect()
    };
    for value in ["0801-1985-02341", "HAB 4821", "12.50", "ab-01"] {
        let shown = show(Rule::Number, text(40), value);
        assert_eq!(shape(&shown), shape(value));
        assert_ne!(shown, value);
        // The same value, the same one.
        assert_eq!(shown, show(Rule::Number, text(40), value));
    }
    assert!(show(Rule::Number, text(40), "0801").starts_with('0'));
    assert_eq!(show(Rule::Number, text(40), "000"), "000");
    let phone = show(Rule::Phone, text(40), "+504 9987-1204");
    assert!(phone.starts_with("+504 0"), "{phone}");
    assert!(show(Rule::Email, text(40), "ana@x.hn").ends_with("@correo.invalid"));
    for room in [10, 22, 34, 100] {
        let name = show(Rule::Name, text(room), "Karla Banegas");
        assert!(name.encode_utf16().count() <= room as usize, "{name}");
        assert_eq!(name.contains(' '), room >= 22);
    }
    let date = show(Rule::Date, DataType::Date, "1985-03-14 10:20:30");
    assert!(date.ends_with(" 10:20:30") && date.starts_with("198"));
    assert_ne!(date, "1985-03-14 10:20:30");
    assert_eq!(
        show(Rule::Date, DataType::Date, "ñandú ñandú ñandú"),
        "same"
    );
    assert_eq!(show(Rule::Keep, text(40), "Tela"), "same");
    assert_eq!(show(Rule::Empty, text(40), "Tela"), "NULL");
    assert_eq!(show(Rule::Empty, text(40), " "), "same");
}

mod saved {
    use super::*;
    use crate::sql::anonymize::saved::{Fit, Saved};
    use crate::sql::anonymize::script::Decision;

    const WHOLE: &str = r#"{"version":1,"day":"2027-01-01","tables":[{"schema":"dbo","name":"Clientes","columns":[{"name":"Id","type":"int","way":"keep"},{"name":"Nombre","type":"nvarchar(120)","way":"name"},{"name":"Notas","type":"nvarchar(400)","way":"fixed"},{"name":"Ciudad","type":"nvarchar(60)","way":"fixed"},{"name":"Codigo","type":"nvarchar(60)"}]},{"schema":"dbo","name":"Facturas","columns":[{"name":"ClienteId","type":"int","way":"keep"}]}]}"#;

    fn tables() -> Vec<Table> {
        let clients = vec![
            column("Id", INT, &["1"; 40]),
            column("Nombre", text(120), &many(PEOPLE, 40)),
            column("Notas", text(400), &many(PEOPLE, 40)),
            column("Ciudad", text(60), &["Tela"; 40]),
            column("Codigo", text(60), &["A"; 40]),
            column("Version", DataType::RowVersion, &[]),
        ];
        let bills = vec![column("ClienteId", INT, &["1"; 40])];
        vec![table("Clientes", clients), table("Facturas", bills)]
    }

    fn types() -> Vec<Vec<String>> {
        let clients = [
            "int",
            "nvarchar(120)",
            "nvarchar(400)",
            "nvarchar(60)",
            "nvarchar(60)",
            "timestamp",
        ];
        let owned = |types: &[&str]| types.iter().map(|one| one.to_string()).collect();
        vec![owned(&clients), owned(&["int"])]
    }

    fn findings(tables: &[Table]) -> Vec<Vec<Finding>> {
        let id = |table| ColumnId { table, column: 0 };
        classify(tables, &[ForeignKey(vec![(id(1), id(0))])], YEAR)
    }

    fn at(column: usize) -> ColumnId {
        ColumnId { table: 0, column }
    }

    fn write(tables: &[Table]) -> String {
        let fixed = Decision::Fixed("Reservado".into());
        let (keep, name) = (Decision::Rule(Rule::Keep), Decision::Rule(Rule::Name));
        let decided = [Some(&keep), Some(&name), Some(&fixed), Some(&fixed), None];
        let saved = Saved::new(
            "2027-01-01".into(),
            tables,
            &types(),
            &findings(tables),
            |id| decided[id.column],
        );
        serde_json::to_string(&saved).unwrap()
    }

    fn fit(tables: &[Table], types: &[Vec<String>]) -> Fit {
        let saved: Saved = serde_json::from_str(WHOLE).unwrap();
        assert_eq!(saved.day, "2027-01-01");
        saved.fit(tables, types, &findings(tables))
    }

    #[test]
    fn it_has_names_types_and_ways_and_never_a_text() {
        let written = write(&tables());
        assert!(!written.contains("Reservado"), "{written}");
        // To the letter.
        assert_eq!(written, WHOLE);
        for value in PEOPLE.iter().chain(&["Tela"]) {
            assert!(!written.contains(value), "{value}");
        }
    }

    #[test]
    fn the_same_columns_come_back_as_they_were_decided() {
        let (tables, rule) = (tables(), |rule| Some(Decision::Rule(rule)));
        let same = Fit {
            ways: vec![
                (at(0), rule(Rule::Keep)),
                (at(1), rule(Rule::Name)),
                // Their texts have to be written again.
                (at(2), Some(Decision::Fixed(String::new()))),
                (at(3), Some(Decision::Fixed(String::new()))),
                // Nobody had decided it, whatever is proposed today.
                (at(4), None),
            ],
            ..Fit::default()
        };
        assert_eq!(fit(&tables, &types()), same);
    }

    #[test]
    fn one_without_a_decision_has_none_though_its_type_changed() {
        let (tables, mut types) = (tables(), types());
        types[0][3] = "nvarchar(80)".into();
        types[0][4] = "nvarchar(80)".into();
        let found = fit(&tables, &types);
        assert_eq!(found.changed, [at(3), at(4)]);
        let undecided = [(at(3), Some(Decision::Fixed(String::new()))), (at(4), None)];
        assert_eq!(found.ways[3..], undecided);
    }

    #[test]
    fn a_way_that_a_foreign_key_takes_away_is_told() {
        let (tables, types) = (tables(), types());
        let id = |table| ColumnId { table, column: 0 };
        let keys = [
            ForeignKey(vec![(id(1), id(0))]),
            ForeignKey(vec![(at(1), at(3))]),
        ];
        let saved: Saved = serde_json::from_str(WHOLE).unwrap();
        let found = saved.fit(&tables, &types, &classify(&tables, &keys, YEAR));
        // `ClienteId` already went with `Id`.
        assert_eq!(found.tied, [at(1)]);
        assert!(!found.ways.iter().any(|(id, _)| *id == at(1)));
    }

    #[test]
    fn what_is_new_changed_or_gone_is_told_apart_and_not_decided() {
        let (mut tables, mut types) = (tables(), types());
        // `Nombre` has another type, `Notas` can't take a fixed text any more,
        // `Ciudad` is gone and there is one more; the one that follows is too.
        types[0][1] = "nvarchar(200)".into();
        tables[0].unique = vec![vec![2]];
        tables[0].columns.remove(3);
        types[0].remove(3);
        tables[0].columns.push(column("Correo", text(120), &[]));
        types[0].push("nvarchar(120)".into());
        tables[0].columns.push(Column {
            computed: true,
            ..column("Calculada", INT, &[])
        });
        types[0].push("int".into());
        let found = fit(&tables, &types);
        let undecided = [(at(2), None), (at(3), None)];
        assert_eq!(found.ways[0], (at(0), Some(Decision::Rule(Rule::Keep))));
        assert_eq!(found.ways[1..], undecided);
        assert_eq!(found.changed, [at(1), at(2)]);
        assert_eq!((found.new, found.gone), (vec![at(5)], 1));
    }

    #[test]
    fn another_schema_with_its_name_is_another_table() {
        let mut tables = tables();
        tables[0].schema = "viejo".into();
        let found = fit(&tables, &types());
        assert_eq!((found.ways.len(), found.new.len(), found.gone), (0, 5, 5));
    }

    #[test]
    fn what_cannot_be_read_is_an_error() {
        let with = |from, to| WHOLE.replace(from, to);
        let bad = [
            String::new(),
            "{}".into(),
            "[]".into(),
            with("\"keep\"", "\"otra\""),
            with("\"version\":1", "\"version\":2"),
            with("\"version\":1,", ""),
            with("2027-01-01", "ayer"),
            with("2027-01-01", "2027-02-30"),
            with("2027-01-01", "2027-01-01T10:20"),
        ];
        for bad in &bad {
            assert!(serde_json::from_str::<Saved>(bad).is_err(), "{bad}");
        }
    }
}
