use clap::{Args, ValueEnum};
use dustbunny_core::export::{ExportFormat, ExportOptions, export_scan_tree};
use dustbunny_core::store::SnapshotStore;
use std::fs::File;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum CliExportFormat {
    Csv,
    Json,
    Md,
}

impl From<CliExportFormat> for ExportFormat {
    fn from(value: CliExportFormat) -> Self {
        match value {
            CliExportFormat::Csv => ExportFormat::Csv,
            CliExportFormat::Json => ExportFormat::Json,
            CliExportFormat::Md => ExportFormat::Markdown,
        }
    }
}

#[derive(Debug, Args)]
pub struct ExportArgs {
    /// Scan ID to export, or `latest`.
    #[arg(default_value = "latest")]
    pub scan: String,
    /// Output format.
    #[arg(long, value_enum, default_value_t = CliExportFormat::Csv)]
    pub format: CliExportFormat,
    /// Maximum directory depth to include.
    #[arg(long, default_value_t = 4)]
    pub depth: u32,
    /// Maximum number of rows to emit.
    #[arg(long, default_value_t = 50_000)]
    pub max_rows: usize,
    /// Write output to this file instead of stdout.
    #[arg(long, short = 'o')]
    pub out: Option<PathBuf>,
}

pub fn run(store: &SnapshotStore, args: ExportArgs) -> dustbunny_core::Result<i32> {
    let id = store.resolve_snapshot_id(&args.scan)?;
    let snapshot = store.load(&id)?;
    let options = ExportOptions {
        format: args.format.into(),
        focus_id: None,
        max_depth: Some(args.depth),
        max_rows: Some(args.max_rows),
    };
    let posix = snapshot.meta.origin.is_remote();
    if let Some(out_path) = args.out {
        let file = File::create(&out_path)?;
        let stats = export_scan_tree(
            &snapshot.tree,
            Some(&snapshot.meta),
            posix,
            &options,
            file,
            &out_path.display().to_string(),
        )?;
        eprintln!(
            "Exported {} rows ({} bytes) to {}",
            stats.rows, stats.bytes_written, stats.path
        );
    } else {
        let stdout = std::io::stdout();
        let lock = stdout.lock();
        export_scan_tree(
            &snapshot.tree,
            Some(&snapshot.meta),
            posix,
            &options,
            lock,
            "stdout",
        )?;
    }
    Ok(0)
}
