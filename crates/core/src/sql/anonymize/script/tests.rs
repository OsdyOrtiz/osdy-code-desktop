use super::*;
use crate::sql::anonymize::Group;
use crate::sql::anonymize::{ForeignKey, Sample, classify};
use crate::sql::dump::parse_objects;
use crate::sql::dump::structure::{Effect, Reader};
use crate::sql::scripts::BackupFile;
use crate::sql::tokens::tokens;

type Cells = Vec<Option<String>>;

fn cells(values: &[&str]) -> Cells {
    let values = values.iter();
    values
        .map(|value| (*value != "NULL").then(|| value.to_string()))
        .collect()
}

fn set(rows: Vec<Cells>) -> ResultSet {
    let mut set = ResultSet::default();
    rows.into_iter().for_each(|row| set.push(row));
    set
}

/// A column as `table_script::query` gives it.
fn col(name: &str, kind: &str, length: i32, null: bool) -> Cells {
    let (precision, scale) = match kind {
        "decimal" => ("18", "2"),
        "datetime2" => ("27", if length == 6 { "0" } else { "7" }),
        _ => ("0", "0"),
    };
    let (length, null) = (length.to_string(), if null { "1" } else { "0" });
    cells(&[
        "column", name, "sys", kind, "0", &length, precision, scale, null, "NULL", "NULL", "0",
        "NULL", "0", "0", "NULL", "NULL", "NULL", "0",
    ])
}

fn with(mut column: Cells, values: &[(usize, &str)]) -> Cells {
    for (at, value) in values {
        column[*at] = Some(value.to_string());
    }
    column
}

/// The rows of a key or an index.
fn index(
    kind: &str,
    name: &str,
    order: &str,
    unique: bool,
    filter: &str,
    on: &[&str],
) -> Vec<Cells> {
    let unique = if unique { "1" } else { "0" };
    let rows = on.iter().map(|column| {
        let (column, included) = match column.strip_prefix('+') {
            Some(column) => (column, "1"),
            None => (*column, "0"),
        };
        cells(&[kind, name, column, "0", included, order, unique, filter])
    });
    rows.collect()
}

fn foreign(name: &str, to: [&str; 2], on: &[(&str, &str)], cascade: bool) -> Vec<Cells> {
    let delete = if cascade { "CASCADE" } else { "NO_ACTION" };
    let rows = on.iter().map(|(from, pointed)| {
        cells(&[
            "foreign",
            name,
            from,
            to[0],
            to[1],
            pointed,
            delete,
            "NO_ACTION",
            "0",
            "0",
        ])
    });
    rows.collect()
}

fn check(name: &str, definition: &str) -> Cells {
    cells(&["check", name, definition, "0", "0"])
}

const ODD: [&str; 2] = ["ven]ta's", "usu'ari]os"];

/// What the server would say of the table `name` of [`SOURCE`].
fn described_by_hand(name: &str) -> Vec<Cells> {
    let id =
        |kind, length, seed, step| with(col("Id", kind, length, false), &[(9, seed), (10, step)]);
    let mut rows = Vec::new();
    match name {
        "clientes" => {
            rows.extend([
                id("int", 4, "1", "1"),
                col("RTN", "varchar", 40, false),
                col("Nombre", "nvarchar", 240, false),
                col("Correo", "nvarchar", 200, true),
                col("Telefono", "varchar", 40, true),
                col("Direccion", "nvarchar", 400, true),
                col("Nacimiento", "date", 3, true),
                with(
                    col("Corto", "nvarchar", 24, true),
                    &[(11, "1"), (12, "([dbo].[f_corto]([Nombre]))")],
                ),
                col("Version", "timestamp", 8, false),
                col("Serie", "char", 3, true),
                col("Numero", "int", 4, true),
            ]);
            rows.extend(index(
                "primary",
                "PK_clientes",
                "CLUSTERED",
                true,
                "NULL",
                &["Id"],
            ));
            rows.extend(index(
                "unique",
                "UQ_rtn",
                "NONCLUSTERED",
                true,
                "NULL",
                &["RTN"],
            ));
            let filter = "([Correo] IS NOT NULL)";
            rows.extend(index(
                "index",
                "UX_correo",
                "NONCLUSTERED",
                true,
                filter,
                &["Correo"],
            ));
            let with_phone = ["Nombre", "+Telefono"];
            rows.extend(index(
                "index",
                "IX_nombre",
                "NONCLUSTERED",
                false,
                "NULL",
                &with_phone,
            ));
            let pair = [("Serie", "Serie"), ("Numero", "Numero")];
            rows.extend(foreign(
                "FK_cliente_contrato",
                ["dbo", "contratos"],
                &pair,
                false,
            ));
            rows.push(check("CK_rtn", "(len([RTN])>=(4))"));
            rows.push(check("CK_correo", "(NOT [Correo] like N'%.invalid')"));
        }
        "contratos" => {
            rows.extend([
                col("Serie", "char", 3, false),
                col("Numero", "int", 4, false),
                col("ClienteRTN", "varchar", 40, false),
                col("Firmante", "nvarchar", 240, true),
                col("Monto", "decimal", 9, false),
                col("Firma", "datetime", 8, true),
            ]);
            let pair = ["Serie", "Numero"];
            rows.extend(index(
                "primary",
                "PK_contratos",
                "CLUSTERED",
                true,
                "NULL",
                &pair,
            ));
            let on = [("ClienteRTN", "RTN")];
            rows.extend(foreign(
                "FK_contrato_cliente",
                ["dbo", "clientes"],
                &on,
                false,
            ));
        }
        "pagos" => {
            rows.extend([
                with(id("bigint", 8, "100", "5"), &[(1, "PagoId")]),
                col("Serie", "char", 3, false),
                col("Numero", "int", 4, false),
                with(
                    col("Recibo", "int", 4, false),
                    &[
                        (14, "1"),
                        (15, "DF_recibo"),
                        (16, "(NEXT VALUE FOR [dbo].[s_recibos])"),
                    ],
                ),
                col("Fecha", "datetime2", 6, false),
                col("Cuenta", "bigint", 8, true),
                col("Pagador", "nvarchar", 240, true),
            ]);
            rows.extend(index(
                "primary",
                "PK_pagos",
                "NONCLUSTERED",
                true,
                "NULL",
                &["PagoId"],
            ));
            rows.extend(index(
                "index",
                "CX_pagos",
                "CLUSTERED",
                false,
                "NULL",
                &["Fecha"],
            ));
            let three = ["Serie", "Numero", "Cuenta"];
            rows.extend(index(
                "index",
                "UX_pago",
                "NONCLUSTERED",
                true,
                "NULL",
                &three,
            ));
            let pair = [("Serie", "Serie"), ("Numero", "Numero")];
            rows.extend(foreign(
                "FK_pago_contrato",
                ["dbo", "contratos"],
                &pair,
                true,
            ));
        }
        "notas" => {
            rows.extend([
                id("int", 4, "1", "1"),
                col("ClienteId", "int", 4, false),
                col("Origen", "nvarchar", 120, true),
                col("Texto", "nvarchar", -1, true),
                col("Privada", "nvarchar", -1, true),
                col("Empresa", "nvarchar", 200, true),
                col("Extra", "xml", -1, true),
            ]);
            rows.extend(index(
                "primary",
                "PK_notas",
                "CLUSTERED",
                true,
                "NULL",
                &["Id"],
            ));
            let on = [("ClienteId", "Id")];
            rows.extend(foreign("FK_nota_cliente", ["dbo", "clientes"], &on, false));
        }
        "trampas" => {
            rows.extend([
                id("int", 4, "1", "1"),
                col("Fecha1", "date", 3, true),
                col("Codigo", "nvarchar", 40, true),
                col("Griego", "nvarchar", 240, true),
                col("Largo", "nvarchar", 900, true),
                col("Huella", "binary", 20, false),
                with(
                    col("Cirilico", "varchar", 80, true),
                    &[(17, "Cyrillic_General_CI_AS")],
                ),
                col("Telefono", "varchar", 40, true),
                col("Estado", "nvarchar", 120, false),
                with(
                    col("Nota", "nvarchar", 120, true),
                    &[
                        (14, "1"),
                        (15, "DF_nota"),
                        (16, "(N'Karla OSDYQUEDA Banegas')"),
                    ],
                ),
                with(
                    col("Aviso", "nvarchar", 62, false),
                    &[(11, "1"), (12, "(N'Atiende Karla OSDYQUEDA Banegas')")],
                ),
            ]);
            rows.extend(index(
                "primary",
                "PK_trampas",
                "CLUSTERED",
                true,
                "NULL",
                &["Id"],
            ));
            rows.push(check("CK_trampas", "([Id]<>(20010045017.))"));
        }
        "zonas" | "rutas" => {
            let accents = [(17, "Latin1_General_CI_AI")];
            rows.push(with(col("Zona", "varchar", 20, false), &accents));
            if name == "zonas" {
                rows.extend(index(
                    "primary",
                    "PK_zonas",
                    "CLUSTERED",
                    true,
                    "NULL",
                    &["Zona"],
                ));
            } else {
                let on = [("Zona", "Zona")];
                rows.extend(foreign("FK_ruta_zona", ["dbo", "zonas"], &on, false));
            }
        }
        "solo_version" => rows.push(col("Version", "timestamp", 8, false)),
        "solo_id" => rows.push(id("int", 4, "1", "1")),
        "sueldos" => {
            rows.extend([
                col("Id", "int", 4, false),
                col("Empleado", "nvarchar", 240, false),
                col("Salario", "money", 8, false),
                col("Desde", "datetime2", 8, false),
                col("Hasta", "datetime2", 8, false),
            ]);
            rows.extend(index(
                "primary",
                "PK_sueldos",
                "CLUSTERED",
                true,
                "NULL",
                &["Id"],
            ));
        }
        _ => {
            rows.extend([
                with(
                    col("Id", "uniqueidentifier", 16, false),
                    &[(14, "1"), (15, "DF_id"), (16, "(newid())")],
                ),
                col("Nombre", "nvarchar", 120, true),
                col("Ape'lli]do", "nvarchar", 120, true),
                col("Correo", "varchar", 80, true),
                col("Clave", "varbinary", 64, false),
                col("Sucursal", "tinyint", 1, false),
                col("Codigo", "varchar", 40, false),
            ]);
            rows.extend(index(
                "primary",
                "PK_usuarios",
                "CLUSTERED",
                true,
                "NULL",
                &["Id"],
            ));
            let pair = ["Sucursal", "Codigo"];
            rows.extend(index(
                "unique",
                "UQ_co]digo",
                "NONCLUSTERED",
                true,
                "NULL",
                &pair,
            ));
        }
    }
    rows
}

