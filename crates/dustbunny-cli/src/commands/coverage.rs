use clap::Args;
use dustbunny_core::coverage::{HiddenKind, IssueKind};
use dustbunny_core::format_bytes;
use dustbunny_core::paths::format_duration_ms;
use dustbunny_core::store::SnapshotStore;
use serde_json::json;

#[derive(Debug, Args)]
pub struct CoverageArgs {
    /// Scan ID, or `latest`.
    #[arg(default_value = "latest")]
    pub scan: String,
    /// Emit JSON.
    #[arg(long)]
    pub json: bool,
    /// Maximum issues to print.
    #[arg(long, default_value_t = 20)]
    pub issues: usize,
}

pub fn run(store: &SnapshotStore, args: CoverageArgs) -> dustbunny_core::Result<i32> {
    let id = store.resolve_snapshot_id(&args.scan)?;
    let meta = store.load_meta(&id)?;
    let coverage = store.load_coverage(&id)?;
    if args.json {
        let value = json!({
            "scan_id": id,
            "meta": meta,
            "coverage": coverage,
        });
        crate::commands::print_json(&crate::commands::json_envelope("coverage", value));
        return Ok(0);
    }
    println!("Coverage for {} ({})", id, meta.display_roots());
    println!(
        "  Scope completeness  {}",
        crate::percent(coverage.scope_completeness)
    );
    if let Some(volume) = coverage.volume_coverage {
        println!("  Volume coverage     {}", crate::percent(volume));
    } else {
        println!("  Volume coverage     n/a (partial folder scan)");
    }
    println!("  Confidence          {}", coverage.confidence_label());
    println!(
        "  Counts              {} files · {} dirs visited · {} denied · {} errors",
        coverage.counts.files,
        coverage.counts.dirs_visited,
        coverage.counts.dirs_denied,
        coverage.counts.errors
    );
    println!(
        "  Bytes               {} allocated · {} logical",
        format_bytes(coverage.bytes.allocated),
        format_bytes(coverage.bytes.logical)
    );
    println!("  Hidden space");
    if coverage.hidden.is_empty() {
        println!("    none");
    } else {
        for hidden in &coverage.hidden {
            let name = if hidden.name.is_empty() {
                hidden_kind_label(hidden.kind)
            } else {
                hidden.name.as_str()
            };
            let mount = hidden
                .mount
                .as_ref()
                .map(|mount| format!(" ({mount})"))
                .unwrap_or_default();
            println!(
                "    {:<16} {:<28} {:>10}{mount}",
                hidden_kind_label(hidden.kind),
                name,
                format_bytes(hidden.bytes)
            );
        }
    }
    println!(
        "  Duration            {} · finished {}",
        format_duration_ms(coverage.duration_ms),
        coverage.finished_at
    );
    println!(
        "  Issues              {} (showing up to {})",
        coverage.issue_count, args.issues
    );
    if !coverage.issues.is_empty() {
        println!();
        for issue in coverage.issues.iter().take(args.issues) {
            println!("  {:<18} {}", issue_label(issue.kind), issue.display_path);
            if let Some(message) = &issue.message {
                println!("                     {message}");
            }
        }
    }
    println!();
    Ok(0)
}

fn issue_label(kind: IssueKind) -> &'static str {
    match kind {
        IssueKind::PermissionDenied => "permission",
        IssueKind::IoError => "I/O",
        IssueKind::MountSkipped => "mount skipped",
        IssueKind::SpecialFile => "special file",
        IssueKind::Placeholder => "placeholder",
        IssueKind::Excluded => "excluded",
        IssueKind::Other => "other",
    }
}

fn hidden_kind_label(kind: HiddenKind) -> &'static str {
    match kind {
        HiddenKind::SystemVolume => "system volume",
        HiddenKind::LocalSnapshots => "local snapshots",
        HiddenKind::Purgeable => "purgeable",
        HiddenKind::SystemReserve => "system reserve",
        HiddenKind::Unreadable => "unreadable",
    }
}
