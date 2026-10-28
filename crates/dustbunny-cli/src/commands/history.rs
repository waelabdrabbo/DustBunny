use clap::Args;
use dustbunny_core::format_bytes;
use dustbunny_core::store::SnapshotStore;
use serde_json::json;

fn format_timestamp(value: &str) -> String {
    value
        .split('.')
        .next()
        .unwrap_or(value)
        .replace('T', " ")
        .trim_end_matches('Z')
        .to_owned()
}

#[derive(Debug, Args)]
pub struct HistoryArgs {
    /// Maximum number of scans to list.
    #[arg(long, default_value_t = 20)]
    pub limit: usize,
    /// Emit JSON.
    #[arg(long)]
    pub json: bool,
}

pub fn run(store: &SnapshotStore, args: HistoryArgs) -> dustbunny_core::Result<i32> {
    let metas = store.list()?;
    if args.json {
        let value = json!({
            "scans": metas.iter().take(args.limit).collect::<Vec<_>>(),
            "count": metas.len(),
        });
        crate::commands::print_json(&crate::commands::json_envelope("history", value));
        return Ok(0);
    }
    if metas.is_empty() {
        println!("No scans yet. Run `dustbunny scan <path>` or open the desktop app.");
        return Ok(0);
    }
    println!(
        "{:<24} {:<38} {:>10} {:>9} {:>7}  STATUS",
        "CREATED (UTC)", "ROOT", "SIZE", "FILES", "COVER"
    );
    println!("{}", "-".repeat(112));
    for meta in metas.iter().take(args.limit) {
        let mut roots = meta
            .roots
            .iter()
            .map(|root| root.display_path.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        if roots.chars().count() > 36 {
            roots = format!(
                "…{}",
                roots
                    .chars()
                    .rev()
                    .take(35)
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect::<String>()
            );
        }
        println!(
            "{:<24} {:<38} {:>10} {:>9} {:>6.1}%  {}{}{}",
            format_timestamp(&meta.created_at),
            roots,
            format_bytes(meta.totals.allocated),
            meta.totals.files,
            meta.coverage.scope_completeness * 100.0,
            match meta.status {
                dustbunny_core::scan::ScanStatus::Complete => "complete",
                dustbunny_core::scan::ScanStatus::Canceled => "canceled",
                dustbunny_core::scan::ScanStatus::Failed => "failed",
                dustbunny_core::scan::ScanStatus::Scanning => "scanning",
            },
            if meta.pinned { " · pinned" } else { "" },
            if meta.live.enabled { " · live" } else { "" },
        );
    }
    println!();
    println!(
        "{} scan(s), {} stored. Use scan IDs with `coverage`, `diff`, or `search --source scan`.",
        metas.len(),
        format_bytes(store.total_bytes())
    );
    Ok(0)
}