const F_CORTO: &str =
    "CREATE FUNCTION dbo.f_corto (@t nvarchar(120)) RETURNS nvarchar(12) WITH SCHEMABINDING AS
BEGIN
    RETURN LEFT(@t, 12);
END;";
const V_CLIENTES: &str = "CREATE VIEW dbo.v_clientes AS
SELECT c.Id, c.Nombre, k.Monto
FROM dbo.clientes AS c JOIN dbo.contratos AS k ON k.ClienteRTN = c.RTN;";
const P_CLIENTE: &str = "CREATE PROCEDURE dbo.p_cliente @rtn varchar(40) AS
/* a comment with a line of its own:
GO
*/
-- Lo pidió Karla OSDYQUEDA Banegas.
SELECT Id, Nombre, \"it's fine\" AS nota FROM dbo.clientes WHERE RTN = @rtn;";
const TR_CLIENTES: &str = "CREATE TRIGGER dbo.tr_clientes ON dbo.clientes AFTER INSERT AS
INSERT INTO dbo.notas (ClienteId, Texto) SELECT Id, N'Alta por el disparador' FROM inserted;";
const TR_MARCA: &str = "CREATE TRIGGER tr_marca ON DATABASE FOR DROP_EXTENDED_PROPERTY AS
BEGIN
    RAISERROR(N'A trigger of the database ran too early.', 16, 1);
    ROLLBACK;
END;";

const P_OTRA: &str = "CREATE PROCEDURE dbo.p_otra AS SELECT Nombre FROM osdy_e_src.dbo.clientes;";
const P_DINAMICA: &str = "CREATE PROCEDURE dbo.p_dinamica @t sysname AS
DECLARE @sql nvarchar(max) = N'SELECT * FROM ' + QUOTENAME(@t);
EXEC (@sql);";

fn structure() -> Structure {
    let objects = [
        &["Tables", "dbo", "clientes"][..],
        &["Tables", "dbo", "contratos"],
        &["Tables", "dbo", "notas"],
        &["Tables", "dbo", "pagos"],
        &["Tables", "dbo", "rutas"],
        &["Tables", "dbo", "solo_id"],
        &["Tables", "dbo", "solo_version"],
        &["Tables", "dbo", "trampas"],
        &["Tables", "dbo", "zonas"],
        &[
            "Synonyms",
            "dbo",
            "y_clientes",
            "[osdy_e_src].[dbo].[clientes]",
        ],
        &["Procedures", "dbo", "p_otra"],
        &["Procedures", "dbo", "p_dinamica"],
        &["Tables", "dbo", "sueldos"],
        &["Tables", "dbo", "sueldos_historia"],
        &["Tables", ODD[0], ODD[1]],
        &["Functions", "dbo", "f_corto"],
        &["Sequences", "dbo", "s_recibos"],
        &["Views", "dbo", "v_clientes"],
        &["Procedures", "dbo", "p_cliente"],
        &["Triggers", "dbo", "tr_clientes", "0", "Tables", "clientes"],
        &["DatabaseTriggers", "NULL", "tr_marca", "0"],
    ];
    let objects = set(objects.iter().map(|row| cells(row)).collect());
    let links = set(vec![
        cells(&["uses", "dbo", "clientes", "dbo", "f_corto"]),
        cells(&["uses", "dbo", "pagos", "dbo", "s_recibos"]),
        cells(&["uses", "dbo", "v_clientes", "dbo", "clientes"]),
    ]);
    let facts = set(vec![
        cells(&["fact", "dbo", "sueldos_historia", "NULL", "HISTORY"]),
        cells(&["fact", "dbo", "sueldos", "NULL", "SYSTEM_VERSIONING"]),
        cells(&["fact", "NULL", "NULL", "NULL", "DATABASE OPTIONS"]),
    ]);
    let objects = parse_objects("osdy_e_src", &objects);
    let mut reader = Reader::new("osdy_e_src", objects, &links, &facts);
    while let Some(query) = reader.query() {
        let module = [
            ("f_corto", F_CORTO, "1"),
            ("v_clientes", V_CLIENTES, "1"),
            ("p_cliente", P_CLIENTE, "0"),
            ("p_otra", P_OTRA, "1"),
            ("p_dinamica", P_DINAMICA, "1"),
            ("y_clientes", "[osdy_e_src].[dbo].[clientes]", "1"),
            ("tr_clientes", TR_CLIENTES, "1"),
            ("tr_marca", TR_MARCA, "1"),
        ];
        let asks = |name: &str| query.contains(&format!("name = {}", literal(name)));
        let module = module.into_iter().find(|(name, ..)| asks(name));
        let rows = match module {
            Some((_, code, quoted)) => vec![cells(&[code, "1", quoted])],
            None if asks("s_recibos") => vec![cells(&[
                "sys",
                "int",
                "0",
                "4",
                "10",
                "0",
                "1",
                "1",
                "1",
                "2147483647",
                "0",
                "0",
                "NULL",
                "4",
            ])],
            None => {
                let tables = [
                    "clientes",
                    "contratos",
                    "pagos",
                    "notas",
                    "sueldos",
                    "trampas",
                    "zonas",
                    "rutas",
                    "solo_version",
                    "solo_id",
                ];
                let table = tables.into_iter().find(|name| asks(name));
                described_by_hand(table.unwrap_or_default())
            }
        };
        reader.answer(&set(rows));
    }
    reader.finish(&[])
}

/// Who reads the source will have this from it.
fn described(structure: &Structure) -> Vec<Table> {
    let tables = structure.tables.iter().map(|table| {
        let raw = described_by_hand(&table.name);
        let columns = table.columns.iter().zip(&raw).map(|(column, row)| {
            let number = |at| cell(row, at).unwrap_or_default().parse().unwrap_or(0);
            super::super::Column {
                name: column.name.clone(),
                data: DataType::new(&column.kind, column.max_length, number(6), number(7)),
                nullable: cell(row, 8) == Some("1"),
                computed: column.computed.is_some(),
                encrypted: false,
                empty: false,
                sample: Sample::default(),
            }
        });
        let place = |name: &String| {
            let mut columns = table.columns.iter();
            columns.position(|column| column.name == *name).unwrap()
        };
        Table {
            schema: table.schema.clone(),
            name: table.name.clone(),
            rows: 10,
            columns: columns.collect(),
            unique: table
                .unique
                .iter()
                .map(|unique| unique.columns.iter().map(place).collect())
                .collect(),
        }
    });
    tables.collect()
}

fn id(tables: &[Table], table: &str, column: &str) -> ColumnId {
    let at = tables.iter().position(|other| other.name == table).unwrap();
    let mut columns = tables[at].columns.iter();
    ColumnId {
        table: at,
        column: columns.position(|other| other.name == column).unwrap(),
    }
}

const FIXED: &str = "It's a text for tests";

/// All of it decided: what isn't here stays as it is, and a column tied to
/// another follows it.
const CHANGES: &[(&str, &str, Rule)] = &[
    ("clientes", "RTN", Rule::Number),
    ("clientes", "Nombre", Rule::Name),
    ("clientes", "Correo", Rule::Email),
    ("clientes", "Telefono", Rule::Phone),
    ("clientes", "Direccion", Rule::Address),
    ("clientes", "Nacimiento", Rule::Date),
    ("contratos", "Firmante", Rule::Name),
    ("contratos", "Monto", Rule::Number),
    ("contratos", "Firma", Rule::Date),
    ("pagos", "Cuenta", Rule::Number),
    ("pagos", "Pagador", Rule::Name),
    ("notas", "Privada", Rule::Fixed),
    ("notas", "Empresa", Rule::Company),
    ("notas", "Extra", Rule::Empty),
    ("sueldos", "Empleado", Rule::Name),
    ("sueldos", "Salario", Rule::Number),
    ("trampas", "Fecha1", Rule::Date),
    ("trampas", "Codigo", Rule::Number),
    ("trampas", "Griego", Rule::Name),
    ("trampas", "Largo", Rule::Name),
    ("trampas", "Huella", Rule::Empty),
    ("trampas", "Cirilico", Rule::Fixed),
    ("trampas", "Telefono", Rule::Phone),
    ("zonas", "Zona", Rule::Number),
    (ODD[1], "Nombre", Rule::Given),
    (ODD[1], "Ape'lli]do", Rule::Surname),
    (ODD[1], "Correo", Rule::Email),
    (ODD[1], "Clave", Rule::Empty),
    (ODD[1], "Codigo", Rule::Number),
];

struct Case {
    structure: Structure,
    tables: Vec<Table>,
    findings: Vec<Vec<Finding>>,
    decisions: Vec<Vec<Option<Decision>>>,
    collation: Collation,
    names: Names,
}

const RUN: &str = "6f9619ff-8b86-d011-b42d-00c04fc964ff";

fn made(created: &str, id: u32) -> Identity {
    Identity {
        id,
        created: format!("CREATED_{created}"),
        run: RUN.into(),
    }
}

/// What the batches would answer with only `found` in them.
fn answers(batches: &[Batch], found: &[(Trouble, &str)]) -> Vec<ResultSet> {
    let batches = batches.iter().map(|batch| match &batch.answer {
        Answer::Counts(asked) => {
            let asked = asked.iter().map(|problem| {
                let is = found.contains(&(problem.trouble, &*problem.place));
                Some(if is { "1" } else { "0" }.to_owned())
            });
            set(vec![asked.collect()])
        }
        _ => ResultSet::default(),
    });
    batches.collect()
}

/// All that makes and checks the new database, with the create first. `found`
/// is accepted.
fn copied(script: &Script, found: &[(Trouble, &str)]) -> Vec<Batch> {
    let before = script.prepare();
    let answers = answers(&before, found);
    let accepted = answered(&before, &answers).unwrap();
    let ready = script.accept(&answers, &accepted).unwrap();
    let mut all = vec![ready.create(script.source.structure).unwrap()];
    all.extend(ready.copy(&made("NEW", 32_002)).unwrap().batches);
    all
}

