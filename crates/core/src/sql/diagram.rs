//! A database's tables as the app's `erd` surface, the one the agents draw data
//! models with.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use super::schema::{Kind, Object, Schema};
use super::{ident, qualified};
use crate::genui::diagram::{MAX_ID, MAX_LABEL, truncate};
use crate::genui::erd::{
    Cardinality, Column, End, Erd, MAX_COLUMNS, MAX_RELATIONS, MAX_TABLES, Relation, Table,
};

/// How many tables are drawn without being asked for. The surface takes
/// [`MAX_TABLES`], but past some forty the lines between them can't be
/// followed, and zoomed out to see them all their names can't be read.
pub const READABLE: usize = 40;

/// The tables to draw, by schema and name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    pub tables: Vec<(String, String)>,
}

/// Schema and table.
type Name<'a> = (&'a str, &'a str);

fn name((schema, table): &(String, String)) -> Name<'_> {
    (schema, table)
}

fn tables(schema: &Schema) -> impl Iterator<Item = (Name<'_>, &Object)> {
    let tables = schema.objects.iter().filter(|o| o.kind == Kind::Table);
    tables.map(|o| ((o.schema.as_str(), o.name.as_str()), o))
}

fn choice<'a>(names: impl Iterator<Item = Name<'a>>) -> Choice {
    Choice {
        tables: names.map(|(s, t)| (s.into(), t.into())).collect(),
    }
}

/// Every table, or the [`READABLE`] ones related to the most others.
pub fn default_choice(schema: &Schema) -> Choice {
    let mut related: HashMap<Name, HashSet<Name>> = HashMap::new();
    for link in &schema.links {
        let (from, to) = (name(&link.from), name(&link.to));
        if from != to {
            related.entry(from).or_default().insert(to);
            related.entry(to).or_default().insert(from);
        }
    }
    let mut names: Vec<_> = tables(schema).map(|(name, _)| name).collect();
    names.sort_by_key(|name| Reverse(related.get(name).map_or(0, HashSet::len)));
    names.truncate(READABLE);
    names.sort();
    choice(names.into_iter())
}

/// A table, those it references and those that reference it, in that order: a
/// table everything points at can have more than [`spec`] draws.
pub fn around(schema: &Schema, table: (&str, &str)) -> Choice {
    let links = || schema.links.iter().map(|l| (name(&l.from), name(&l.to)));
    let out = links().filter(|(from, _)| *from == table).map(|(_, to)| to);
    let into = links().filter(|(_, to)| *to == table).map(|(from, _)| from);
    let mut left: HashSet<_> = tables(schema).map(|(name, _)| name).collect();
    let Some(own) = left.take(&table) else {
        return Choice::default();
    };
    let others = out.chain(into).filter(|name| left.remove(name));
    choice(std::iter::once(own).chain(others))
}

