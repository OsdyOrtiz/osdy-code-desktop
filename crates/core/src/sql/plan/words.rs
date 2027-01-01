//! What each operator is called in plain words: English keys for the app's `t()`.

/// What an operator does, for its icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The statement itself, where the rows arrive.
    Result,
    Scan,
    Seek,
    Lookup,
    Join,
    Aggregate,
    Sort,
    Insert,
    /// An update, a delete or both.
    Change,
    Other,
}

pub(super) type Words = (Kind, &'static str, &'static str);

const DROPS: &str = "Reads it whole, row by row, and drops the rows that don't match.";
/// A scan that filters nothing.
pub(super) const ALL_ROWS: &str = "Reads it whole. All of its rows are needed here.";
pub(super) const RESULT: Words = (Kind::Result, "Result", "Hands the rows to the query.");
pub(super) const CHANGED: Words = (Kind::Result, "Result", "Says how many rows changed.");

const HASH: &str =
    "Builds a table in memory with one side and looks up in it each row of the other.";
const LOOPS: &str = "For each row of one side, looks for its matches on the other.";
const MERGE: &str = "Goes through both sides at once: they come in the same order.";
const EXISTS: &str = "Lets each row through when the other side has at least one match.";
const MISSING: &str = "Lets each row through when the other side has no match.";