impl Case {
    fn new() -> Self {
        let structure = structure();
        let tables = described(&structure);
        let keys = structure.tables.iter().flat_map(|table| {
            let keys = table.foreign.iter();
            keys.map(|key| {
                let pairs = key.columns.iter().map(|(from, to)| {
                    (id(&tables, &table.name, from), id(&tables, &key.table, to))
                });
                ForeignKey(pairs.collect())
            })
        });
        let keys: Vec<_> = keys.collect();
        let findings = classify(&tables, &keys, 2027);
        let mut decisions: Vec<Vec<_>> = findings
            .iter()
            .map(|table| {
                let keep = |found: &Finding| match found.follows {
                    None => Some(Decision::Rule(Rule::Keep)),
                    Some(_) => None,
                };
                table.iter().map(keep).collect()
            })
            .collect();
        for (table, column, rule) in CHANGES {
            let id = id(&tables, table, column);
            decisions[id.table][id.column] = Some(match rule {
                Rule::Fixed => Decision::Fixed(FIXED.into()),
                rule => Decision::Rule(*rule),
            });
        }
        Self {
            structure,
            tables,
            findings,
            decisions,
            collation: Collation::new("Modern_Spanish_CI_AS").unwrap(),
            names: Names {
                run: RUN.into(),
                source: "osdy_e_src".into(),
                temporary: "osdy_e_tmp".into(),
                made: made("TMP", 32_001),
                photo: None,
                new: "osdy_e_new".into(),
            },
        }
    }

    fn script(&self) -> Result<Script<'_>, Vec<Refusal>> {
        let source = Source {
            tables: &self.tables,
            findings: &self.findings,
            decisions: &self.decisions,
            structure: &self.structure,
            collation: &self.collation,
            compatibility: 130,
        };
        Script::new(self.names.clone(), source)
    }

    fn decide(&mut self, table: &str, column: &str, decision: Option<Decision>) -> ColumnId {
        let id = id(&self.tables, table, column);
        self.decisions[id.table][id.column] = decision;
        id
    }
}

fn of<'a>(batches: &'a [Batch], phase: Phase, place: &str) -> Vec<&'a Batch> {
    let batches = batches.iter();
    let is = |batch: &&Batch| batch.phase == phase && batch.place == place;
    batches.filter(is).collect()
}

fn asked(batch: &Batch) -> Vec<(Trouble, &str)> {
    let Answer::Counts(asked) = &batch.answer else {
        return Vec::new();
    };
    let asked = asked.iter();
    asked
        .map(|problem| (problem.trouble, &*problem.place))
        .collect()
}

/// The proof goes before a batch, and the server takes these only first.
#[test]
fn what_must_be_first_in_its_batch_runs_as_a_text() {
    for batch in super::super::rules::setup() {
        let text = batch.trim_start();
        for first in ["SCHEMA", "VIEW", "PROCEDURE", "FUNCTION", "TRIGGER"] {
            assert!(!text.starts_with(&format!("CREATE {first}")), "{first}");
        }
    }
}

#[test]
fn nothing_is_written_with_an_undecided_column() {
    let mut case = Case::new();
    assert!(case.script().is_ok());
    let missing = case.decide("notas", "Texto", None);
    assert_eq!(
        case.findings[missing.table][missing.column].group,
        Group::Undecided
    );
    assert_eq!(case.script().unwrap_err(), [Refusal::Undecided(missing)]);
    // A proposal that nobody confirmed isn't a decision.
    let found = &mut case.findings[missing.table][missing.column];
    found.group = Group::Change(Rule::Name);
    assert_eq!(case.script().unwrap_err(), [Refusal::Undecided(missing)]);
    // What has no signs is confirmed too, all at once.
    let mut case = Case::new();
    let quiet = case.decide("trampas", "Estado", None);
    assert_eq!(case.script().unwrap_err(), [Refusal::Undecided(quiet)]);
    // Nor is a list that is too short.
    case.decisions.truncate(1);
    assert!(
        case.script()
            .unwrap_err()
            .contains(&Refusal::Undecided(missing))
    );
}

#[test]
fn a_choice_the_column_cannot_take_is_refused() {
    for (table, column, decision) in [
        ("notas", "Extra", Decision::Rule(Rule::Number)),
        ("notas", "Privada", Decision::Rule(Rule::Fixed)),
        ("notas", "Origen", Decision::Fixed("x".repeat(61))),
        // It would repeat.
        ("clientes", "RTN", Decision::Fixed("x".into())),
    ] {
        let mut case = Case::new();
        let id = case.decide(table, column, Some(decision));
        let refused = case.script().unwrap_err();
        assert!(refused.contains(&Refusal::NotOffered(id)), "{refused:?}");
    }
    // The ones of a foreign key go together, whatever was found.
    let mut case = Case::new();
    let own = case.decide("contratos", "ClienteRTN", Some(Decision::Rule(Rule::Keep)));
    assert!(
        case.script()
            .unwrap_err()
            .contains(&Refusal::KeyDisagrees(own))
    );
    case.findings[own.table][own.column].follows = None;
    assert_eq!(case.script().unwrap_err(), [Refusal::KeyDisagrees(own)]);
}

#[test]
fn a_column_nobody_described_stops_it() {
    let mut case = Case::new();
    let at = case.tables.iter().position(|table| table.name == "notas");
    case.tables[at.unwrap()].columns[2].name = "Otro".into();
    let refused = case.script().unwrap_err();
    for name in ["[dbo].[notas].[Origen]", "[dbo].[notas].[Otro]"] {
        assert!(
            refused.contains(&Refusal::Unknown(name.into())),
            "{refused:?}"
        );
    }
    for bad in ["osdy_e_SRC", "osdy_e_tmp", " ", "master"] {
        let mut case = Case::new();
        case.names.new = bad.into();
        assert_eq!(case.script().unwrap_err(), [Refusal::Names], "{bad}");
    }
    let mut case = Case::new();
    case.names.run = "x'; DROP".into();
    assert_eq!(case.script().unwrap_err(), [Refusal::Names]);
    // The temporary one is of another run.
    let mut case = Case::new();
    case.names.made.run = "00000000".into();
    assert_eq!(case.script().unwrap_err(), [Refusal::Names]);
}

#[test]
fn the_phases_go_in_order_and_the_new_database_waits() {
    let case = Case::new();
    let script = case.script().unwrap();
    let (before, after) = (script.prepare(), copied(&script, &[]));
    for batches in [&before, &after] {
        assert!(batches.is_sorted_by_key(|batch| batch.phase));
    }
    assert!(before.iter().all(|batch| batch.phase <= Phase::Search));
    for batch in &before {
        assert!(!batch.sql.contains("osdy_e_new") && batch.database != "osdy_e_new");
    }
    let all = [before, after].concat();
    for batch in &all {
        let words: Vec<_> = tokens(&batch.sql)
            .iter()
            .map(|token| token.text.to_uppercase())
            .collect();
        for bad in ["GO", "TRUNCATE", "STRING_AGG", "TRANSLATE", "TRIM"] {
            assert!(
                !words.iter().any(|word| word == bad),
                "{bad} in {}",
                batch.sql
            );
        }
        let count = |of: &str| words.iter().filter(|word| *word == of).count();
        assert_eq!(count("("), count(")"), "{}", batch.sql);
        // Only what the new one is made with writes in it.
        let wrote =
            batch.sql.contains("INTO [osdy_e_src]") || batch.sql.contains("UPDATE [osdy_e_src]");
        assert!(!wrote, "{}", batch.sql);
        assert!(!batch.sql.contains("USE ["));
    }
    let create = all
        .iter()
        .filter(|batch| batch.sql.contains("CREATE DATABASE"));
    let create: Vec<_> = create.collect();
    assert_eq!(create.len(), 1);
    assert_eq!(
        (create[0].phase, &*create[0].database),
        (Phase::Create, "master")
    );
    // One database at a time for the restored one, too.
    let places = |phase| {
        let batches = all.iter().filter(move |batch| batch.phase == phase);
        batches.map(|batch| &*batch.database).collect::<Vec<_>>()
    };
    assert!(places(Phase::Fill).iter().all(|name| *name == "osdy_e_src"));
    // Closed and marked before it has anything.
    let at = |text: &str| {
        all.iter()
            .position(|batch| batch.sql.contains(text))
            .unwrap()
    };
    assert_eq!(at("SET RESTRICTED_USER"), at("CREATE DATABASE"));
    assert_eq!(at("sp_addextendedproperty"), at("CREATE DATABASE"));
    assert!(at("sys.database_principals") < at("CREATE TABLE [dbo]"));
    assert!(!all.iter().any(|batch| batch.sql.contains("ENABLE TRIGGER")));
}

#[test]
fn nothing_is_made_until_all_was_answered_and_accepted() {
    let case = Case::new();
    let script = case.script().unwrap();
    let batches = script.prepare();
    let found = (Trouble::NameInside, "[dbo].[notas].[Texto]");
    let good = answers(&batches, &[found]);
    let accepted = answered(&batches, &good).unwrap();
    assert!(script.accept(&good, &accepted).is_ok());
    assert_eq!(
        script.accept(&good, &[]).unwrap_err(),
        Refusal::Found(accepted[0].clone())
    );
    // One that didn't answer, or answered something else.
    let short = &good[..good.len() - 1];
    let unanswered = |answers: &[ResultSet]| {
        let refused = script.accept(answers, &accepted).unwrap_err();
        matches!(refused, Refusal::Unanswered(_))
    };
    assert!(unanswered(short) && unanswered(&[]));
    let mut odd = good.clone();
    *odd.last_mut().unwrap() = ResultSet::default();
    assert!(unanswered(&odd));
    // What can't be let be, though someone did.
    let repeated = (Trouble::Repeated, "[dbo].[clientes].[UX_correo]");
    let bad = answers(&batches, &[repeated]);
    let all = answered(&batches, &bad).unwrap();
    assert_eq!(
        script.accept(&bad, &all).unwrap_err(),
        Refusal::Found(all[0].clone())
    );
}

#[test]
fn a_source_that_changed_is_not_copied() {
    let case = Case::new();
    let script = case.script().unwrap();
    let good = answers(&script.prepare(), &[]);
    let ready = script.accept(&good, &[]).unwrap();
    let mut again = structure();
    assert!(ready.create(&again).is_ok());
    again.tables[0].columns[0].name.push('2');
    assert_eq!(ready.create(&again).unwrap_err(), Refusal::Changed);
    let mut other = made("NEW", 9);
    other.run = "00000000".into();
    assert_eq!(ready.copy(&other).unwrap_err(), Refusal::NotOurs);
}