/// The diagram of the chosen tables and the foreign keys between them. What
/// isn't a table of the schema is skipped, and past [`MAX_TABLES`] so are the
/// rest: the caller can tell by the count.
///
/// Ids and column names are ones the surface keeps when it reads the diagram
/// from JSON, where it trims them and cuts them at [`MAX_ID`].
pub fn spec(schema: &Schema, choice: &Choice) -> Erd {
    let mut left: HashMap<_, _> = tables(schema).collect();
    let chosen = choice.tables.iter().filter_map(|table| {
        let table = name(table);
        Some((table, left.remove(&table)?))
    });
    let mut erd = Erd::default();
    let mut drawn = HashMap::new();
    for (table, object) in chosen.take(MAX_TABLES) {
        let (card, names) = card(schema, object);
        drawn.insert(table, (erd.tables.len(), object, names));
        erd.tables.push(card);
    }

    let mut relations = Vec::new();
    for link in &schema.links {
        let ends = (drawn.get(&name(&link.from)), drawn.get(&name(&link.to)));
        let (Some((from, object, from_names)), Some((to, _, to_names))) = ends else {
            continue;
        };
        // With its table's whole key in the foreign key, no two rows can point
        // at the same one.
        let is_in = |name: &String| link.columns.iter().any(|(from, _)| from == name);
        let mut keys = object.columns.iter().filter(|c| c.key).peekable();
        let one = keys.peek().is_some() && keys.all(|c| is_in(&c.name));
        let cardinality = if one {
            Cardinality::OneOne
        } else {
            Cardinality::ManyOne
        };
        for (at, (from_column, to_column)) in link.columns.iter().enumerate() {
            let shown = (
                from_names.get(from_column.as_str()),
                to_names.get(to_column.as_str()),
            );
            let (Some(&from_column), Some(&to_column)) = shown else {
                continue;
            };
            let to = &erd.tables[*to];
            let to = End::new(&to.id, &to.columns[to_column].name);
            let table = &mut erd.tables[*from];
            let column = &mut table.columns[from_column];
            column.fk.get_or_insert_with(|| to.clone());
            let own = qualified(&link.from.0, &link.name);
            let relation = Relation {
                id: id(format!("{own}#{}", at + 1)),
                from: End::new(&table.id, &column.name),
                to,
                cardinality,
                // The surface relates single columns: the name tells which
                // lines are one foreign key.
                label: (link.columns.len() > 1).then(|| clean(&link.name, MAX_LABEL)),
            };
            relations.push((at, relation));
        }
    }
    // If they don't all fit, every foreign key has a line before any has two.
    relations.sort_by_key(|(at, _)| *at);
    relations.truncate(MAX_RELATIONS);
    erd.relations = relations.into_iter().map(|(_, r)| r).collect();
    erd
}

/// The table as it is drawn, and where in it each column is.
fn card<'a>(schema: &Schema, object: &'a Object) -> (Table, HashMap<&'a str, usize>) {
    let own = (object.schema.as_str(), object.name.as_str());
    let mut columns: Vec<_> = object.columns.iter().collect();
    let mut missing = 0;
    if columns.len() > MAX_COLUMNS {
        let mut out = HashSet::new();
        let mut into = HashSet::new();
        for link in &schema.links {
            if name(&link.from) == own {
                out.extend(link.columns.iter().map(|(from, _)| from));
            }
            if name(&link.to) == own {
                into.extend(link.columns.iter().map(|(_, to)| to));
            }
        }
        columns.sort_by_key(|c| match &c.name {
            _ if c.key => 0,
            name if out.contains(name) => 1,
            name if into.contains(name) => 2,
            _ => 3,
        });
        missing = columns.len() - (MAX_COLUMNS - 1);
        columns.truncate(MAX_COLUMNS - 1);
    }

    let label = format!("{}.{}", object.schema, object.name);
    let label = clean(&label, MAX_LABEL);
    let mut table = Table::new(id(qualified(&object.schema, &object.name)), label);
    let mut places = HashMap::new();
    for column in columns {
        // With room for the suffix that tells two apart.
        let mut shown = clean(&column.name, MAX_ID - 4);
        if shown.is_empty() {
            shown = ident(" ");
        }
        let kind = (!column.kind.is_empty()).then(|| clean(&column.kind, MAX_LABEL));
        places.insert(column.name.as_str(), table.columns.len());
        table.columns.push(Column {
            pk: column.key,
            nullable: column.nullable,
            ..Column::new(table.fresh_column(&shown), kind)
        });
    }
    if missing > 0 {
        // As a row: the app keeps a table's note but doesn't draw it.
        let rest = format!("… {missing} more columns");
        let rest = Column::new(table.fresh_column(&rest), None);
        table.columns.push(rest);
    }
    (table, places)
}

fn clean(text: &str, max: usize) -> String {
    truncate(text.trim(), max)
}

