//! What can follow the cursor in a script: the tables, columns, procedures and
//! variables that fit where it is, and the language's own words.
//!
//! Only the batch the cursor is in is read, and only the tables its statement
//! names are looked into, so a large script or database costs little.

mod offers;
mod place;
#[cfg(test)]
mod tests;
pub(super) mod words;

use super::batches::split;
use super::schema::Schema;
use super::tokens::{reserved, tokens};
use offers::Offers;
pub(super) use place::written;
use place::{Place, Typed};
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    /// A word of the language, or a few that go together.
    Keyword,
    /// One of the server's own.
    Function,
    Schema,
    /// Also a query named in a `WITH`, and a trigger's `inserted`.
    Table,
    View,
    Procedure,
    TableFunction,
    ScalarFunction,
    /// Also the condition a foreign key gives to a `JOIN`.
    Column,
    /// Also a procedure's parameter.
    Variable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub label: String,
    /// What goes in the script, with brackets when the name needs them.
    pub insert: String,
    /// A column's or a variable's type, a function's arguments, a table's
    /// schema, a condition's foreign key.
    pub detail: String,
    pub kind: ItemKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completions {
    /// What an item's `insert` replaces: the word at the cursor, whole and
    /// with its brackets, or nothing.
    pub range: Range<usize>,
    /// Best first.
    pub items: Vec<Item>,
}

/// The best `limit` completions at `cursor`, a byte offset. None where nothing
/// can be told: in a text, a comment or a number, after an unknown alias, or
/// at an offset that isn't one of the script's.
pub fn complete(script: &str, cursor: usize, schema: &Schema, limit: usize) -> Completions {
    let mut cursor = cursor.min(script.len() + 1);
    let mut found = Completions {
        range: 0..0,
        items: Vec::new(),
    };
    if !script.is_char_boundary(cursor) {
        while !script.is_char_boundary(cursor) {
            cursor -= 1;
        }
        found.range = cursor..cursor;
        return found;
    }
    found.range = cursor..cursor;
    let Some(typed) = Typed::at(script, cursor) else {
        return found;
    };
    let before = tokens(&script[typed.batch..typed.range.start]);
    let after = &script[typed.range.end..];
    let after = split(after).into_iter().next().filter(|b| b.line == 0);
    let after = after.map(|batch| batch.sql).unwrap_or_default();
    let place = Place::new(before, &after, schema, typed.starts_line);
    let mut offers = Offers {
        typed: typed.text.to_lowercase(),
        quoted: typed.quoted,
        found: Vec::new(),
    };
    place.offer(&mut offers);
    found.range = typed.range;
    found.items = offers.best(limit);
    found
}

/// Whether `typed`, the word that `found` is about, needs nothing more: it
/// names the first item, is one of the language's words, or nothing fits it.
/// The key that accepts an item is then the person's own.
pub fn is_whole(typed: &str, found: &Completions) -> bool {
    let Some(first) = found.items.first() else {
        return true;
    };
    let name = typed.trim_matches(['[', ']', '"']);
    // A name's label can have its schema before it.
    let label = first.label.rsplit('.').next().unwrap_or_default();
    let names = [&first.label, &first.insert, label];
    reserved(typed) || !name.is_empty() && names.iter().any(|own| place::same(own, name))
}