#[test]
fn it_is_opened_only_checked_and_without_the_real_data() {
    let case = Case::new();
    let script = case.script().unwrap();
    let ready = || {
        let good = answers(&script.prepare(), &[]);
        script.accept(&good, &[]).unwrap()
    };
    let ready = ready();
    let copy = || ready.copy(&made("NEW", 32_002)).unwrap();
    let batches = copy().batches().to_vec();
    let bad = answers(&batches, &[(Trouble::Different, "[dbo].[notas]")]);
    let refused = copy().checked(&bad).unwrap_err();
    assert!(matches!(refused, Refusal::Found(problem) if problem.trouble == Trouble::Different));
    assert!(matches!(
        copy().checked(&[]).unwrap_err(),
        Refusal::Unanswered(_)
    ));
    let checked = copy().checked(&answers(&batches, &[])).unwrap();
    let drop = checked.drop_temporary().remove(0);
    assert!(
        drop.sql
            .contains("DROP DATABASE [osdy_e_tmp];\nSELECT COUNT_BIG(*)")
    );
    let there = checked.open(&[set(vec![cells(&["1"])])]).unwrap_err();
    assert!(matches!(there, Refusal::Found(problem) if problem.trouble == Trouble::StillThere));
    assert!(checked.open(&[]).is_err());
    let open = checked.open(&[set(vec![cells(&["0"])])]).unwrap();
    assert!(open[0].sql.contains("SET MULTI_USER") && open[1].sql.contains("sp_dropext"));
    assert!(Phase::Drop < Phase::Open);
}

#[test]
fn what_writes_proves_first_which_database_it_is() {
    let case = Case::new();
    let script = case.script().unwrap();
    let all = [script.prepare(), copied(&script, &[])].concat();
    let writes = all
        .iter()
        .filter(|batch| batch.answer == Answer::Nothing && !batch.sql.contains("CREATE DATABASE"));
    let mut count = 0;
    for batch in writes {
        let (name, created, id) = match batch.phase {
            Phase::Lists | Phase::Search => ("osdy_e_tmp", "CREATED_TMP", "32001"),
            _ => ("osdy_e_new", "CREATED_NEW", "32002"),
        };
        let (proof, rest) = batch.sql.split_once("RETURN;\nEND;\n").expect(&batch.sql);
        for piece in [
            format!("EXEC [{name}].sys.sp_executesql"),
            format!("name = N'{name}' AND database_id = {id}"),
            format!("= N'{created}'"),
            format!("@found <> N'{RUN}'"),
        ] {
            assert!(proof.contains(&piece), "{piece} isn't in\n{proof}");
        }
        assert!(!rest.is_empty());
        count += 1;
    }
    assert!(count > 50);
}

#[test]
fn no_debug_text_has_a_value() {
    let mut case = Case::new();
    case.decide(
        "notas",
        "Privada",
        Some(Decision::Fixed("OSDYMARCA".into())),
    );
    let mut written = format!("{:?}", case.decisions);
    let script = case.script().unwrap();
    written += &format!("{script:?} {:?}", script.prepare());
    written += &format!("{:?}", copied(&script, &[]));
    written += &format!("{:?}", case.structure);
    for value in ["OSDYMARCA", "OSDYQUEDA", "20010045017", "disparador"] {
        assert!(!written.contains(value), "{value}");
    }
    let batch = &script.prepare()[0];
    let failure = batch.failure(2627);
    assert_eq!((failure.number, failure.phase), (2627, batch.phase));
}

#[test]
fn every_column_is_copied_and_no_real_value_is_the_way_out() {
    let case = Case::new();
    let script = case.script().unwrap();
    let all = copied(&script, &[]);
    for table in &case.structure.tables {
        let fill = of(&all, Phase::Fill, &table.qualified());
        assert_eq!(fill.len(), 1, "{}", table.name);
        let sql = &fill[0].sql;
        assert!(sql.contains("WITH (TABLOCK)"));
        if table.columns.iter().all(Column::is_servers) {
            assert!(
                sql.contains("FROM") || sql.contains("USING [dbo].[solo_version] AS s ON 1 = 0")
            );
            assert!(sql.ends_with("WHEN NOT MATCHED THEN INSERT DEFAULT VALUES;"));
            continue;
        }
        let (names, _) = sql.split_once("\nSELECT ").unwrap();
        for column in &table.columns {
            let named = names.contains(&ident(&column.name));
            assert_eq!(named, !column.is_servers(), "{}", column.name);
        }
        for bad in ["COALESCE", "ISNULL("] {
            assert!(!sql.contains(bad), "{sql}");
        }
    }
    let clients = &of(&all, Phase::Fill, "[dbo].[clientes]")[0].sql;
    for piece in [
        "SET IDENTITY_INSERT [osdy_e_new].[dbo].[clientes] ON;",
        "CASE WHEN s.[RTN] IS NULL OR CONVERT(nvarchar(400), s.[RTN]) COLLATE \
         Latin1_General_100_BIN2 = N'' THEN s.[RTN] ELSE m1.fresh COLLATE Modern_Spanish_CI_AS END",
        "DATEADD(day, m6.shift, s.[Nacimiento])",
        "LEFT JOIN [osdy_e_tmp].osdy_anon.number AS m1 ON m1.original = CONVERT(nvarchar(400), \
         s.[RTN]) COLLATE Latin1_General_100_BIN2",
        "EXEC(N'DBCC CHECKIDENT (N''[osdy_e_new].[dbo].[clientes]'', RESEED, ' + @last",
        // From what it has, and not what the source ever had.
        "SELECT MAX([Id]) AS most, MIN([Id]) AS least FROM [osdy_e_new].[dbo].[clientes]",
    ] {
        assert!(clients.contains(piece), "{piece} isn't in\n{clients}");
    }
    let notes = &of(&all, Phase::Fill, "[dbo].[notas]")[0].sql;
    assert!(notes.contains("ELSE N'It''s a text for tests' END"));
    assert!(notes.contains("s.[Texto],") && !notes.contains("s.[Extra]"));
    let pays = &of(&all, Phase::Fill, "[dbo].[sueldos]")[0].sql;
    assert!(pays.contains("CONVERT(money, m2.fresh)"));
    assert!(pays.contains("CONVERT(nvarchar(400), s.[Salario], 2)"));
    let odd = &of(&all, Phase::Fill, "[ven]]ta's].[usu'ari]]os]")[0].sql;
    assert!(odd.contains("       0x,") && odd.contains("s.[Ape'lli]]do]"));
}

#[test]
fn a_list_has_the_values_of_all_the_columns_that_share_it() {
    let case = Case::new();
    let script = case.script().unwrap();
    let all = script.prepare();
    let fills = |list: &str| {
        let to = format!("MERGE [osdy_e_tmp].osdy_anon.{list} AS m");
        let batches = all.iter().filter(move |batch| batch.sql.contains(&to));
        batches.map(|batch| batch.sql.clone()).collect::<Vec<_>>()
    };
    let numbers = fills("number").concat();
    for column in ["RTN", "ClienteRTN", "Monto", "Cuenta", "Salario", "Codigo"] {
        assert!(
            numbers.contains(&format!("s.{}", ident(column))),
            "{column}"
        );
    }
    // The largest that each type takes, money without its point.
    assert!(numbers.contains(
        "s.[Cuenta]) COLLATE Latin1_General_100_BIN2, CONVERT(decimal(38, 0), 9223372036854775807))"
    ));
    assert!(numbers.contains("s.[Salario], 2) COLLATE Latin1_General_100_BIN2, CONVERT(decimal(38, 0), 9223372036854775807))"));
    assert!(
        numbers
            .contains("s.[Monto]) COLLATE Latin1_General_100_BIN2, CONVERT(decimal(38, 0), NULL))")
    );
    assert!(numbers.contains("THEN UPDATE SET cap = d.most"));
    let emails = fills("email");
    assert_eq!(emails.len(), 2);
    assert!(emails.concat().contains(", 100)") && emails.concat().contains(", 80)"));
    assert!(emails[0].contains("THEN UPDATE SET room = d.most"));
    // Two that an accent tells apart are one for the foreign key.
    let create = all
        .iter()
        .find(|batch| batch.sql.contains("CREATE TABLE osdy_anon.number "));
    assert!(
        create
            .unwrap()
            .sql
            .contains("canon nvarchar(64) COLLATE Latin1_General_CI_AI NULL")
    );
    let at = |text: &str| {
        all.iter()
            .position(|batch| batch.sql.contains(text))
            .unwrap()
    };
    assert!(at("CREATE TABLE osdy_anon.number ") < at("MERGE [osdy_e_tmp].osdy_anon.number"));
    assert!(at("MERGE [osdy_e_tmp].osdy_anon.number") < at("INSERT INTO osdy_anon.number_canon"));
    // What a list would cut is known before it is filled.
    let long = of(&all, Phase::Lists, "[dbo].[notas]");
    assert!(long.iter().all(|batch| asked(batch).is_empty()), "it fits");
    let long = of(&all, Phase::Lists, "[dbo].[trampas]");
    let long: Vec<_> = long
        .iter()
        .filter(|batch| !asked(batch).is_empty())
        .collect();
    assert_eq!(
        asked(long[0]),
        [(Trouble::TooLong, "[dbo].[trampas].[Largo]")]
    );
    // An emoji is two of UTF-16, in every collation.
    assert!(
        long[0]
            .sql
            .contains("DATALENGTH(RTRIM(CONVERT(nvarchar(max), s.[Largo]))) > 800 THEN")
    );
    // Each value is counted once: what follows another has the same ones.
    assert_eq!(script.lists_size(), 21 * 10 * 2048);
}

