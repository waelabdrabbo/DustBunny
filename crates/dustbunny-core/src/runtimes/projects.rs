//! Project-local build artifact sweeper (`node_modules`, Rust `target/`,
//! Python `.venv`, `.next`, Gradle `build/`), sorted by project last-modified
//! time so stale workspaces surface first (kondo / npkill / cargo-sweep pattern).

use crate::cleanup::{
    CleanupCategory, CleanupPlan, CleanupPlanItem, CleanupResult, SafetyLevel,
    delete_paths_permanently, trash_paths, validate_path_for_cleanup_with_protected,
};
use crate::error::{Error, Result};
use crate::runtimes::{SharedSizeCache, SizeCache};
use crate::settings::DeleteMode;
use crate::store::encode_path;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, UNIX_EPOCH};

const MAX_SWEEP_DEPTH: usize = 5;
const MAX_PROJECT_ARTIFACTS: usize = 400;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(60);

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
pub struct ProjectSweepProgress {
    pub phase: String,
    pub current_path: String,
    pub dirs_visited: u64,
    pub artifacts_found: u64,
    pub artifacts_sized: u64,
    pub total_bytes: u64,
    pub roots_done: u64,
    pub roots_total: u64,
    pub elapsed_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectSweepResult {
    pub roots: Vec<String>,
    pub artifacts: Vec<ProjectArtifact>,
    pub total_bytes: u64,
    pub truncated: bool,
    #[serde(default)]
    pub canceled: bool,
    pub scanned_at: String,
}

const FALLBACK_HOME_CANDIDATES: &[&str] = &[
    "Projects",
    "Developer",
    "Code",
    "Workspace",
    "Workspaces",
    "src",
    "repos",
    "Repos",
    "git",
    "dev",
    "Dev",
    "work",
    "Work",
    "Documents",
    "Desktop",
];

pub fn default_project_roots(home: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(home) else {
        return FALLBACK_HOME_CANDIDATES
            .iter()
            .map(|name| home.join(name))
            .filter(|path| path.is_dir())
            .collect();
    };

    let mut ranked: Vec<(u8, String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() || !ft.is_dir() {
            continue;
        }
        let name_os = entry.file_name();
        let name = name_os.to_string_lossy();
        if should_skip_home_dir(&name) {
            continue;
        }
        let tier = home_dir_priority(&name);
        ranked.push((tier, name.to_ascii_lowercase(), entry.path()));
    }

    ranked.sort_by(|left, right| {
        left.0
            .cmp(&right.0)
            .then_with(|| left.1.cmp(&right.1))
            .then_with(|| left.2.cmp(&right.2))
    });
    ranked.into_iter().map(|(_, _, path)| path).collect()
}

fn home_dir_priority(name: &str) -> u8 {
    match name.to_ascii_lowercase().as_str() {
        "projects" | "developer" | "code" | "workspace" | "workspaces" | "src" | "repos"
        | "git" | "dev" | "work" => 0,
        "documents" | "desktop" => 2,
        _ => 1,
    }
}

fn should_skip_home_dir(name: &str) -> bool {
    if should_skip_walk_dir(name) {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".localized")
        || lower.ends_with(".photoslibrary")
        || lower.ends_with(".musiclibrary")
        || lower.ends_with(".tvlibrary")
        || lower.ends_with(".fcpbundle")
        || lower.ends_with(".vmwarevm")
        || lower.ends_with(".pvm")
        || matches!(
            lower.as_str(),
            "applications"
                | "library"
                | "downloads"
                | "movies"
                | "music"
                | "pictures"
                | "public"
                | "videos"
                | "templates"
                | "appdata"
                | "contacts"
                | "favorites"
                | "links"
                | "saved games"
                | "searches"
                | "onedrive"
                | "dropbox"
                | "google drive"
                | "creative cloud files"
                | "orbstack"
                | "parallels"
                | "applications (parallels)"
                | "snap"
                | "miniconda3"
                | "anaconda3"
                | "miniforge3"
                | "mambaforge"
                | "micromamba"
        )
}

/// Find build artifacts under `roots` and size them. A size recorded in
/// `sizes` for an unchanged artifact folder is reused instead of walked.
pub fn sweep_project_artifacts(
    roots: &[PathBuf],
    sizes: Option<&SharedSizeCache>,
) -> ProjectSweepResult {
    sweep_project_artifacts_with_progress(roots, sizes, None, |_| {})
}

pub fn sweep_project_artifacts_with_progress(
    roots: &[PathBuf],
    sizes: Option<&SharedSizeCache>,
    cancel: Option<&AtomicBool>,
    on_progress: impl Fn(ProjectSweepProgress) + Sync,
) -> ProjectSweepResult {
    let started = Instant::now();
    let valid_roots: Vec<&PathBuf> = roots.iter().filter(|r| r.is_dir()).collect();
    let roots_total = valid_roots.len() as u64;
    let mut found: Vec<(ProjectArtifactKind, PathBuf, PathBuf)> = Vec::new();
    let mut seen_artifacts: HashSet<PathBuf> = HashSet::new();
    let mut truncated = false;
    let mut dirs_visited = 0u64;
    let mut last_emit = Instant::now() - PROGRESS_INTERVAL;

    on_progress(ProjectSweepProgress {
        phase: "walking".to_owned(),
        current_path: valid_roots
            .first()
            .map(|r| r.display().to_string())
            .unwrap_or_default(),
        dirs_visited: 0,
        artifacts_found: 0,
        artifacts_sized: 0,
        total_bytes: 0,
        roots_done: 0,
        roots_total,
        elapsed_ms: 0,
    });

    for (root_index, root) in valid_roots.iter().enumerate() {
        if is_canceled(cancel) {
            return canceled_result(roots);
        }
        let mut walk_state = WalkState {
            found: &mut found,
            seen: &mut seen_artifacts,
            truncated: &mut truncated,
            dirs_visited: &mut dirs_visited,
            roots_done: root_index as u64,
            roots_total,
            started,
            last_emit: &mut last_emit,
            cancel,
            on_progress: &on_progress,
        };
        walk_projects(root, 0, &mut walk_state);
        if is_canceled(cancel) {
            return canceled_result(roots);
        }
        let roots_done = (root_index + 1) as u64;
        last_emit = Instant::now();
        on_progress(ProjectSweepProgress {
            phase: "walking".to_owned(),
            current_path: root.display().to_string(),
            dirs_visited,
            artifacts_found: found.len() as u64,
            artifacts_sized: 0,
            total_bytes: 0,
            roots_done,
            roots_total,
            elapsed_ms: started.elapsed().as_millis() as u64,
        });
        if truncated {
            break;
        }
    }

    if is_canceled(cancel) {
        return canceled_result(roots);
    }

    let artifacts_found = found.len() as u64;
    let artifacts_sized = AtomicU64::new(0);
    let measured_bytes = AtomicU64::new(0);
    let sizing_gate = Mutex::new(Instant::now() - PROGRESS_INTERVAL);

    if artifacts_found > 0 {
        on_progress(ProjectSweepProgress {
            phase: "sizing".to_owned(),
            current_path: found[0].2.display().to_string(),
            dirs_visited,
            artifacts_found,
            artifacts_sized: 0,
            total_bytes: 0,
            roots_done: roots_total,
            roots_total,
            elapsed_ms: started.elapsed().as_millis() as u64,
        });
    }

    let sizes: Vec<u64> = super::map_bounded(&found, |(_, _, artifact)| {
        if is_canceled(cancel) {
            return 0;
        }
        let size = if let Some(cached) = sizes.and_then(|sizes| sizes.lock().ok()?.get(artifact)) {
            cached
        } else {
            let stamp = SizeCache::mtime_stamp(artifact);
            let Some(measured) = super::tree_allocated_cancelable(artifact, cancel) else {
                return 0;
            };
            if let Some(sizes) = sizes
                && let Ok(mut sizes) = sizes.lock()
            {
                sizes.insert(artifact, stamp, measured);
            }
            measured
        };
        let done = artifacts_sized.fetch_add(1, Ordering::Relaxed) + 1;
        let bytes = measured_bytes.fetch_add(size, Ordering::Relaxed) + size;
        if let Ok(mut last) = sizing_gate.lock()
            && (done == artifacts_found || last.elapsed() >= PROGRESS_INTERVAL)
        {
            *last = Instant::now();
            on_progress(ProjectSweepProgress {
                phase: "sizing".to_owned(),
                current_path: artifact.display().to_string(),
                dirs_visited,
                artifacts_found,
                artifacts_sized: done,
                total_bytes: bytes,
                roots_done: roots_total,
                roots_total,
                elapsed_ms: started.elapsed().as_millis() as u64,
            });
        }
        size
    });

    if is_canceled(cancel) {
        return canceled_result(roots);
    }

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
        canceled: false,
        scanned_at: crate::now_rfc3339(),
    }
}