/// Physical and logical operator; an empty logical one is any other.
#[rustfmt::skip]
const OPERATORS: &[(&str, &str, Words)] = &[
    ("Clustered Index Scan", "", (Kind::Scan, "Scan the clustered index", DROPS)),
    ("Index Scan", "", (Kind::Scan, "Scan the index", DROPS)),
    ("Columnstore Index Scan", "", (Kind::Scan, "Scan the columnstore index", DROPS)),
    ("Table Scan", "", (Kind::Scan, "Scan the table", DROPS)),
    ("Clustered Index Seek", "", (Kind::Seek, "Seek in the clustered index", "Goes straight to the rows it needs, without reading the others.")),
    ("Index Seek", "", (Kind::Seek, "Seek in the index", "Goes straight to the rows it needs, without reading the others.")),
    ("Key Lookup", "", (Kind::Lookup, "Look up the rest of the row", "The index lacks some column: fetches it from the table, row by row.")),
    ("RID Lookup", "", (Kind::Lookup, "Look up the rest of the row", "The index lacks some column: fetches it from the table, row by row.")),
    ("Hash Match", "Aggregate", (Kind::Aggregate, "Group with a hash table", "Gathers each group's rows in memory and works out its totals.")),
    ("Hash Match", "Partial Aggregate", (Kind::Aggregate, "Group a part with a hash table", "Each thread gathers its own rows; another step joins the totals.")),
    ("Hash Match", "Left Semi Join", (Kind::Join, "Check that it exists", EXISTS)),
    ("Hash Match", "Right Semi Join", (Kind::Join, "Check that it exists", EXISTS)),
    ("Hash Match", "Left Anti Semi Join", (Kind::Join, "Check that it doesn't exist", MISSING)),
    ("Hash Match", "Right Anti Semi Join", (Kind::Join, "Check that it doesn't exist", MISSING)),
    ("Hash Match", "Flow Distinct", (Kind::Aggregate, "Remove duplicates", "Keeps in memory the rows already seen and drops the repeated ones.")),
    ("Hash Match", "Union", (Kind::Aggregate, "Remove duplicates", "Keeps in memory the rows already seen and drops the repeated ones.")),
    ("Hash Match", "", (Kind::Join, "Join with a hash table", HASH)),
    ("Nested Loops", "Left Semi Join", (Kind::Join, "Check that it exists", EXISTS)),
    ("Nested Loops", "Left Anti Semi Join", (Kind::Join, "Check that it doesn't exist", MISSING)),
    ("Nested Loops", "", (Kind::Join, "Join row by row", LOOPS)),
    ("Merge Join", "Left Semi Join", (Kind::Join, "Check that it exists", EXISTS)),
    ("Merge Join", "Right Semi Join", (Kind::Join, "Check that it exists", EXISTS)),
    ("Merge Join", "Left Anti Semi Join", (Kind::Join, "Check that it doesn't exist", MISSING)),
    ("Merge Join", "Right Anti Semi Join", (Kind::Join, "Check that it doesn't exist", MISSING)),
    ("Merge Join", "", (Kind::Join, "Join two sorted sides", MERGE)),
    ("Adaptive Join", "", (Kind::Join, "Join, choosing how as it runs", "Picks a hash table or row by row once it sees how many rows come.")),
    ("Stream Aggregate", "", (Kind::Aggregate, "Group rows already sorted", "Works out each group's totals as its rows go by.")),
    ("Window Aggregate", "", (Kind::Aggregate, "Work out a window function", "Works out totals or positions over each group without joining its rows.")),
    ("Sort", "TopN Sort", (Kind::Sort, "Sort and keep the first ones", "Sorts the rows and keeps only the first ones.")),
    ("Sort", "Distinct Sort", (Kind::Sort, "Sort and remove duplicates", "Sorts the rows and keeps one of each.")),
    ("Sort", "", (Kind::Sort, "Sort the rows", "Waits for every row and sorts them in memory.")),
    ("Top", "", (Kind::Other, "Keep the first ones", "Stops once it has the rows that were asked for.")),
    ("Filter", "", (Kind::Other, "Filter the rows", "Drops the rows that don't match.")),
    ("Compute Scalar", "", (Kind::Other, "Work out a value", "Adds to each row a value worked out from its columns.")),
    ("Concatenation", "", (Kind::Other, "Put the rows together", "Hands over the rows of each side, one after the other.")),
    ("Constant Scan", "", (Kind::Other, "Values of the script itself", "Makes rows without reading any table.")),
    ("Segment", "", (Kind::Other, "Split into groups", "Marks where each group of rows begins.")),
    ("Sequence Project", "", (Kind::Other, "Number the rows", "Gives each row its number or position.")),
    ("Parallelism", "Gather Streams", (Kind::Other, "Gather the threads", "Puts together the rows of several threads.")),
    ("Parallelism", "Distribute Streams", (Kind::Other, "Hand out to the threads", "Hands out the rows among several threads.")),
    ("Parallelism", "", (Kind::Other, "Hand out again among the threads", "Moves each row to the thread that has to work on it.")),
    ("Bitmap", "", (Kind::Other, "Filter in advance", "Notes which values have a match, to drop the others sooner.")),
    ("Table Spool", "", (Kind::Other, "Keep a copy for later", "Keeps the rows in tempdb to use them again.")),
    ("Index Spool", "", (Kind::Other, "Build a temporary index", "Keeps the rows in tempdb with an index, only for this query.")),
    ("Row Count Spool", "", (Kind::Other, "Keep how many there are", "Remembers how many rows there were, not the rows.")),
    ("Table-valued function", "", (Kind::Other, "Read a function", "Takes the rows a function returns.")),
    ("Remote Query", "", (Kind::Other, "Ask another server", "Runs a part of the query on a linked server.")),
    ("Clustered Index Insert", "", (Kind::Insert, "Insert into the clustered index", "Writes each new row.")),
    ("Index Insert", "", (Kind::Insert, "Insert into the index", "Writes each new row in the index.")),
    ("Table Insert", "", (Kind::Insert, "Insert into the table", "Writes each new row.")),
    ("Clustered Index Update", "", (Kind::Change, "Update the clustered index", "Writes the new values in each row.")),
    ("Index Update", "", (Kind::Change, "Update the index", "Writes the new values in the index.")),
    ("Table Update", "", (Kind::Change, "Update the table", "Writes the new values in each row.")),
    ("Clustered Index Delete", "", (Kind::Change, "Delete from the clustered index", "Deletes each row.")),
    ("Index Delete", "", (Kind::Change, "Delete from the index", "Deletes each row from the index.")),
    ("Table Delete", "", (Kind::Change, "Delete from the table", "Deletes each row.")),
    ("Clustered Index Merge", "", (Kind::Change, "Merge into the clustered index", "Inserts, updates or deletes each row as it matches.")),
    ("Table Merge", "", (Kind::Change, "Merge into the table", "Inserts, updates or deletes each row as it matches.")),
];

pub(super) fn words(physical: &str, logical: &str) -> Option<Words> {
    let known =
        |(p, l, _): &&(&str, &str, Words)| *p == physical && (l.is_empty() || *l == logical);
    OPERATORS.iter().find(known).map(|(.., words)| *words)
}

/// Every name and explanation an operator can have: what needs a translation.
pub fn phrases() -> impl Iterator<Item = &'static str> {
    let words = OPERATORS.iter().map(|(.., words)| *words);
    let words = words.chain([RESULT, CHANGED]);
    words
        .flat_map(|(_, name, about)| [name, about])
        .chain([ALL_ROWS])
}
