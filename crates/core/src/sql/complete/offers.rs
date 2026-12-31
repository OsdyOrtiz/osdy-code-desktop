//! What was found, by how well it matches what is typed.

use super::place::{same, written};
use super::{Item, ItemKind};
use crate::fuzzy::fuzzy_score;
use crate::sql::schema::{Kind as ObjectKind, Object};

/// An item before it is written: most of them never are.
pub(super) enum Offer<'a> {
    Item(Item),
    /// With its schema when it isn't `dbo`.
    Object(&'a Object),
    /// After its schema.
    Member(&'a Object),
    Schema(&'a str),
}

impl Offer<'_> {
    fn item(self) -> Item {
        let (object, alone) = match self {
            Self::Item(item) => return item,
            Self::Schema(name) => {
                return Item {
                    label: name.into(),
                    insert: written(name),
                    detail: String::new(),
                    kind: ItemKind::Schema,
                };
            }
            Self::Member(object) => (object, true),
            // A function that gives a value always needs its schema.
            Self::Object(object) => {
                let scalar = object.kind == ObjectKind::ScalarFunction;
                (object, !scalar && same(&object.schema, "dbo"))
            }
        };
        let (label, insert) = match alone {
            true => (object.name.clone(), written(&object.name)),
            false => (
                format!("{}.{}", object.schema, object.name),
                format!("{}.{}", written(&object.schema), written(&object.name)),
            ),
        };
        Item {
            label,
            insert,
            detail: object.schema.clone(),
            kind: match object.kind {
                ObjectKind::Table => ItemKind::Table,
                ObjectKind::View => ItemKind::View,
                ObjectKind::Procedure => ItemKind::Procedure,
                ObjectKind::TableFunction => ItemKind::TableFunction,
                ObjectKind::ScalarFunction => ItemKind::ScalarFunction,
            },
        }
    }
}

pub(super) struct Offers<'a> {
    /// What is typed, in lowercase.
    pub(super) typed: String,
    /// See [`Typed::quoted`].
    pub(super) quoted: bool,
    /// How well each one matches, its group, its score, its turn.
    pub(super) found: Vec<((u8, u8, usize, usize), Offer<'a>)>,
}

impl<'a> Offers<'a> {
    pub(super) fn add(&mut self, group: u8, name: &str, offer: Offer<'a>) {
        if let Some((tier, score)) = rank(&self.typed, name) {
            let turn = self.found.len();
            self.found.push(((tier, group, score, turn), offer));
        }
    }

    pub(super) fn text(
        &mut self,
        group: u8,
        name: &str,
        insert: String,
        detail: &str,
        kind: ItemKind,
    ) {
        let own = matches!(kind, ItemKind::Keyword | ItemKind::Function);
        // The language's words are many and known: letters here and there in
        // one say nothing.
        if own && (self.quoted || rank(&self.typed, name).is_none_or(|(tier, _)| tier > 2)) {
            return;
        }
        let item = Item {
            label: if own { insert.clone() } else { name.to_owned() },
            insert,
            detail: detail.to_owned(),
            kind,
        };
        self.add(group, name, Offer::Item(item));
    }

    /// A word where an alias can go too: only one that is being written, and an
    /// alias is often a letter.
    pub(super) fn follower(&mut self, word: &'static str) {
        let alias = self.typed.chars().count() == 1;
        if !alias && starts_with(word, &self.typed) {
            self.text(6, word, word.into(), "", ItemKind::Keyword);
        }
    }

    pub(super) fn column(&mut self, group: u8, name: &str, insert: String, detail: &str) {
        self.text(group, name, insert, detail, ItemKind::Column);
    }

    pub(super) fn variables(&mut self, variables: Vec<(String, String)>) {
        for (name, kind) in variables {
            self.text(2, &name, name.clone(), &kind, ItemKind::Variable);
        }
    }

    /// A condition, before anything else.
    pub(super) fn first(&mut self, condition: String, link: &str) {
        if rank(&self.typed, &condition).is_some() {
            let item = Item {
                label: condition.clone(),
                insert: condition,
                detail: link.to_owned(),
                kind: ItemKind::Column,
            };
            let turn = self.found.len();
            self.found.push(((0, 0, 0, turn), Offer::Item(item)));
        }
    }

    pub(super) fn best(mut self, limit: usize) -> Vec<Item> {
        self.found.sort_unstable_by_key(|(rank, _)| *rank);
        let best = self.found.into_iter().take(limit);
        best.map(|(_, offer)| offer.item()).collect()
    }
}

/// How well `name` matches what is typed, lower first: 0 the same, 1 it starts
/// with it, 2 one of its words does, 3 its letters are there. Then a score
/// inside each.
fn rank(typed: &str, name: &str) -> Option<(u8, usize)> {
    if typed.is_empty() {
        return Some((1, 0));
    }
    if starts_with(name, typed) {
        return Some((u8::from(name.len() != typed.len()), 0));
    }
    let score = fuzzy_score(typed, name)?;
    let mut before = ' ';
    for (at, c) in name.char_indices() {
        let word = !before.is_alphanumeric() || before.is_lowercase() && c.is_uppercase();
        if word && c.is_alphanumeric() && starts_with(&name[at..], typed) {
            return Some((2, at));
        }
        before = c;
    }
    Some((3, score))
}

/// Without telling cases apart; `start` is already in lowercase.
fn starts_with(text: &str, start: &str) -> bool {
    let mut text = text.chars().flat_map(char::to_lowercase);
    start.chars().all(|c| text.next() == Some(c))
}
