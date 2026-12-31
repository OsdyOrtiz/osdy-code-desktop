//! What `sql::import` finds, in words.

use gentle_core::sql::import::{Blocker, Reason, Why};
use gentle_core::sql::rows::Misfit;

use crate::features::database::design::grouped;
use crate::shared::i18n::t;

/// Why a column gets its type.
pub(super) fn reason(reason: Reason) -> &'static str {
    t(match reason {
        Reason::Empty => "It has no values to tell its type by.",
        Reason::Booleans => "All of its values are true or false.",
        Reason::Integers => "All of its values are whole numbers.",
        Reason::Decimals => "All of its values are numbers, some with decimals.",
        Reason::LongDecimals => "Its numbers have more digits than a decimal should copy.",
        Reason::Dates => "All of its values are dates.",
        Reason::Times => "All of its values are times.",
        Reason::DateTimes => "Its values are dates, some with their time.",
        Reason::Guids => "All of its values are GUIDs.",
        Reason::Text => "Its values are text.",
        Reason::Mixed => "It has values of several kinds, so it is text.",
        Reason::Codes => {
            "They look like codes, not amounts: as numbers they would lose zeros or signs."
        }
        Reason::WhichNumbers => "1.234 can be a thousand or one and a bit: say how it reads.",
        Reason::WhichDates => "03/04/2024 can be in March or in April: say how it reads.",
    })
}

/// Why a value doesn't go in.
pub(super) fn why(why: Why) -> String {
    match why {
        Why::Misfit(Misfit::TooLong(most)) => {
            t("Longer than the {count} its column takes").replace("{count}", &grouped(most as u64))
        }
        why => t(match why {
            Why::Misfit(Misfit::Null) => "Empty, and its column can't be",
            Why::Misfit(Misfit::Format) => "Not written as its column's type",
            Why::Misfit(Misfit::Range) => {
                "Too large or too small for its column, or a date that doesn't exist"
            }
            Why::Misfit(Misfit::Decimals) => "It would lose decimals",
            Why::Misfit(Misfit::Character) => "It has a character that a script can't carry",
            Why::NumberFormat => "Its number format hasn't been chosen",
            Why::DateOrder => "The order of its date hasn't been chosen",
            Why::TimeLost => "A date column would lose its time",
            Why::Misfit(Misfit::TooLong(_)) => unreachable!("said above"),
        })
        .into(),
    }
}

/// What keeps the import from having a script, and the destination's column it
/// is about.
pub(super) fn blocker(blocker: Blocker) -> (&'static str, Option<usize>) {
    let (text, column) = match blocker {
        Blocker::Partial => ("The file wasn't read whole.", None),
        Blocker::NoRows => ("The file has no rows to import.", None),
        Blocker::NoColumns => ("No column of the file goes in.", None),
        Blocker::TableName => ("The table needs a name, of at most 128 characters.", None),
        Blocker::ColumnName(at) => ("It needs a name, of at most 128 characters.", Some(at)),
        Blocker::RepeatedName(at) => ("Another column has this name.", Some(at)),
        Blocker::Type(at) => (
            "Nothing can be written in this type, or its size is out of range.",
            Some(at),
        ),
        Blocker::Required(at) => ("It can't be empty, and nothing fills it.", Some(at)),
        Blocker::Computed(at) => ("The server calculates it: it can't be filled.", Some(at)),
        Blocker::IdName => (
            "The numbering column needs a name that no other column has.",
            None,
        ),
        Blocker::Key => (
            "The primary key needs at least one column, and none of nvarchar(max).",
            None,
        ),
    };
    (t(text), column)
}
