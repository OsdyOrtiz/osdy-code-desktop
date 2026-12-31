//! What a database holds, read at once: for completing names, drawing its
//! tables and telling an agent about them.

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Schema {
    /// By schema and name.
    pub objects: Vec<Object>,
    pub links: Vec<Link>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Table,
    View,
    Procedure,
    /// Used in `FROM`.
    TableFunction,
    /// Used as a value.
    ScalarFunction,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Object {
    pub kind: Kind,
    pub schema: String,
    pub name: String,
    /// In order. A procedure's or function's parameters are here too, with
    /// their `@`.
    pub columns: Vec<Column>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    /// As it is declared: `nvarchar(50)`.
    pub kind: String,
    pub nullable: bool,
    /// Part of the primary key.
    pub key: bool,
}

/// A foreign key, with its columns in pairs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub name: String,
    /// Schema and table.
    pub from: (String, String),
    pub to: (String, String),
    pub columns: Vec<(String, String)>,
}
