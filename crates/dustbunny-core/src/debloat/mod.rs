//! Operating-system debloating catalogs, detection, execution, and restore.
//!
//! [`plan`] owns the shared safety and history flow. The `macos` and `windows`
//! modules only translate validated operations into native system calls.

pub mod catalog;
pub mod catalog_linux;
pub mod catalog_macos;
pub mod catalog_windows;
pub mod detect;
pub mod linux;
pub mod macos;
pub mod plan;
pub mod runner;
pub mod safety;
pub mod store;
pub mod types;
pub mod windows;

pub use catalog::{catalog_for, validate};
pub use plan::{
    ApplyResult, DebloatExecutor, ProbeSnapshot, apply_selection, build_plan, empty_overview,
    overview, overview_with_desired, restore_all, restore_from_history,
};
pub use store::DebloatStore;
pub use types::*;

use std::path::Path;

/// The executor for the host OS. Unsupported hosts get `None`, so the UI can
/// explain the limitation without loading a catalog.
pub fn current_executor(data_root: &Path) -> Option<Box<dyn DebloatExecutor>> {
    #[cfg(target_os = "macos")]
    {
        let _ = data_root;
        return Some(Box::new(macos::MacExecutor::new(runner::system_runner())));
    }
    #[cfg(target_os = "windows")]
    {
        return Some(Box::new(windows::WindowsExecutor::new(
            runner::system_runner(),
            data_root.to_path_buf(),
        )));
    }
    #[cfg(target_os = "linux")]
    {
        let _ = data_root;
        return Some(Box::new(linux::LinuxExecutor::new(runner::system_runner())));
    }
    #[allow(unreachable_code)]
    {
        let _ = data_root;
        None
    }
}

/// Read-only OS information for an unsupported host.
pub fn unsupported_overview() -> DebloatOverview {
    empty_overview(detect::unsupported_info())
}
