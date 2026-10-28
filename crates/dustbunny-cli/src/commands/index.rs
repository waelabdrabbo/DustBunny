use clap::{Args, Subcommand};
use dustbunny_core::coverage::RootCoverage;
use dustbunny_core::index::{IndexStore, meta_from_outcome};
use dustbunny_core::scan::{ScanRequest, ScanStatus, prepare_scan, run_scan};
use dustbunny_core::settings::Settings;
use dustbunny_core::store::SnapshotStore;
use dustbunny_core::store::SnapshotTotals;
use indicatif::{ProgressBar, ProgressStyle};
use serde_json::json;
use std::io::IsTerminal;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Args)]
pub struct IndexArgs {
    #[command(subcommand)]
    pub command: IndexCommand,
}

#[derive(Debug, Subcommand)]
pub enum IndexCommand {
    /// Build or rebuild the whole-disk index.
    Build {
        /// Locations to index. Defaults to the configured index roots, then home.
        #[arg(value_name = "PATH")]
        roots: Vec<PathBuf>,
        /// Do not show progress.
        #[arg(long)]
        no_progress: bool,
        /// Emit JSON.
        #[arg(long)]
        json: bool,
    },
    /// Show index status.
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Rebuild the index using its configured roots.
    Rebuild {
        #[arg(long)]
        no_progress: bool,
        #[arg(long)]
        json: bool,
    },
    /// Build/update alias.
    Update {
        #[arg(long)]
        no_progress: bool,
        #[arg(long)]
        json: bool,
    },
    /// Remove the index.
    Clear {
        #[arg(long)]
        json: bool,
    },
    /// Pause is available in the desktop app.
    Pause,
    /// Resume is available in the desktop app.
    Resume,
}

pub fn run(store: &SnapshotStore, args: IndexArgs) -> dustbunny_core::Result<i32> {
    match args.command {
        IndexCommand::Build {
            roots,
            no_progress,
            json,
        } => build(store, roots, no_progress, json),
        IndexCommand::Rebuild { no_progress, json }
        | IndexCommand::Update { no_progress, json } => build(store, Vec::new(), no_progress, json),
        IndexCommand::Status { json } => status(store, json),
        IndexCommand::Clear { json } => clear(store, json),
        IndexCommand::Pause | IndexCommand::Resume => {
            println!("Pause and resume are controlled from the desktop app while it is indexing.");
            Ok(0)
        }
    }
}

fn build(
    store: &SnapshotStore,
    roots: Vec<PathBuf>,
    no_progress: bool,
    json: bool,
) -> dustbunny_core::Result<i32> {
    let mut settings = Settings::load_or_default(&store.paths.settings_file);
    let mut roots = roots;
    if roots.is_empty() {
        roots = settings.index_roots.iter().map(PathBuf::from).collect();
    }
    if roots.is_empty()
        && let Some(home) = dustbunny_core::volumes::home_dir()
    {
        roots.push(home);
    }
    if roots.is_empty() {
        return Err(dustbunny_core::Error::InvalidPath(
            "no locations to index".into(),
        ));
    }
    settings.index_enabled = true;
    settings.index_roots = roots
        .iter()
        .map(|path| path.display().to_string())
        .collect();
    let mut options = settings.to_scan_options();
    options.live_updates = false;
    options.exclude_app_data = true;
    let prepared = prepare_scan(ScanRequest {
        roots: roots.clone(),
        options: options.clone(),
    })?;
    let interactive = std::io::stderr().is_terminal() && !json && !no_progress;
    let bar = if interactive {
        let bar = ProgressBar::new_spinner();
        bar.set_style(
            ProgressStyle::with_template(
                "{spinner:.green} {msg}\n  {human_pos} entries · {elapsed_precise}",
            )
            .unwrap_or_else(|_| ProgressStyle::default_spinner()),
        );
        bar.enable_steady_tick(Duration::from_millis(120));
        Some(bar)
    } else {
        None
    };
    let bar_cb = bar.clone();
    let outcome = run_scan(&prepared, move |progress| {
        if let Some(bar) = &bar_cb {
            bar.set_message(format!(
                "{} files · {}",
                progress.total_files,
                dustbunny_core::format_bytes(progress.allocated)
            ));
        }
    })?;
    if let Some(bar) = bar {
        bar.finish_and_clear();
    }
    let tree = prepared
        .tree
        .read()
        .map_err(|_| dustbunny_core::Error::internal("index tree lock poisoned"))?;
    let totals = SnapshotTotals {
        logical: tree.total_logical,
        allocated: tree.total_allocated,
        files: tree.total_files,
        dirs: tree.total_dirs,
    };
    let root_coverages: Vec<RootCoverage> = prepared.scope.roots.clone();
    let meta = meta_from_outcome(&outcome, root_coverages, options, totals);
    let index_store = IndexStore::open(&store.paths.root)?;
    index_store.save(&meta, &tree)?;
    drop(tree);
    settings.save(&store.paths.settings_file)?;
    if json {
        crate::commands::print_json(&crate::commands::json_envelope(
            "index build",
            json!({
                "status": outcome.status,
                "built_at": meta.built_at,
                "roots": meta.roots,
                "totals": meta.totals,
                "duration_ms": meta.duration_ms,
                "coverage": meta.coverage_completeness,
            }),
        ));
    } else {
        println!(
            "Indexed {} files ({}), {} dirs, {} duration",
            meta.totals.files,
            dustbunny_core::format_bytes(meta.totals.allocated),
            meta.totals.dirs,
            dustbunny_core::paths::format_duration_ms(meta.duration_ms)
        );
        if outcome.status != ScanStatus::Complete {
            println!("Index build finished with status {:?}", outcome.status);
        }
    }
    Ok(0)
}

fn status(store: &SnapshotStore, json: bool) -> dustbunny_core::Result<i32> {
    let index_store = IndexStore::open(&store.paths.root)?;
    let meta = index_store.meta()?;
    if json {
        crate::commands::print_json(&crate::commands::json_envelope(
            "index status",
            match meta {
                Some(meta) => json!({ "built": true, "meta": meta }),
                None => json!({ "built": false }),
            },
        ));
        return Ok(0);
    }
    if let Some(meta) = meta {
        println!("Dust Index ready");
        println!("  Built       {}", meta.built_at);
        println!(
            "  Totals      {} files · {} folders · {}",
            meta.totals.files,
            meta.totals.dirs,
            dustbunny_core::format_bytes(meta.totals.allocated)
        );
        println!(
            "  Roots       {}",
            meta.roots
                .iter()
                .map(|root| root.display_path.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
        println!(
            "  Coverage    {}",
            crate::percent(meta.coverage_completeness)
        );
    } else {
        println!("The Dust Index has not been built. Run `dustbunny index build`.");
    }
    Ok(0)
}

fn clear(store: &SnapshotStore, json: bool) -> dustbunny_core::Result<i32> {
    IndexStore::open(&store.paths.root)?.clear()?;
    if json {
        crate::commands::print_json(&crate::commands::json_envelope(
            "index clear",
            json!({ "cleared": true }),
        ));
    } else {
        println!("Dust Index cleared.");
    }
    Ok(0)
}