#[test]
fn what_would_fail_is_looked_for_over_the_invented_rows() {
    let case = Case::new();
    let all = case.script().unwrap().prepare();
    let of_index = |place: &str| {
        let found = of(&all, Phase::Search, place);
        assert_eq!(found.len(), 1, "{place}");
        (found[0].sql.clone(), asked(found[0]))
    };
    let (sql, asks) = of_index("[dbo].[clientes].[UX_correo]");
    assert_eq!(asks, [(Trouble::Repeated, "[dbo].[clientes].[UX_correo]")]);
    assert!(sql.contains(
        "AS p\nWHERE ([Correo] IS NOT NULL)\nGROUP BY p.[Correo] HAVING COUNT_BIG(*) > 1"
    ));
    // Computed from the invented name, not from the real one.
    assert!(
        sql.contains("SELECT c.*,\n       ([dbo].[f_corto]([Nombre])) AS [Corto]\nFROM (SELECT ")
    );
    let (sql, _) = of_index("[dbo].[pagos].[UX_pago]");
    assert!(sql.contains("GROUP BY p.[Serie], p.[Numero], p.[Cuenta]"));
    of_index("[ven]]ta's].[usu'ari]]os].[UQ_co]]digo]");
    // Nothing of these changes.
    for place in [
        "[dbo].[clientes].[PK_clientes]",
        "[dbo].[contratos].[PK_contratos]",
    ] {
        assert!(of(&all, Phase::Search, place).is_empty());
    }
    let (sql, asks) = of_index("[dbo].[clientes].[CK_correo]");
    assert_eq!(asks[0].0, Trouble::Broken);
    assert!(sql.ends_with("WHERE NOT ((NOT [Correo] like N'%.invalid'));"));

    let clients = of(&all, Phase::Search, "[dbo].[clientes]");
    let asks = asked(clients[0]);
    for column in ["RTN", "Nombre", "Correo", "Telefono", "Direccion"] {
        let place = format!("[dbo].[clientes].[{column}]");
        assert!(asks.contains(&(Trouble::NoInvented, &place)));
        assert!(asks.contains(&(Trouble::DoesNotFit, &place)));
    }
    assert!(asks.contains(&(Trouble::NoInvented, "[dbo].[clientes].[Nacimiento]")));
    assert!(
        clients[0]
            .sql
            .contains("m1.fresh COLLATE Modern_Spanish_CI_AS)) > 40 OR")
    );
    // What its code page can't hold would be written as another letter.
    let traps = of(&all, Phase::Search, "[dbo].[trampas]");
    let place = "[dbo].[trampas].[Cirilico]";
    assert!(asked(traps[0]).contains(&(Trouble::DoesNotFit, place)));
    assert!(traps[0].sql.contains(
        "CONVERT(nvarchar(max), CONVERT(varchar(max), N'It''s a text for tests' COLLATE \
         Cyrillic_General_CI_AS)) COLLATE Latin1_General_100_BIN2 <> N'It''s a text for tests'"
    ));
    // And the text for all may be someone's.
    assert!(asked(traps[0]).contains(&(Trouble::RealValue, place)));
    for (trouble, place) in [
        (Trouble::Dealt, "[dbo].[clientes].[RTN]"),
        (Trouble::Kept, "[dbo].[clientes].[RTN]"),
        (Trouble::Kept, "[dbo].[clientes].[Nacimiento]"),
        (Trouble::MayRepeat, "[dbo].[clientes].[Nombre]"),
    ] {
        assert!(asks.contains(&(trouble, place)), "{trouble:?} {place}");
        assert!(!trouble.stops());
    }
    assert!(
        clients[0]
            .sql
            .contains("CONVERT(nvarchar(max), m2.fresh COLLATE Modern_Spanish_CI_AS)) > 240 THEN")
    );
}

#[test]
fn a_problem_is_read_from_its_answer_or_the_run_stops() {
    let case = Case::new();
    let script = case.script().unwrap();
    let all = script.prepare();
    let broken = of(&all, Phase::Search, "[dbo].[clientes].[CK_correo]")[0];
    let found = broken.problems(&set(vec![cells(&["3"])])).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].0.trouble, found[0].1), (Trouble::Broken, 3));
    assert_eq!(broken.problems(&set(vec![cells(&["0"])])), Some(Vec::new()));
    for bad in [
        vec![],
        vec![cells(&["NULL"])],
        vec![cells(&["x"])],
        vec![cells(&["1", "1"])],
    ] {
        assert_eq!(broken.problems(&set(bad)), None);
    }
    // The person was told: it is created without looking at the rows.
    let check = |found: &[(Trouble, &str)], name: &str| {
        let all = copied(&script, found);
        of(&all, Phase::Rest, name)[0].sql.clone()
    };
    let (mail, other) = ("[dbo].[clientes].[CK_correo]", "[dbo].[clientes].[CK_rtn]");
    let told = [(Trouble::Broken, mail)];
    assert!(check(&told, mail).contains("WITH NOCHECK ADD CONSTRAINT [CK_correo]"));
    assert!(!check(&told, other).contains("NOCHECK"));
    assert!(!check(&[], mail).contains("NOCHECK"));
    // The ones to decide again.
    let repeated = of(&all, Phase::Search, "[dbo].[clientes].[UX_correo]")[0];
    let found = repeated.problems(&set(vec![cells(&["1"])])).unwrap();
    assert_eq!(found[0].0.columns, [id(&case.tables, "clientes", "Correo")]);
}

#[test]
fn real_values_are_looked_for_only_in_what_stays() {
    let case = Case::new();
    let all = case.script().unwrap().prepare();
    let notes = of(&all, Phase::Search, "[dbo].[notas]");
    let asks: Vec<_> = notes.iter().flat_map(|batch| asked(batch)).collect();
    let (source, text) = ("[dbo].[notas].[Origen]", "[dbo].[notas].[Texto]");
    for trouble in [
        Trouble::RealValue,
        Trouble::EmailInside,
        Trouble::NameInside,
        Trouble::NumberInside,
        Trouble::WordInside,
    ] {
        assert!(asks.contains(&(trouble, source)) && asks.contains(&(trouble, text)));
        assert!(!trouble.stops());
    }
    for changed in ["Privada", "Empresa", "Extra"] {
        let place = format!("[dbo].[notas].[{changed}]");
        let wanted = |(trouble, other): &&(Trouble, &str)| {
            use Trouble::*;
            let inside = [EmailInside, NameInside, NumberInside, WordInside];
            *other == place && inside.contains(trouble)
        };
        assert!(!asks.iter().any(|ask| wanted(&ask)), "{changed}");
    }
    // A whole number can be someone's; three letters can't.
    let sql: String = of(&all, Phase::Search, "[dbo].[contratos]")
        .iter()
        .map(|batch| batch.sql.clone())
        .collect();
    assert!(sql.contains("r1.v = CONVERT(nvarchar(400), s.[Numero])"));
    assert!(!sql.contains("LEFT(CONVERT(nvarchar(400), s.[Serie])"));
    // Who is in two columns is one in a text.
    let odd = of(&all, Phase::Search, "[ven]]ta's].[usu'ari]]os]");
    assert!(odd.iter().any(|batch| batch.sql.contains("s.[Nombre]) COLLATE Latin1_General_100_BIN2 + N' ' + CONVERT(nvarchar(400), s.[Ape'lli]]do])")));
    // What the modules say goes with them.
    let code: Vec<_> = all
        .iter()
        .filter(|batch| batch.purpose == "Real values written in the code")
        .collect();
    let names: Vec<_> = code.iter().flat_map(|batch| asked(batch)).collect();
    assert!(names.contains(&(Trouble::InCode, "[tr_clientes]")));
    let code: String = code.iter().map(|batch| batch.sql.clone()).collect();
    for said in [
        "N'Alta por el disparador'",
        // A computed column, a default, a check's number, a comment and the
        // text a person wrote for all.
        "N'Atiende Karla OSDYQUEDA Banegas'",
        "N'Karla OSDYQUEDA Banegas'",
        "N'20010045017'",
        "N'Lo pidió Karla OSDYQUEDA Banegas.'",
        "N'It''s a text for tests'",
    ] {
        assert!(code.contains(said), "{said}");
    }
    assert!(names.contains(&(Trouble::InCode, "[dbo].[trampas]")));
    assert!(names.contains(&(Trouble::InCode, "[dbo].[p_cliente]")));
    // Only the source's: not what this app writes around it.
    assert!(!code.contains("N'DISABLE TRIGGER"));

    // Only the first rows of a large table.
    let mut case = Case::new();
    let at = id(&case.tables, "notas", "Texto").table;
    case.tables[at].rows = 1_000_001;
    let sql: String = case
        .script()
        .unwrap()
        .prepare()
        .iter()
        .map(|batch| batch.sql.clone())
        .collect();
    assert_eq!(sql.matches("TABLESAMPLE (1000000 ROWS)").count(), 2);
}

#[test]
fn the_new_database_is_checked_against_the_source() {
    let case = Case::new();
    let script = case.script().unwrap();
    let all = copied(&script, &[]);
    let clients = of(&all, Phase::Check, "[dbo].[clientes]");
    let asks: Vec<_> = clients.iter().flat_map(|batch| asked(batch)).collect();
    assert!(asks.contains(&(Trouble::OtherRows, "[dbo].[clientes]")));
    for column in [
        "RTN",
        "Nombre",
        "Correo",
        "Telefono",
        "Direccion",
        "Nacimiento",
    ] {
        let place = format!("[dbo].[clientes].[{column}]");
        assert!(asks.contains(&(Trouble::Lost, &place)));
        assert!(asks.contains(&(Trouble::NotInvented, &place)));
        // Two days of two people can be the same.
        assert_eq!(
            asks.contains(&(Trouble::Original, &place)),
            column != "Nacimiento"
        );
    }
    assert!(asks.iter().all(|(trouble, _)| trouble.stops()));
    // Row by row, with every difference, and without what the server writes.
    let each = clients[2];
    assert_eq!(asked(each), [(Trouble::Different, "[dbo].[clientes]")]);
    assert_eq!(each.sql.matches("EXCEPT").count(), 2);
    assert!(
        each.sql
            .contains("CONVERT(nvarchar(4000), n.[Nombre]) COLLATE Latin1_General_100_BIN2")
    );
    assert!(each.sql.contains("FROM [osdy_e_new].[dbo].[clientes] AS n"));
    assert!(!each.sql.contains("n.[Version]") && !each.sql.contains("n.[Corto]"));
    // A query inside another needs a name for each of its columns.
    assert!(
        each.sql
            .contains("n.[Id] AS e0, CONVERT(nvarchar(4000), n.[RTN])")
    );
    assert_eq!(each.sql.matches(" AS e9").count(), 0);
    assert_eq!(each.sql.matches(" AS e8").count(), 4);
    assert_eq!(of(&all, Phase::Check, "[dbo].[solo_version]").len(), 1);
    assert!(clients[1].sql.contains("ON o1.original = CONVERT(nvarchar(400), s.[RTN]) COLLATE Latin1_General_100_BIN2 AND o1.how = 0"));
    // What was emptied or has the fixed text has nothing else.
    let notes = of(&all, Phase::Check, "[dbo].[notas]");
    assert!(notes[1].sql.contains("s.[Extra] IS NOT NULL THEN 1"));
    assert!(notes[1].sql.contains("<> N'It''s a text for tests' THEN 1"));
    assert!(!notes[0].sql.contains("[Extra]"));
    // A table with nothing changed is counted too.
    let mut case = Case::new();
    for (table, column, _) in CHANGES.iter().filter(|(table, ..)| *table == "pagos") {
        case.decide(table, column, Some(Decision::Rule(Rule::Keep)));
    }
    let all = copied(&case.script().unwrap(), &[]);
    assert_eq!(of(&all, Phase::Check, "[dbo].[pagos]").len(), 2);
}

