//! Command-line interface for DustBunny.

use clap::{Parser, Subcommand};

use std::ffi::OsString;

pub mod commands;

/// Restore the default SIGPIPE behaviour so `dustbunny ... | head` exits
/// quietly instead of panicking on a broken stdout.
#[cfg(unix)]
pub fn reset_sigpipe() {
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
}

#[cfg(not(unix))]
pub fn reset_sigpipe() {}

#[derive(Debug, Parser)]
#[command(
    name = "dustbunny",
    version,
    about = "Explore storage, search files, manage apps, and optimize your system.",
    long_about = "DustBunny is a cross-platform toolkit to explore storage, search files, compare scans, manage apps and runtimes, optimize the system, and clean up.\n\nRun without a subcommand to open the desktop app."
)]
pub struct Cli {
    /// Use a different data directory.
    #[arg(long, global = true, value_name = "DIR")]
    pub data_dir: Option<std::path::PathBuf>,
    /// Disable colored output.
    #[arg(long, global = true)]
    pub no_color: bool,
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Open the desktop app, optionally at a path or scan ID.
    Open {
        #[arg(value_name = "PATH_OR_SCAN")]
        target: Option<String>,
    },
    /// List installed applications and inspect their associated paths.
    Apps(commands::apps::AppsArgs),
    /// List and clean developer and local-AI runtimes.
    Runtimes(commands::runtimes::RuntimesArgs),
    /// Inspect, apply, export, or restore OS debloat tweaks.
    Debloat(commands::debloat::DebloatArgs),
    /// Scan a directory or volume without opening the GUI.
    Scan(commands::scan::ScanArgs),
    /// List local filesystem snapshots.
    Snapshots(commands::snapshots::SnapshotsArgs),
    /// List saved scans.
    History(commands::history::HistoryArgs),
    /// Show coverage for a saved scan.
    Coverage(commands::coverage::CoverageArgs),
    /// Compare two saved scans.
    Diff(commands::diff::DiffArgs),
    /// Export a saved scan to CSV, JSON, or Markdown.
    Export(commands::export::ExportArgs),
    /// Search a saved scan.
    Search(commands::search::SearchArgs),
    /// Remove scans or selected files with safety checks.
    Clean(commands::clean::CleanArgs),
    /// Manage the whole-disk index.
    Index(commands::index::IndexArgs),
    /// Show application and data-directory information.
    Info(commands::info::InfoArgs),
    /// Generate shell completions.
    Completions {
        #[arg(value_enum)]
        shell: clap_complete::Shell,
    },
}

/// How the desktop entry point decides whether it is being invoked as a CLI or a
/// desktop application. Unknown first arguments are left to the GUI so macOS
/// Finder arguments (for example `-psn_...`) do not become usage errors.
pub fn should_run_cli(args: &[OsString]) -> bool {
    let Some(first) = args.first() else {
        return false;
    };
    let Some(first) = first.to_str() else {
        return false;
    };
    matches!(
        first,
        "open"
            | "apps"
            | "runtimes"
            | "debloat"
            | "scan"
            | "snapshots"
            | "history"
            | "coverage"
            | "diff"
            | "export"
            | "search"
            | "clean"
            | "index"
            | "info"
            | "completions"
            | "help"
            | "--help"
            | "-h"
            | "--version"
            | "-V"
    )
}

/// Run the CLI and return a process exit code.
pub fn run_from_args(args: &[OsString]) -> i32 {
    let cli = Cli::parse_from(std::iter::once("dustbunny".into()).chain(args.iter().cloned()));
    match run(cli) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("dustbunny: {err}");
            exit_code_for_error(&err)
        }
    }
}

fn run(cli: Cli) -> dustbunny_core::Result<i32> {
    let Some(command) = cli.command else {
        return Err(dustbunny_core::Error::Internal(
            "the desktop application should be launched instead".into(),
        ));
    };
    let store = dustbunny_core::store::SnapshotStore::open(cli.data_dir)?;
    match command {
        Command::Open { target } => commands::open::run(&store, target),
        Command::Apps(args) => commands::apps::run(args),
        Command::Runtimes(args) => commands::runtimes::run(&store, args),
        Command::Debloat(args) => commands::debloat::run(&store, args),
        Command::Scan(args) => commands::scan::run(&store, args, cli.no_color),
        Command::Snapshots(args) => commands::snapshots::run(args),
        Command::History(args) => commands::history::run(&store, args),
        Command::Coverage(args) => commands::coverage::run(&store, args),
        Command::Diff(args) => commands::diff::run(&store, args),
        Command::Export(args) => commands::export::run(&store, args),
        Command::Search(args) => commands::search::run(&store, args),
        Command::Clean(args) => commands::clean::run(&store, args),
        Command::Index(args) => commands::index::run(&store, args),
        Command::Info(args) => commands::info::run(&store, args),
        Command::Completions { shell } => commands::completions::run(shell),
    }
}

pub fn percent(value: f64) -> String {
    format!("{:.1}%", (value * 1000.0).round() / 10.0)
}

pub fn exit_code_for_error(err: &dustbunny_core::Error) -> i32 {
    match err.kind() {
        dustbunny_core::ErrorKind::InvalidPath | dustbunny_core::ErrorKind::UnsupportedFormat => 2,
        dustbunny_core::ErrorKind::NotFound => 3,
        dustbunny_core::ErrorKind::Permission => 4,
        dustbunny_core::ErrorKind::Safety => 5,
        dustbunny_core::ErrorKind::Canceled => 6,
        dustbunny_core::ErrorKind::Busy => 7,
        dustbunny_core::ErrorKind::Io
        | dustbunny_core::ErrorKind::DataCorrupt
        | dustbunny_core::ErrorKind::Remote
        | dustbunny_core::ErrorKind::Ssh
        | dustbunny_core::ErrorKind::Internal => 1,
    }
}
