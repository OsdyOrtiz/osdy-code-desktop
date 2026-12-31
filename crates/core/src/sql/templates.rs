//! Starting scripts for a new object, as the ones "New…" opens in Management
//! Studio. `<name>` and the like aren't T-SQL: a script with one left to fill
//! in fails as a whole batch.

use super::catalog::{Folder, Kind, Node};
use super::ident;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Template {
    Table,
    View,
    Procedure,
    ScalarFunction,
    TableFunction,
    Trigger,
    Index,
    Schema,
    Synonym,
    Sequence,
}

/// What can be created in a folder of the explorer.
pub fn for_folder(folder: &Node) -> &'static [Template] {
    let Kind::Folder(kind) = folder.kind() else {
        return &[];
    };
    let of_table = folder.parent.as_ref();
    let of_table = of_table.is_some_and(|parent| parent.kind() == Kind::Table);
    match kind {
        Folder::Tables => &[Template::Table],
        Folder::Views => &[Template::View],
        Folder::Procedures => &[Template::Procedure],
        Folder::Functions => &[Template::ScalarFunction, Template::TableFunction],
        // A view's need another kind of trigger, and a view made for indexes.
        Folder::Triggers if of_table => &[Template::Trigger],
        Folder::Indexes if of_table => &[Template::Index],
        Folder::Schemas => &[Template::Schema],
        Folder::Synonyms => &[Template::Synonym],
        Folder::Sequences => &[Template::Sequence],
        _ => &[],
    }
}

