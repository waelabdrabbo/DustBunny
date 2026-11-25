//! Installed-application inventory, footprint discovery, and reviewed
//! uninstall/reset plans.
//!
//! Discovery is driven by [`AppEnvironment`], so the platform root tables and
//! catalogs can be exercised with synthetic macOS, Windows, and Linux profiles.
//! Companion paths match an exact bundle id, package id, or installer-derived
//! folder name; a display name is never matched as a substring.

use crate::cleanup::{
    CleanupCategory, CleanupPlan, CleanupPlanItem, CleanupResult, SafetyLevel,
    delete_paths_permanently, trash_paths, validate_path_for_cleanup,
};
use crate::cleanup_env::{KnownDirs, PlatformKind, path_is_under};
use crate::error::{Error, Result};
use crate::paths::OsBytes;
use crate::settings::DeleteMode;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppArtifactKind {
    Bundle,
    Support,
    Cache,
    Container,
    Preferences,
    Logs,
    SavedState,
    LaunchAgent,
    Other,
}

impl AppArtifactKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bundle => "bundle",
            Self::Support => "support",
            Self::Cache => "cache",
            Self::Container => "container",
            Self::Preferences => "preferences",
            Self::Logs => "logs",
            Self::SavedState => "saved_state",
            Self::LaunchAgent => "launch_agent",
            Self::Other => "other",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppActionMode {
    Uninstall,
    Reset,
}

impl AppActionMode {
    pub fn category(self) -> &'static str {
        match self {
            Self::Uninstall => "app_uninstall",
            Self::Reset => "app_reset",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppArtifact {
    pub path: String,
    pub path_b64: String,
    pub kind: AppArtifactKind,
    pub allocated: u64,
    pub safety: SafetyLevel,
    pub default_selected: bool,
    pub shared_with: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InstalledAppRecord {
    pub id: String,
    pub name: String,
    pub version: Option<String>,
    pub publisher: Option<String>,
    pub install_path: String,
    pub source: String,
    pub last_used: Option<i64>,
    pub bundle_bytes: u64,
    pub data_bytes: u64,
    pub total_bytes: u64,
    pub running: bool,
    pub protected: bool,
    #[serde(default)]
    pub sizes_pending: bool,
    #[serde(skip)]
    pub icon_hint: Option<String>,
    pub artifacts: Vec<AppArtifact>,
}

/// Persistent path-size cache keyed by canonical path string and mtime seconds
/// so subsequent opens skip walking unchanged companion directories.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AppSizeCache {
    entries: HashMap<String, CachedPathSize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct CachedPathSize {
    mtime_secs: i64,
    allocated: u64,
}

impl AppSizeCache {
    const RELATIVE_PATH: &'static str = "apps/size-cache.json";

    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join(Self::RELATIVE_PATH);
        let Ok(bytes) = std::fs::read(&path) else {
            return Self::default();
        };
        serde_json::from_slice(&bytes).unwrap_or_default()
    }

    pub fn save(&self, data_dir: &Path) -> Result<()> {
        let path = data_dir.join(Self::RELATIVE_PATH);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let encoded = serde_json::to_vec(self)?;
        let temp = path.with_extension("json.tmp");
        std::fs::write(&temp, encoded)?;
        std::fs::rename(&temp, &path)?;
        Ok(())
    }

    pub fn get(&self, path: &Path) -> Option<u64> {
        let mtime_secs = path_mtime_secs(path)?;
        let key = path.to_string_lossy();
        let entry = self.entries.get(key.as_ref())?;
        (entry.mtime_secs == mtime_secs).then_some(entry.allocated)
    }

    pub fn insert(&mut self, path: &Path, allocated: u64) {
        let Some(mtime_secs) = path_mtime_secs(path) else {
            return;
        };
        self.entries.insert(
            path.to_string_lossy().into_owned(),
            CachedPathSize {
                mtime_secs,
                allocated,
            },
        );
    }

    pub fn retain_existing_paths(&mut self, active: &HashSet<String>) {
        self.entries.retain(|key, _| active.contains(key));
    }
}

fn path_mtime_secs(path: &Path) -> Option<i64> {
    let modified = std::fs::symlink_metadata(path).ok()?.modified().ok()?;
    let duration = modified
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs() as i64)
        .or_else(|| {
            std::time::UNIX_EPOCH
                .duration_since(modified)
                .ok()
                .map(|d| -(d.as_secs() as i64))
        })?;
    Some(duration)
}

pub struct FastAppsResult {
    pub records: Vec<InstalledAppRecord>,
    pub pending_paths: Vec<PathBuf>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppPlanItem {
    pub path: String,
    pub path_b64: String,
    pub kind: AppArtifactKind,
    pub safety: SafetyLevel,
    pub allocated: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppActionPlan {
    pub token: String,
    pub app_id: String,
    pub mode: AppActionMode,
    pub items: Vec<AppPlanItem>,
    pub total_allocated: u64,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug)]
struct AppCatalogEntry {
    id: String,
    name: String,
    version: Option<String>,
    publisher: Option<String>,
    install_path: String,
    source: String,
    folder_names: Vec<String>,
    icon_hint: Option<String>,
}

/// The platform roots and metadata catalogs an application inventory is read
/// from. The host fills it from [`AppEnvironment::discover`]; tests fill it
/// with fixtures.
#[derive(Clone, Debug)]
pub struct AppEnvironment {
    platform: PlatformKind,
    home: Option<PathBuf>,
    app_roots: Vec<PathBuf>,
    library: Option<PathBuf>,
    desktop_dirs: Vec<PathBuf>,
    flatpak_app_dirs: Vec<PathBuf>,
    snap_dir: Option<PathBuf>,
    cache: Option<PathBuf>,
    config: Option<PathBuf>,
    data: Option<PathBuf>,
    data_local: Option<PathBuf>,
    state: Option<PathBuf>,
    program_data: Option<PathBuf>,
    catalog: Vec<AppCatalogEntry>,
    running: RunningApps,
    last_used: HashMap<String, i64>,
}

impl Default for AppEnvironment {
    fn default() -> Self {
        Self {
            platform: PlatformKind::current(),
            home: None,
            app_roots: Vec::new(),
            library: None,
            desktop_dirs: Vec::new(),
            flatpak_app_dirs: Vec::new(),
            snap_dir: None,
            cache: None,
            config: None,
            data: None,
            data_local: None,
            state: None,
            program_data: None,
            catalog: Vec::new(),
            running: RunningApps::default(),
            last_used: HashMap::new(),
        }
    }
}

impl AppEnvironment {
    pub fn discover() -> Self {
        let known = KnownDirs::discover();
        let platform = PlatformKind::current();
        let (running, mut environment) = std::thread::scope(|scope| {
            let running_handle = scope.spawn(RunningApps::discover);
            let mut environment = Self {
                platform,
                home: known.home.clone(),
                cache: known.cache.clone(),
                config: known.config.clone(),
                data: known.data.clone(),
                data_local: known.data_local.clone(),
                state: known.state.clone(),
                program_data: known.program_data.clone(),
                ..Self::default()
            };
            match environment.platform {
                PlatformKind::Macos => discover_macos_host(&mut environment, &known),
                PlatformKind::Linux => discover_linux_host(&mut environment, &known),
                PlatformKind::Windows => discover_windows_host(&mut environment),
            }
            let running = running_handle.join().unwrap_or_default();
            (running, environment)
        });
        environment.running = running;
        environment
    }

    /// Every root a companion artifact of this profile can live under. Bundle
    /// paths are validated against their own parent instead.
    fn cleanup_roots(&self) -> Vec<PathBuf> {
        let mut roots = Vec::new();
        match self.platform {
            PlatformKind::Macos => {
                if let Some(library) = self.library.as_deref() {
                    for relative in [
                        "Application Support",
                        "Caches",
                        "Containers",
                        "Group Containers",
                        "Preferences",
                        "Saved Application State",
                        "Logs",
                        "LaunchAgents",
                        "HTTPStorages",
                        "WebKit",
                    ] {
                        roots.push(library.join(relative));
                    }
                }
            }
            PlatformKind::Linux => {
                for root in [&self.cache, &self.config, &self.data, &self.state]
                    .into_iter()
                    .flatten()
                {
                    roots.push(root.clone());
                }
                if let Some(home) = self.home.as_deref() {
                    roots.push(home.join(".var").join("app"));
                    roots.push(home.join("snap"));
                }
            }
            PlatformKind::Windows => {
                for root in [&self.config, &self.data_local, &self.program_data]
                    .into_iter()
                    .flatten()
                {
                    roots.push(root.clone());
                }
            }
        }
        roots.retain(|root| !root.as_os_str().is_empty());
        roots
    }
}

#[derive(Clone, Debug, Default)]
pub struct RunningApps {
    executables: Vec<PathBuf>,
}

impl RunningApps {
    pub fn from_executables(executables: impl IntoIterator<Item = PathBuf>) -> Self {
        Self {
            executables: executables.into_iter().collect(),
        }
    }

    fn discover() -> Self {
        use sysinfo::{ProcessRefreshKind, RefreshKind, UpdateKind};
        let system = sysinfo::System::new_with_specifics(
            RefreshKind::nothing()
                .with_processes(ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet)),
        );
        Self::from_executables(
            system
                .processes()
                .values()
                .filter_map(|process| process.exe().map(Path::to_path_buf)),
        )
    }