fn is_canceled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|flag| flag.load(Ordering::Relaxed))
}

fn canceled_result(roots: &[PathBuf]) -> ProjectSweepResult {
    ProjectSweepResult {
        roots: roots.iter().map(|r| r.display().to_string()).collect(),
        artifacts: Vec::new(),
        total_bytes: 0,
        truncated: false,
        canceled: true,
        scanned_at: crate::now_rfc3339(),
    }
}

struct WalkState<'a, F: Fn(ProjectSweepProgress)> {
    found: &'a mut Vec<(ProjectArtifactKind, PathBuf, PathBuf)>,
    seen: &'a mut HashSet<PathBuf>,
    truncated: &'a mut bool,
    dirs_visited: &'a mut u64,
    roots_done: u64,
    roots_total: u64,
    started: Instant,
    last_emit: &'a mut Instant,
    cancel: Option<&'a AtomicBool>,
    on_progress: &'a F,
}

fn walk_projects<F: Fn(ProjectSweepProgress)>(
    dir: &Path,
    depth: usize,
    state: &mut WalkState<'_, F>,
) {
    if depth > MAX_SWEEP_DEPTH || *state.truncated || is_canceled(state.cancel) {
        return;
    }
    *state.dirs_visited += 1;
    if state.last_emit.elapsed() >= PROGRESS_INTERVAL {
        *state.last_emit = Instant::now();
        (state.on_progress)(ProjectSweepProgress {
            phase: "walking".to_owned(),
            current_path: dir.display().to_string(),
            dirs_visited: *state.dirs_visited,
            artifacts_found: state.found.len() as u64,
            artifacts_sized: 0,
            total_bytes: 0,
            roots_done: state.roots_done,
            roots_total: state.roots_total,
            elapsed_ms: state.started.elapsed().as_millis() as u64,
        });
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
            if state.seen.insert(path.clone()) {
                if state.found.len() >= MAX_PROJECT_ARTIFACTS {
                    *state.truncated = true;
                    return;
                }
                state.found.push((kind, dir.to_path_buf(), path.clone()));
            }
        }
    }

    for (name, path) in subdirs {
        if artifact_names.contains(&name) || should_skip_walk_dir(&name) {
            continue;
        }
        walk_projects(&path, depth + 1, state);
        if *state.truncated || is_canceled(state.cancel) {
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
            resolved_b64: String::new(),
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
        blocked: Vec::new(),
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
        cache
            .lock()
            .unwrap()
            .insert(&target, SizeCache::mtime_stamp(&target), 1);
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

    #[test]
    fn default_roots_include_projects_directly_under_home_and_skip_system_dirs() {
        let home = std::env::temp_dir().join(format!("dustbunny-home-{}", uuid::Uuid::now_v7()));
        for dir in [
            "DustBunny",
            "Projects",
            "Documents",
            "Desktop",
            "Downloads",
            "Library",
            "Pictures",
            "Movies",
            "Music",
            "Public",
            "OrbStack",
            "miniconda3",
            ".cache",
            "Tool.app",
            "Virtual Machines.localized",
        ] {
            fs::create_dir_all(home.join(dir)).unwrap();
        }
        fs::write(home.join("README.md"), b"note").unwrap();

        let roots = default_project_roots(&home);
        let names: Vec<String> = roots
            .iter()
            .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_owned))
            .collect();
        assert_eq!(names, vec!["Projects", "DustBunny", "Desktop", "Documents"]);

        fs::create_dir_all(home.join("DustBunny/target/debug")).unwrap();
        fs::write(home.join("DustBunny/Cargo.toml"), b"[package]").unwrap();
        fs::write(home.join("DustBunny/target/debug/bin"), vec![1u8; 8192]).unwrap();

        let sweep = sweep_project_artifacts(&roots, None);
        assert_eq!(sweep.artifacts.len(), 1);
        assert_eq!(sweep.artifacts[0].project_name, "DustBunny");
        assert_eq!(sweep.artifacts[0].kind, ProjectArtifactKind::RustTarget);

        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn emits_progress_and_honors_cancellation() {
        let root = std::env::temp_dir().join(format!("dustbunny-prog-{}", uuid::Uuid::now_v7()));
        let app = root.join("app");
        fs::create_dir_all(app.join("node_modules/pkg")).unwrap();
        fs::write(app.join("package.json"), b"{}").unwrap();
        fs::write(app.join("node_modules/pkg/index.js"), vec![1u8; 8192]).unwrap();

        let events = Mutex::new(Vec::new());
        let sweep =
            sweep_project_artifacts_with_progress(std::slice::from_ref(&root), None, None, |ev| {
                events.lock().unwrap().push(ev);
            });
        assert!(!sweep.canceled);
        assert_eq!(sweep.artifacts.len(), 1);
        let recorded = events.lock().unwrap();
        assert!(recorded.iter().any(|ev| ev.phase == "walking"));
        assert!(
            recorded
                .iter()
                .any(|ev| ev.phase == "sizing" && ev.artifacts_sized == 1)
        );

        let cancel = AtomicBool::new(true);
        let stopped = sweep_project_artifacts_with_progress(
            std::slice::from_ref(&root),
            None,
            Some(&cancel),
            |_| {},
        );
        assert!(stopped.canceled);
        assert!(stopped.artifacts.is_empty());

        let _ = fs::remove_dir_all(root);
    }
}
