//! What a column's name says of it, in Spanish and English, with prefixes,
//! suffixes and abbreviations.

use super::{DataType, Kind};

/// A name cut in words, lowercase and without accents.
pub(super) struct Words {
    words: Vec<String>,
    joined: String,
}

/// Lowercase and without accents.
pub(super) fn plain(text: &str) -> String {
    let plain = |c: char| match c {
        'á' | 'à' | 'â' | 'ä' | 'ã' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        c => c,
    };
    text.chars()
        .flat_map(char::to_lowercase)
        .map(plain)
        .collect()
}

/// `NumRTNCliente2`, `num_rtn_cliente`: num, rtn, cliente.
pub(super) fn words(name: &str) -> Words {
    let chars: Vec<char> = name.chars().collect();
    let mut words = vec![String::new()];
    for (at, &c) in chars.iter().enumerate() {
        let before = at.checked_sub(1).map(|at| chars[at]);
        let after = chars.get(at + 1);
        let starts = c.is_uppercase()
            && before.is_some_and(|before| {
                before.is_lowercase()
                    || before.is_uppercase() && after.is_some_and(|after| after.is_lowercase())
            });
        if starts || !c.is_alphabetic() {
            words.push(String::new());
        }
        if c.is_alphabetic()
            && let Some(word) = words.last_mut()
        {
            word.push(c);
        }
    }
    words.retain(|word| !word.is_empty());
    let words: Vec<_> = words.iter().map(|word| plain(word)).collect();
    Words {
        joined: words.concat(),
        words,
    }
}

/// The kind, what says it anywhere in the name (also glued to other words) and
/// what says it only as a whole word.
type Entry = (Kind, &'static [&'static str], &'static [&'static str]);

/// The first that matches decides, so what nobody should decide for the person
/// goes before, and who something belongs to goes last: `CorreoCliente` is an
/// email.
#[rustfmt::skip]
const ENTRIES: &[Entry] = &[
    (Kind::Sensitive, &[
        "salario", "sueldo", "salary", "latitud", "longitud", "latitude", "longitude", "geoloc",
        "huella", "fingerprint", "biometr", "password", "passwd", "contrasen", "token", "secret",
        "diagnos", "enfermedad", "discapaci", "religion", "etnia", "estadocivil", "marital", "genero", "gender",
        "nacionalidad", "nationality", "apikey",
    ], &[
        "foto", "photo", "selfie", "clave", "pin", "pwd", "pass", "sexo", "sex", "raza", "race", "wage",
        "income", "ingreso", "lat", "lng", "lon", "embarazo", "alergia", "sangre",
    ]),
    (Kind::FreeText, &[
        "observa", "comentari", "comment", "remark", "mensaje", "message", "anotaci",
    ], &["nota", "note", "obs", "memo", "detalle", "body", "cuerpo"]),
    (Kind::FileName, &["archivo", "filename", "filepath", "adjunto", "attachment"], &["file", "ruta", "path", "url"]),
    (Kind::Email, &["correo", "email"], &["mail", "mails"]),
    (Kind::Ip, &["direccionip", "ipaddress", "dirip", "ipaddr"], &["ip", "ipv"]),
    (Kind::Phone, &["telefon", "celular", "phone", "mobile", "whatsapp", "telcasa", "telcli", "numtel", "nrotel"], &[
        "tel", "telf", "telef", "tfno", "fono", "cel", "movil", "fax",
    ]),
    (Kind::Identity, &[
        "identidad", "cedula", "pasaporte", "passport", "licencia", "license", "licence", "identificacion",
        "numerodocumento", "nrodocumento", "numdoc", "nrodoc", "documentnumber", "socialsecurity", "numid", "nationalid", "taxid",
    ], &["dni", "rtn", "nit", "nss", "ssn", "dui", "cui", "dpi", "rfc", "curp", "ruc", "rnp", "ced", "cif", "nif"]),
    (Kind::Account, &["cuenta", "tarjeta", "account", "creditcard", "cardnumber"], &["cta", "iban", "card", "clabe", "cvv"]),
    (Kind::Plate, &["placa", "poliza", "matricula", "chasis", "chassis", "licenseplate"], &["plate", "vin", "policy"]),
    (Kind::Birth, &["nacimiento", "birth", "fecnac", "fechanac", "fnac"], &["dob", "nac"]),
    (Kind::Address, &["direccion", "domicilio", "address", "residencia", "vivienda", "dircli"], &[
        "calle", "colonia", "barrio", "street", "dir", "addr",
    ]),
    (Kind::Username, &["usuario", "username"], &["user", "login", "usr", "createdby", "modifiedby"]),
    (Kind::Company, &["razonsocial", "empresa", "company", "proveedor", "supplier", "patrono", "empleador", "employer"], &[
        "vendor", "negocio",
    ]),
    (Kind::Given, &["primernombre", "segundonombre", "firstname", "givenname", "middlename"], &[]),
    (Kind::Surname, &["apellido", "surname", "lastname"], &["ape", "apell"]),
    (Kind::Person, &[
        "nombre", "titular", "beneficiari", "cliente", "contacto", "fullname", "holder", "arrendatari", "arrendador",
        "fiador", "deudor", "conyuge", "espos", "representante", "solicitante", "propietari", "conductor", "empleado",
        "paciente", "alumno", "estudiante", "destinatari", "remitente", "demanda", "abogado", "asegurado", "visitante",
        "inquilino", "customer", "client", "employee", "tenant", "guarantor", "spouse", "contact", "beneficiary",
        "patient", "student", "recipient", "lawyer", "vendedor", "ejecutivo", "responsable", "custname", "nomcli",
        "referencia", "huesped", "donante", "acreedor", "garante", "mandatario",
    ], &[
        "nom", "nomb", "name", "firma", "persona", "person", "aval", "socio", "owner", "driver", "sender", "cli",
        "benef", "medico", "doctor", "agente", "gestor",
    ]),
];

