use clap::Args;
use dustbunny_core::diff::{ChangeKind, compare_snapshots};
use dustbunny_core::store::SnapshotStore;
use dustbunny_core::{format_bytes, format_percent};
use serde_json::json;

#[derive(Debug, Args)]
pub struct DiffArgs {
    /// Base scan ID, or `latest`.
    pub base: String,
    /// Target scan ID, or `latest`.
    pub target: String,
    /// Emit JSON.
    #[arg(long)]
    pub json: bool,
    /// Maximum changes to print.
    #[arg(long, default_value_t = 20)]
    pub top: usize,
}

pub fn run(store: &SnapshotStore, args: DiffArgs) -> dustbunny_core::Result<i32> {
    let base_id = store.resolve_snapshot_id(&args.base)?;
    let target_id = store.resolve_snapshot_id(&args.target)?;
    if base_id == target_id {
        return Err(dustbunny_core::Error::InvalidPath(
            "choose two different scans to compare".into(),
        ));
    }
    let base = store.load(&base_id)?;
    let target = store.load(&target_id)?;
    let diff = compare_snapshots(&base.meta, &base.tree, &target.meta, &target.tree);
    if args.json {
        crate::commands::print_json(&crate::commands::json_envelope(
            "diff",
            json!({
                "base_id": base_id,
                "target_id": target_id,
                "summary": diff,
            }),
        ));
        return Ok(0);
    }
    let sign = if diff.net_bytes >= 0 { "+" } else { "−" };
    println!("{} → {}", base_id, target_id);
    println!(
        "  On disk   {} → {}  ({sign}{})",
        format_bytes(diff.base_totals.allocated),
        format_bytes(diff.target_totals.allocated),
        format_bytes(diff.net_bytes.unsigned_abs())
    );
    println!(
        "  Files     {} → {}  ·  folders {} → {}",
        diff.base_totals.files,
        diff.target_totals.files,
        diff.base_totals.dirs,
        diff.target_totals.dirs
    );
    println!(
        "  Changes   +{} files (+{}) · −{} files (−{}) · {} modified",
        diff.added_files,
        format_bytes(diff.added_bytes),
        diff.removed_files,
        format_bytes(diff.removed_bytes),
        diff.changed_files
    );
    println!(
        "  Coverage  {}{}",
        format_percent(base.meta.coverage.scope_completeness),
        if diff.coverage_mismatch {
            " · coverage differs; treat the delta with care"
        } else {
            ""
        }
    );
    if diff.scope_mismatch {
        println!(
            "  Scope     {} roots matched · {} added · {} removed",
            diff.matched_roots,
            diff.added_roots.len(),
            diff.removed_roots.len()
        );
    }
    if !diff.changes.is_empty() {
        println!();
        println!("  Biggest changes");
        for change in diff.changes.iter().take(args.top) {
            let marker = match change.change {
                ChangeKind::Added => "+",
                ChangeKind::Removed => "−",
                ChangeKind::Changed => "±",
            };
            println!(
                "  {marker} {:>10}  {}",
                format_bytes(change.delta.unsigned_abs()),
                change.path
            );
        }
    }
    Ok(0)
}
