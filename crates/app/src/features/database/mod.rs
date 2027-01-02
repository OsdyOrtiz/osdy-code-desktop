//! The Database screen: SQL Server through Microsoft's TDS driver, one for the
//! window and outside every workspace. One thread per connection (`driver`),
//! its values as text (`values`) and the saved connections (`store`), whose
//! passwords only live in the system's credential store. What a connection is
//! marked as looks the same everywhere (`environment`).
//!
//! `screen` holds a `view` per server, switched in `servers`. A server has its
//! saved list and form (`connections`, with a `memory_project` for the
//! assistant), with an opening over it (`intro`), its objects (`explorer`), its `forms`
//! and its queries (`query`): each with a connection of its own, its `script`
//! with what edits it (`editing`) and completes it (`completion`, from the
//! `names` its database holds), the `functions` it can call, its `results`, also as a
//! `chart`, the `filter` over them, what
//! shares them (`export`), the `status` bar under them, the execution
//! `plan` beside them, the changes to its rows (`edits`) and its current
//! database (`databases`). `tabs` draws the queries' tabs and toolbar, `diagram`
//! a database's tables and `design` one table's columns, each in one of those
//! tabs, as `properties`, a database's page, `activity`, who is connected to the
//! server and who blocks whom, and `anonymize`, a copy of a database without its
//! personal data. `library` keeps the scripts
//! that ran and the favorites. `search`
//! looks in a database's names and code. Over all of it goes `agent`, the assistant.

mod activity;
mod agent;
mod anonymize;
mod chart;
mod completion;
mod connections;
mod databases;
mod design;
mod diagram;
mod driver;
mod editing;
mod edits;
mod environment;
mod explorer;
mod export;
mod filter;
mod forms;
mod functions;
mod intro;
mod library;
mod memory_project;
mod names;
mod plan;
mod properties;
mod query;
mod results;
mod screen;
mod script;
mod search;
mod servers;
mod status;
mod store;
mod tabs;
#[cfg(test)]
pub(crate) mod tests;
mod values;
mod view;

pub use agent::AgentEvent;
pub(in crate::features) use anonymize::ask_to_quit;
pub use screen::{DatabaseEvent, DatabaseScreen};
pub use view::{Work, bind_keys};