#[test]
fn the_rest_of_the_structure_comes_after_the_rows() {
    let case = Case::new();
    let all = copied(&case.script().unwrap(), &[]);
    let at = |text: &str| {
        all.iter()
            .position(|batch| batch.sql.contains(text))
            .unwrap()
    };
    let in_order = [
        "CREATE SCHEMA [ven]]ta''s]",
        "CREATE SEQUENCE",
        "CREATE FUNCTION dbo.f_corto",
        "CREATE TABLE [dbo].[clientes]",
        "INSERT INTO [osdy_e_new]",
        "ADD CONSTRAINT [UQ_rtn]",
        "ADD CONSTRAINT [CK_rtn]",
        "ADD CONSTRAINT [FK_",
        "CREATE VIEW",
        "CREATE TRIGGER dbo.tr_clientes",
        "CREATE TRIGGER tr_marca",
        "DISABLE TRIGGER ALL ON DATABASE",
        "is_not_trusted",
    ];
    assert!(in_order.is_sorted_by_key(|text| at(text)));
    assert_eq!(
        all[at("CREATE CLUSTERED INDEX [CX_pagos]")].phase,
        Phase::Tables
    );
    assert_eq!(all[at("[PK_pagos]")].phase, Phase::Rest);
    // Only what may have been broken already doesn't stop the run.
    for batch in &all {
        let module = batch.purpose == "View, procedure, function or trigger";
        let creates = module && batch.sql.contains("EXEC(N'CREATE ");
        assert_eq!(batch.may_fail, creates, "{}", batch.sql);
    }
    let history = case.structure.not_copied.iter();
    let history: Vec<_> = history
        .filter(|left| left.effect == Effect::Absent)
        .map(|left| (&*left.name, &*left.what))
        .collect();
    assert_eq!(history, [("[dbo].[sueldos_historia]", "HISTORY")]);
    for gone in ["sueldos_historia", "p_otra", "p_dinamica", "y_clientes"] {
        assert!(!all.iter().any(|batch| batch.sql.contains(gone)), "{gone}");
    }
}

#[test]
fn a_filter_that_compares_a_changed_column_is_told() {
    let mut case = Case::new();
    assert!(case.script().unwrap().moved_filters().is_empty());
    let clients = case.structure.tables.iter_mut();
    let clients = clients.into_iter().find(|table| table.name == "clientes");
    clients.unwrap().filters[0].1 = "([Correo]>'m')".into();
    assert_eq!(
        case.script().unwrap().moved_filters(),
        ["[dbo].[clientes].[UX_correo]"]
    );
}

#[test]
fn a_restore_never_goes_over_another_database() {
    let file = |logical: &str, physical: &str| BackupFile {
        logical: logical.into(),
        physical: physical.into(),
        is_log: false,
    };
    let files = [file("datos", r"D:\prod.mdf"), file("log", r"D:\prod.ldf")];
    let to = |places: &[(&str, &str)]| {
        let places = places.iter();
        let moves = places.map(|(logical, to)| (logical.to_string(), to.to_string()));
        server::restore("a]'b", RUN, r"C:\it's.bak", 2, &files, moves.collect())
    };
    let batch = to(&[("datos", r"D:\x.mdf"), ("log", r"D:\x.ldf")]).unwrap();
    assert_eq!((&*batch.database, batch.phase), ("master", Phase::Restore));
    assert_eq!(batch.answer, Answer::Identity);
    assert!(batch.sql.starts_with(
        r"IF DB_ID(N'a]''b') IS NOT NULL
BEGIN
    RAISERROR(N'There is already a database with this name: nothing was restored.', 16, 1);
    RETURN;
END;
RESTORE DATABASE [a]]'b]
FROM DISK = N'C:\it''s.bak'
WITH FILE = 2,
    MOVE N'datos' TO N'D:\x.mdf',
    MOVE N'log' TO N'D:\x.ldf',
    RESTRICTED_USER,
    STATS = 5;
IF @@ERROR <> 0 RETURN;"
    ));
    // Its triggers are off before anything else is done in it.
    let at = |text: &str| batch.sql.find(text).unwrap();
    assert!(at("DISABLE TRIGGER ALL ON DATABASE") < at("sp_addextendedproperty"));
    // Every file has a new place of its own.
    for bad in [
        &[][..],
        &[("datos", r"D:\x.mdf")],
        &[("datos", r"D:\x.mdf"), ("otro", r"D:\x.ldf")],
        &[("datos", r"D:\x.mdf"), ("log", r"d:\X.MDF")],
        &[("datos", r"D:\x.mdf"), ("log", r"d:\PROD.ldf")],
    ] {
        assert!(to(bad).is_err(), "{bad:?}");
    }
    let after = server::after_restore("a]'b", &made("TMP", 7));
    assert!(
        after
            .iter()
            .all(|batch| batch.sql.starts_with("DECLARE @found"))
    );
    assert!(after[1].sql.contains("ALTER SECURITY POLICY"));
}

#[test]
fn nothing_is_dropped_without_its_proof() {
    let rows = set(vec![cells(&["7", "2027-01-01T10:20:30.123", RUN])]);
    let made = server::parse_identity(&rows).unwrap();
    let unmarked = set(vec![cells(&["7", "2027-01-01T10:20:30.123", "NULL"])]);
    assert_eq!(server::parse_identity(&unmarked), None);
    let batch = server::drop_database("a]'b", &made);
    assert_eq!(batch.database, "master");
    let (proof, drop) = batch.sql.split_once("RETURN;\nEND;\n").unwrap();
    for piece in [
        "EXEC [a]]'b].sys.sp_executesql N'SELECT @found",
        "name = N''osdy.anonymize'''",
        "@found IS NULL OR @found <> N'6f9619ff-8b86-d011-b42d-00c04fc964ff'",
        "name = N'a]''b' AND database_id = 7",
        "= N'2027-01-01T10:20:30.123'",
    ] {
        assert!(proof.contains(piece), "{piece} isn't in\n{proof}");
    }
    assert!(!proof.contains("DROP"));
    assert!(drop.contains("DROP DATABASE [a]]'b];\nSELECT COUNT_BIG(*) AS n0"));
    assert_eq!(asked(&batch), [(Trouble::StillThere, "[a]]'b]")]);
}

#[test]
fn a_full_disk_is_seen_before_the_next_table() {
    let gb = 1_u64 << 30;
    let space = |free: u64, total: u64| {
        let row = [r"C:\", &(free * gb).to_string(), &(total * gb).to_string()];
        server::parse_space(&set(vec![cells(&row)])).remove(0)
    };
    assert!(space(1, 10).is_short());
    assert!(space(20, 511).is_short());
    assert!(!space(30, 511).is_short());
    assert!(server::space_query("a'b").contains("DB_ID(N'a''b')"));
    assert!(server::size_query("a]b").contains("[a]]b].sys.allocation_units"));
}

/// The invented source, as a person would have made it. `OSDYMARCA` is in all
/// that looks real but for the numbers, `OSDYQUEDA` in what a column that
/// stays has of it.
const SOURCE: &str = "
CREATE DATABASE osdy_e_src COLLATE Modern_Spanish_CI_AS;
GO
ALTER DATABASE osdy_e_src SET RECOVERY SIMPLE;
GO
USE osdy_e_src;
GO
IF DB_NAME() <> N'osdy_e_src' SET NOEXEC ON;
GO
CREATE SCHEMA [ven]]ta's];
GO
CREATE SEQUENCE dbo.s_recibos AS int START WITH 1 INCREMENT BY 1 MINVALUE 1 NO CACHE;
GO
{F_CORTO}
GO
CREATE TABLE dbo.clientes (
    Id int IDENTITY(1,1) NOT NULL CONSTRAINT PK_clientes PRIMARY KEY CLUSTERED,
    RTN varchar(40) NOT NULL CONSTRAINT UQ_rtn UNIQUE NONCLUSTERED,
    Nombre nvarchar(120) NOT NULL,
    Correo nvarchar(100) NULL,
    Telefono varchar(40) NULL,
    Direccion nvarchar(200) NULL,
    Nacimiento date NULL,
    Corto AS (dbo.f_corto(Nombre)),
    Version rowversion NOT NULL,
    Serie char(3) NULL,
    Numero int NULL,
    CONSTRAINT CK_rtn CHECK (LEN(RTN) >= 4),
    CONSTRAINT CK_correo CHECK (Correo NOT LIKE N'%.invalid'));
CREATE UNIQUE NONCLUSTERED INDEX UX_correo ON dbo.clientes (Correo) WHERE Correo IS NOT NULL;
CREATE NONCLUSTERED INDEX IX_nombre ON dbo.clientes (Nombre) INCLUDE (Telefono);
CREATE TABLE dbo.contratos (
    Serie char(3) NOT NULL,
    Numero int NOT NULL,
    ClienteRTN varchar(40) NOT NULL CONSTRAINT FK_contrato_cliente REFERENCES dbo.clientes (RTN),
    Firmante nvarchar(120) NULL,
    Monto decimal(18,2) NOT NULL,
    Firma datetime NULL,
    CONSTRAINT PK_contratos PRIMARY KEY CLUSTERED (Serie, Numero));
ALTER TABLE dbo.clientes ADD CONSTRAINT FK_cliente_contrato
    FOREIGN KEY (Serie, Numero) REFERENCES dbo.contratos (Serie, Numero);
CREATE TABLE dbo.pagos (
    PagoId bigint IDENTITY(100,5) NOT NULL CONSTRAINT PK_pagos PRIMARY KEY NONCLUSTERED,
    Serie char(3) NOT NULL,
    Numero int NOT NULL,
    Recibo int NOT NULL CONSTRAINT DF_recibo DEFAULT (NEXT VALUE FOR dbo.s_recibos),
    Fecha datetime2(0) NOT NULL,
    Cuenta bigint NULL,
    Pagador nvarchar(120) NULL,
    CONSTRAINT FK_pago_contrato FOREIGN KEY (Serie, Numero)
        REFERENCES dbo.contratos (Serie, Numero) ON DELETE CASCADE);