    pub fn is_running(&self, install_path: &str) -> bool {
        let install_path = install_path.trim();
        if install_path.is_empty() {
            return false;
        }
        let install = Path::new(install_path);
        self.executables
            .iter()
            .any(|executable| path_is_under(executable, install))
    }
}

/// List every application the host can see, including the Spotlight
/// last-used stamp and physical bundle sizes when macOS provides them.
pub fn list_apps() -> Vec<InstalledAppRecord> {
    let mut cache = AppSizeCache::default();
    let mut fast = discover_apps_fast(&cache);
    if !fast.pending_paths.is_empty() {
        finish_pending_sizes(&mut fast.records, &fast.pending_paths, &mut cache);
    }
    fast.records
}

/// Fast initial inventory: discovers apps, companion paths, running status,
/// batched macOS Spotlight metadata (last-used + physical bundle size), and
/// mtime-validated cached sizes without walking uncached directories.
pub fn discover_apps_fast(cache: &AppSizeCache) -> FastAppsResult {
    let environment = AppEnvironment::discover();
    discover_apps_fast_with(&environment, cache, true)
}

pub fn discover_apps_fast_with(
    environment: &AppEnvironment,
    cache: &AppSizeCache,
    use_spotlight: bool,
) -> FastAppsResult {
    let records = match environment.platform {
        PlatformKind::Macos => collect_macos_records(environment),
        PlatformKind::Windows => collect_windows_records(environment),
        PlatformKind::Linux => collect_linux_records(environment),
    };
    finalize_fast(records, environment, cache, use_spotlight)
}

/// Measure any uncached artifact paths from [`discover_apps_fast`], updating
/// both the records and the persistent size cache.
pub fn finish_pending_sizes(
    records: &mut [InstalledAppRecord],
    pending_paths: &[PathBuf],
    cache: &mut AppSizeCache,
) {
    if pending_paths.is_empty() {
        for record in records.iter_mut() {
            record.sizes_pending = false;
        }
        return;
    }
    let measured = measure_paths(pending_paths);
    let mut by_path: HashMap<String, u64> = HashMap::with_capacity(pending_paths.len());
    for (path, allocated) in pending_paths.iter().zip(measured) {
        cache.insert(path, allocated);
        by_path.insert(path.display().to_string(), allocated);
    }
    for record in records.iter_mut() {
        let mut updated = false;
        for artifact in &mut record.artifacts {
            if let Some(&allocated) = by_path.get(&artifact.path) {
                artifact.allocated = allocated;
                updated = true;
            }
        }
        if updated || record.sizes_pending {
            recompute_totals(record);
            record.sizes_pending = false;
        }
    }
    let active: HashSet<String> = records
        .iter()
        .flat_map(|record| {
            record
                .artifacts
                .iter()
                .map(|artifact| artifact.path.clone())
        })
        .collect();
    cache.retain_existing_paths(&active);
}

/// Measure any pending artifact sizes on a single app record on demand (for
/// example when opening the review dialog before background sizing finishes).
pub fn measure_single_app(record: &mut InstalledAppRecord, cache: &mut AppSizeCache) {
    if !record.sizes_pending {
        return;
    }
    let pending: Vec<PathBuf> = record
        .artifacts
        .iter()
        .filter(|artifact| artifact.allocated == 0)
        .map(|artifact| PathBuf::from(&artifact.path))
        .collect();
    if pending.is_empty() {
        record.sizes_pending = false;
        return;
    }
    let measured = measure_paths(&pending);
    for (path, allocated) in pending.iter().zip(measured) {
        cache.insert(path, allocated);
        let display = path.display().to_string();
        for artifact in &mut record.artifacts {
            if artifact.path == display {
                artifact.allocated = allocated;
            }
        }
    }
    recompute_totals(record);
    record.sizes_pending = false;
}

/// Re-check the live running and protected flags for one app without scanning
/// every installed application on the system.
pub fn refresh_app_status(record: &mut InstalledAppRecord) {
    let running = RunningApps::discover();
    record.running = running.is_running(&record.install_path);
    record.protected = is_protected_app(&record.install_path, &record.id, &record.name);
}

pub fn list_apps_with(environment: &AppEnvironment) -> Vec<InstalledAppRecord> {
    let mut cache = AppSizeCache::default();
    let mut fast = discover_apps_fast_with(environment, &cache, false);
    if !fast.pending_paths.is_empty() {
        finish_pending_sizes(&mut fast.records, &fast.pending_paths, &mut cache);
    }
    fast.records
}

pub fn plan_app_action(
    app: &InstalledAppRecord,
    mode: AppActionMode,
    selected_paths_b64: &[String],
) -> Result<AppActionPlan> {
    check_app_action(app)?;
    let mut seen = HashSet::with_capacity(selected_paths_b64.len());
    let mut items = Vec::with_capacity(selected_paths_b64.len());
    let mut warnings = Vec::new();
    for encoded in selected_paths_b64 {
        let artifact = app
            .artifacts
            .iter()
            .find(|artifact| &artifact.path_b64 == encoded)
            .ok_or_else(|| {
                Error::safety(format!("the selection does not belong to {}", app.name))
            })?;
        if !seen.insert(artifact.path_b64.clone()) {
            continue;
        }
        if mode == AppActionMode::Reset && artifact.kind == AppArtifactKind::Bundle {
            continue;
        }
        if !artifact.shared_with.is_empty() {
            warnings.push(format!(
                "{} is shared with {}.",
                artifact.path,
                artifact.shared_with.join(", ")
            ));
        }
        items.push(AppPlanItem {
            path: artifact.path.clone(),
            path_b64: artifact.path_b64.clone(),
            kind: artifact.kind,
            safety: artifact.safety,
            allocated: artifact.allocated,
        });
    }
    let total_allocated = items
        .iter()
        .fold(0u64, |total, item| total.saturating_add(item.allocated));
    Ok(AppActionPlan {
        token: uuid::Uuid::now_v7().to_string(),
        app_id: app.id.clone(),
        mode,
        items,
        total_allocated,
        warnings,
    })
}

/// Validate and execute a stored plan against the live filesystem. The app
/// record is re-checked so a process that started after planning still blocks
/// the action.
pub fn execute_app_action(
    environment: &AppEnvironment,
    app: &InstalledAppRecord,
    plan: &AppActionPlan,
    mode: DeleteMode,
    confirmed: bool,
    data_dir: &Path,
) -> Result<CleanupResult> {
    check_app_action(app)?;
    if mode == DeleteMode::Permanent && !confirmed {
        return Err(Error::safety("permanent deletion was not confirmed"));
    }
    let roots = action_roots(environment, plan);
    let mut items = Vec::with_capacity(plan.items.len());
    for item in &plan.items {
        let path = plan_item_path(item);
        validate_path_for_cleanup(&path, &roots, data_dir)?;
        items.push(CleanupPlanItem {
            node_id: 0,
            path: item.path.clone(),
            path_b64: item.path_b64.clone(),
            category: CleanupCategory::AppLeftovers,
            safety: item.safety,
            allocated: item.allocated,
            is_dir: std::fs::symlink_metadata(&path)
                .map(|metadata| metadata.is_dir())
                .unwrap_or(true),
        });
    }
    let cleanup_plan = CleanupPlan {
        token: plan.token.clone(),
        scan_id: String::new(),
        items,
        total_allocated: plan.total_allocated,
        warnings: plan.warnings.clone(),
    };
    let result = match mode {
        DeleteMode::Trash => trash_paths(&cleanup_plan),
        DeleteMode::Permanent => delete_paths_permanently(&cleanup_plan),
    };
    if let Err(err) = append_action_journal(data_dir, plan, mode, &result) {
        tracing::warn!(?err, "cannot write app action journal entry");
    }
    Ok(result)
}

fn check_app_action(app: &InstalledAppRecord) -> Result<()> {
    if app.protected {
        return Err(Error::safety(format!(
            "{} is a protected system application",
            app.name
        )));
    }
    if app.running {
        return Err(Error::Busy(format!(
            "{} is running; quit it before uninstalling or resetting",
            app.name
        )));
    }
    Ok(())
}

fn action_roots(environment: &AppEnvironment, plan: &AppActionPlan) -> Vec<PathBuf> {
    let mut roots = environment.cleanup_roots();
    for item in &plan.items {
        if item.kind != AppArtifactKind::Bundle {
            continue;
        }
        if let Some(parent) = plan_item_path(item).parent() {
            roots.push(parent.to_path_buf());
        }
    }
    let mut seen = HashSet::new();
    roots.retain(|root| seen.insert(crate::paths::path_key(root)));
    roots
}

/// Append the executed app action as one cleanup-journal session so the
/// existing activity and history views include it.
fn append_action_journal(
    data_root: &Path,
    plan: &AppActionPlan,
    mode: DeleteMode,
    result: &CleanupResult,
) -> Result<()> {
    use std::io::Write;
    let directory = data_root.join("cleanup");
    std::fs::create_dir_all(&directory)?;
    let path = directory.join("journal.jsonl");
    let items: Vec<serde_json::Value> = plan
        .items
        .iter()
        .map(|item| {
            serde_json::json!({
                "path": item.path,
                "category": serde_json::Value::Null,
                "allocated": item.allocated,
            })
        })
        .collect();
    let entry = serde_json::json!({
        "at": crate::now_rfc3339(),
        "scan_id": "",
        "token": plan.token,
        "items": items,
        "mode": match mode {
            DeleteMode::Trash => "trash",
            DeleteMode::Permanent => "permanent",
        },
        "category": plan.mode.category(),
        "removed": result.removed,
        "failed": result.failed,
        "bytes": result.bytes,
        "errors": result.errors,
    });
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(file, "{entry}")?;
    Ok(())
}

fn discover_macos_host(environment: &mut AppEnvironment, known: &KnownDirs) {
    environment.app_roots.push(PathBuf::from("/Applications"));
    if let Some(home) = known.home.as_deref() {
        environment.app_roots.push(home.join("Applications"));
        environment.library = Some(home.join("Library"));
    }
}

fn discover_linux_host(environment: &mut AppEnvironment, known: &KnownDirs) {
    if let Some(data) = known.data.as_deref() {
        environment.desktop_dirs.push(data.join("applications"));
        environment
            .flatpak_app_dirs
            .push(data.join("flatpak").join("app"));
        environment.desktop_dirs.push(
            data.join("flatpak")
                .join("exports")
                .join("share")
                .join("applications"),
        );
    }
    let mut data_dirs: Vec<PathBuf> = std::env::var_os("XDG_DATA_DIRS")
        .map(|value| std::env::split_paths(&value).collect())
        .unwrap_or_default();
    if data_dirs.is_empty() {
        data_dirs = vec![
            PathBuf::from("/usr/local/share"),
            PathBuf::from("/usr/share"),
        ];
    }
    for directory in &data_dirs {
        environment
            .desktop_dirs
            .push(directory.join("applications"));
    }
    environment
        .desktop_dirs
        .push(PathBuf::from("/var/lib/flatpak/exports/share/applications"));
    environment
        .desktop_dirs
        .push(PathBuf::from("/var/lib/snapd/desktop/applications"));
    environment
        .flatpak_app_dirs
        .push(PathBuf::from("/var/lib/flatpak/app"));
    if let Some(home) = known.home.as_deref() {
        environment.snap_dir = Some(home.join("snap"));
    }
}

fn discover_windows_host(environment: &mut AppEnvironment) {
    if environment.program_data.is_none() {
        environment.program_data = std::env::var_os("ProgramData").map(PathBuf::from);
    }
    environment.catalog = windows_registry_catalog();
}

fn collect_macos_records(environment: &AppEnvironment) -> Vec<InstalledAppRecord> {
    let bundles: Vec<MacBundle> = collect_app_bundles(environment)
        .iter()
        .filter_map(|path| read_bundle(path))
        .collect();
    let installed: Vec<(String, String)> = bundles
        .iter()
        .map(|bundle| (bundle.id.clone(), bundle.name.clone()))
        .collect();
    let library = environment.library.as_deref();
    let group_containers = library
        .map(|library| directory_names(&library.join("Group Containers")))
        .unwrap_or_default();
    let launch_agents = library
        .map(|library| directory_names(&library.join("LaunchAgents")))
        .unwrap_or_default();
    let mut records = Vec::with_capacity(bundles.len());
    for bundle in &bundles {
        let mut artifacts = Vec::new();
        push_artifact(
            &mut artifacts,
            bundle.path.clone(),
            AppArtifactKind::Bundle,
            Vec::new(),
        );
        if let Some(library) = library {
            let join = |parts: &[&str]| {
                let mut path = library.to_path_buf();
                for part in parts {
                    path.push(part);
                }
                path
            };
            let push_existing = |artifacts: &mut Vec<AppArtifact>,
                                 parts: &[&str],
                                 kind: AppArtifactKind,
                                 shared_with: Vec<String>| {
                let path = join(parts);
                if path.exists() {
                    push_artifact(artifacts, path, kind, shared_with);
                }
            };
            push_existing(
                &mut artifacts,
                &["Application Support", &bundle.id],
                AppArtifactKind::Support,
                Vec::new(),
            );
            push_existing(
                &mut artifacts,
                &["Caches", &bundle.id],
                AppArtifactKind::Cache,
                Vec::new(),
            );
            push_existing(
                &mut artifacts,
                &["Containers", &bundle.id],
                AppArtifactKind::Container,
                Vec::new(),
            );
            push_existing(
                &mut artifacts,
                &["Preferences", &format!("{}.plist", bundle.id)],
                AppArtifactKind::Preferences,
                Vec::new(),
            );
            push_existing(
                &mut artifacts,
                &[
                    "Saved Application State",
                    &format!("{}.savedState", bundle.id),
                ],
                AppArtifactKind::SavedState,
                Vec::new(),
            );
            push_existing(
                &mut artifacts,
                &["Logs", &bundle.name],
                AppArtifactKind::Logs,
                Vec::new(),
            );
            push_existing(
                &mut artifacts,
                &["HTTPStorages", &bundle.id],
                AppArtifactKind::Cache,
                Vec::new(),
            );
            push_existing(
                &mut artifacts,
                &["WebKit", &bundle.id],
                AppArtifactKind::Cache,
                Vec::new(),
            );
            for container in &group_containers {
                if !bundle_id_in_name(container, &bundle.id) {
                    continue;
                }
                let shared_with: Vec<String> = installed
                    .iter()
                    .filter(|(id, _)| id != &bundle.id && bundle_id_in_name(container, id))
                    .map(|(_, name)| name.clone())
                    .collect();
                push_existing(
                    &mut artifacts,
                    &["Group Containers", container],
                    AppArtifactKind::Container,
                    shared_with,
                );
            }
            for agent in &launch_agents {
                let stem = agent.strip_suffix(".plist").unwrap_or(agent);
                if stem == bundle.id || stem.starts_with(&bundle.id) {
                    push_existing(
                        &mut artifacts,
                        &["LaunchAgents", agent],
                        AppArtifactKind::LaunchAgent,
                        Vec::new(),
                    );
                }
            }
        }
        records.push(InstalledAppRecord {
            id: bundle.id.clone(),
            name: bundle.name.clone(),
            version: bundle.version.clone(),
            publisher: None,
            install_path: bundle.path.display().to_string(),
            source: "app_bundle".to_owned(),
            last_used: None,
            bundle_bytes: 0,
            data_bytes: 0,
            total_bytes: 0,
            running: false,
            protected: false,
            sizes_pending: false,
            icon_hint: None,
            artifacts,
        });
    }
    records
}

fn collect_windows_records(environment: &AppEnvironment) -> Vec<InstalledAppRecord> {
    let mut records = Vec::new();
    for entry in &environment.catalog {
        let install = Path::new(&entry.install_path);
        let mut artifacts = Vec::new();
        if !entry.install_path.trim().is_empty() && install.exists() {
            push_artifact(
                &mut artifacts,
                PathBuf::from(&entry.install_path),
                AppArtifactKind::Bundle,
                Vec::new(),
            );
        }
        for root in [
            environment.config.as_deref(),
            environment.data_local.as_deref(),
            environment.program_data.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            for name in &entry.folder_names {
                let path = root.join(name);
                if path.exists() {
                    push_artifact(&mut artifacts, path, AppArtifactKind::Support, Vec::new());
                }
            }
        }
        records.push(InstalledAppRecord {
            id: entry.id.clone(),
            name: entry.name.clone(),
            version: entry.version.clone(),
            publisher: entry.publisher.clone(),
            install_path: entry.install_path.clone(),
            source: entry.source.clone(),
            last_used: None,
            bundle_bytes: 0,
            data_bytes: 0,
            total_bytes: 0,
            running: false,
            protected: false,
            sizes_pending: false,
            icon_hint: entry.icon_hint.clone(),
            artifacts,
        });
    }
    if let Some(packages) = environment
        .data_local
        .as_deref()
        .map(|local| local.join("Packages"))
    {
        for package in child_directories(&packages) {
            let Some(file_name) = package.file_name().and_then(OsStr::to_str) else {
                continue;
            };
            let family = file_name.split('_').next().unwrap_or(file_name).to_owned();
            let mut artifacts = Vec::new();
            push_artifact(
                &mut artifacts,
                package.clone(),
                AppArtifactKind::Bundle,
                Vec::new(),
            );
            for (name, kind) in [
                ("LocalCache", AppArtifactKind::Cache),
                ("LocalState", AppArtifactKind::Support),
                ("RoamingState", AppArtifactKind::Support),
                ("Settings", AppArtifactKind::Preferences),
                ("SystemAppData", AppArtifactKind::Other),
            ] {
                let path = package.join(name);
                if path.exists() {
                    push_artifact(&mut artifacts, path, kind, Vec::new());
                }
            }
            records.push(InstalledAppRecord {
                id: file_name.to_owned(),
                name: family,
                version: None,
                publisher: None,
                install_path: package.display().to_string(),
                source: "msix".to_owned(),
                last_used: None,
                bundle_bytes: 0,
                data_bytes: 0,
                total_bytes: 0,
                running: false,
                protected: false,
                sizes_pending: false,
                icon_hint: None,
                artifacts,
            });
        }
    }
    records
}

fn collect_linux_records(environment: &AppEnvironment) -> Vec<InstalledAppRecord> {
    let mut apps: Vec<LinuxApp> = Vec::new();
    let mut seen = HashSet::new();
    for directory in &environment.desktop_dirs {
        for (path, entry) in read_desktop_entries(directory) {
            if entry.no_display || entry.hidden {
                continue;
            }
            let stem = path
                .file_stem()
                .and_then(OsStr::to_str)
                .unwrap_or_default()
                .to_owned();
            if stem.is_empty() {
                continue;
            }
            let exec = entry.exec.as_deref();
            let (id, source) = if let Some(id) = exec.and_then(flatpak_identity) {
                (id, "flatpak")
            } else if let Some(name) = exec.and_then(snap_identity) {
                (name, "snap")
            } else {
                (stem, "desktop")
            };
            if id.is_empty() || !seen.insert(id.clone()) {
                continue;
            }
            let name = entry.name.clone().unwrap_or_else(|| id.clone());
            apps.push(LinuxApp {
                install_path: String::new(),
                id,
                name,
                source: source.to_owned(),
                exec: exec.map(str::to_owned),
                icon: entry.icon.clone(),
            });
        }
    }
    for directory in &environment.flatpak_app_dirs {
        for path in child_directories(directory) {
            let Some(id) = path.file_name().and_then(OsStr::to_str).map(str::to_owned) else {
                continue;
            };
            if seen.insert(id.clone()) {
                apps.push(LinuxApp {
                    name: id.clone(),
                    id,
                    source: "flatpak".to_owned(),
                    exec: None,
                    install_path: String::new(),
                    icon: None,
                });
            }
        }
    }
    if let Some(snap_dir) = environment.snap_dir.as_deref() {
        for path in child_directories(snap_dir) {
            let Some(id) = path.file_name().and_then(OsStr::to_str).map(str::to_owned) else {
                continue;
            };
            if seen.insert(id.clone()) {
                apps.push(LinuxApp {
                    name: id.clone(),
                    id,
                    source: "snap".to_owned(),
                    exec: None,
                    install_path: String::new(),
                    icon: None,
                });
            }
        }
    }
    let mut records = Vec::with_capacity(apps.len());
    for app in apps {
        let mut artifacts = Vec::new();
        let mut install_path = app.install_path.clone();
        if app.source == "flatpak"
            && let Some(install) = flatpak_install_dir(environment, &app.id)
        {
            install_path = install.display().to_string();
            push_artifact(&mut artifacts, install, AppArtifactKind::Bundle, Vec::new());
        }
        if app.source == "snap"
            && let Some(install) = snap_install_path(&app.id)
        {
            install_path = install.display().to_string();
            push_artifact(&mut artifacts, install, AppArtifactKind::Bundle, Vec::new());
        }
        if install_path.is_empty()
            && let Some(program) = app.exec.as_deref().and_then(exec_program)
        {
            install_path = program;
        }
        if install_path.is_empty() {
            install_path = app.install_path.clone();
        }
        if let Some(home) = environment.home.as_deref() {
            for (path, kind) in [
                (
                    home.join(".var").join("app").join(&app.id),
                    AppArtifactKind::Support,
                ),
                (home.join("snap").join(&app.id), AppArtifactKind::Support),
            ] {
                if path.exists() {
                    push_artifact(&mut artifacts, path, kind, Vec::new());
                }
            }
        }
        for (root, kind) in [
            (environment.cache.as_deref(), AppArtifactKind::Cache),
            (environment.config.as_deref(), AppArtifactKind::Preferences),
            (environment.data.as_deref(), AppArtifactKind::Support),
            (environment.state.as_deref(), AppArtifactKind::SavedState),
        ] {
            let Some(root) = root else {
                continue;
            };
            for name in [&app.id, &app.name] {
                let path = root.join(name);
                if path.exists() {
                    push_artifact(&mut artifacts, path, kind, Vec::new());
                }
            }
        }
        records.push(InstalledAppRecord {
            id: app.id,
            name: app.name,
            version: None,
            publisher: None,
            install_path,
            source: app.source,
            last_used: None,
            bundle_bytes: 0,
            data_bytes: 0,
            total_bytes: 0,
            running: false,
            protected: false,
            sizes_pending: false,
            icon_hint: app.icon,
            artifacts,
        });
    }
    records
}

fn recompute_totals(record: &mut InstalledAppRecord) {
    record.bundle_bytes = record
        .artifacts
        .iter()
        .filter(|artifact| artifact.kind == AppArtifactKind::Bundle)
        .fold(0u64, |total, artifact| {
            total.saturating_add(artifact.allocated)
        });
    record.data_bytes = record
        .artifacts
        .iter()
        .filter(|artifact| artifact.kind != AppArtifactKind::Bundle)
        .fold(0u64, |total, artifact| {
            total.saturating_add(artifact.allocated)
        });
    record.total_bytes = record.bundle_bytes.saturating_add(record.data_bytes);
}

fn finalize_fast(
    mut records: Vec<InstalledAppRecord>,
    environment: &AppEnvironment,
    cache: &AppSizeCache,
    use_spotlight: bool,
) -> FastAppsResult {
    for record in &mut records {
        let mut seen = HashSet::new();
        record
            .artifacts
            .retain(|artifact| seen.insert(artifact.path_b64.clone()));
    }
    let mut seen = HashSet::new();
    records.retain(|record| !record.id.is_empty() && seen.insert(record.id.clone()));

    let spotlight = if use_spotlight && environment.platform == PlatformKind::Macos {
        let bundle_paths: Vec<PathBuf> = records
            .iter()
            .map(|record| PathBuf::from(&record.install_path))
            .collect();
        spotlight_bundle_metadata(&bundle_paths)
    } else {
        HashMap::new()
    };

    let mut pending_paths = Vec::new();
    let mut pending_seen = HashSet::new();

    for record in &mut records {
        let meta = spotlight.get(&record.install_path).copied();
        let mut any_pending = false;
        for artifact in &mut record.artifacts {
            let path = Path::new(&artifact.path);
            if artifact.kind == AppArtifactKind::Bundle
                && let Some(size) = meta.and_then(|entry| entry.physical_size)
            {
                artifact.allocated = size;
            } else if let Some(cached) = cache.get(path) {
                artifact.allocated = cached;
            } else {
                any_pending = true;
                if pending_seen.insert(artifact.path.clone()) {
                    pending_paths.push(path.to_path_buf());
                }
            }
        }
        record.sizes_pending = any_pending;
        recompute_totals(record);
        record.running = environment.running.is_running(&record.install_path);
        record.protected = is_protected_app(&record.install_path, &record.id, &record.name);
        if record.last_used.is_none() {
            record.last_used = meta
                .and_then(|entry| entry.last_used)
                .or_else(|| environment.last_used.get(&record.install_path).copied());
        }
    }
    records.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.id.cmp(&right.id))
    });
    FastAppsResult {
        records,
        pending_paths,
    }
}

