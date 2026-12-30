//! The Database pane: SQL Server through Microsoft's TDS driver. One thread per
//! connection (`driver`), its values as text (`values`) and the saved
//! connections (`store`), whose passwords only live in the system's
//! credential store.

// Until the pane (T3) uses it.
#![allow(dead_code)]

pub mod driver;
pub mod store;
mod values;
