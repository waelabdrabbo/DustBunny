//! Project-local build artifact sweeper (`node_modules`, Rust `target/`,
//! Python `.venv`, `.next`, Gradle `build/`), sorted by project last-modified
//! time so stale workspaces surface first (kondo / npkill / cargo-sweep pattern).

use crate::cleanup::{
    CleanupCategory, CleanupPlan, CleanupPlanItem, CleanupResult, SafetyLevel,
    delete_paths_permanently, trash_paths, validate_path_for_cleanup_with_protected,
};
use crate::error::{Error, Result};
use crate::runtimes::SharedSizeCache;
use crate::settings::DeleteMode;
use crate::store::encode_path;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const MAX_SWEEP_DEPTH: usize = 5;
const MAX_PROJECT_ARTIFACTS: usize = 400;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectArtifactKind {
    NodeModules,
    RustTarget,
    PythonVenv,
    NextBuild,
    GradleBuild,
}

impl ProjectArtifactKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::NodeModules => "Node.js (node_modules)",
            Self::RustTarget => "Rust (target/)",
            Self::PythonVenv => "Python (.venv)",
            Self::NextBuild => "Next.js (.next)",
            Self::GradleBuild => "Gradle (build/)",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectArtifact {
    pub id: String,
    pub kind: ProjectArtifactKind,
    pub project_name: String,
    pub project_path: String,
    pub artifact_name: String,
    pub artifact_path: String,
    pub path_b64: String,
    pub bytes: u64,
    pub project_mtime: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectSweepResult {
    pub roots: Vec<String>,
    pub artifacts: Vec<ProjectArtifact>,
    pub total_bytes: u64,
    pub truncated: bool,
    pub scanned_at: String,
}

pub fn default_project_roots(home: &Path) -> Vec<PathBuf> {
    let candidates = [
        "Projects",
        "Developer",
        "Code",
        "Workspace",
        "Workspaces",
        "src",
        "repos",
        "Repos",
        "git",
        "Documents",
        "Desktop",
    ];
    let mut roots: Vec<PathBuf> = candidates
        .iter()
        .map(|name| home.join(name))
        .filter(|path| path.is_dir())
        .collect();
    if roots.is_empty() && home.is_dir() {
        roots.push(home.to_path_buf());
    }
    roots
}

/// Find build artifacts under `roots` and size them. A size recorded in
/// `sizes` for an unchanged artifact folder is reused instead of walked.
pub fn sweep_project_artifacts(
    roots: &[PathBuf],
    sizes: Option<&SharedSizeCache>,
) -> ProjectSweepResult {
    let mut found: Vec<(ProjectArtifactKind, PathBuf, PathBuf)> = Vec::new();
    let mut seen_artifacts: HashSet<PathBuf> = HashSet::new();
    let mut truncated = false;

    for root in roots {
        if !root.is_dir() {
            continue;
        }
        walk_projects(root, 0, &mut found, &mut seen_artifacts, &mut truncated);
        if truncated {
            break;
        }
    }

    let sizes: Vec<u64> = super::map_bounded(&found, |(_, _, artifact)| {
        if let Some(size) = sizes.and_then(|sizes| sizes.lock().ok()?.get(artifact)) {
            return size;
        }
        let size = super::tree_allocated(artifact);
        if let Some(sizes) = sizes
            && let Ok(mut sizes) = sizes.lock()
        {
            sizes.insert(artifact, size);
        }
        size
    });

    let mut artifacts = Vec::new();
    for ((kind, project_dir, artifact_dir), bytes) in found.into_iter().zip(sizes) {
        if bytes == 0 {
            continue;
        }
        let project_name = project_dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("project")
            .to_owned();
        let artifact_name = artifact_dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("artifact")
            .to_owned();
        let project_mtime = project_last_modified(&project_dir, &artifact_name);
        let path_b64 = encode_path(&artifact_dir);
        artifacts.push(ProjectArtifact {
            id: format!("proj:{path_b64}"),
            kind,
            project_name,
            project_path: project_dir.display().to_string(),
            artifact_name,
            artifact_path: artifact_dir.display().to_string(),
            path_b64,
            bytes,
            project_mtime,
        });
    }

    // Sort by project last-modified ascending (stalest projects first), then largest.
    artifacts.sort_by(|left, right| {
        left.project_mtime
            .cmp(&right.project_mtime)
            .then_with(|| right.bytes.cmp(&left.bytes))
            .then_with(|| left.artifact_path.cmp(&right.artifact_path))
    });

    let total_bytes = artifacts.iter().map(|a| a.bytes).sum();
    ProjectSweepResult {
        roots: roots.iter().map(|r| r.display().to_string()).collect(),
        artifacts,
        total_bytes,
        truncated,
        scanned_at: crate::now_rfc3339(),
    }
}

fn walk_projects(
    dir: &Path,
    depth: usize,
    found: &mut Vec<(ProjectArtifactKind, PathBuf, PathBuf)>,
    seen: &mut HashSet<PathBuf>,
    truncated: &mut bool,
) {
    if depth > MAX_SWEEP_DEPTH || *truncated {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };

    let mut subdirs = Vec::new();
    let mut has_package_json = false;
    let mut has_cargo_toml = false;
    let mut has_python_manifest = false;
    let mut has_gradle = false;

    for entry in entries.flatten() {
        let name_os = entry.file_name();
        let name = name_os.to_string_lossy();
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_file() {
            match name.as_ref() {
                "package.json" => has_package_json = true,
                "Cargo.toml" => has_cargo_toml = true,
                "pyproject.toml" | "requirements.txt" | "setup.py" | "Pipfile" => {
                    has_python_manifest = true;
                }
                "build.gradle" | "build.gradle.kts" | "settings.gradle" | "settings.gradle.kts" => {
                    has_gradle = true;
                }
                _ => {}
            }
        } else if ft.is_dir() {
            subdirs.push((name.into_owned(), path));
        }
    }

    let mut artifact_names = HashSet::new();
    for (name, path) in &subdirs {
        let kind = match name.as_str() {
            "node_modules" if has_package_json => Some(ProjectArtifactKind::NodeModules),
            "target" if has_cargo_toml => Some(ProjectArtifactKind::RustTarget),
            ".venv" | "venv" if has_python_manifest => Some(ProjectArtifactKind::PythonVenv),
            ".next" if has_package_json => Some(ProjectArtifactKind::NextBuild),
            "build" if has_gradle => Some(ProjectArtifactKind::GradleBuild),
            _ => None,
        };
        if let Some(kind) = kind {
            artifact_names.insert(name.clone());
            if seen.insert(path.clone()) {
                if found.len() >= MAX_PROJECT_ARTIFACTS {
                    *truncated = true;
                    return;
                }
                found.push((kind, dir.to_path_buf(), path.clone()));
            }
        }
    }

    for (name, path) in subdirs {
        if artifact_names.contains(&name) || should_skip_walk_dir(&name) {
            continue;
        }
        walk_projects(&path, depth + 1, found, seen, truncated);
        if *truncated {
            return;
        }
    }
}

fn should_skip_walk_dir(name: &str) -> bool {
    name.starts_with('.')
        || name.ends_with(".app")
        || name.ends_with(".framework")
        || name.ends_with(".xcarchive")
        || matches!(
            name,
            "node_modules"
                | "target"
                | "Library"
                | "Applications"
                | "System"
                | "AppData"
                | "venv"
                | "__pycache__"
                | "Pods"
                | "Carthage"
                | "vendor"
        )
}

fn project_last_modified(project_dir: &Path, artifact_name: &str) -> i64 {
    let mut latest = super::mtime_secs(project_dir).unwrap_or(0);
    let Ok(entries) = std::fs::read_dir(project_dir) else {
        return latest;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name == artifact_name
            || name == "node_modules"
            || name == "target"
            || name == ".venv"
            || name == ".next"
            || name == "build"
            || name == ".git"
        {
            continue;
        }
        if let Ok(meta) = entry.metadata()
            && let Ok(modified) = meta.modified()
            && let Ok(elapsed) = modified.duration_since(UNIX_EPOCH)
        {
            latest = latest.max(elapsed.as_secs() as i64);
        }
    }
    latest
}

pub fn clean_project_artifacts(
    artifact_paths: &[PathBuf],
    allowed_roots: &[PathBuf],
    mode: DeleteMode,
    confirmed: bool,
    data_dir: &Path,
    user_protected: &[PathBuf],
) -> Result<CleanupResult> {
    if !confirmed {
        return Err(Error::safety("project artifact cleanup was not confirmed"));
    }
    let mut items = Vec::new();
    for path in artifact_paths {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if !matches!(
            name,
            "node_modules" | "target" | ".venv" | "venv" | ".next" | "build"
        ) {
            return Err(Error::safety(format!(
                "refusing to clean non-artifact directory: {}",
                path.display()
            )));
        }
        validate_path_for_cleanup_with_protected(path, allowed_roots, data_dir, user_protected)?;
        let meta = std::fs::symlink_metadata(path)?;
        if !meta.is_dir() {
            continue;
        }
        items.push(CleanupPlanItem {
            node_id: 0,
            path: path.display().to_string(),
            path_b64: encode_path(path),
            category: CleanupCategory::DeveloperArtifacts,
            safety: SafetyLevel::Safe,
            allocated: super::tree_allocated(path),
            is_dir: true,
        });
    }
    let total_allocated = items.iter().map(|i| i.allocated).sum();
    let plan = CleanupPlan {
        token: uuid::Uuid::now_v7().to_string(),
        scan_id: String::new(),
        items,
        total_allocated,
        warnings: Vec::new(),
    };
    match mode {
        DeleteMode::Trash => Ok(trash_paths(&plan)),
        DeleteMode::Permanent => Ok(delete_paths_permanently(&plan)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn sweeps_node_rust_python_next_and_gradle_artifacts_and_cleans_safely() {
        let root = std::env::temp_dir().join(format!("dustbunny-proj-{}", uuid::Uuid::now_v7()));
        let data_dir =
            std::env::temp_dir().join(format!("dustbunny-proj-data-{}", uuid::Uuid::now_v7()));
        fs::create_dir_all(&data_dir).unwrap();

        let web = root.join("web-app");
        fs::create_dir_all(web.join("node_modules/pkg")).unwrap();
        fs::create_dir_all(web.join(".next/cache")).unwrap();
        fs::write(web.join("package.json"), b"{}").unwrap();
        fs::write(web.join("node_modules/pkg/index.js"), vec![1u8; 8192]).unwrap();
        fs::write(web.join(".next/cache/chunk.js"), vec![2u8; 4096]).unwrap();

        let rust_proj = root.join("cli-tool");
        fs::create_dir_all(rust_proj.join("target/debug")).unwrap();
        fs::write(rust_proj.join("Cargo.toml"), b"[package]").unwrap();
        fs::write(rust_proj.join("target/debug/app"), vec![3u8; 16_384]).unwrap();

        let py_proj = root.join("ml-app");
        fs::create_dir_all(py_proj.join(".venv/lib")).unwrap();
        fs::write(py_proj.join("pyproject.toml"), b"[project]").unwrap();
        fs::write(py_proj.join(".venv/lib/mod.py"), vec![4u8; 4096]).unwrap();

        let gradle_proj = root.join("android-app");
        fs::create_dir_all(gradle_proj.join("build/outputs")).unwrap();
        fs::write(gradle_proj.join("build.gradle.kts"), b"plugins {}").unwrap();
        fs::write(gradle_proj.join("build/outputs/app.apk"), vec![5u8; 8192]).unwrap();

        // A random `target` folder without Cargo.toml must NOT be swept.
        let non_rust = root.join("notes/target");
        fs::create_dir_all(&non_rust).unwrap();
        fs::write(non_rust.join("doc.txt"), vec![6u8; 4096]).unwrap();

        let cache = crate::runtimes::shared_size_cache();
        let sweep = sweep_project_artifacts(std::slice::from_ref(&root), Some(&cache));
        assert_eq!(sweep.artifacts.len(), 5);
        let target = rust_proj.join("target");
        let measured = cache.lock().unwrap().get(&target);
        assert!(measured.is_some_and(|bytes| bytes >= 16_384));
        cache.lock().unwrap().insert(&target, 1);
        let again = sweep_project_artifacts(std::slice::from_ref(&root), Some(&cache));
        let cached = again
            .artifacts
            .iter()
            .find(|artifact| artifact.artifact_path == target.display().to_string())
            .map(|artifact| artifact.bytes);
        assert_eq!(
            cached,
            Some(1),
            "an unchanged folder answers from the cache"
        );
        assert!(
            sweep
                .artifacts
                .iter()
                .all(|a| !a.artifact_path.contains("notes/target"))
        );

        let result = clean_project_artifacts(
            &[rust_proj.join("target")],
            std::slice::from_ref(&root),
            DeleteMode::Permanent,
            true,
            &data_dir,
            &[],
        )
        .unwrap();
        assert_eq!(result.removed, 1);
        assert!(!rust_proj.join("target").exists());

        // Rejects non-artifact directory names.
        assert!(
            clean_project_artifacts(
                std::slice::from_ref(&web),
                std::slice::from_ref(&root),
                DeleteMode::Permanent,
                true,
                &data_dir,
                &[],
            )
            .is_err()
        );

        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(data_dir);
    }
}
