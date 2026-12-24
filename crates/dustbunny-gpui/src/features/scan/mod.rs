//! Scanning a place and exploring what it holds.

mod actions;
mod carry;
mod coverage;
pub mod explorer;
pub mod filter;
pub mod groups;
mod inspector;
mod lists;
mod page;
pub mod progress;
mod reclaim;
mod results;
pub mod selection;
pub mod settings;

pub use actions::{evicted, preview_paths};
pub use explorer::{is_read_only, kept};
pub use page::ScanPage;
pub use progress::scan_share;