fn is_protected_app(install_path: &str, id: &str, name: &str) -> bool {
    let identifier = id.trim().to_ascii_lowercase();
    if identifier == "com.apple" || identifier.starts_with("com.apple.") {
        return true;
    }
    if identifier.starts_with("com.dustbunny") {
        return true;
    }
    if name.trim().eq_ignore_ascii_case(crate::APP_NAME) {
        return true;
    }
    let install_path = install_path.trim();
    if install_path.is_empty() {
        return false;
    }
    if let Ok(executable) = std::env::current_exe()
        && path_is_under(&executable, Path::new(install_path))
    {
        return true;
    }
    let normalized = install_path
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase();
    for prefix in ["/system", "/usr", "c:/windows"] {
        if normalized == prefix || normalized.starts_with(&format!("{prefix}/")) {
            return true;
        }
    }
    false
}

fn push_artifact(
    artifacts: &mut Vec<AppArtifact>,
    path: PathBuf,
    kind: AppArtifactKind,
    shared_with: Vec<String>,
) {
    let (safety, default_selected) = artifact_safety(kind, &shared_with);
    artifacts.push(AppArtifact {
        path: path.display().to_string(),
        path_b64: encode_path(&path),
        kind,
        allocated: 0,
        safety,
        default_selected,
        shared_with,
    });
}

