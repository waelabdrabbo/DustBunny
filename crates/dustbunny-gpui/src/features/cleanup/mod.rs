//! Choosing what to remove, removing it, and what that changed.

mod automation;
mod domains;
mod duplicates;
mod history;
pub mod page;
pub mod panel;
pub mod removal;
mod trash;

pub use domains::labelled_check;
pub use panel::item_count;
pub use removal::{failures, safety_name, show_result};