impl Template {
    /// For the folder it was offered in.
    pub fn text(&self, folder: &Node) -> String {
        let parent = folder.parent.as_deref();
        let table = parent.map_or("<schema>.<table>".into(), Node::qualified);
        let schema = parent.map_or("<schema>".into(), |parent| ident(&parent.schema));
        folder.in_database(&match self {
            Self::Table => "\
CREATE TABLE dbo.<name> (
    id int IDENTITY(1,1) NOT NULL,
    <column> nvarchar(50) NULL,
    CONSTRAINT <key name> PRIMARY KEY CLUSTERED (id)
)
"
            .into(),
            Self::View => "\
CREATE VIEW dbo.<name>
AS
SELECT <columns>
FROM <schema>.<table>
"
            .into(),
            Self::Procedure => "\
CREATE PROCEDURE dbo.<name>
    @id int
AS
BEGIN
    SET NOCOUNT ON;

    SELECT <columns>
    FROM <schema>.<table>
    WHERE <column> = @id;
END
"
            .into(),
            Self::ScalarFunction => "\
CREATE FUNCTION dbo.<name> (@value int)
RETURNS int
AS
BEGIN
    RETURN <expression>;
END
"
            .into(),
            Self::TableFunction => "\
CREATE FUNCTION dbo.<name> (@id int)
RETURNS TABLE
AS
RETURN (
    SELECT <columns>
    FROM <schema>.<table>
    WHERE <column> = @id
)
"
            .into(),
            // A trigger is always in its table's schema.
            Self::Trigger => format!(
                "\
CREATE TRIGGER {schema}.<name>
ON {table}
AFTER INSERT, UPDATE, DELETE
AS
BEGIN
    SET NOCOUNT ON;

    -- It runs once per statement: inserted and deleted have all its rows.
    <statements>
END
"
            ),
            Self::Index => {
                format!("CREATE NONCLUSTERED INDEX <name>\nON {table} (<column>)\n")
            }
            Self::Schema => "CREATE SCHEMA <name> AUTHORIZATION dbo\n".into(),
            Self::Synonym => "CREATE SYNONYM dbo.<name>\nFOR <schema>.<object>\n".into(),
            Self::Sequence => "\
CREATE SEQUENCE dbo.<name>
    AS bigint
    START WITH 1
    INCREMENT BY 1
"
            .into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::catalog::{Children, root};
    use super::super::results::ResultSet;
    use super::*;

    fn parse(folder: &Node, row: &[&str]) -> Node {
        let mut set = ResultSet::default();
        set.push(row.iter().map(|value| Some(value.to_string())).collect());
        folder.parse(&set).pop().unwrap()
    }

    fn folder(node: &Node, wanted: Folder) -> Option<Node> {
        let Children::Nodes(children) = node.children() else {
            return None;
        };
        children.into_iter().find_map(|child| {
            if child.kind() == Kind::Folder(wanted) {
                Some(child)
            } else {
                folder(&child, wanted)
            }
        })
    }

    #[test]
    fn each_folder_starts_its_own_objects_in_its_database() {
        let database = parse(&root()[0], &["", "d]b", "ONLINE", "1"]);
        let table = parse(&folder(&database, Folder::Tables).unwrap(), &["s'x", "o]y"]);
        let view = parse(&folder(&database, Folder::Views).unwrap(), &["dbo", "v"]);
        type Offered = &'static [(Template, &'static str)];
        let cases: &[(&Node, Folder, Offered)] = &[
            (
                &database,
                Folder::Tables,
                &[(
                    Template::Table,
                    "\
CREATE TABLE dbo.<name> (
    id int IDENTITY(1,1) NOT NULL,
    <column> nvarchar(50) NULL,
    CONSTRAINT <key name> PRIMARY KEY CLUSTERED (id)
)
",
                )],
            ),
            (
                &database,
                Folder::Views,
                &[(
                    Template::View,
                    "\
CREATE VIEW dbo.<name>
AS
SELECT <columns>
FROM <schema>.<table>
",
                )],
            ),
            (
                &database,
                Folder::Procedures,
                &[(
                    Template::Procedure,
                    "\
CREATE PROCEDURE dbo.<name>
    @id int
AS
BEGIN
    SET NOCOUNT ON;

    SELECT <columns>
    FROM <schema>.<table>
    WHERE <column> = @id;
END
",
                )],
            ),
            (
                &database,
                Folder::Functions,
                &[
                    (
                        Template::ScalarFunction,
                        "\
CREATE FUNCTION dbo.<name> (@value int)
RETURNS int
AS
BEGIN
    RETURN <expression>;
END
",
                    ),
                    (
                        Template::TableFunction,
                        "\
CREATE FUNCTION dbo.<name> (@id int)
RETURNS TABLE
AS
RETURN (
    SELECT <columns>
    FROM <schema>.<table>
    WHERE <column> = @id
)
",
                    ),
                ],
            ),
            (
                &table,
                Folder::Triggers,
                &[(
                    Template::Trigger,
                    "\
CREATE TRIGGER [s'x].<name>
ON [s'x].[o]]y]
AFTER INSERT, UPDATE, DELETE
AS
BEGIN
    SET NOCOUNT ON;

    -- It runs once per statement: inserted and deleted have all its rows.
    <statements>
END
",
                )],
            ),
            (
                &table,
                Folder::Indexes,
                &[(
                    Template::Index,
                    "\
CREATE NONCLUSTERED INDEX <name>
ON [s'x].[o]]y] (<column>)
",
                )],
            ),
            (
                &database,
                Folder::Schemas,
                &[(Template::Schema, "CREATE SCHEMA <name> AUTHORIZATION dbo\n")],
            ),
            (
                &database,
                Folder::Synonyms,
                &[(
                    Template::Synonym,
                    "CREATE SYNONYM dbo.<name>\nFOR <schema>.<object>\n",
                )],
            ),
            (
                &database,
                Folder::Sequences,
                &[(
                    Template::Sequence,
                    "\
CREATE SEQUENCE dbo.<name>
    AS bigint
    START WITH 1
    INCREMENT BY 1
",
                )],
            ),
            (&database, Folder::Users, &[]),
            (&table, Folder::Columns, &[]),
            // An AFTER trigger isn't for a view, nor is just any index.
            (&view, Folder::Triggers, &[]),
            (&view, Folder::Indexes, &[]),
        ];
        for (parent, kind, expected) in cases {
            let folder = folder(parent, *kind).unwrap();
            let offered: Vec<_> = expected.iter().map(|(template, _)| *template).collect();
            assert_eq!(for_folder(&folder), offered, "{kind:?}");
            for (template, text) in *expected {
                assert_eq!(template.text(&folder), format!("USE [d]]b]\nGO\n{text}"));
            }
        }
        assert_eq!(for_folder(&table), []);
        assert_eq!(for_folder(&root()[0]), []);
    }
}
