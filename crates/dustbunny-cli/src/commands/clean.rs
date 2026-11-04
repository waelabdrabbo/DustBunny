use clap::Args;
use dustbunny_core::cleanup::{
    CleanupCategory, CleanupPlan, CleanupPlanItem, CleanupResult, DuplicateOptions, SafetyLevel,
    delete_paths_permanently, plan_from_nodes, scan_tree_for_cleanup,
    scan_tree_for_cleanup_with_duplicates, trash_paths, validate_path_for_cleanup,
};
use dustbunny_core::cleanup_env::CleanupEnvironment;
use dustbunny_core::paths::OsBytes;
use dustbunny_core::store::SnapshotStore;
use dustbunny_core::{Error, format_bytes};
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Args)]
pub struct CleanArgs {
    /// Scan to clean from, or `latest`.
    #[arg(long, default_value = "latest")]
    pub from_scan: String,
    /// Only clean this category.
    #[arg(long)]
    pub category: Option<String>,
    /// Specific paths to clean.
    #[arg(long = "path")]
    pub paths: Vec<String>,
    /// Only show the plan (default).
    #[arg(long)]
    pub dry_run: bool,
    /// Move selected items to the OS trash.
    #[arg(long, conflicts_with = "delete")]
    pub trash: bool,
    /// Delete selected items permanently.
    #[arg(long, conflicts_with = "trash")]
    pub delete: bool,
    /// Skip the interactive confirmation.
    #[arg(long)]
    pub yes: bool,
    /// Emit JSON.
    #[arg(long)]
    pub json: bool,
}

