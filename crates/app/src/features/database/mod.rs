//! The Database pane: SQL Server through Microsoft's TDS driver. One thread per
//! connection (`driver`), its values as text (`values`) and the saved
//! connections (`store`), whose passwords only live in the system's
//! credential store. The pane is `view` (its state and the driver's events),
//! `connections` (the saved list and the connect form), `script` (the editor,
//! its file and running it) and `results` (the grid and the messages).

mod connections;
mod driver;
mod explorer;
mod forms;
mod results;
mod script;
mod store;
#[cfg(test)]
pub(crate) mod tests;
mod values;
mod view;

pub use view::{DatabaseEvent, DatabaseView, bind_keys};