fn artifact_safety(kind: AppArtifactKind, shared_with: &[String]) -> (SafetyLevel, bool) {
    if kind == AppArtifactKind::Other {
        return (SafetyLevel::Review, false);
    }
    if kind == AppArtifactKind::Container && !shared_with.is_empty() {
        return (SafetyLevel::Risky, false);
    }
    (SafetyLevel::Review, true)
}

fn plan_item_path(item: &AppPlanItem) -> PathBuf {
    decode_path(&item.path_b64).unwrap_or_else(|| PathBuf::from(&item.path))
}

fn encode_path(path: &Path) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(OsBytes::from_path(path).0)
}

fn decode_path(encoded: &str) -> Option<PathBuf> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    Some(OsBytes::from(bytes).into_path_buf())
}

pub(crate) fn measure_paths(paths: &[PathBuf]) -> Vec<u64> {
    let workers = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(4)
        .clamp(1, 8);
    map_bounded(paths, workers, |path| allocated_size(path))
}

fn map_bounded<T, R>(items: &[T], workers: usize, work: impl Fn(&T) -> R + Sync) -> Vec<R>
where
    T: Sync,
    R: Send,
{
    if items.is_empty() {
        return Vec::new();
    }
    let workers = workers.clamp(1, items.len());
    let chunk = items.len().div_ceil(workers);
    let mut slots: Vec<Option<R>> = std::iter::repeat_with(|| None).take(items.len()).collect();
    std::thread::scope(|scope| {
        let mut slot_chunks = slots.chunks_mut(chunk);
        for item_chunk in items.chunks(chunk) {
            let Some(slot_chunk) = slot_chunks.next() else {
                break;
            };
            let work = &work;
            scope.spawn(move || {
                for (item, slot) in item_chunk.iter().zip(slot_chunk.iter_mut()) {
                    *slot = Some(work(item));
                }
            });
        }
    });
    slots
        .into_iter()
        .map(|slot| slot.expect("every measured slot is filled"))
        .collect()
}

pub(crate) fn allocated_size(path: &Path) -> u64 {
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if !metadata.is_dir() {
        return crate::platform::sized_meta(&metadata, path).allocated;
    }
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(directory) = stack.pop() {
        let Ok(reader) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in reader.flatten() {
            let path = entry.path();
            let Ok(metadata) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if metadata.is_dir() {
                stack.push(path);
            } else {
                total =
                    total.saturating_add(crate::platform::sized_meta(&metadata, &path).allocated);
            }
        }
    }
    total
}

fn collect_app_bundles(environment: &AppEnvironment) -> Vec<PathBuf> {
    let mut bundles = Vec::new();
    let mut seen = HashSet::new();
    for root in &environment.app_roots {
        walk_app_bundles(root, 0, &mut bundles, &mut seen);
    }
    bundles.sort();
    bundles
}

fn walk_app_bundles(
    directory: &Path,
    depth: usize,
    bundles: &mut Vec<PathBuf>,
    seen: &mut HashSet<Vec<u8>>,
) {
    let Ok(reader) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in reader.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_dir() {
            continue;
        }
        let path = entry.path();
        if path_is_under(&path, Path::new("/System")) {
            continue;
        }
        if is_app_bundle(&path) {
            if seen.insert(crate::paths::path_key(&path)) {
                bundles.push(path);
            }
        } else if depth < 1 {
            walk_app_bundles(&path, depth + 1, bundles, seen);
        }
    }
}

fn is_app_bundle(path: &Path) -> bool {
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| extension.eq_ignore_ascii_case("app"))
}

struct MacBundle {
    path: PathBuf,
    id: String,
    name: String,
    version: Option<String>,
}

