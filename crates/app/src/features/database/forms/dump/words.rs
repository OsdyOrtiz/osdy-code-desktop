//! What a script doesn't have, in words. The script's own comments say it in
//! English.

use gentle_core::sql::dump::{LeftOut, LeftOutWhy, NoData};

use crate::shared::i18n::t;

pub(super) fn left_out(left: &LeftOut) -> String {
    let text = match &left.why {
        LeftOutWhy::OnlyData => t("{name}: only the data was asked for").into(),
        LeftOutWhy::Kind(_) => t("{name}: this kind of object isn't scripted").into(),
        LeftOutWhy::Hidden => {
            t("{name}: encrypted, or this login may not see its definition").into()
        }
        LeftOutWhy::OtherName(other) => {
            t("{name}: its definition creates {other}, as after sp_rename")
                .replace("{other}", other)
        }
        LeftOutWhy::Part(part) => t("{name}, without {part}").replace("{part}", part),
        LeftOutWhy::NoData(why) => no_data(why),
        LeftOutWhy::Masked(columns) => format!("{{name}}: {}", columns.join(", ")),
    };
    // Last: a name can have what looks like one of the others.
    text.replacen("{name}", &left.name, 1)
}

fn no_data(why: &NoData) -> String {
    match why {
        NoData::HiddenColumn => {
            t("The data of {name}: this login can't see one of its columns").into()
        }
        NoData::Nothing => {
            t("The data of {name}: this login can't see it, or none of its columns takes a value")
                .into()
        }
        NoData::Masked(columns) => t(
            "The data of {name}: this login only reads the mask of {columns}, not the real values",
        )
        .replace("{columns}", &columns.join(", ")),
        NoData::Filtered => {
            t("The data of {name}: a security policy may hide some of its rows").into()
        }
        NoData::MaybeFiltered => {
            t("The data of {name}: without VIEW DEFINITION in the database, it isn't known whether a security policy hides rows").into()
        }
        NoData::Type {
            column,
            kind: Some(kind),
        } => t("The data of {name}: {column} is {type}, which can't be written whole")
            .replace("{type}", kind)
            .replace("{column}", column),
        NoData::Type { column, kind: None } => {
            t("The data of {name}: {column} has a type of its own, which can't be written whole")
                .replace("{column}", column)
        }
    }
}
