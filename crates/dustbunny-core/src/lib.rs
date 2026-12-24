//! Core engine for DustBunny.
//!
//! The core crate is UI-agnostic. It owns scanning, the mutable scan tree,
//! coverage, snapshot persistence, search indexing, and cleanup safety so the
//! desktop app and the CLI share exactly the same behaviour.

pub mod apps;
pub mod automation;
pub mod blake3_hash;
pub mod catalog;
pub mod cleanup;
pub mod cleanup_env;
pub mod coverage;
pub mod debloat;
pub mod diff;
#[cfg(target_os = "macos")]
pub mod dir_bulk;
pub mod dir_win;
pub mod disk_health;
pub mod domain_cleaners;
pub mod duplicates;
pub mod elevated;
pub mod error;
pub mod export;
pub mod filetypes;
pub mod filter;
pub mod forecast;
pub mod growth;
pub mod index;
pub mod low_disk;
pub mod macos_extensions;
pub mod mount_table;
pub mod paths;
pub mod platform;
pub mod process;
pub mod receipts;
pub mod reclaim;
pub mod remote;
pub mod runtimes;
pub(crate) mod safe_remove;
pub mod scan;
pub mod search;
pub mod settings;
pub mod source;
pub mod startup;
pub mod storage_hidden;
pub mod storage_pool;
pub mod store;
pub mod system_status;
pub mod trash_ops;
pub mod tree;
mod tree_size;
pub mod volumes;
#[cfg(windows)]
pub mod win_registry;

pub use error::{Error, ErrorKind, Result};

use std::path::PathBuf;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

pub const APP_NAME: &str = "DustBunny";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const TREE_FORMAT_VERSION: u32 = 1;
pub const SNAPSHOT_FORMAT_VERSION: u32 = 3;

/// Return the current UTC time formatted as RFC 3339.
pub fn now_rfc3339() -> String {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".to_owned())
}

/// The shared data directory used by both the desktop app and the CLI.
///
/// Overridable with `DUSTBUNNY_DATA_DIR`, which is also what integration tests
/// and portable installs use.
pub fn default_data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("DUSTBUNNY_DATA_DIR") {
        return PathBuf::from(dir);
    }
    let base = directories::BaseDirs::new();
    let root = base
        .as_ref()
        .map(|b| b.data_local_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    #[cfg(target_os = "macos")]
    let name = "DustBunny";
    #[cfg(not(target_os = "macos"))]
    let name = "dustbunny";
    root.join(name)
}

/// Human-readable byte formatting used by CLI and error messages.
/// The GUI uses locale-aware formatting instead.
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1000.0 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    if value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else if value >= 10.0 {
        format!("{value:.1} {}", UNITS[unit])
    } else {
        format!("{value:.2} {}", UNITS[unit])
    }
}

/// Percentage with one decimal place, clamped for display.
pub fn format_percent(fraction: f64) -> String {
    if !fraction.is_finite() {
        return "0%".to_owned();
    }
    format!("{:.1}%", (fraction * 1000.0).round() / 10.0)
}