pub fn run(store: &SnapshotStore, args: CleanArgs) -> dustbunny_core::Result<i32> {
    let scan_id = store.resolve_snapshot_id(&args.from_scan)?;
    let snapshot = store.load(&scan_id)?;
    let roots: Vec<PathBuf> = snapshot
        .meta
        .roots
        .iter()
        .map(|root| PathBuf::from(&root.display_path))
        .collect();
    let destructive = args.trash || args.delete;
    if destructive && !args.yes {
        return Err(Error::safety(
            "destructive cleanup requires --yes; run with --dry-run first",
        ));
    }
    let plan = if !args.paths.is_empty() {
        let items = args
            .paths
            .iter()
            .map(PathBuf::from)
            .map(|path| {
                validate_path_for_cleanup(&path, &roots, &store.paths.root)?;
                let metadata = std::fs::symlink_metadata(&path)?;
                let allocated = allocated_bytes(&metadata);
                Ok(CleanupPlanItem {
                    node_id: 0,
                    path: path.display().to_string(),
                    path_b64: encode_path(&path),
                    category: CleanupCategory::LargeFiles,
                    safety: SafetyLevel::Review,
                    allocated,
                    is_dir: metadata.is_dir(),
                })
            })
            .collect::<dustbunny_core::Result<Vec<_>>>()?;
        CleanupPlan {
            token: uuid::Uuid::now_v7().to_string(),
            scan_id: scan_id.clone(),
            total_allocated: items.iter().map(|item| item.allocated).sum(),
            items,
            warnings: vec!["Paths were supplied directly; verify the preview carefully.".into()],
        }
    } else {
        let category = args
            .category
            .as_deref()
            .ok_or_else(|| Error::InvalidPath("use --category or --path".into()))?;
        let category = parse_category(category)?;
        let environment = CleanupEnvironment::discover(vec![store.paths.root.clone()]);
        let candidates = if category == CleanupCategory::Duplicates {
            scan_tree_for_cleanup_with_duplicates(
                &snapshot.tree,
                &scan_id,
                &environment,
                &DuplicateOptions::default(),
            )
        } else {
            scan_tree_for_cleanup(&snapshot.tree, &scan_id, &environment)
        };
        let selected: Vec<_> = candidates
            .items
            .iter()
            .filter(|item| item.category == category)
            .collect();
        if selected.is_empty() {
            println!("No items found in category {}.", category.as_str());
            return Ok(0);
        }
        let selection: HashMap<u32, (CleanupCategory, SafetyLevel)> = selected
            .iter()
            .map(|item| (item.node_id, (item.category, item.safety)))
            .collect();
        let mut plan = plan_from_nodes(
            &snapshot.tree,
            &scan_id,
            selected.iter().map(|item| item.node_id).collect(),
            &roots,
            &store.paths.root,
        )?;
        for item in &mut plan.items {
            if let Some((category, safety)) = selection.get(&item.node_id) {
                item.category = *category;
                item.safety = *safety;
            }
        }
        plan
    };

    if args.dry_run || !destructive {
        if args.json {
            crate::commands::print_json(&crate::commands::json_envelope(
                "clean",
                json!({ "dry_run": true, "plan": plan }),
            ));
        } else {
            println!(
                "Dry run · {} items · {}",
                plan.items.len(),
                format_bytes(plan.total_allocated)
            );
            for item in &plan.items {
                println!("  {:>10}  {}", format_bytes(item.allocated), item.path);
            }
            println!("Nothing was changed. Add --trash or --delete --yes to execute.");
        }
        return Ok(0);
    }

    let result: CleanupResult = if args.delete {
        delete_paths_permanently(&plan)
    } else {
        trash_paths(&plan)
    };
    if result.removed > 0 {
        let mut tree = snapshot.tree;
        for item in &plan.items {
            if item.node_id != 0 && !std::path::Path::new(&item.path).exists() {
                tree.remove_subtree(item.node_id);
            }
        }
        let totals = dustbunny_core::store::SnapshotTotals {
            logical: tree.total_logical,
            allocated: tree.total_allocated,
            files: tree.total_files,
            dirs: tree.total_dirs,
        };
        if let Err(err) = store.persist_live_catalog(&scan_id, &tree, totals, &snapshot.meta.live) {
            eprintln!("warning: cleanup succeeded but the snapshot could not be updated: {err}");
        }
    }
    if args.json {
        crate::commands::print_json(&crate::commands::json_envelope(
            "clean",
            json!({ "dry_run": false, "plan": plan, "result": result }),
        ));
    } else {
        println!(
            "Removed {}/{} items · {} reclaimed",
            result.removed,
            plan.items.len(),
            format_bytes(result.bytes)
        );
        for error in &result.errors {
            eprintln!("  ! {}: {}", error.path, error.message);
        }
    }
    Ok(if result.failed == 0 { 0 } else { 1 })
}

fn parse_category(value: &str) -> dustbunny_core::Result<CleanupCategory> {
    match value.to_ascii_lowercase().replace('-', "_").as_str() {
        "developer_artifacts" | "developer" => Ok(CleanupCategory::DeveloperArtifacts),
        "caches" | "cache" => Ok(CleanupCategory::Caches),
        "logs" => Ok(CleanupCategory::Logs),
        "temp" => Ok(CleanupCategory::Temp),
        "ai_tools" | "ai" => Ok(CleanupCategory::AiTools),
        "app_leftovers" | "leftovers" => Ok(CleanupCategory::AppLeftovers),
        "system_data" | "system" => Ok(CleanupCategory::SystemData),
        "old_downloads" | "downloads" => Ok(CleanupCategory::OldDownloads),
        "old_files" | "old" => Ok(CleanupCategory::OldFiles),
        "duplicates" | "duplicate" => Ok(CleanupCategory::Duplicates),
        "large_files" | "large" => Ok(CleanupCategory::LargeFiles),
        "trash" => Ok(CleanupCategory::Trash),
        other => Err(Error::InvalidPath(format!(
            "unknown cleanup category {other}"
        ))),
    }
}

fn allocated_bytes(metadata: &std::fs::Metadata) -> u64 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        metadata.blocks().saturating_mul(512)
    }
    #[cfg(not(unix))]
    {
        metadata.len()
    }
}

fn encode_path(path: &std::path::Path) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(OsBytes::from_path(path).0)
}