/// `name`, or if it is longer than the surface keeps, its start and a hash
/// (FNV-1a) of all of it: the same every time, and apart from its likes.
fn id(name: String) -> String {
    if name.chars().count() <= MAX_ID {
        return name;
    }
    let hash = name.bytes().fold(0xcbf2_9ce4_8422_2325, |hash: u64, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    let start: String = name.chars().take(MAX_ID - 17).collect();
    format!("{start}~{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::super::schema::{Column, Kind, Link, Object};
    use super::*;
    use crate::genui::edits::Editable;
    use crate::genui::erd::{End, MAX_COLUMNS, MAX_RELATIONS, MAX_TABLES};

    fn column(name: &str, key: bool) -> Column {
        Column {
            name: name.into(),
            kind: "int".into(),
            nullable: !key,
            key,
        }
    }

    /// Its key, `id`, and the other columns.
    fn table(schema: &str, name: &str, columns: &[&str]) -> Object {
        let mut all = vec![column("id", true)];
        all.extend(columns.iter().map(|name| column(name, false)));
        Object {
            kind: Kind::Table,
            schema: schema.into(),
            name: name.into(),
            columns: all,
        }
    }

    fn own(pair: (&str, &str)) -> (String, String) {
        (pair.0.into(), pair.1.into())
    }

    fn link(name: &str, from: (&str, &str), to: (&str, &str), columns: &[(&str, &str)]) -> Link {
        Link {
            name: name.into(),
            from: own(from),
            to: own(to),
            columns: columns.iter().map(|pair| own(*pair)).collect(),
        }
    }

    /// Between two tables of [`many`].
    fn to(from: &str, to: &str) -> Link {
        link(from, ("dbo", from), ("dbo", to), &[("other", "id")])
    }

    fn choice(tables: &[(&str, &str)]) -> Choice {
        Choice {
            tables: tables.iter().map(|table| own(*table)).collect(),
        }
    }

    /// The diagram, which the surface must read back the same from its JSON.
    fn drawn(schema: &Schema, choice: &Choice) -> Erd {
        let erd = spec(schema, choice);
        assert_eq!(Erd::parse(&erd.to_value()).as_ref(), Ok(&erd));
        erd
    }

    fn relations(erd: &Erd) -> Vec<(String, &'static str, Option<&str>)> {
        let end = |end: &End| format!("{}.{}", end.table, end.column);
        erd.relations
            .iter()
            .map(|r| {
                let ends = format!("{} -> {}", end(&r.from), end(&r.to));
                (ends, r.cardinality.name(), r.label.as_deref())
            })
            .collect()
    }

    /// `count` tables, `t000` on, and a view.
    fn many(count: usize, links: Vec<Link>) -> Schema {
        let mut objects: Vec<_> = (0..count)
            .map(|at| table("dbo", &format!("t{at:03}"), &["other"]))
            .collect();
        objects.push(Object {
            kind: Kind::View,
            ..table("dbo", "v", &[])
        });
        Schema { objects, links }
    }

    fn names(choice: &Choice) -> Vec<&str> {
        choice.tables.iter().map(|(_, name)| &**name).collect()
    }

    #[test]
    fn a_small_database_is_drawn_whole_and_a_big_one_by_its_most_connected() {
        let whole = default_choice(&many(READABLE, vec![]));
        assert_eq!(whole.tables.len(), READABLE);
        assert!(!names(&whole).contains(&"v"));

        let some = default_choice(&many(
            READABLE + 5,
            vec![
                to("t044", "t001"),
                to("t043", "t001"),
                // To itself, it connects nothing.
                to("t042", "t042"),
            ],
        ));
        let some = names(&some);
        assert_eq!(some.len(), READABLE);
        assert_eq!(some[..2], ["t000", "t001"]);
        assert_eq!(some[READABLE - 3..], ["t037", "t043", "t044"]);
        assert_eq!(default_choice(&Schema::default()), Choice::default());
    }

    #[test]
    fn around_a_table_go_those_it_references_and_then_those_that_reference_it() {
        let schema = many(
            6,
            vec![
                to("t000", "t003"),
                to("t001", "t000"),
                to("t002", "t003"),
                to("t003", "t003"),
                to("t003", "t005"),
                to("t003", "t000"),
                to("t003", "gone"),
            ],
        );
        let near = around(&schema, ("dbo", "t003"));
        assert_eq!(names(&near), ["t003", "t005", "t000", "t002"]);
        assert_eq!(around(&schema, ("dbo", "t9")), Choice::default());
    }

    #[test]
    fn tables_with_their_columns_keys_and_relations() {
        let (details, orders) = (("a.b", "Order ]Details"), ("dbo", "Orders"));
        let schema = Schema {
            objects: vec![
                table("a.b", "Order ]Details", &["order", "backup order"]),
                table("dbo", "Orders", &["parent"]),
                table("sales", "Orders", &[]),
            ],
            links: vec![
                link("FK_1", details, orders, &[("order", "id")]),
                link("FK_2", details, orders, &[("backup order", "id")]),
                link("FK_3", orders, orders, &[("parent", "id")]),
                link("FK_4", orders, ("not", "chosen"), &[("id", "id")]),
                // On its whole key: one row for one row.
                link("FK_5", ("sales", "Orders"), orders, &[("id", "id")]),
            ],
        };
        let all = choice(&[
            details,
            orders,
            ("sales", "Orders"),
            orders,
            ("dbo", "missing"),
        ]);
        let erd = drawn(&schema, &all);
        let tables: Vec<_> = erd.tables.iter().map(|t| (&*t.id, &*t.name)).collect();
        assert_eq!(
            tables,
            [
                ("[a.b].[Order ]]Details]", "a.b.Order ]Details"),
                ("[dbo].[Orders]", "dbo.Orders"),
                ("[sales].[Orders]", "sales.Orders"),
            ]
        );
        let line = |ends: &str, cardinality| (ends.to_string(), cardinality, None);
        assert_eq!(
            relations(&erd),
            [
                line("[a.b].[Order ]]Details].order -> [dbo].[Orders].id", "n-1"),
                line(
                    "[a.b].[Order ]]Details].backup order -> [dbo].[Orders].id",
                    "n-1"
                ),
                line("[dbo].[Orders].parent -> [dbo].[Orders].id", "n-1"),
                line("[sales].[Orders].id -> [dbo].[Orders].id", "1-1"),
            ]
        );
        assert_eq!(erd.relations[0].id, "[a.b].[FK_1]#1");
        let id = erd.tables[1].column("id").unwrap();
        assert_eq!((id.pk, id.nullable, &id.fk), (true, false, &None));
        let parent = erd.tables[1].column("parent").unwrap();
        assert_eq!((parent.pk, parent.nullable), (false, true));
        assert_eq!(parent.ty.as_deref(), Some("int"));
        assert_eq!(parent.fk, Some(End::new("[dbo].[Orders]", "id")));
    }

    #[test]
    fn a_composite_key_is_a_relation_per_pair_under_its_name() {
        let mut lines = table("s", "Lines", &[]);
        lines.columns.push(column("part", true));
        let schema = Schema {
            objects: vec![
                lines,
                table("s", "Notes", &["line", "part"]),
                table("s", "Orders", &[]),
            ],
            links: vec![
                // On a part of its table's key: many rows for one.
                link("FK_order", ("s", "Lines"), ("s", "Orders"), &[("id", "id")]),
                link(
                    "FK_line",
                    ("s", "Notes"),
                    ("s", "Lines"),
                    &[("line", "id"), ("part", "part")],
                ),
            ],
        };
        let erd = drawn(&schema, &default_choice(&schema));
        let line = |ends: &str, label| (ends.to_string(), "n-1", label);
        assert_eq!(
            relations(&erd),
            [
                line("[s].[Lines].id -> [s].[Orders].id", None),
                line("[s].[Notes].line -> [s].[Lines].id", Some("FK_line")),
                line("[s].[Notes].part -> [s].[Lines].part", Some("FK_line")),
            ]
        );
    }

    #[test]
    fn a_wide_table_keeps_its_keys_and_says_how_many_columns_are_missing() {
        let extra: Vec<_> = (0..MAX_COLUMNS + 20).map(|at| format!("c{at}")).collect();
        let extra: Vec<_> = extra.iter().map(String::as_str).collect();
        let mut wide = table("s", "wide", &extra);
        wide.columns.rotate_left(1);
        let schema = Schema {
            objects: vec![table("s", "a", &["wide"]), wide],
            links: vec![
                link("FK_1", ("s", "wide"), ("s", "a"), &[("c95", "id")]),
                link("FK_2", ("s", "a"), ("s", "wide"), &[("wide", "c97")]),
            ],
        };
        let erd = drawn(&schema, &default_choice(&schema));
        let shown = &erd.tables[1].columns;
        assert_eq!(shown.len(), MAX_COLUMNS);
        let first: Vec<_> = shown[..5].iter().map(|c| c.name.as_str()).collect();
        assert_eq!(first, ["id", "c95", "c97", "c0", "c1"]);
        assert_eq!(shown[MAX_COLUMNS - 1].name, "… 22 more columns");
        assert_eq!(erd.relations.len(), 2);

        // One that just fits keeps the order it was declared in.
        let mut fits = schema.clone();
        fits.objects[1].columns.drain(..21);
        let erd = drawn(&fits, &choice(&[("s", "wide")]));
        assert_eq!(erd.tables[0].columns.len(), MAX_COLUMNS);
        assert_eq!(erd.tables[0].columns[0].name, "c21");
    }

    #[test]
    fn past_the_surfaces_limits_each_foreign_key_goes_before_any_second_pair() {
        let pairs = [("id", "id"), ("other", "other")];
        let links = (0..MAX_RELATIONS)
            .map(|at| {
                let pairs = if at == 0 { &pairs[..] } else { &pairs[..1] };
                link(&format!("FK_{at}"), ("dbo", "t000"), ("dbo", "t001"), pairs)
            })
            .collect();
        let schema = many(MAX_TABLES + 10, links);
        let tables = schema.objects.iter();
        let all = Choice {
            tables: tables.map(|o| own((&o.schema, &o.name))).collect(),
        };
        let erd = drawn(&schema, &all);
        assert_eq!(erd.tables.len(), MAX_TABLES);
        assert_eq!(erd.relations.len(), MAX_RELATIONS);
        assert!(erd.relations.iter().all(|r| r.from.column == "id"));
    }

    #[test]
    fn long_and_padded_names_stay_apart_and_keep_their_relations() {
        let long = "x".repeat(126);
        let (one, two) = (&*format!("{long}_1"), &*format!("{long}_2"));
        let schema = Schema {
            objects: vec![
                table("dbo", one, &[one, two, " pad", "pad", " "]),
                table("dbo", two, &[]),
            ],
            links: vec![
                link(one, ("dbo", one), ("dbo", two), &[(two, "id")]),
                link(two, ("dbo", one), ("dbo", two), &[("pad", "id")]),
                link("p", ("dbo", one), ("dbo", two), &[(" ", "id")]),
            ],
        };
        let erd = drawn(&schema, &default_choice(&schema));
        assert_ne!(erd.tables[0].id, erd.tables[1].id);
        let columns: Vec<_> = erd.relations.iter().map(|r| &*r.from.column).collect();
        let cut = format!("{}…_2", "x".repeat(59));
        assert_eq!(columns, [cut.as_str(), "pad_2", "[ ]"]);
        // A table has the same id whatever is drawn with it.
        let alone = drawn(&schema, &choice(&[("dbo", two)]));
        assert_eq!(alone.tables[0].id, erd.tables[1].id);
    }
}