fn read_bundle(path: &Path) -> Option<MacBundle> {
    let value = plist::Value::from_file(path.join("Contents").join("Info.plist")).ok()?;
    let dictionary = value.into_dictionary()?;
    let read = |key: &str| {
        dictionary
            .get(key)
            .and_then(|value| value.as_string())
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    let stem = path.file_stem().and_then(OsStr::to_str)?.to_owned();
    let name = read("CFBundleDisplayName")
        .or_else(|| read("CFBundleName"))
        .unwrap_or_else(|| stem.clone());
    let id = read("CFBundleIdentifier").unwrap_or(stem);
    Some(MacBundle {
        path: path.to_path_buf(),
        id,
        name,
        version: read("CFBundleShortVersionString"),
    })
}

fn bundle_id_in_name(name: &str, id: &str) -> bool {
    if id.is_empty() || name.is_empty() {
        return false;
    }
    name == id
        || name.starts_with(&format!("{id}."))
        || name.ends_with(&format!(".{id}"))
        || name.contains(&format!(".{id}."))
}

fn directory_names(directory: &Path) -> Vec<String> {
    let Ok(reader) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    reader
        .flatten()
        .filter_map(|entry| entry.file_name().to_str().map(str::to_owned))
        .collect()
}

fn child_directories(directory: &Path) -> Vec<PathBuf> {
    let Ok(reader) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    reader
        .flatten()
        .filter_map(|entry| {
            entry
                .file_type()
                .ok()
                .filter(|file_type| file_type.is_dir())
                .map(|_| entry.path())
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct SpotlightBundleMeta {
    last_used: Option<i64>,
    physical_size: Option<u64>,
}

#[cfg(all(test, target_os = "macos"))]
fn parse_mdls_date(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "(null)" {
        return None;
    }
    let core = trimmed.get(..19)?;
    let format = time::macros::format_description!("[year]-[month]-[day] [hour]:[minute]:[second]");
    let parsed = time::PrimitiveDateTime::parse(core, format).ok()?;
    Some(parsed.assume_utc().unix_timestamp())
}

#[cfg(target_os = "macos")]
fn parse_mdls_plist(bytes: &[u8]) -> Vec<SpotlightBundleMeta> {
    let Ok(value) = plist::Value::from_reader_xml(std::io::Cursor::new(bytes)) else {
        return Vec::new();
    };
    let Some(entries) = value.as_array() else {
        return Vec::new();
    };
    entries
        .iter()
        .map(|entry| {
            let Some(dict) = entry.as_dictionary() else {
                return SpotlightBundleMeta::default();
            };
            let last_used = dict
                .get("kMDItemLastUsedDate")
                .and_then(|value| value.as_date())
                .and_then(|date| {
                    let system_time = std::time::SystemTime::from(date);
                    system_time
                        .duration_since(std::time::UNIX_EPOCH)
                        .ok()
                        .map(|d| d.as_secs() as i64)
                });
            let physical_size = dict
                .get("kMDItemPhysicalSize")
                .and_then(|value| value.as_unsigned_integer());
            SpotlightBundleMeta {
                last_used,
                physical_size,
            }
        })
        .collect()
}

fn spotlight_bundle_metadata(paths: &[PathBuf]) -> HashMap<String, SpotlightBundleMeta> {
    #[cfg(target_os = "macos")]
    {
        let mut results = HashMap::with_capacity(paths.len());
        const CHUNK_SIZE: usize = 200;
        for chunk in paths.chunks(CHUNK_SIZE) {
            if chunk.is_empty() {
                continue;
            }
            let Ok(output) = std::process::Command::new("mdls")
                .args([
                    "-name",
                    "kMDItemLastUsedDate",
                    "-name",
                    "kMDItemPhysicalSize",
                    "-plist",
                    "-",
                ])
                .args(chunk)
                .output()
            else {
                continue;
            };
            if !output.status.success() {
                continue;
            }
            let parsed = parse_mdls_plist(&output.stdout);
            if parsed.len() != chunk.len() {
                continue;
            }
            for (path, meta) in chunk.iter().zip(parsed) {
                results.insert(path.display().to_string(), meta);
            }
        }
        results
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = paths;
        HashMap::new()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RegistryApp {
    pub key: String,
    pub display_name: Option<String>,
    pub display_version: Option<String>,
    pub publisher: Option<String>,
    pub install_location: Option<String>,
    pub uninstall_string: Option<String>,
    pub display_icon: Option<String>,
}

/// Parse `reg.exe query ... /s` output for the per-app uninstall keys.
pub fn parse_registry_uninstall_output(text: &str) -> Vec<RegistryApp> {
    let mut apps: Vec<RegistryApp> = Vec::new();
    let mut current: Option<RegistryApp> = None;
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let indented = line.starts_with(' ') || line.starts_with('\t');
        if !indented {
            if let Some(app) = current.take() {
                apps.push(app);
            }
            let key = line.trim().to_owned();
            if key.to_ascii_uppercase().starts_with("HKEY_") {
                current = Some(RegistryApp {
                    key,
                    ..RegistryApp::default()
                });
            }
            continue;
        }
        let Some(app) = current.as_mut() else {
            continue;
        };
        let Some((name, value)) = split_registry_value(line.trim()) else {
            continue;
        };
        match name.to_ascii_lowercase().as_str() {
            "displayname" => app.display_name = Some(value),
            "displayversion" => app.display_version = Some(value),
            "publisher" => app.publisher = Some(value),
            "installlocation" => app.install_location = Some(value),
            "uninstallstring" => app.uninstall_string = Some(value),
            "displayicon" => app.display_icon = Some(value),
            _ => continue,
        }
    }
    if let Some(app) = current.take() {
        apps.push(app);
    }
    apps.retain(|app| {
        app.display_name
            .as_deref()
            .is_some_and(|name| !name.trim().is_empty())
    });
    apps
}

fn split_registry_value(line: &str) -> Option<(String, String)> {
    for (index, _) in line.match_indices("REG_") {
        let rest = &line[index..];
        let end = rest
            .find(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
            .unwrap_or(rest.len());
        let value_type = &rest[..end];
        if !matches!(
            value_type,
            "REG_SZ"
                | "REG_EXPAND_SZ"
                | "REG_MULTI_SZ"
                | "REG_DWORD"
                | "REG_QWORD"
                | "REG_BINARY"
                | "REG_NONE"
        ) {
            continue;
        }
        let name = line[..index].trim();
        if name.is_empty() {
            return None;
        }
        let value = line[index + end..].trim();
        return Some((name.to_owned(), value.to_owned()));
    }
    None
}

fn windows_folder_name(value: &str) -> Option<String> {
    let trimmed = value.trim().trim_end_matches(['\\', '/']);
    let name = trimmed.rsplit(['\\', '/']).next()?.trim();
    if name.is_empty() {
        return None;
    }
    Some(name.to_owned())
}

fn windows_parent_path(value: &str) -> Option<String> {
    let trimmed = value.trim();
    let unquoted = trimmed.strip_prefix('"').unwrap_or(trimmed);
    let executable = unquoted
        .split('"')
        .next()
        .unwrap_or(unquoted)
        .split(',')
        .next()
        .unwrap_or(unquoted)
        .trim();
    let (parent, _) = executable.rsplit_once(['\\', '/'])?;
    if parent.is_empty() {
        return None;
    }
    Some(parent.to_owned())
}

/// Folder names an installer-derived entry is allowed to claim under the
/// per-user and shared data roots. Matching is exact and case-insensitive.
pub fn installer_folder_names(app: &RegistryApp) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    if let Some(name) = app.display_name.as_deref() {
        push_unique_name(&mut names, name);
    }
    if let Some(location) = app.install_location.as_deref()
        && let Some(name) = windows_folder_name(location)
    {
        push_unique_name(&mut names, &name);
    }
    if let Some(key) = app.key.rsplit(['\\', '/']).next()
        && !key.is_empty()
        && !key.starts_with('{')
    {
        push_unique_name(&mut names, key);
    }
    names
}

fn push_unique_name(names: &mut Vec<String>, value: &str) {
    let trimmed = value.trim().trim_matches('"').trim();
    if trimmed.is_empty()
        || names
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(trimmed))
    {
        return;
    }
    names.push(trimmed.to_owned());
}

fn windows_install_path(app: &RegistryApp) -> String {
    if let Some(location) = app.install_location.as_deref().map(str::trim)
        && !location.is_empty()
    {
        return location.to_owned();
    }
    for value in [app.display_icon.as_deref(), app.uninstall_string.as_deref()] {
        if let Some(parent) = value.and_then(windows_parent_path) {
            return parent;
        }
    }
    String::new()
}

fn windows_registry_catalog() -> Vec<AppCatalogEntry> {
    let roots = [
        r"HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall",
        r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall",
    ];
    let mut catalog = Vec::new();
    for root in roots {
        let Ok(output) = std::process::Command::new("reg")
            .args(["query", root, "/s"])
            .output()
        else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        for app in parse_registry_uninstall_output(&String::from_utf8_lossy(&output.stdout)) {
            if app.key.is_empty() {
                continue;
            }
            catalog.push(AppCatalogEntry {
                id: app.key.clone(),
                name: app.display_name.clone().unwrap_or_default(),
                version: app.display_version.clone(),
                publisher: app.publisher.clone(),
                install_path: windows_install_path(&app),
                source: "win_installer".to_owned(),
                folder_names: installer_folder_names(&app),
                icon_hint: app.display_icon.clone(),
            });
        }
    }
    catalog
}

struct LinuxApp {
    id: String,
    name: String,
    source: String,
    exec: Option<String>,
    install_path: String,
    icon: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DesktopEntry {
    pub name: Option<String>,
    pub exec: Option<String>,
    pub icon: Option<String>,
    pub no_display: bool,
    pub hidden: bool,
}

/// Parse the `[Desktop Entry]` group of a `.desktop` file.
pub fn parse_desktop_entry(text: &str) -> DesktopEntry {
    let mut entry = DesktopEntry::default();
    let mut in_main = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_main = line == "[Desktop Entry]";
            continue;
        }
        if !in_main {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        match key {
            "Name" => {
                entry.name.get_or_insert_with(|| value.to_owned());
            }
            "Exec" => {
                entry.exec.get_or_insert_with(|| value.to_owned());
            }
            "Icon" => {
                entry.icon.get_or_insert_with(|| value.to_owned());
            }
            "NoDisplay" => entry.no_display = value.eq_ignore_ascii_case("true"),
            "Hidden" => entry.hidden = value.eq_ignore_ascii_case("true"),
            _ => continue,
        }
    }
    entry
}

/// The application id a Flatpak `Exec` line launches, if it is one.
pub fn flatpak_identity(exec: &str) -> Option<String> {
    let mut parts = exec
        .split_whitespace()
        .map(|part| part.trim_matches(['"', '\'']));
    let program = parts.next()?;
    let program = Path::new(program)
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or(program);
    if program != "flatpak" || parts.next()? != "run" {
        return None;
    }
    parts.find(|part| !part.starts_with('-')).map(str::to_owned)
}

/// The snap name a `snap run` line or `/snap/bin/<name>` path launches.
pub fn snap_identity(exec: &str) -> Option<String> {
    let mut parts = exec
        .split_whitespace()
        .map(|part| part.trim_matches(['"', '\'']));
    let program = parts.next()?;
    let name = Path::new(program)
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or(program);
    if name == "snap" {
        if parts.next()? != "run" {
            return None;
        }
        return parts.find(|part| !part.starts_with('-')).map(str::to_owned);
    }
    program
        .strip_prefix("/snap/bin/")
        .and_then(|rest| rest.split('/').next())
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}

fn exec_program(exec: &str) -> Option<String> {
    let mut parts = exec
        .split_whitespace()
        .map(|part| part.trim_matches(['"', '\'']));
    let mut program = parts.next()?.to_owned();
    if program == "env" {
        for part in parts {
            if !part.contains('=') {
                program = part.to_owned();
                break;
            }
        }
    }
    if program.is_empty() {
        None
    } else {
        Some(program)
    }
}

fn read_desktop_entries(directory: &Path) -> Vec<(PathBuf, DesktopEntry)> {
    let Ok(reader) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for entry in reader.flatten() {
        let path = entry.path();
        if path.extension().and_then(OsStr::to_str) != Some("desktop") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        entries.push((path, parse_desktop_entry(&text)));
    }
    entries
}

fn flatpak_install_dir(environment: &AppEnvironment, id: &str) -> Option<PathBuf> {
    environment
        .flatpak_app_dirs
        .iter()
        .map(|directory| directory.join(id))
        .find(|path| path.exists())
}

fn snap_install_path(name: &str) -> Option<PathBuf> {
    let path = PathBuf::from(format!("/snap/{name}/current"));
    path.exists().then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ErrorKind;

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("dustbunny-apps-{label}-{}", uuid::Uuid::now_v7()));
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }

        fn join(&self, parts: &[&str]) -> PathBuf {
            let mut path = self.path.clone();
            for part in parts {
                path.push(part);
            }
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn write_file(path: &Path, bytes: usize) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent");
        }
        std::fs::write(path, vec![7u8; bytes]).expect("write fixture file");
    }

    fn write_text(path: &Path, text: impl AsRef<[u8]>) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent");
        }
        std::fs::write(path, text).expect("write fixture text");
    }

    fn write_dir(path: &Path) {
        std::fs::create_dir_all(path).expect("create fixture dir");
    }

    fn write_app(applications: &Path, name: &str, id: &str) {
        let bundle = applications.join(format!("{name}.app"));
        write_dir(&bundle.join("Contents"));
        let plist = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
             \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
             <plist version=\"1.0\">\n\
             <dict>\n\
             <key>CFBundleIdentifier</key><string>{id}</string>\n\
             <key>CFBundleDisplayName</key><string>{name}</string>\n\
             <key>CFBundleShortVersionString</key><string>1.2.3</string>\n\
             </dict>\n\
             </plist>\n"
        );
        std::fs::write(bundle.join("Contents/Info.plist"), plist).expect("write Info.plist");
        write_file(&bundle.join("Contents/MacOS").join(name), 2048);
    }

    fn mac_environment(root: &Path) -> AppEnvironment {
        AppEnvironment {
            platform: PlatformKind::Macos,
            app_roots: vec![root.join("Applications")],
            library: Some(root.join("Library")),
            ..AppEnvironment::default()
        }
    }

    fn select_all(app: &InstalledAppRecord) -> Vec<String> {
        app.artifacts
            .iter()
            .map(|artifact| artifact.path_b64.clone())
            .collect()
    }

    fn find<'a>(records: &'a [InstalledAppRecord], id: &str) -> &'a InstalledAppRecord {
        records
            .iter()
            .find(|record| record.id == id)
            .unwrap_or_else(|| panic!("missing app {id}"))
    }

    #[test]
    fn mac_companions_match_exact_ids_and_names() {
        let dir = TempDir::new("mac-exact");
        let applications = dir.join(&["Applications"]);
        write_app(&applications, "Mail", "com.apple.mail");
        write_app(&applications, "MailMate", "com.acme.mailmate");
        write_app(
            &applications.join("Utilities"),
            "Utility",
            "com.acme.utility",
        );
        write_app(
            &applications.join("Vendor").join("Nested"),
            "TooDeep",
            "com.acme.toodeep",
        );

        let library = dir.join(&["Library"]);
        write_dir(&library.join("Application Support").join("com.apple.mail"));
        write_dir(
            &library
                .join("Application Support")
                .join("com.acme.mailmate"),
        );
        write_dir(&library.join("Caches").join("com.apple.mail"));
        write_dir(&library.join("Caches").join("com.acme.mailmate"));
        write_dir(&library.join("Logs").join("Mail"));
        write_dir(&library.join("Logs").join("MailMate"));
        write_file(
            &library.join("Preferences").join("com.apple.mail.plist"),
            64,
        );
        write_file(
            &library.join("Preferences").join("com.acme.mailmate.plist"),
            64,
        );
        write_file(
            &library.join("LaunchAgents").join("com.acme.mailmate.plist"),
            16,
        );

        let records = list_apps_with(&mac_environment(dir.path()));
        let mail = find(&records, "com.apple.mail");
        let mailmate = find(&records, "com.acme.mailmate");
        assert!(
            find(&records, "com.acme.utility")
                .artifacts
                .iter()
                .any(|a| a.kind == AppArtifactKind::Bundle)
        );
        assert!(!records.iter().any(|record| record.id == "com.acme.toodeep"));

        assert!(mail.artifacts.iter().any(|artifact| {
            artifact
                .path
                .ends_with("Application Support/com.apple.mail")
        }));
        assert!(
            !mail
                .artifacts
                .iter()
                .any(|artifact| artifact.path.contains("com.acme.mailmate"))
        );
        assert!(
            !mail
                .artifacts
                .iter()
                .any(|artifact| artifact.path.ends_with("Logs/MailMate"))
        );
        assert!(
            mail.artifacts
                .iter()
                .any(|artifact| artifact.path.ends_with("Logs/Mail"))
        );
        assert!(
            !mailmate
                .artifacts
                .iter()
                .any(|artifact| artifact.path.contains("com.apple.mail"))
        );
        assert!(
            !mailmate
                .artifacts
                .iter()
                .any(|artifact| artifact.path.ends_with("Logs/Mail"))
        );
        assert!(
            mailmate
                .artifacts
                .iter()
                .any(|artifact| artifact.kind == AppArtifactKind::LaunchAgent)
        );
        assert!(
            !mail
                .artifacts
                .iter()
                .any(|artifact| artifact.kind == AppArtifactKind::LaunchAgent)
        );
        assert!(mail.protected);
        assert!(!mailmate.protected);
        assert_eq!(mail.version.as_deref(), Some("1.2.3"));
        assert!(mail.bundle_bytes > 0);
        assert!(mailmate.data_bytes > 0);
        assert_eq!(
            mailmate.total_bytes,
            mailmate.bundle_bytes + mailmate.data_bytes
        );
    }

    #[test]
    fn shared_group_containers_are_risky_and_unselected() {
        let dir = TempDir::new("mac-shared");
        let applications = dir.join(&["Applications"]);
        write_app(&applications, "Alpha", "com.acme.alpha");
        write_app(&applications, "Beta", "com.acme.beta");
        let library = dir.join(&["Library"]);
        write_dir(
            &library
                .join("Group Containers")
                .join("group.com.acme.alpha"),
        );
        write_dir(
            &library
                .join("Group Containers")
                .join("group.com.acme.alpha.com.acme.beta"),
        );

        let records = list_apps_with(&mac_environment(dir.path()));
        let alpha = find(&records, "com.acme.alpha");
        let shared = alpha
            .artifacts
            .iter()
            .find(|artifact| {
                artifact
                    .path
                    .ends_with("group.com.acme.alpha.com.acme.beta")
            })
            .expect("shared container");
        assert_eq!(shared.safety, SafetyLevel::Risky);
        assert!(!shared.default_selected);
        assert_eq!(shared.shared_with, vec!["Beta".to_owned()]);

        let own = alpha
            .artifacts
            .iter()
            .find(|artifact| artifact.path.ends_with("group.com.acme.alpha"))
            .expect("own container");
        assert_eq!(own.safety, SafetyLevel::Review);
        assert!(own.default_selected);
        assert!(own.shared_with.is_empty());

        let plan = plan_app_action(alpha, AppActionMode::Uninstall, &select_all(alpha)).unwrap();
        assert!(plan.warnings.iter().any(|warning| warning.contains("Beta")));
    }

    #[test]
    fn plan_refuses_protected_and_running_apps() {
        let dir = TempDir::new("mac-guards");
        let applications = dir.join(&["Applications"]);
        write_app(&applications, "Mail", "com.apple.mail");
        write_app(&applications, "Alpha", "com.acme.alpha");
        let running = RunningApps::from_executables(vec![
            applications.join("Alpha.app").join("Contents/MacOS/Alpha"),
        ]);
        let environment = AppEnvironment {
            running,
            ..mac_environment(dir.path())
        };
        let records = list_apps_with(&environment);
        let mail = find(&records, "com.apple.mail");
        let alpha = find(&records, "com.acme.alpha");
        assert!(alpha.running);
        assert!(!alpha.protected);

        let error = plan_app_action(mail, AppActionMode::Uninstall, &select_all(mail)).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Safety);
        let error =
            plan_app_action(alpha, AppActionMode::Uninstall, &select_all(alpha)).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Busy);
    }

    #[test]
    fn reset_never_includes_the_bundle() {
        let dir = TempDir::new("mac-reset");
        let applications = dir.join(&["Applications"]);
        write_app(&applications, "Alpha", "com.acme.alpha");
        let library = dir.join(&["Library"]);
        write_dir(&library.join("Caches").join("com.acme.alpha"));
        write_dir(&library.join("Application Support").join("com.acme.alpha"));

        let records = list_apps_with(&mac_environment(dir.path()));
        let alpha = find(&records, "com.acme.alpha");
        let selected = select_all(alpha);
        assert_eq!(selected.len(), 3);

        let uninstall = plan_app_action(alpha, AppActionMode::Uninstall, &selected).unwrap();
        assert_eq!(uninstall.items.len(), 3);
        assert_eq!(uninstall.items[0].kind, AppArtifactKind::Bundle);
        assert_eq!(uninstall.total_allocated, alpha.total_bytes);

        let reset = plan_app_action(alpha, AppActionMode::Reset, &selected).unwrap();
        assert_eq!(reset.mode, AppActionMode::Reset);
        assert_eq!(reset.items.len(), 2);
        assert!(
            reset
                .items
                .iter()
                .all(|item| item.kind != AppArtifactKind::Bundle)
        );
        assert_eq!(reset.total_allocated, alpha.data_bytes);
    }

    #[test]
    fn plan_rejects_selections_outside_the_record() {
        let dir = TempDir::new("mac-selection");
        let applications = dir.join(&["Applications"]);
        write_app(&applications, "Alpha", "com.acme.alpha");
        let records = list_apps_with(&mac_environment(dir.path()));
        let alpha = find(&records, "com.acme.alpha");
        let error = plan_app_action(
            alpha,
            AppActionMode::Uninstall,
            &["bm90IGFuIGFydGlmYWN0".to_owned()],
        )
        .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Safety);
        let mut mixed = select_all(alpha);
        mixed.push("bm90IGFuIGFydGlmYWN0".to_owned());
        assert!(plan_app_action(alpha, AppActionMode::Uninstall, &mixed).is_err());
    }

    #[test]
    fn uninstall_plan_writes_a_categorized_journal_entry() {
        let dir = TempDir::new("mac-journal");
        let applications = dir.join(&["Applications"]);
        write_app(&applications, "Alpha", "com.acme.alpha");
        let library = dir.join(&["Library"]);
        write_dir(&library.join("Caches").join("com.acme.alpha"));
        write_dir(&library.join("Application Support").join("com.acme.alpha"));

        let environment = mac_environment(dir.path());
        let records = list_apps_with(&environment);
        let alpha = find(&records, "com.acme.alpha");
        let plan = plan_app_action(alpha, AppActionMode::Uninstall, &select_all(alpha)).unwrap();
        assert_eq!(plan.items[0].kind, AppArtifactKind::Bundle);
        assert_eq!(plan.items.len(), alpha.artifacts.len());

        let data = TempDir::new("data");
        let result = CleanupResult {
            token: plan.token.clone(),
            removed: plan.items.len(),
            failed: 0,
            bytes: plan.total_allocated,
            errors: Vec::new(),
            finished_at: crate::now_rfc3339(),
        };
        append_action_journal(data.path(), &plan, DeleteMode::Trash, &result).unwrap();

        let journal = data.path().join("cleanup").join("journal.jsonl");
        let text = std::fs::read_to_string(&journal).unwrap();
        let value: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(value["category"], "app_uninstall");
        assert_eq!(value["mode"], "trash");
        assert_eq!(value["bytes"], plan.total_allocated);
        assert_eq!(value["removed"], plan.items.len());
        assert_eq!(value["failed"], 0);
        assert_eq!(
            value["items"].as_array().map(Vec::len),
            Some(plan.items.len())
        );
        assert_eq!(value["items"][0]["path"], alpha.artifacts[0].path);

        let page = crate::cleanup::read_journal_page(
            std::io::BufReader::new(std::fs::File::open(&journal).unwrap()),
            0,
            10,
        );
        assert_eq!(page.entries.len(), 1);
        assert_eq!(page.entries[0].mode, "trash");
        assert_eq!(page.entries[0].category.as_deref(), Some("app_uninstall"));

        let activity = crate::cleanup::summarize_journal(std::io::BufReader::new(
            std::fs::File::open(&journal).unwrap(),
        ));
        assert_eq!(activity.session_count, 1);
        assert_eq!(activity.total_bytes, plan.total_allocated);
        assert_eq!(activity.trashed_bytes, plan.total_allocated);
    }

    #[test]
    fn execute_validates_against_data_roots_and_bundle_parents() {
        let dir = TempDir::new("mac-execute");
        let applications = dir.join(&["Applications"]);
        write_app(&applications, "Alpha", "com.acme.alpha");
        let library = dir.join(&["Library"]);
        write_dir(&library.join("Caches").join("com.acme.alpha"));
        let environment = mac_environment(dir.path());
        let records = list_apps_with(&environment);
        let alpha = find(&records, "com.acme.alpha");
        let plan = plan_app_action(alpha, AppActionMode::Uninstall, &select_all(alpha)).unwrap();
        let roots = action_roots(&environment, &plan);
        assert!(roots.iter().any(|root| root == &applications));
        assert!(roots.iter().any(|root| root == &library.join("Caches")));

        let data = TempDir::new("data");
        let outside = TempDir::new("outside");
        let outside_file = outside.join(&["note.txt"]);
        write_file(&outside_file, 128);
        let escape = AppActionPlan {
            token: plan.token.clone(),
            app_id: alpha.id.clone(),
            mode: AppActionMode::Uninstall,
            items: vec![AppPlanItem {
                path: outside_file.display().to_string(),
                path_b64: encode_path(&outside_file),
                kind: AppArtifactKind::Other,
                safety: SafetyLevel::Review,
                allocated: 128,
            }],
            total_allocated: 128,
            warnings: Vec::new(),
        };
        let error = execute_app_action(
            &environment,
            alpha,
            &escape,
            DeleteMode::Trash,
            true,
            data.path(),
        )
        .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Safety);
        assert!(outside_file.exists());

        let unconfirmed = AppActionPlan {
            items: Vec::new(),
            total_allocated: 0,
            ..escape.clone()
        };
        let error = execute_app_action(
            &environment,
            alpha,
            &unconfirmed,
            DeleteMode::Permanent,
            false,
            data.path(),
        )
        .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Safety);
    }

    #[test]
    fn empty_plan_executes_and_records_a_session() {
        let dir = TempDir::new("mac-empty");
        let applications = dir.join(&["Applications"]);
        write_app(&applications, "Alpha", "com.acme.alpha");
        let environment = mac_environment(dir.path());
        let records = list_apps_with(&environment);
        let alpha = find(&records, "com.acme.alpha");
        let data = TempDir::new("data");
        let plan = AppActionPlan {
            token: uuid::Uuid::now_v7().to_string(),
            app_id: alpha.id.clone(),
            mode: AppActionMode::Reset,
            items: Vec::new(),
            total_allocated: 0,
            warnings: Vec::new(),
        };
        let result = execute_app_action(
            &environment,
            alpha,
            &plan,
            DeleteMode::Trash,
            true,
            data.path(),
        )
        .unwrap();
        assert_eq!(result.removed, 0);
        assert_eq!(result.bytes, 0);
        let journal =
            std::fs::read_to_string(data.path().join("cleanup").join("journal.jsonl")).unwrap();
        let value: serde_json::Value = serde_json::from_str(journal.trim()).unwrap();
        assert_eq!(value["category"], "app_reset");
    }

    #[test]
    fn classifies_protected_installs() {
        assert!(is_protected_app(
            "/System/Applications/Mail.app",
            "com.example.mail",
            "Mail"
        ));
        assert!(is_protected_app("/usr/bin/foo", "org.foo", "Foo"));
        assert!(is_protected_app(
            "C:\\Windows\\System32\\foo.exe",
            "foo",
            "Foo"
        ));
        assert!(is_protected_app(
            "/Applications/Safari.app",
            "com.apple.Safari",
            "Safari"
        ));
        assert!(is_protected_app(
            "/Applications/DustBunny.app",
            "com.dustbunny.app",
            "DustBunny"
        ));
        assert!(is_protected_app(
            "/Applications/Something.app",
            "com.other",
            "DustBunny"
        ));
        assert!(!is_protected_app(
            "/Applications/Alpha.app",
            "com.acme.alpha",
            "Alpha"
        ));
        assert!(!is_protected_app("", "", ""));
    }

    #[test]
    fn bundle_ids_only_match_on_component_boundaries() {
        assert!(bundle_id_in_name("group.com.acme.app", "com.acme.app"));
        assert!(bundle_id_in_name("TEAMID.com.acme.app", "com.acme.app"));
        assert!(bundle_id_in_name("com.acme.app.helper", "com.acme.app"));
        assert!(bundle_id_in_name("com.acme.app", "com.acme.app"));
        assert!(!bundle_id_in_name("com.acme.app2", "com.acme.app"));
        assert!(!bundle_id_in_name(
            "group.com.acme.application",
            "com.acme.app"
        ));
        assert!(!bundle_id_in_name("", "com.acme.app"));
    }

    #[test]
    fn artifact_defaults_follow_kind_and_sharing() {
        assert_eq!(
            artifact_safety(AppArtifactKind::Support, &[]),
            (SafetyLevel::Review, true)
        );
        assert_eq!(
            artifact_safety(AppArtifactKind::Bundle, &[]),
            (SafetyLevel::Review, true)
        );
        assert_eq!(
            artifact_safety(AppArtifactKind::Other, &[]),
            (SafetyLevel::Review, false)
        );
        assert_eq!(
            artifact_safety(AppArtifactKind::Container, &["Other".to_owned()]),
            (SafetyLevel::Risky, false)
        );
    }

    #[test]
    fn measures_allocated_bytes_without_following_symlinks() {
        let dir = TempDir::new("measure");
        let file = dir.join(&["plain.bin"]);
        write_file(&file, 64 * 1024);
        let nested = dir.join(&["nested"]);
        write_file(&nested.join("deep.bin"), 32 * 1024);
        assert!(allocated_size(&file) >= 64 * 1024);
        assert!(allocated_size(&nested) >= 32 * 1024);
        assert_eq!(allocated_size(&dir.join(&["missing"])), 0);
    }

    #[test]
    fn parses_registry_uninstall_output() {
        let output = r#"
HKEY_LOCAL_MACHINE\Software\Microsoft\Windows\CurrentVersion\Uninstall\{11111111-1111-1111-1111-111111111111}
    DisplayName    REG_SZ    Acme Editor
    DisplayVersion    REG_SZ    2.4.1
    Publisher    REG_SZ    Acme Corp
    InstallLocation    REG_SZ    C:\Program Files\Acme Editor
    DisplayIcon    REG_SZ    C:\Program Files\Acme Editor\acme.exe,0
    UninstallString    REG_SZ    "C:\Program Files\Acme Editor\uninstall.exe"

HKEY_LOCAL_MACHINE\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\LegacyTool
    DisplayName    REG_SZ    Legacy Tool
    Publisher    REG_EXPAND_SZ    Old Co

HKEY_LOCAL_MACHINE\Software\Microsoft\Windows\CurrentVersion\Uninstall\NoDisplayName
    DisplayVersion    REG_SZ    9.9
"#;
        let apps = parse_registry_uninstall_output(output);
        assert_eq!(apps.len(), 2);
        assert_eq!(
            apps[0].key,
            "HKEY_LOCAL_MACHINE\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{11111111-1111-1111-1111-111111111111}"
        );
        assert_eq!(apps[0].display_name.as_deref(), Some("Acme Editor"));
        assert_eq!(apps[0].display_version.as_deref(), Some("2.4.1"));
        assert_eq!(apps[0].publisher.as_deref(), Some("Acme Corp"));
        assert_eq!(
            apps[0].install_location.as_deref(),
            Some("C:\\Program Files\\Acme Editor")
        );
        assert_eq!(
            apps[0].display_icon.as_deref(),
            Some("C:\\Program Files\\Acme Editor\\acme.exe,0")
        );
        assert_eq!(
            apps[0].uninstall_string.as_deref(),
            Some("\"C:\\Program Files\\Acme Editor\\uninstall.exe\"")
        );
        assert_eq!(
            windows_install_path(&apps[0]),
            "C:\\Program Files\\Acme Editor"
        );
        assert_eq!(
            installer_folder_names(&apps[0]),
            vec!["Acme Editor".to_owned()]
        );

        assert_eq!(apps[1].display_name.as_deref(), Some("Legacy Tool"));
        assert_eq!(apps[1].publisher.as_deref(), Some("Old Co"));
        assert_eq!(apps[1].install_location, None);
        assert_eq!(windows_install_path(&apps[1]), "");
        assert_eq!(
            installer_folder_names(&apps[1]),
            vec!["Legacy Tool".to_owned(), "LegacyTool".to_owned()]
        );
    }

    #[test]
    fn windows_companion_folders_match_exactly() {
        let dir = TempDir::new("win");
        let roaming = dir.join(&["AppData", "Roaming"]);
        let local = dir.join(&["AppData", "Local"]);
        let program_data = dir.join(&["ProgramData"]);
        let install = dir.join(&["Apps", "Acme Editor"]);
        write_file(&install.join("acme.exe"), 4096);
        write_dir(&roaming.join("Acme Editor"));
        write_dir(&local.join("Acme Editor"));
        write_dir(&program_data.join("Acme Editor"));
        write_dir(&roaming.join("Acme Editor Beta"));
        write_dir(&roaming.join("Acme"));

        let environment = AppEnvironment {
            platform: PlatformKind::Windows,
            config: Some(roaming.clone()),
            data_local: Some(local.clone()),
            program_data: Some(program_data.clone()),
            catalog: vec![AppCatalogEntry {
                id: "HKEY_LOCAL_MACHINE\\Software\\Acme".to_owned(),
                name: "Acme Editor".to_owned(),
                version: Some("2.4.1".to_owned()),
                publisher: Some("Acme Corp".to_owned()),
                install_path: install.display().to_string(),
                source: "win_installer".to_owned(),
                folder_names: vec!["Acme Editor".to_owned()],
                icon_hint: None,
            }],
            ..AppEnvironment::default()
        };
        let records = list_apps_with(&environment);
        assert_eq!(records.len(), 1);
        let app = &records[0];
        assert_eq!(app.source, "win_installer");
        assert_eq!(app.version.as_deref(), Some("2.4.1"));
        assert_eq!(app.publisher.as_deref(), Some("Acme Corp"));
        let support: Vec<&AppArtifact> = app
            .artifacts
            .iter()
            .filter(|artifact| artifact.kind == AppArtifactKind::Support)
            .collect();
        assert_eq!(support.len(), 3);
        assert!(
            app.artifacts
                .iter()
                .any(|artifact| artifact.kind == AppArtifactKind::Bundle)
        );
        assert!(
            !app.artifacts
                .iter()
                .any(|artifact| artifact.path.contains("Acme Editor Beta"))
        );
        assert!(
            !app.artifacts
                .iter()
                .any(|artifact| artifact.path.ends_with("/Acme"))
        );
    }

    #[test]
    fn parses_linux_desktop_entries_and_launchers() {
        let entry = parse_desktop_entry(
            "[Desktop Entry]\nType=Application\nName=Example App\nName[de]=Beispiel\n\
             Exec=env FOO=1 /usr/bin/example %U\nIcon=example\nNoDisplay=false\n\
             [Desktop Action new]\nName=Ignored\n",
        );
        assert_eq!(entry.name.as_deref(), Some("Example App"));
        assert_eq!(entry.exec.as_deref(), Some("env FOO=1 /usr/bin/example %U"));
        assert_eq!(entry.icon.as_deref(), Some("example"));
        assert!(!entry.no_display);
        assert_eq!(
            exec_program(entry.exec.as_deref().unwrap()).as_deref(),
            Some("/usr/bin/example")
        );
        assert!(parse_desktop_entry("[Desktop Entry]\nName=Hidden\nNoDisplay=true\n").no_display);
        assert_eq!(
            flatpak_identity("flatpak run --branch=stable org.example.App %U").as_deref(),
            Some("org.example.App")
        );
        assert_eq!(flatpak_identity("/usr/bin/spotify %U"), None);
        assert_eq!(
            snap_identity("snap run firefox").as_deref(),
            Some("firefox")
        );
        assert_eq!(
            snap_identity("/snap/bin/firefox").as_deref(),
            Some("firefox")
        );
        assert_eq!(snap_identity("firefox"), None);
    }

    #[test]
    fn linux_inventory_maps_exact_xdg_names() {
        let dir = TempDir::new("linux");
        let home = dir.path().to_path_buf();
        let applications = home.join(".local/share/applications");
        let cache = home.join(".cache");
        let config = home.join(".config");
        let state = home.join(".local/state");
        let data = home.join(".local/share");
        let exec = home.join(".local/bin/example");
        write_text(
            &applications.join("org.example.App.desktop"),
            format!(
                "[Desktop Entry]\nType=Application\nName=Example App\nExec={} --flag\nIcon=example\n",
                exec.display()
            ),
        );
        write_dir(&cache.join("org.example.App"));
        write_dir(&config.join("org.example.App"));
        write_dir(&data.join("org.example.App"));
        write_dir(&state.join("org.example.App"));
        write_dir(&cache.join("org.example.AppBeta"));
        write_text(
            &applications.join("org.example.Flat.desktop"),
            "[Desktop Entry]\nType=Application\nName=Flat\nExec=flatpak run --branch=stable org.example.Flat %U\n",
        );
        let flatpak_app = data.join("flatpak/app/org.example.Flat");
        write_file(&flatpak_app.join("current/active/files/bin/flat"), 1024);
        write_dir(&home.join(".var/app/org.example.Flat"));
        write_text(
            &applications.join("firefox_firefox.desktop"),
            "[Desktop Entry]\nType=Application\nName=Firefox\nExec=/snap/bin/firefox\n",
        );
        write_dir(&home.join("snap/firefox/123"));

        let environment = AppEnvironment {
            platform: PlatformKind::Linux,
            home: Some(home.clone()),
            desktop_dirs: vec![applications.clone()],
            flatpak_app_dirs: vec![data.join("flatpak/app")],
            snap_dir: Some(home.join("snap")),
            cache: Some(cache.clone()),
            config: Some(config.clone()),
            data: Some(data.clone()),
            state: Some(state.clone()),
            ..AppEnvironment::default()
        };
        let records = list_apps_with(&environment);
        assert_eq!(records.len(), 3);

        let example = find(&records, "org.example.App");
        assert_eq!(example.source, "desktop");
        assert_eq!(example.install_path, exec.display().to_string());
        assert!(!example.protected);
        assert!(
            example
                .artifacts
                .iter()
                .any(|artifact| artifact.kind == AppArtifactKind::Cache
                    && artifact.path.ends_with(".cache/org.example.App"))
        );
        assert!(
            example
                .artifacts
                .iter()
                .any(|artifact| artifact.kind == AppArtifactKind::Preferences
                    && artifact.path.ends_with(".config/org.example.App"))
        );
        assert!(
            example
                .artifacts
                .iter()
                .any(|artifact| artifact.kind == AppArtifactKind::SavedState
                    && artifact.path.ends_with(".local/state/org.example.App"))
        );
        assert!(
            !example
                .artifacts
                .iter()
                .any(|artifact| artifact.path.contains("org.example.AppBeta"))
        );

        let flat = find(&records, "org.example.Flat");
        assert_eq!(flat.source, "flatpak");
        assert!(
            flat.artifacts
                .iter()
                .any(|artifact| artifact.kind == AppArtifactKind::Bundle
                    && artifact.path.ends_with("flatpak/app/org.example.Flat"))
        );
        assert!(
            flat.artifacts
                .iter()
                .any(|artifact| artifact.path.ends_with(".var/app/org.example.Flat"))
        );

        let firefox = find(&records, "firefox");
        assert_eq!(firefox.source, "snap");
        assert_eq!(firefox.install_path, "/snap/bin/firefox");
        assert!(
            firefox
                .artifacts
                .iter()
                .any(|artifact| artifact.kind == AppArtifactKind::Support
                    && artifact.path.ends_with("snap/firefox"))
        );
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn parses_spotlight_last_used_dates() {
        let expected = time::macros::datetime!(2026-10-25 09:34:56 UTC).unix_timestamp();
        assert_eq!(parse_mdls_date("2026-10-25 09:34:56 +0000"), Some(expected));
        assert_eq!(parse_mdls_date("(null)"), None);
        assert_eq!(parse_mdls_date(""), None);
        assert_eq!(parse_mdls_date("not a date"), None);
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn parses_batched_spotlight_plist_metadata() {
        let xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<array>
  <dict>
    <key>kMDItemLastUsedDate</key>
    <date>2026-10-25T09:34:56Z</date>
    <key>kMDItemPhysicalSize</key>
    <integer>315797504</integer>
  </dict>
  <dict>
    <key>kMDItemLastUsedDate</key>
    <date>2026-11-01T12:00:00Z</date>
  </dict>
  <dict/>
</array>
</plist>"#;
        let parsed = parse_mdls_plist(xml);
        assert_eq!(parsed.len(), 3);
        assert_eq!(
            parsed[0].last_used,
            Some(time::macros::datetime!(2026-10-25 09:34:56 UTC).unix_timestamp())
        );
        assert_eq!(parsed[0].physical_size, Some(315_797_504));
        assert_eq!(
            parsed[1].last_used,
            Some(time::macros::datetime!(2026-11-01 12:00:00 UTC).unix_timestamp())
        );
        assert_eq!(parsed[1].physical_size, None);
        assert_eq!(parsed[2], SpotlightBundleMeta::default());
    }

    #[test]
    fn fast_discovery_reuses_persistent_size_cache() {
        let dir = TempDir::new("fast-cache");
        let applications = dir.join(&["Applications"]);
        let library = dir.join(&["Library"]);
        write_app(&applications, "FastApp", "com.example.fast");
        write_file(&library.join("Caches/com.example.fast/blob.bin"), 16 * 1024);
        let environment = mac_environment(dir.path());
        let data_dir = dir.join(&["data"]);

        let mut cache = AppSizeCache::load(&data_dir);
        let mut first = discover_apps_fast_with(&environment, &cache, false);
        assert_eq!(first.records.len(), 1);
        assert!(first.records[0].sizes_pending);
        assert!(!first.pending_paths.is_empty());

        finish_pending_sizes(&mut first.records, &first.pending_paths, &mut cache);
        assert!(!first.records[0].sizes_pending);
        assert!(first.records[0].bundle_bytes > 0);
        assert!(first.records[0].data_bytes > 0);
        cache.save(&data_dir).expect("save size cache");

        let reloaded = AppSizeCache::load(&data_dir);
        let second = discover_apps_fast_with(&environment, &reloaded, false);
        assert_eq!(second.records.len(), 1);
        assert!(!second.records[0].sizes_pending);
        assert!(second.pending_paths.is_empty());
        assert_eq!(second.records[0].total_bytes, first.records[0].total_bytes);
    }
}
