use clap::Args;
use dustbunny_core::coverage::IssueKind;
use dustbunny_core::paths::format_duration_ms;
use dustbunny_core::scan::{
    PreparedScan, ScanProgress, ScanRequest, ScanStatus, prepare_scan, run_scan,
};
use dustbunny_core::settings::Settings;
use dustbunny_core::store::SnapshotStore;
use dustbunny_core::tree::{ChildSort, NodeId, Tree};
use dustbunny_core::{format_bytes, format_percent};
use indicatif::{ProgressBar, ProgressStyle};
use serde_json::{Value, json};
use std::io::IsTerminal;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Args)]
pub struct ScanArgs {
    /// Directories or volumes to scan.
    #[arg(required_unless_present = "paths_from", value_name = "PATH")]
    pub paths: Vec<PathBuf>,
    /// Read more paths from a file, one encoded path per line.
    #[arg(long, hide = true, value_name = "FILE")]
    pub paths_from: Option<PathBuf>,
    /// Write the hard-link groups, which a saved tree leaves out, to a file.
    #[arg(long, hide = true, value_name = "FILE")]
    pub links_to: Option<PathBuf>,
    /// Tree depth in terminal and JSON output.
    #[arg(long, default_value_t = 2)]
    pub depth: usize,
    /// Number of children shown per directory.
    #[arg(long, default_value_t = 5)]
    pub top: usize,
    /// Emit a single JSON document on stdout.
    #[arg(long)]
    pub json: bool,
    /// Do not save this scan to history.
    #[arg(long)]
    pub no_save: bool,
    /// Exclude paths matching this glob (repeatable).
    #[arg(long = "exclude", value_name = "GLOB")]
    pub exclude: Vec<String>,
    /// Include hidden files and directories (default).
    #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
    pub hidden: bool,
    /// Cross filesystem boundaries.
    #[arg(long)]
    pub cross_filesystems: bool,
    /// Skip the progress display.
    #[arg(long)]
    pub no_progress: bool,
}

