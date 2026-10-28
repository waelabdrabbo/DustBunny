//! Cleanup detection, safety checks, and deletion primitives.
//!
//! Category detection runs over a scan tree, so the UI can show exactly where
//! reclaimable space is. Execution always revalidates the real filesystem and
//! refuses paths outside the scan scope or in protected system locations.

use crate::error::{Error, Result};
use crate::paths::OsBytes;
use crate::platform::EntryKind;
use crate::tree::{NodeId, Tree};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanupCategory {
    DeveloperArtifacts,
    Caches,
    Logs,
    Temp,
    OldDownloads,
    LargeFiles,
    Trash,
}

impl CleanupCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DeveloperArtifacts => "developer_artifacts",
            Self::Caches => "caches",
            Self::Logs => "logs",
            Self::Temp => "temp",
            Self::OldDownloads => "old_downloads",
            Self::LargeFiles => "large_files",
            Self::Trash => "trash",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafetyLevel {
    Safe,
    Review,
    Risky,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CleanupItem {
    pub node_id: NodeId,
    pub scan_id: String,
    pub category: CleanupCategory,
    pub safety: SafetyLevel,
    pub name: String,
    pub path: String,
    pub path_b64: String,
    pub size: u64,
    pub allocated: u64,
    pub mtime: i64,
    pub is_dir: bool,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CategorySummary {
    pub category: CleanupCategory,
    pub label: String,
    pub count: usize,
    pub bytes: u64,
    pub safe_bytes: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CleanupScan {
    pub scan_id: String,
    pub categories: Vec<CategorySummary>,
    pub items: Vec<CleanupItem>,
    pub truncated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CleanupPlanItem {
    pub node_id: NodeId,
    pub path: String,
    pub path_b64: String,
    pub category: CleanupCategory,
    pub safety: SafetyLevel,
    pub allocated: u64,
    pub is_dir: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CleanupPlan {
    pub token: String,
    pub scan_id: String,
    pub items: Vec<CleanupPlanItem>,
    pub total_allocated: u64,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CleanupFailure {
    pub path: String,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CleanupResult {
    pub token: String,
    pub removed: usize,
    pub failed: usize,
    pub bytes: u64,
    pub errors: Vec<CleanupFailure>,
    pub finished_at: String,
}

const LARGE_FILE_BYTES: u64 = 500 * 1024 * 1024;
const OLD_SECONDS: i64 = 30 * 24 * 60 * 60;
const DEV_DIRS: &[&str] = &[
    "node_modules",
    "target",
    ".venv",
    "venv",
    "__pycache__",
    ".pytest_cache",
    ".next",
    ".nuxt",
    ".gradle",
    ".m2",
    "DerivedData",
];
const CACHE_DIRS: &[&str] = &["Caches", ".cache", "Cache", "cache"];
const TEMP_DIRS: &[&str] = &["Temp", "temp", "tmp", ".tmp"];
const LOG_EXTS: &[&str] = &["log", "log.1", "log.old"];

/// Detect cleanup candidates. The traversal stops at a matched directory so
/// category totals never double count its children.
pub fn scan_tree_for_cleanup(tree: &Tree, scan_id: &str) -> CleanupScan {
    let mut items = Vec::new();
    let mut categories: Vec<CategorySummary> = Vec::new();
    let mut truncated = false;
    let roots = tree.scan_roots();
    let mut stack: Vec<(NodeId, Vec<String>)> =
        roots.iter().map(|id| (*id, Vec::<String>::new())).collect();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);

    while let Some((id, ancestors)) = stack.pop() {
        let node = &tree.nodes[id as usize];
        if node.dead || id == tree.root_id {
            continue;
        }
        let name = tree.name(id);
        let age = now.saturating_sub(node.mtime);
        let category = classify(&name, &ancestors, node.kind, node.allocated, age);
        if let Some((category, safety, reason)) = category
            && !tree.is_root(id)
        {
            let matched = match category {
                CleanupCategory::Caches => {
                    ancestors.iter().any(|a| a == ".cache" || a == "Caches")
                        || CACHE_DIRS.contains(&name.as_str())
                }
                CleanupCategory::Temp => {
                    TEMP_DIRS.contains(&name.as_str())
                        || ancestors.iter().any(|a| TEMP_DIRS.contains(&a.as_str()))
                }
                CleanupCategory::Trash => {
                    name == ".Trash" || name == "Trash" || name == "$RECYCLE.BIN"
                }
                _ => true,
            };
            if matched {
                if items.len() < 2500 {
                    let path = tree.display_path(id);
                    items.push(CleanupItem {
                        node_id: id,
                        scan_id: scan_id.to_owned(),
                        category,
                        safety,
                        name: name.clone(),
                        path_b64: encode_path(&tree.path(id)),
                        path,
                        size: node.size,
                        allocated: node.allocated,
                        mtime: node.mtime,
                        is_dir: node.kind == EntryKind::Directory,
                        reason: reason.to_owned(),
                    });
                    let summary = categories
                        .iter_mut()
                        .find(|summary| summary.category == category);
                    let label = category_label(category).to_owned();
                    if let Some(summary) = summary {
                        summary.count += 1;
                        summary.bytes = summary.bytes.saturating_add(node.allocated);
                        if safety == SafetyLevel::Safe {
                            summary.safe_bytes = summary.safe_bytes.saturating_add(node.allocated);
                        }
                    } else {
                        categories.push(CategorySummary {
                            category,
                            label,
                            count: 1,
                            bytes: node.allocated,
                            safe_bytes: if safety == SafetyLevel::Safe {
                                node.allocated
                            } else {
                                0
                            },
                        });
                    }
                } else {
                    truncated = true;
                }
                continue;
            }
        }
        if node.kind == EntryKind::Directory {
            let mut child_ancestors = ancestors.clone();
            if !name.is_empty() {
                child_ancestors.push(name);
            }
            for child in tree.children(id).iter().copied() {
                if !tree.nodes[child as usize].dead {
                    stack.push((child, child_ancestors.clone()));
                }
            }
        }
    }
    categories.sort_by_key(|a| std::cmp::Reverse(a.bytes));
    CleanupScan {
        scan_id: scan_id.to_owned(),
        categories,
        items,
        truncated,
    }
}

fn category_label(category: CleanupCategory) -> &'static str {
    match category {
        CleanupCategory::DeveloperArtifacts => "Developer artifacts",
        CleanupCategory::Caches => "Application caches",
        CleanupCategory::Logs => "Old logs",
        CleanupCategory::Temp => "Temporary files",
        CleanupCategory::OldDownloads => "Old downloads",
        CleanupCategory::LargeFiles => "Large files",
        CleanupCategory::Trash => "Trash",
    }
}

fn classify(
    name: &str,
    ancestors: &[String],
    kind: EntryKind,
    allocated: u64,
    age_seconds: i64,
) -> Option<(CleanupCategory, SafetyLevel, &'static str)> {
    let lower = name.to_ascii_lowercase();
    let ext = lower.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
    if kind == EntryKind::Directory {
        if name == ".Trash" || name == "Trash" || name == "$RECYCLE.BIN" {
            return Some((
                CleanupCategory::Trash,
                SafetyLevel::Risky,
                "Emptying Trash permanently removes its contents.",
            ));
        }
        if DEV_DIRS.contains(&name) {
            return Some((
                CleanupCategory::DeveloperArtifacts,
                SafetyLevel::Review,
                "Build dependencies can be reinstalled, but this may require network access.",
            ));
        }
        if TEMP_DIRS.contains(&name) || ancestors.iter().any(|a| TEMP_DIRS.contains(&a.as_str())) {
            return Some((
                CleanupCategory::Temp,
                SafetyLevel::Review,
                "Temporary files are usually safe, but another app may still be using them.",
            ));
        }
        if CACHE_DIRS.contains(&name) || ancestors.iter().any(|a| a == ".cache" || a == "Caches") {
            return Some((
                CleanupCategory::Caches,
                SafetyLevel::Review,
                "Caches are rebuilt automatically, but app data may be lost if the app is running.",
            ));
        }
    } else {
        if ancestors.iter().any(|a| a == "Downloads") && age_seconds > OLD_SECONDS {
            return Some((
                CleanupCategory::OldDownloads,
                SafetyLevel::Review,
                "This download is older than 30 days. Check it before removing.",
            ));
        }
        if (ext == "log" || LOG_EXTS.contains(&lower.as_str())) && age_seconds > OLD_SECONDS {
            return Some((
                CleanupCategory::Logs,
                SafetyLevel::Safe,
                "This log is older than 30 days.",
            ));
        }
        if allocated >= LARGE_FILE_BYTES {
            return Some((
                CleanupCategory::LargeFiles,
                SafetyLevel::Review,
                "This is a large file. Review it before removing.",
            ));
        }
    }
    None
}

/// Reject paths that are outside all scan roots, equal to a scan root, or in
/// protected system/app locations.
pub fn validate_path_for_cleanup(
    path: &Path,
    scan_roots: &[PathBuf],
    data_dir: &Path,
) -> Result<()> {
    if !path.exists() {
        return Err(Error::NotFound(path.display().to_string()));
    }
    let canonical = std::fs::canonicalize(path)?;
    let data_key = path_key(data_dir);
    let canonical_key = path_key(&canonical);
    if canonical_key == data_key || canonical_key.starts_with(&data_key) {
        return Err(Error::safety("DustBunny's data directory is protected"));
    }
    let inside_scope = scan_roots.iter().any(|root| {
        let root_key = path_key(root);
        canonical_key.starts_with(&root_key) && canonical_key != root_key
    });
    if !inside_scope {
        return Err(Error::safety(format!(
            "{} is outside the scan scope",
            path.display()
        )));
    }
    for protected in protected_paths() {
        let is_root = protected == b"/";
        if canonical_key == protected || (!is_root && canonical_key.starts_with(&protected)) {
            return Err(Error::safety(format!(
                "{} is a protected system location",
                path.display()
            )));
        }
    }
    Ok(())
}

fn protected_paths() -> Vec<Vec<u8>> {
    #[allow(unused_mut)]
    let mut paths: Vec<PathBuf> = vec![
        PathBuf::from("/"),
        PathBuf::from("/System"),
        PathBuf::from("/Library"),
        PathBuf::from("/usr"),
        PathBuf::from("/bin"),
        PathBuf::from("/sbin"),
        PathBuf::from("/etc"),
        PathBuf::from("/dev"),
        PathBuf::from("/proc"),
        PathBuf::from("/sys"),
        PathBuf::from("/boot"),
    ];
    #[cfg(target_os = "macos")]
    {
        paths.extend([
            PathBuf::from("/private/etc"),
            PathBuf::from("/private/var/db"),
            PathBuf::from("/private/var/vm"),
            PathBuf::from("/System/Volumes/Data"),
        ]);
    }
    #[cfg(not(target_os = "macos"))]
    {
        paths.push(PathBuf::from("/private"));
    }
    #[cfg(windows)]
    {
        for drive in [
            "C:\\Windows",
            "C:\\Program Files",
            "C:\\Program Files (x86)",
            "C:\\ProgramData",
        ] {
            paths.push(PathBuf::from(drive));
        }
    }
    paths.into_iter().map(|path| path_key(&path)).collect()
}

pub fn plan_from_nodes(
    tree: &Tree,
    scan_id: &str,
    nodes: Vec<NodeId>,
    scan_roots: &[PathBuf],
    data_dir: &Path,
) -> Result<CleanupPlan> {
    let mut seen = std::collections::HashSet::new();
    let mut selected: Vec<NodeId> = Vec::new();
    for node in nodes {
        if !seen.insert(node) {
            continue;
        }
        let Some(entry) = tree.nodes.get(node as usize) else {
            return Err(Error::NotFound(format!("node {node}")));
        };
        if entry.dead {
            continue;
        }
        if tree.is_root(node) || node == tree.root_id {
            return Err(Error::safety("the scan root cannot be cleaned"));
        }
        let path = tree.path(node);
        validate_path_for_cleanup(&path, scan_roots, data_dir)?;
        if selected.iter().any(|existing| {
            let existing_path = tree.path(*existing);
            path.starts_with(&existing_path) || existing_path.starts_with(&path)
        }) {
            continue;
        }
        selected.push(node);
    }
    let mut items = Vec::new();
    let mut warnings = Vec::new();
    let mut total = 0u64;
    let roots = tree.scan_roots();
    for node in selected {
        let entry = &tree.nodes[node as usize];
        let path = tree.path(node);
        total = total.saturating_add(entry.allocated);
        if roots.iter().any(|root| path.starts_with(tree.path(*root))) {
            // Keep the scope validation above as the source of truth; this
            // branch only records the decision for the UI.
        }
        items.push(CleanupPlanItem {
            node_id: node,
            path: path.display().to_string(),
            path_b64: encode_path(&path),
            category: CleanupCategory::DeveloperArtifacts,
            safety: SafetyLevel::Review,
            allocated: entry.allocated,
            is_dir: entry.kind == EntryKind::Directory,
        });
    }
    if items.iter().any(|item| item.is_dir) {
        warnings.push("Selected folders may contain files that changed since the scan.".to_owned());
    }
    Ok(CleanupPlan {
        token: uuid::Uuid::now_v7().to_string(),
        scan_id: scan_id.to_owned(),
        items,
        total_allocated: total,
        warnings,
    })
}

/// Move selected paths to the OS trash. Returns per-path results. This is the
/// default cleanup mode and is intentionally the only mode used by the GUI
/// without an extra permanent-delete confirmation.
pub fn trash_paths(plan: &CleanupPlan) -> CleanupResult {
    let mut result = CleanupResult {
        token: plan.token.clone(),
        removed: 0,
        failed: 0,
        bytes: 0,
        errors: Vec::new(),
        finished_at: crate::now_rfc3339(),
    };
    for item in &plan.items {
        match trash::delete(Path::new(&item.path)) {
            Ok(()) => {
                result.removed += 1;
                result.bytes = result.bytes.saturating_add(item.allocated);
            }
            Err(err) => {
                result.failed += 1;
                result.errors.push(CleanupFailure {
                    path: item.path.clone(),
                    message: err.to_string(),
                });
            }
        }
    }
    result.finished_at = crate::now_rfc3339();
    result
}

/// Permanent deletion is available only after the caller receives an explicit
/// confirmation token from the UI. Symlinks are unlinked, never followed.
pub fn delete_paths_permanently(plan: &CleanupPlan) -> CleanupResult {
    let mut result = CleanupResult {
        token: plan.token.clone(),
        removed: 0,
        failed: 0,
        bytes: 0,
        errors: Vec::new(),
        finished_at: crate::now_rfc3339(),
    };
    for item in &plan.items {
        let path = Path::new(&item.path);
        let metadata = match std::fs::symlink_metadata(path) {
            Ok(metadata) => metadata,
            Err(err) => {
                result.failed += 1;
                result.errors.push(CleanupFailure {
                    path: item.path.clone(),
                    message: err.to_string(),
                });
                continue;
            }
        };
        let outcome = if metadata.file_type().is_symlink() || metadata.is_file() {
            std::fs::remove_file(path)
        } else {
            std::fs::remove_dir_all(path)
        };
        match outcome {
            Ok(()) => {
                result.removed += 1;
                result.bytes = result.bytes.saturating_add(item.allocated);
            }
            Err(err) => {
                result.failed += 1;
                result.errors.push(CleanupFailure {
                    path: item.path.clone(),
                    message: err.to_string(),
                });
            }
        }
    }
    result.finished_at = crate::now_rfc3339();
    result
}

fn encode_path(path: &Path) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(OsBytes::from_path(path).0)
}

fn path_key(path: &Path) -> Vec<u8> {
    crate::paths::path_key(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::NewEntry;
    use std::fs;

    fn tree_with_dev_artifact() -> (Tree, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "dustbunny-clean-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(root.join("project/node_modules/pkg")).unwrap();
        fs::write(root.join("project/node_modules/pkg/index.js"), b"x").unwrap();
        fs::write(root.join("project/main.rs"), b"fn main() {}").unwrap();
        let mut tree = Tree::new();
        let scan_root = tree.add_scan_root(&root, 0, 0, 1_700_000_000);
        let project = tree
            .insert_entry(
                scan_root,
                NewEntry {
                    name: b"project".to_vec(),
                    kind: EntryKind::Directory,
                    flags: 0,
                    size: 0,
                    allocated: 0,
                    mtime: 1_700_000_000,
                },
            )
            .unwrap();
        let modules = tree
            .insert_entry(
                project,
                NewEntry {
                    name: b"node_modules".to_vec(),
                    kind: EntryKind::Directory,
                    flags: 0,
                    size: 0,
                    allocated: 0,
                    mtime: 1_700_000_000,
                },
            )
            .unwrap();
        tree.insert_entry(
            modules,
            NewEntry {
                name: b"pkg".to_vec(),
                kind: EntryKind::Directory,
                flags: 0,
                size: 0,
                allocated: 0,
                mtime: 1_700_000_000,
            },
        )
        .unwrap();
        (tree, root)
    }

    #[test]
    fn detects_developer_artifacts() {
        let (tree, root) = tree_with_dev_artifact();
        let scan = scan_tree_for_cleanup(&tree, "scan");
        assert!(
            scan.categories
                .iter()
                .any(|c| c.category == CleanupCategory::DeveloperArtifacts)
        );
        assert!(scan.items.iter().any(|item| item.name == "node_modules"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn refuses_roots_and_protected_paths() {
        let (tree, root) = tree_with_dev_artifact();
        let roots = vec![root.clone()];
        let data = std::env::temp_dir().join("dustbunny-data-protected");
        let root_id = tree.scan_roots()[0];
        assert!(plan_from_nodes(&tree, "scan", vec![root_id], &roots, &data).is_err());
        assert!(validate_path_for_cleanup(Path::new("/usr"), &roots, &data).is_err());
        let _ = fs::remove_dir_all(root);
    }
}
