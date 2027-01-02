//! SQL Server, pure side: cutting a script into its `GO` batches, what in it
//! deserves a question before it runs, the T-SQL the Database screen's forms
//! write, the object explorer's queries and tree, saved connections and the
//! results' text forms. The app connects and runs.

pub mod activity;
pub mod agent;
pub mod anonymize;
pub mod batches;
pub mod catalog;
pub mod chart;
pub mod colors;
pub mod complete;
pub mod connection;
pub mod design;
pub mod diagram;
pub mod dump;
pub mod edit;
pub mod format;
pub mod functions;
pub mod guard;
pub mod highlight;
pub mod import;
pub mod library;
pub mod plan;
pub mod properties;
pub mod results;
pub mod rows;
pub mod schema;
pub mod scripts;
pub mod search;
pub mod table_script;
pub mod templates;
mod tokens;
pub mod xlsx;

/// `name` as a delimited identifier: `[name]`, with `]` doubled.
pub fn ident(name: &str) -> String {
    format!("[{}]", name.replace(']', "]]"))
}

/// `value` as a Unicode literal: `N'value'`, with `'` doubled.
pub fn literal(value: &str) -> String {
    format!("N'{}'", value.replace('\'', "''"))
}

/// `[schema].[name]`.
pub fn qualified(schema: &str, name: &str) -> String {
    format!("{}.{}", ident(schema), ident(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_or_a_value_cannot_close_its_own_quotes() {
        assert_eq!(ident("a]; DROP DATABASE x--"), "[a]]; DROP DATABASE x--]");
        assert_eq!(literal("it's'"), "N'it''s'''");
        assert_eq!(qualified("dbo", "Order Details"), "[dbo].[Order Details]");
    }
}