pub fn run(store: &SnapshotStore, args: ScanArgs, _no_color: bool) -> dustbunny_core::Result<i32> {
    let settings = Settings::load_or_default(&store.paths.settings_file);
    let mut options = settings.to_scan_options();
    options.exclude_patterns.extend(args.exclude.clone());
    options.include_hidden = args.hidden;
    options.cross_filesystems = args.cross_filesystems;
    options.live_updates = true;
    let request = ScanRequest {
        roots: requested_paths(&args)?,
        options,
    };
    let prepared = prepare_scan(request)?;
    let interactive = std::io::stderr().is_terminal() && !args.json && !args.no_progress;
    let progress = if interactive {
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
    let bar = progress.clone();
    let outcome = run_scan(&prepared, move |progress| {
        if let Some(bar) = &bar {
            bar.set_message(format!(
                "{} files · {} · {}",
                progress.total_files,
                format_bytes(progress.allocated),
                progress.current_path
            ));
        }
    })?;
    if let Some(bar) = progress {
        bar.finish_and_clear();
    }

    if let Some(file) = &args.links_to {
        let groups = prepared
            .tree
            .read()
            .map_err(|_| dustbunny_core::Error::internal("scan tree lock poisoned"))?
            .link_groups();
        std::fs::write(file, serde_json::to_vec(&groups)?)?;
    }

    let mut saved_meta = None;
    if !args.no_save {
        let finished = dustbunny_core::now_rfc3339();
        saved_meta = Some(store.save_scan(&prepared, &outcome, &finished)?);
    }

    if args.json {
        let tree = prepared
            .tree
            .read()
            .map_err(|_| dustbunny_core::Error::internal("scan tree lock poisoned"))?;
        let value = json!({
            "scan_id": prepared.id.to_string(),
            "saved": saved_meta.is_some(),
            "status": outcome.status,
            "duration_ms": outcome.duration_ms,
            "started_at": prepared.started_at,
            "roots": prepared.scope.roots,
            "totals": {
                "logical": tree.total_logical,
                "allocated": tree.total_allocated,
                "files": tree.total_files,
                "dirs": tree.total_dirs,
            },
            "coverage": outcome.coverage,
            "tree": {
                "name": "scan",
                "allocated": tree.total_allocated,
                "size": tree.total_logical,
                "children": tree.scan_roots().into_iter().map(|root| tree_json(&tree, root, args.depth, args.top, true)).collect::<Vec<_>>(),
            },
        });
        crate::commands::print_json(&crate::commands::json_envelope("scan", value));
        return Ok(0);
    }

    let tree = prepared
        .tree
        .read()
        .map_err(|_| dustbunny_core::Error::internal("scan tree lock poisoned"))?;
    println!(
        "{}  {} · {} files · {} dirs · {}{}",
        prepared
            .scope
            .roots
            .iter()
            .map(|root| root.display_path.as_str())
            .collect::<Vec<_>>()
            .join(", "),
        format_bytes(tree.total_allocated),
        tree.total_files,
        tree.total_dirs,
        format_duration_ms(outcome.duration_ms),
        if outcome.status == ScanStatus::Canceled {
            " · canceled"
        } else {
            ""
        }
    );
    println!(
        "coverage {} · {} issues · confidence {}{}",
        format_percent(outcome.coverage.scope_completeness),
        outcome.coverage.issue_count,
        outcome.coverage.confidence_label(),
        outcome
            .coverage
            .volume_coverage
            .map(|value| format!(" · volume {}", format_percent(value)))
            .unwrap_or_default()
    );
    if let Some(meta) = &saved_meta {
        println!(
            "saved as {} ({})",
            meta.id,
            format_bytes(meta.totals.allocated)
        );
    }
    println!();
    let roots = tree.scan_roots();
    for (index, root) in roots.iter().enumerate() {
        print_tree(
            &tree,
            *root,
            args.depth,
            args.top,
            "",
            index + 1 == roots.len(),
            true,
        );
    }
    println!();
    Ok(0)
}

fn requested_paths(args: &ScanArgs) -> dustbunny_core::Result<Vec<PathBuf>> {
    let mut paths = args.paths.clone();
    if let Some(file) = &args.paths_from {
        for line in std::fs::read_to_string(file)?.lines() {
            let path = dustbunny_core::store::decode_path(line)?;
            if path.is_dir() {
                paths.push(path);
            }
        }
    }
    Ok(paths)
}

fn tree_json(tree: &Tree, id: NodeId, depth: usize, top: usize, is_root: bool) -> Value {
    let node = &tree.nodes[id as usize];
    let mut object = json!({
        "name": if is_root { tree.display_path(id) } else { tree.name(id) },
        "kind": format!("{:?}", node.kind).to_lowercase(),
        "size": node.size,
        "allocated": node.allocated,
        "files": node.file_count,
        "dirs": node.dir_count.saturating_sub(if node.kind == dustbunny_core::platform::EntryKind::Directory { 1 } else { 0 }),
        "path": tree.display_path(id),
        "flags": node.flags,
    });
    if depth > 0 && node.kind == dustbunny_core::platform::EntryKind::Directory {
        let children: Vec<Value> = tree
            .children_sorted(id, ChildSort::AllocatedDesc)
            .into_iter()
            .take(top)
            .map(|child| tree_json(tree, child, depth - 1, top, false))
            .collect();
        object["children"] = Value::Array(children);
    }
    object
}

fn print_tree(
    tree: &Tree,
    id: NodeId,
    depth: usize,
    top: usize,
    prefix: &str,
    last: bool,
    is_root: bool,
) {
    let node = &tree.nodes[id as usize];
    let name = if is_root {
        tree.display_path(id)
    } else {
        tree.name(id)
    };
    let marker = if is_root {
        String::new()
    } else if last {
        format!("{prefix}└─ ")
    } else {
        format!("{prefix}├─ ")
    };
    let percent = if is_root {
        100.0
    } else {
        let parent = &tree.nodes[node.parent as usize];
        if parent.allocated == 0 {
            0.0
        } else {
            node.allocated as f64 / parent.allocated as f64 * 100.0
        }
    };
    let suffix = if node.kind == dustbunny_core::platform::EntryKind::Directory {
        format!("  {} files", node.file_count)
    } else {
        String::new()
    };
    println!(
        "{marker}{:>10}  {:>5.1}%  {}{suffix}",
        format_bytes(node.allocated),
        percent,
        if name.is_empty() {
            ".".to_owned()
        } else {
            name
        }
    );
    if depth > 0 && node.kind == dustbunny_core::platform::EntryKind::Directory {
        let children = tree.children_sorted(id, ChildSort::AllocatedDesc);
        let shown = children.len().min(top);
        let child_prefix = if is_root {
            String::new()
        } else if last {
            format!("{prefix}   ")
        } else {
            format!("{prefix}│  ")
        };
        for (index, child) in children.iter().take(shown).enumerate() {
            print_tree(
                tree,
                *child,
                depth - 1,
                top,
                &child_prefix,
                index + 1 == shown,
                false,
            );
        }
        if children.len() > shown {
            println!(
                "{child_prefix}└─ … {} more",
                children.len().saturating_sub(shown)
            );
        }
    }
}

/// Useful for `--json` consumers and tests that only need the progress summary.
pub fn progress_summary(progress: &ScanProgress) -> Value {
    json!({
        "status": progress.status,
        "files": progress.files,
        "dirs_visited": progress.dirs_visited,
        "logical": progress.logical,
        "allocated": progress.allocated,
        "errors": progress.errors,
    })
}

#[allow(dead_code)]
fn describe_issue(kind: IssueKind) -> &'static str {
    match kind {
        IssueKind::PermissionDenied => "permission denied",
        IssueKind::IoError => "I/O error",
        IssueKind::MountSkipped => "mount skipped",
        IssueKind::SpecialFile => "special file",
        IssueKind::Placeholder => "cloud placeholder",
        IssueKind::Excluded => "excluded",
        IssueKind::Other => "other",
    }
}

#[allow(dead_code)]
fn prepared_tree_state(prepared: &PreparedScan) -> (u64, u64) {
    prepared
        .tree
        .read()
        .map(|tree| (tree.total_logical, tree.total_allocated))
        .unwrap_or((0, 0))
}
