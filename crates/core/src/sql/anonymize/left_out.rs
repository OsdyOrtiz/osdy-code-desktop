//! What isn't copied as it was, in words: [`structure`] says it in SQL's.
//!
//! [`structure`]: crate::sql::dump::structure

/// Something that isn't copied, or not as it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Told<'a> {
    /// An English key for the app's `t()`. `{name}` is [`Self::name`].
    pub text: &'static str,
    pub name: &'a str,
}

/// What [`NotCopied::what`] says. `None` for what this app has no words for:
/// then it is told as it came.
///
/// [`NotCopied::what`]: crate::sql::dump::structure::NotCopied::what
pub fn told(what: &str) -> Option<Told<'_>> {
    if let Some(name) = what.strip_prefix("USES ") {
        let text = "It uses {name}, which isn't copied.";
        return Some(Told { text, name });
    }
    if let Some(name) = what.strip_prefix("CREATED AS ") {
        let text = "It was renamed: it is created with its first name, {name}.";
        return Some(Told { text, name });
    }
    let parts = [
        (
            " (FOREIGN KEY)",
            "The foreign key {name}: what it points to isn't copied.",
        ),
        (" (CHECK)", "The check {name}: it can't be read."),
        (" (DEFAULT)", "The default of {name}: it can't be read."),
    ];
    for (end, text) in parts {
        if let Some(name) = what.strip_suffix(end) {
            return Some(Told { text, name });
        }
    }
    if what.ends_with("index)") || what.ends_with(" index") {
        let text = "An index of a special kind: {name}.";
        return Some(Told { text, name: what });
    }
    let text = match what {
        "HISTORY" => "A history table: it repeats the personal data of its table.",
        "MEMORY_OPTIMIZED" => "A memory-optimized table, with its rows.",
        "EXTERNAL" => "An external table.",
        "LEDGER" => "A ledger table, with its rows.",
        "NODE" | "EDGE" => "A graph table, with its rows.",
        "FILETABLE" => "A FileTable, with its files.",
        "COLUMN_SET" => "A table with a column set, with its rows.",
        "CLR TYPE" => "A type of its own made in .NET, and what uses it.",
        "TABLE TYPE" => "A table type, or code that uses one.",
        "ENCRYPTED OR HIDDEN" => "Its definition is encrypted, or this login can't see it.",
        "OTHER DATABASE" => "It uses another database or server, maybe the original.",
        "DYNAMIC SQL" => "It runs text that isn't known until then: it may reach another database.",
        "OPENROWSET" | "OPENQUERY" | "OPENDATASOURCE" | "BULK INSERT" => {
            "It reads files or other servers."
        }
        "SYNONYM" => "A synonym: it may point to another database, maybe the original.",
        "TRIGGER, DISABLED" => "A trigger: it is copied turned off, and stays so.",
        "SYSTEM_VERSIONING" => "Its history: it is copied as an ordinary table.",
        "CDC" => "Its change data capture, with the changes it kept.",
        "CHANGE_TRACKING" => "Its change tracking.",
        "PARTITIONS" => "Its partitions: it is copied whole.",
        "FILEGROUP" => "Its filegroup: it goes to the default one.",
        "INDEX OPTIONS" => "Some options of its indexes.",
        "COMPRESSION" => "Its compression.",
        "SPARSE" => "Its sparse storage.",
        "FILESTREAM" => "Its FILESTREAM storage: it is copied as an ordinary column.",
        "XML SCHEMA COLLECTION" => "Its XML schema: any XML fits in it.",
        "RULE" => "The rule bound to it.",
        "MASKED" => "Its mask: everyone sees what it has.",
        "ENCRYPTED" => "Its encryption: it is created without it, and empty.",
        "NOT FOR REPLICATION" => "That it isn't for replication.",
        "BINARY(8)" => "It may have saved a rowversion, and those are made again.",
        "VIEW INDEX" => "An index of a view.",
        "DISABLED INDEX" => "An index that was disabled.",
        "DATABASE OPTIONS" => {
            "The database's options, but its collation and compatibility level: the server's are used."
        }
        "QUERY STORE" => "Query Store: it may keep real values. It is off in the new one.",
        "STATISTICS" => "Statistics: they keep real values. The server makes them again.",
        "EXTENDED PROPERTIES" => "Descriptions and other extended properties: they are free text.",
        "USERS" => "Users.",
        "ROLES" => "Database roles.",
        "PERMISSIONS" => "Permissions.",
        "SECURITY POLICY" => "Security policies.",
        "SERVICE BROKER" => "Service Broker's queues and services.",
        "ASSEMBLIES" => ".NET assemblies.",
        "SYMMETRIC KEYS" | "ASYMMETRIC KEYS" | "CERTIFICATES" => "Keys and certificates.",
        "FULLTEXT CATALOGS" => "Full-text catalogs.",
        "XML SCHEMA COLLECTIONS" => "XML schema collections.",
        "RULES AND DEFAULTS" => "Rules and defaults of their own.",
        _ => return None,
    };
    Some(Told { text, name: "" })
}