CREATE CLUSTERED INDEX CX_pagos ON dbo.pagos (Fecha);
CREATE UNIQUE NONCLUSTERED INDEX UX_pago ON dbo.pagos (Serie, Numero, Cuenta);
CREATE TABLE dbo.notas (
    Id int IDENTITY(1,1) NOT NULL CONSTRAINT PK_notas PRIMARY KEY CLUSTERED,
    ClienteId int NOT NULL CONSTRAINT FK_nota_cliente REFERENCES dbo.clientes (Id),
    Origen nvarchar(60) NULL,
    Texto nvarchar(max) NULL,
    Privada nvarchar(max) NULL,
    Empresa nvarchar(100) NULL,
    Extra xml NULL);
CREATE TABLE dbo.sueldos (
    Id int NOT NULL CONSTRAINT PK_sueldos PRIMARY KEY CLUSTERED,
    Empleado nvarchar(120) NOT NULL,
    Salario money NOT NULL,
    Desde datetime2(7) GENERATED ALWAYS AS ROW START NOT NULL,
    Hasta datetime2(7) GENERATED ALWAYS AS ROW END NOT NULL,
    PERIOD FOR SYSTEM_TIME (Desde, Hasta))
WITH (SYSTEM_VERSIONING = ON (HISTORY_TABLE = dbo.sueldos_historia));
CREATE TABLE [ven]]ta's].[usu'ari]]os] (
    Id uniqueidentifier NOT NULL CONSTRAINT DF_id DEFAULT (NEWID()) CONSTRAINT PK_usuarios PRIMARY KEY CLUSTERED,
    Nombre nvarchar(60) NULL,
    [Ape'lli]]do] nvarchar(60) NULL,
    Correo varchar(80) NULL,
    Clave varbinary(64) NOT NULL,
    Sucursal tinyint NOT NULL,
    Codigo varchar(40) NOT NULL,
    CONSTRAINT [UQ_co]]digo] UNIQUE NONCLUSTERED (Sucursal, Codigo));
CREATE TABLE dbo.trampas (
    Id int IDENTITY(1,1) NOT NULL CONSTRAINT PK_trampas PRIMARY KEY CLUSTERED,
    Fecha1 date NULL,
    Codigo nvarchar(20) NULL,
    Griego nvarchar(120) NULL,
    Largo nvarchar(450) NULL,
    Huella binary(20) NOT NULL,
    Cirilico varchar(80) COLLATE Cyrillic_General_CI_AS NULL,
    Telefono varchar(40) NULL,
    Estado nvarchar(60) NOT NULL,
    Nota nvarchar(60) NULL CONSTRAINT DF_nota DEFAULT (N'Karla OSDYQUEDA Banegas'),
    Aviso AS (N'Atiende Karla OSDYQUEDA Banegas'),
    CONSTRAINT CK_trampas CHECK (Id <> 20010045017));
CREATE TABLE dbo.zonas (Zona varchar(20) COLLATE Latin1_General_CI_AI NOT NULL CONSTRAINT PK_zonas PRIMARY KEY CLUSTERED);
CREATE TABLE dbo.rutas (Zona varchar(20) COLLATE Latin1_General_CI_AI NOT NULL CONSTRAINT FK_ruta_zona REFERENCES dbo.zonas (Zona));
CREATE TABLE dbo.solo_version (Version rowversion NOT NULL);
CREATE TABLE dbo.solo_id (Id int IDENTITY(1,1) NOT NULL);
CREATE SYNONYM dbo.y_clientes FOR osdy_e_src.dbo.clientes;
GO
INSERT INTO dbo.clientes (RTN, Nombre, Correo, Telefono, Direccion, Nacimiento) VALUES
('OSDYMARCA-0801-1985-02341', N'Ana OSDYMARCA Mejía', N'ana.OSDYMARCA@ejemplo.hn', '+504 9987-1204', N'Col. OSDYMARCA, casa 1', '19850314'),
('OSDYMARCA-0501-1990-11827', N'Karla OSDYQUEDA Banegas', N'karla.OSDYMARCA@ejemplo.hn', '(504) 2232-4415', N'Bo. OSDYMARCA, casa 2', '19900101'),
('osdymarca-1804-1978-00563', N'ANA OSDYMARCA MEJÍA', N'otra.OSDYMARCA@ejemplo.hn', '2232-4415', NULL, '19850314'),
('OSDYMARCA 7', N'Óscar OSDYMARCA', NULL, 'OSDYMARCA 3318-0972', N'', '19000101'),
('OSDYMARCA-9', N'', NULL, '   ', N'Res. OSDYMARCA', NULL);
INSERT INTO dbo.contratos (Serie, Numero, ClienteRTN, Firmante, Monto, Firma) VALUES
('A-1', 1, 'OSDYMARCA-0801-1985-02341', N'Ana OSDYMARCA Mejía', 31750.00, '20240131 10:20:30.123'),
('A-1', 2, 'OSDYMARCA-0501-1990-11827', N'Firmante OSDYMARCA', 1200.50, '20240229'),
('B-2', 1, 'osdymarca-1804-1978-00563', NULL, 0, NULL);
UPDATE dbo.clientes SET Serie = 'A-1', Numero = 1 WHERE Id = 1;
UPDATE dbo.clientes SET Serie = 'B-2', Numero = 1 WHERE Id = 3;
INSERT INTO dbo.pagos (Serie, Numero, Fecha, Cuenta, Pagador) VALUES
('A-1', 1, '2024-02-01', 20010045017, N'Ana OSDYMARCA Mejía'),
('A-1', 1, '2024-03-01', 20010045018, N'Pagador OSDYMARCA Uno'),
('A-1', 2, '2024-02-01', 20010045017, N''),
('B-2', 1, '2024-02-02', NULL, NULL);
INSERT INTO dbo.notas (ClienteId, Origen, Texto, Privada, Empresa, Extra) VALUES
(1, N'web', N'Llamar a karla osdyqueda, al (504) 2232-4415.', N'OSDYMARCA secreto', N'Comercial OSDYMARCA', N'<a>OSDYMARCA</a>'),
(2, N'99871204', N'Pagó a la cuenta 2001-0045-017 el 2024-02-01.', NULL, N'Comercial OSDYMARCA', NULL),
(3, NULL, N'Escribir a alguien@ejemplo.hn', N'', N'Talleres OSDYMARCA', NULL),
(4, N'web', N'Nada que decir de nadie', N'otro OSDYMARCA', NULL, N'<b/>');
DELETE FROM dbo.notas WHERE Id = 4;
INSERT INTO dbo.sueldos (Id, Empleado, Salario) VALUES (1, N'Ana OSDYMARCA Mejía', 31750.25), (2, N'Otro OSDYMARCA Más', 18000);
UPDATE dbo.sueldos SET Salario = 33000 WHERE Id = 1;
INSERT INTO [ven]]ta's].[usu'ari]]os] (Nombre, [Ape'lli]]do], Correo, Clave, Sucursal, Codigo) VALUES
(N'OSDYMARCA', N'OSDYMARCA', 'ANA.OSDYMARCA@EJEMPLO.HN', CONVERT(varbinary(64), N'OSDYMARCA'), 1, 'OSDYMARCA-001'),
(N'Luis OSDYMARCA', N'OSDYMARCA Paz', NULL, CONVERT(varbinary(64), 'OSDYMARCA'), 1, 'OSDYMARCA-002'),
(NULL, N'', '', 0x, 2, 'OSDYMARCA-001');
INSERT INTO dbo.trampas (Fecha1, Codigo, Griego, Largo, Huella, Cirilico, Telefono, Estado, Nota) VALUES
('19850314', N'Ñ-12345678', N'Ελένη OSDYMARCA Παππά', N'OSDYMARCA ' + REPLICATE(N'x', 388) + NCHAR(55357) + NCHAR(56832),
 CONVERT(binary(20), N'OSDYMARCA'), 'Bo. OSDYMARCA, casa 2', '(504) 2232-44150', N'Entregado a Karla OSDYQUEDA Banegas', NULL),
('19720229', N'ñ-87654321', N'Иван OSDYMARCA Петров', NULL, 0x, NULL, NULL, N'Pendiente', NULL);
INSERT INTO dbo.trampas (Fecha1, Huella, Estado, Nota)
SELECT TOP (19) DATEADD(year, -ROW_NUMBER() OVER (ORDER BY (SELECT 1)), '20010602'), 0x, N'Pedido en camino', NULL FROM sys.all_columns;
INSERT INTO dbo.zonas (Zona) VALUES ('OSDYMARCÁ-1'), ('OSDYMARCA-2');
INSERT INTO dbo.rutas (Zona) VALUES ('osdymarca-1'), ('OSDYMARCA-2'), ('OSDYMÁRCA-2');
INSERT INTO dbo.solo_version DEFAULT VALUES;
INSERT INTO dbo.solo_version DEFAULT VALUES;
INSERT INTO dbo.solo_id DEFAULT VALUES;
INSERT INTO dbo.solo_id DEFAULT VALUES;
INSERT INTO dbo.solo_id DEFAULT VALUES;
DELETE FROM dbo.solo_id WHERE Id = 3;
GO
{P_OTRA}
GO
{P_DINAMICA}
GO
{V_CLIENTES}
GO
SET QUOTED_IDENTIFIER OFF;
GO
{P_CLIENTE_AS_IT_RUNS}
GO
SET QUOTED_IDENTIFIER ON;
GO
{TR_CLIENTES}
GO
{TR_MARCA}
GO
";

/// What is looked at by hand at the end.
const AFTER: &str = r"
-- ===== The marks left in each text column. with_mark: 0 in all. The one that stays: 1 in dbo.notas.Texto and
-- in dbo.trampas.Estado, 21 in dbo.trampas.Aviso (it is in its definition) =====
USE osdy_e_new;
GO
IF DB_NAME() <> N'osdy_e_new' SET NOEXEC ON;
GO
DECLARE @sql nvarchar(max) = N'';
SELECT @sql += CASE WHEN @sql = N'' THEN N'' ELSE N' UNION ALL ' END
    + N'SELECT N''' + REPLACE(s.name + N'.' + t.name + N'.' + c.name, N'''', N'''''') + N''' AS text_column, COUNT(*) AS all_rows,
    COUNT(CASE WHEN x.v LIKE N''%OSDYMARCA%'' THEN 1 END) AS with_mark, COUNT(CASE WHEN x.v LIKE N''%OSDYQUEDA%'' THEN 1 END) AS with_the_one_that_stays
FROM ' + QUOTENAME(s.name) + N'.' + QUOTENAME(t.name) + N' AS o
CROSS APPLY (SELECT CONVERT(nvarchar(max), o.' + QUOTENAME(c.name) + N') COLLATE Latin1_General_100_CI_AI AS v) AS x'
FROM sys.columns AS c JOIN sys.tables AS t ON t.object_id = c.object_id JOIN sys.schemas AS s ON s.schema_id = t.schema_id
WHERE c.system_type_id IN (35, 99, 167, 175, 231, 239, 241);
EXEC(@sql);
-- Of each pair, the same: a phone written in two ways, a name and an email with other capitals.
SELECT Id, Telefono, Nombre, Corto, Correo, RTN, Direccion, Nacimiento FROM dbo.clientes;
SELECT * FROM dbo.contratos;
SELECT * FROM dbo.pagos;
SELECT * FROM dbo.notas;
SELECT * FROM dbo.sueldos;
SELECT * FROM [ven]]ta's].[usu'ari]]os];
SELECT * FROM dbo.trampas;
SELECT r.Zona AS the_same, z.Zona AS for_the_key FROM dbo.rutas AS r JOIN dbo.zonas AS z ON z.Zona = r.Zona;
SELECT COUNT(*) AS should_be_3 FROM dbo.v_clientes;
SELECT COUNT(*) AS should_be_2 FROM dbo.solo_version;
-- None of these came: a synonym, a name of another database and dynamic SQL.
SELECT COUNT(*) AS should_be_0 FROM sys.objects WHERE name IN (N'y_clientes', N'p_otra', N'p_dinamica');
SELECT name, is_disabled AS should_be_1 FROM sys.triggers;
-- The next ones follow what was written: 6, 4, 120 and 3; and the sequence, 5.
SELECT IDENT_CURRENT('dbo.clientes') + 1 AS client, IDENT_CURRENT('dbo.notas') + 1 AS note,
       IDENT_CURRENT('dbo.pagos') + 5 AS payment, IDENT_CURRENT('dbo.solo_id') + 1 AS alone;