/// Words that many columns have and say nothing of what is in them.
const COMMON: &[&str] = &[
    "id",
    "codigo",
    "cod",
    "code",
    "numero",
    "num",
    "nro",
    "no",
    "number",
    "key",
    "valor",
    "value",
    "tipo",
    "type",
    "descripcion",
    "description",
    "desc",
    "estado",
    "status",
    "fecha",
    "date",
];

impl Words {
    fn has(&self, word: &str) -> bool {
        let same = |own: &String| own == word || own.strip_suffix('s') == Some(word);
        self.words.iter().any(same)
    }

    /// What the name says, among what a column of that type can hold.
    pub(super) fn kind(&self, data: DataType) -> Option<Kind> {
        let entries = ENTRIES.iter().filter(|(kind, ..)| holds(data, *kind));
        let mut kinds = entries
            .filter(|(_, anywhere, whole)| {
                anywhere.iter().any(|word| self.joined.contains(word))
                    || whole.iter().any(|word| self.has(word))
            })
            .map(|(kind, ..)| *kind);
        kinds.next()
    }

    /// `ClienteId`: a number that points to another row.
    pub(super) fn refers(&self) -> bool {
        ["id", "fk", "pk"].iter().any(|word| self.has(word))
    }

    /// `NombreCliente`, but not `NombreCompleto`.
    pub(super) fn is_plain_name(&self) -> bool {
        let whole = ["complet", "full"];
        ["nombre", "nom", "name"].iter().any(|word| self.has(word))
            && !whole.iter().any(|word| self.joined.contains(word))
    }

    /// Only common words: two columns called so have nothing in common.
    pub(super) fn is_common(&self) -> bool {
        self.words
            .iter()
            .all(|word| COMMON.contains(&word.as_str()))
    }
}

/// Whether a column of `data` could hold what its name says.
fn holds(data: DataType, kind: Kind) -> bool {
    match data {
        DataType::Text(_) => true,
        DataType::Integer(_) | DataType::Float => matches!(
            kind,
            Kind::Sensitive
                | Kind::Phone
                | Kind::Identity
                | Kind::Account
                | Kind::Plate
                | Kind::Birth
        ),
        DataType::Decimal { scale, .. } => {
            kind == Kind::Sensitive
                || scale == 0 && matches!(kind, Kind::Phone | Kind::Identity | Kind::Account)
        }
        DataType::Money | DataType::Bit | DataType::Guid => kind == Kind::Sensitive,
        DataType::Date => kind == Kind::Birth,
        _ => false,
    }
}