SELECT NEXT VALUE FOR dbo.s_recibos AS receipt;
SELECT name, is_disabled, is_not_trusted FROM sys.check_constraints;
SELECT name, user_access_desc, recovery_model_desc, compatibility_level, collation_name FROM sys.databases WHERE name LIKE N'osdy[_]e[_]%';
GO
";

/// A whole run over an invented source that it creates first, to read or to
/// run by hand on a server of SQL Server 2016 or later:
/// `cargo test -p gentle-core print_a_run -- --ignored --nocapture`.
/// Nothing is restored: it reads the source directly, as a live one.
#[test]
#[ignore = "prints a script"]
fn print_a_run() {
    let case = Case::new();
    let script = case.script().unwrap();
    let before = script.prepare();
    let after = copied(
        &script,
        &[(Trouble::Broken, "[dbo].[clientes].[CK_correo]")],
    );
    // What a person would have been told with the first choice for a column.
    let mut first = Case::new();
    first.decide("trampas", "Cirilico", Some(Decision::Rule(Rule::Address)));
    let first = first.script().unwrap().prepare();
    let refused = of(&first, Phase::Search, "[dbo].[trampas]")[0];

    let mut text = "\
-- Databases osdy_e_src, osdy_e_tmp and osdy_e_new. If one exists, nothing runs.
-- Nothing is restored: osdy_e_src is read directly, and osdy_e_tmp has only the lists.
-- Each search gives a row of numbers, after what each one is. They are 0, but for:
--   Values without an invented one that fits:
--     [dbo].[clientes]: Kept 1 in Nacimiento (1900-01-01).
--     [dbo].[contratos]: Kept 1 in Monto (0.00).
--     [ven]]ta's].[usu'ari]]os]: MayRepeat 2 in Nombre and 2 in Ape'lli]do.
--     [dbo].[trampas], the second time, with its first choice: DoesNotFit 1 in Cirilico. It would stop.
--   Checks the new values break, CK_correo: 3.
--   Real values in what stays, [dbo].[notas]: RealValue 1 in Origen; EmailInside 1 in Texto.
--   Real values inside the texts that stay:
--     [dbo].[notas]: WordInside 1 in Origen and 1 in Texto, NameInside 1 in Texto; NumberInside 1 in Origen and 2 in Texto.
--     [dbo].[trampas]: NameInside 1 in Estado (one among 21 texts).
--   Real values written in the code, by its three batches:
--     1: [dbo].[trampas] 2 (the default and the number of the check).
--     2: [dbo].[trampas] 2 and 1 (the computed column and the default; the number), [dbo].[p_cliente] 1 and 0 (its comment).
--     3: [dbo].[trampas] 1 (the number).
--   Nothing in it yet, and all of Checking the new database: 0. Dropping: 0.
-- What isn't copied as it was, as the app tells it:
"
    .to_owned();
    for left in &case.structure.not_copied {
        text.push_str(&format!(
            "--   {:?} {} {}\n",
            left.effect, left.name, left.what
        ));
    }
    text.push_str(
        "SET NOCOUNT ON;
IF DB_ID(N'osdy_e_src') IS NOT NULL OR DB_ID(N'osdy_e_tmp') IS NOT NULL OR DB_ID(N'osdy_e_new') IS NOT NULL
BEGIN
    RAISERROR(N'Stopped: one of the databases exists.', 16, 1);
    SET NOEXEC ON;
END;
GO
",
    );
    text.push_str("-- ===== The invented source =====\n");
    text.push_str(SETTINGS);
    text.push_str("\nGO");
    // sqlcmd and Management Studio cut at a `GO` inside a comment too.
    let source = [
        ("{F_CORTO}", F_CORTO),
        ("{V_CLIENTES}", V_CLIENTES),
        (
            "{P_CLIENTE_AS_IT_RUNS}",
            &P_CLIENTE.replace("\nGO\n", "\nGO.\n"),
        ),
        ("{TR_CLIENTES}", TR_CLIENTES),
        ("{TR_MARCA}", TR_MARCA),
        ("{P_OTRA}", P_OTRA),
        ("{P_DINAMICA}", P_DINAMICA),
    ];
    let source = source.iter().fold(SOURCE.to_owned(), |text, (mark, code)| {
        text.replace(mark, code)
    });
    text.push_str(&source);
    text.push_str(&format!(
        "USE master;\nGO\nCREATE DATABASE osdy_e_tmp;\nGO\n{}\nGO\n",
        server::mark_and_identify("osdy_e_tmp", RUN)
    ));

    let mut now = (None, String::new());
    let mut add = |text: &mut String, batch: &Batch| {
        if now.0 != Some(batch.phase) {
            text.push_str(&format!("-- ===== {} =====\n", batch.phase.label()));
            now.0 = Some(batch.phase);
        }
        if now.1 != batch.database {
            // Nothing is made in another one if an earlier batch failed.
            text.push_str(&format!(
                "USE {};\nGO\nIF DB_NAME() <> {} SET NOEXEC ON;\nGO\n",
                ident(&batch.database),
                literal(&batch.database)
            ));
            now.1.clone_from(&batch.database);
        }
        let title = format!("{}: {}", batch.purpose, batch.place);
        let sql = match &batch.answer {
            // With what it looks for before its numbers.
            Answer::Counts(asked) => {
                let asked = asked.iter().enumerate();
                let asked: Vec<_> = asked
                    .map(|(at, problem)| {
                        format!("-- n{at}: {:?} {}", problem.trouble, problem.place)
                    })
                    .collect();
                format!(
                    "{}\nSELECT {} AS looking;\n{}",
                    asked.join("\n"),
                    literal(&title),
                    batch.sql
                )
            }
            _ => batch.sql.replace("\nGO\n", "\nGO.\n"),
        };
        text.push_str(&format!("-- {title}\n{sql}\nGO\n"));
    };
    for batch in server::after_restore("osdy_e_tmp", &case.names.made) {
        add(&mut text, &batch);
    }
    for batch in before.iter().chain([refused]).chain(&after) {
        add(&mut text, batch);
    }
    let checked = Checked {
        script: &script,
        made: made("NEW", 32_002),
    };
    let dropped = set(vec![cells(&["0"])]);
    add(&mut text, &checked.drop_temporary()[0]);
    for batch in checked.open(&[dropped]).unwrap() {
        add(&mut text, &batch);
    }
    text.push_str(AFTER);
    // What the app asks before all this, which the run above has by hand.
    text.push_str("-- ===== What the app reads of the source =====\nUSE osdy_e_src;\nGO\n");
    let plan = crate::sql::dump::structure::plan("osdy_e_src", Vec::new());
    for sql in [
        crate::sql::dump::structure::facts_query("osdy_e_src"),
        plan.query(),
        server::size_query("osdy_e_src"),
        server::space_query("osdy_e_src"),
    ] {
        text.push_str(&format!("{sql}\nGO\n"));
    }
    text.push_str(
        "USE master;
GO
SELECT name AS left_here FROM sys.databases WHERE name LIKE N'osdy[_]e[_]%';
GO
SET NOEXEC OFF;
GO
-- To look for in the bytes of osdy_e_new (its .mdf, its .ldf and a backup without compression), as
-- text of one and of two bytes: OSDYMARCA and osdymarca, 0; OSDYQUEDA is there, in what stays.
-- At the end, by hand:
-- DROP DATABASE osdy_e_new; DROP DATABASE osdy_e_src;
",
    );
    // The app reads which ones they are when it makes them; here it is asked.
    for (name, created, id) in [
        ("osdy_e_tmp", "TMP", "32001"),
        ("osdy_e_new", "NEW", "32002"),
    ] {
        let asked = format!(
            "(SELECT CONVERT(nvarchar(30), create_date, 126) FROM sys.databases WHERE name = N'{name}')"
        );
        text = text.replace(&format!("N'CREATED_{created}'"), &asked);
        text = text.replace(
            &format!("database_id = {id}"),
            &format!("database_id = DB_ID(N'{name}')"),
        );
    }
    println!("{text}");
}
