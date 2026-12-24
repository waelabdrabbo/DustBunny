//! Installed-application inventory, footprint discovery, and reviewed
//! uninstall/reset plans.
//!
//! Discovery is driven by [`AppEnvironment`], so the platform root tables and
//! catalogs can be exercised with synthetic macOS, Windows, and Linux profiles.
//! Companion paths match a bundle id on component boundaries, a package id, or
//! an installer-derived folder name and are selected by default. On macOS a
//! looser bundle-id prefix or a leading display-name match is also listed, but
//! left unselected for review; a display name is never matched as a substring.

use crate::cleanup::{
    CleanupCategory, CleanupFailure, CleanupPlan, CleanupPlanItem, CleanupResult, SafetyLevel,
    delete_paths_permanently, trash_paths, validate_app_uninstall_path,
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
    UserData,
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
            Self::UserData => "user_data",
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
    /// Base64 paths of the files a grouped artifact stands for; `path` is
    /// then a display pattern such as `…/DiagnosticReports/App-*`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<String>,
    /// The folder could not be read, so `allocated` is not its size.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unmeasured: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InstalledAppRecord {
    pub id: String,
    pub name: String,
    pub version: Option<String>,
    pub publisher: Option<String>,
    pub install_path: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cask_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uninstall_string: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_uninstall_string: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry_key: Option<String>,
    pub last_used: Option<i64>,
    pub bundle_bytes: u64,
    pub data_bytes: u64,
    #[serde(default)]
    pub review_bytes: u64,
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

const APP_SIZE_CACHE_TTL_SECS: i64 = 24 * 60 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct CachedPathSize {
    mtime_secs: i64,
    #[serde(default)]
    child_mtime_secs: i64,
    #[serde(default)]
    child_count: u32,
    #[serde(default)]
    cached_at_secs: i64,
    allocated: u64,
}

impl AppSizeCache {
    const RELATIVE_PATH: &'static str = "apps/size-cache.json";

    pub fn load(data_dir: &Path) -> Self {
        Self::load_file(&data_dir.join(Self::RELATIVE_PATH))
    }

    pub fn save(&self, data_dir: &Path) -> Result<()> {
        self.save_file(&data_dir.join(Self::RELATIVE_PATH))
    }

    /// Load a cache kept at `path`; an unreadable file is an empty cache.
    pub fn load_file(path: &Path) -> Self {
        let Ok(bytes) = std::fs::read(path) else {
            return Self::default();
        };
        serde_json::from_slice(&bytes).unwrap_or_default()
    }

    /// Write the cache to `path` atomically.
    pub fn save_file(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let encoded = serde_json::to_vec(self)?;
        let temp = path.with_file_name(format!(".size-cache.{}.tmp", uuid::Uuid::now_v7()));
        {
            use std::io::Write;
            let mut file = std::fs::File::create(&temp)?;
            file.write_all(&encoded)?;
            let _ = file.sync_all();
        }
        match std::fs::rename(&temp, path) {
            Ok(()) => Ok(()),
            Err(err) => {
                #[cfg(windows)]
                if path.exists()
                    && std::fs::remove_file(path).is_ok()
                    && std::fs::rename(&temp, path).is_ok()
                {
                    return Ok(());
                }
                let _ = std::fs::remove_file(&temp);
                Err(err.into())
            }
        }
    }

    pub fn get(&self, path: &Path) -> Option<u64> {
        let key = path.to_string_lossy();
        let entry = self.entries.get(key.as_ref())?;
        let now = now_unix_secs();
        if entry.cached_at_secs > 0
            && now.saturating_sub(entry.cached_at_secs) > APP_SIZE_CACHE_TTL_SECS
        {
            return None;
        }
        let (mtime_secs, child_mtime_secs, child_count) = path_fingerprint(path)?;
        (entry.mtime_secs == mtime_secs
            && entry.child_mtime_secs == child_mtime_secs
            && entry.child_count == child_count)
            .then_some(entry.allocated)
    }

    /// The size last recorded for `path`, even when the folder has changed
    /// since: a placeholder to show while it is measured again.
    pub fn last_known(&self, path: &Path) -> Option<u64> {
        self.entries
            .get(path.to_string_lossy().as_ref())
            .map(|entry| entry.allocated)
    }

    pub fn insert(&mut self, path: &Path, allocated: u64) {
        let Some((mtime_secs, child_mtime_secs, child_count)) = path_fingerprint(path) else {
            return;
        };
        self.entries.insert(
            path.to_string_lossy().into_owned(),
            CachedPathSize {
                mtime_secs,
                child_mtime_secs,
                child_count,
                cached_at_secs: now_unix_secs(),
                allocated,
            },
        );
    }

    pub fn retain_existing_paths(&mut self, active: &HashSet<String>) {
        self.entries.retain(|key, _| active.contains(key));
    }
}

fn now_unix_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn path_fingerprint(path: &Path) -> Option<(i64, i64, u32)> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    let mtime = system_time_secs(meta.modified().ok()?);
    if !meta.is_dir() {
        return Some((mtime, 0, 0));
    }
    let mut max_child_mtime = mtime;
    let mut count = 0u32;
    if let Ok(entries) = std::fs::read_dir(path) {
        for entry in entries.flatten().take(256) {
            count = count.saturating_add(1);
            if let Ok(cmeta) = entry.metadata()
                && let Ok(cm) = cmeta.modified()
            {
                let secs = system_time_secs(cm);
                if secs > max_child_mtime {
                    max_child_mtime = secs;
                }
            }
        }
    }
    Some((mtime, max_child_mtime, count))
}

fn system_time_secs(modified: std::time::SystemTime) -> i64 {
    modified
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs() as i64)
        .or_else(|| {
            std::time::UNIX_EPOCH
                .duration_since(modified)
                .ok()
                .map(|d| -(d.as_secs() as i64))
        })
        .unwrap_or(0)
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unmeasured: bool,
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
    uninstall_string: Option<String>,
    quiet_uninstall_string: Option<String>,
    registry_key: Option<String>,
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
    system_library: Option<PathBuf>,
    receipts_dir: Option<PathBuf>,
    user_cache: Option<PathBuf>,
    user_temp: Option<PathBuf>,
    desktop_dirs: Vec<PathBuf>,
    flatpak_app_dirs: Vec<PathBuf>,
    snap_dir: Option<PathBuf>,
    cache: Option<PathBuf>,
    config: Option<PathBuf>,
    data: Option<PathBuf>,
    data_local: Option<PathBuf>,
    state: Option<PathBuf>,
    program_data: Option<PathBuf>,
    start_menu_dirs: Vec<PathBuf>,
    desktop_dir: Option<PathBuf>,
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
            system_library: None,
            receipts_dir: None,
            user_cache: None,
            user_temp: None,
            desktop_dirs: Vec::new(),
            flatpak_app_dirs: Vec::new(),
            snap_dir: None,
            cache: None,
            config: None,
            data: None,
            data_local: None,
            state: None,
            program_data: None,
            start_menu_dirs: Vec::new(),
            desktop_dir: None,
            catalog: Vec::new(),
            running: RunningApps::default(),
            last_used: HashMap::new(),
        }
    }
}

/// A bare environment for tests: no discovery, only the paths a test sets.
#[cfg(test)]
pub(crate) fn test_environment(home: &Path, library: &Path) -> AppEnvironment {
    AppEnvironment {
        home: Some(home.to_owned()),
        library: Some(library.to_owned()),
        ..AppEnvironment::default()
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

    /// User `~/Library` path when configured (macOS).
    pub fn user_library(&self) -> Option<&Path> {
        self.library.as_deref()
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
                        "Application Scripts",
                        "Caches",
                        "Containers",
                        "Cookies",
                        "Group Containers",
                        "Preferences",
                        "Saved Application State",
                        "Logs",
                        "LaunchAgents",
                        "HTTPStorages",
                        "WebKit",
                        "Audio/Plug-Ins",
                        "PreferencePanes",
                        "QuickLook",
                        "Internet Plug-Ins",
                        "Screen Savers",
                        "Services",
                    ] {
                        roots.push(library.join(relative));
                    }
                }
                if let Some(sys_lib) = self.system_library.as_deref() {
                    for relative in [
                        "Application Support",
                        "Caches",
                        "Preferences",
                        "LaunchAgents",
                        "LaunchDaemons",
                        "PrivilegedHelperTools",
                        "Frameworks",
                        "Audio/Plug-Ins",
                        "PreferencePanes",
                        "QuickLook",
                        "Internet Plug-Ins",
                    ] {
                        roots.push(sys_lib.join(relative));
                    }
                }
                if let Some(user_cache) = self.user_cache.as_deref() {
                    roots.push(user_cache.to_path_buf());
                    roots.extend(code_sign_clones(user_cache));
                }
                if let Some(user_temp) = self.user_temp.as_deref() {
                    roots.push(user_temp.to_path_buf());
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
                for root in [
                    &self.config,
                    &self.data_local,
                    &self.program_data,
                    &self.desktop_dir,
                ]
                .into_iter()
                .flatten()
                {
                    roots.push(root.clone());
                }
                roots.extend(self.start_menu_dirs.iter().cloned());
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

    pub(crate) fn discover() -> Self {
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
    discover_apps_fast_with_mode(&environment, cache, true, false)
}

/// Fast initial inventory for an explicit refresh: seeds placeholders from
/// `cache.last_known` so rows do not drop to zero while every path is queued
/// for fresh measurement.
pub fn discover_apps_fast_forced(cache: &AppSizeCache) -> FastAppsResult {
    let environment = AppEnvironment::discover();
    discover_apps_fast_with_mode(&environment, cache, true, true)
}

pub fn discover_apps_fast_with(
    environment: &AppEnvironment,
    cache: &AppSizeCache,
    use_spotlight: bool,
) -> FastAppsResult {
    discover_apps_fast_with_mode(environment, cache, use_spotlight, false)
}

fn discover_apps_fast_with_mode(
    environment: &AppEnvironment,
    cache: &AppSizeCache,
    use_spotlight: bool,
    force_remeasure: bool,
) -> FastAppsResult {
    let records = match environment.platform {
        PlatformKind::Macos => collect_macos_records(environment),
        PlatformKind::Windows => collect_windows_records(environment),
        PlatformKind::Linux => collect_linux_records(environment),
    };
    finalize_fast(records, environment, cache, use_spotlight, force_remeasure)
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
    let mut by_path: HashMap<String, Option<u64>> = HashMap::with_capacity(pending_paths.len());
    let mut uncached: Vec<PathBuf> = Vec::new();
    for path in pending_paths {
        match cache.get(path) {
            Some(allocated) => {
                by_path.insert(path.display().to_string(), Some(allocated));
            }
            None => uncached.push(path.clone()),
        }
    }
    let measured = measure_paths(&uncached);
    for (path, allocated) in uncached.iter().zip(measured) {
        if let Some(allocated) = allocated {
            cache.insert(path, allocated);
        }
        by_path.insert(path.display().to_string(), allocated);
    }
    for record in records.iter_mut() {
        let mut updated = false;
        for artifact in &mut record.artifacts {
            if let Some(&allocated) = by_path.get(&artifact.path) {
                artifact.allocated = allocated.unwrap_or(0);
                artifact.unmeasured = allocated.is_none();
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
    let mut pending = Vec::new();
    for artifact in &mut record.artifacts {
        if !artifact.members.is_empty() {
            continue;
        }
        let path = Path::new(&artifact.path);
        if let Some(cached) = cache.get(path) {
            artifact.allocated = cached;
            artifact.unmeasured = false;
        } else if artifact.kind == AppArtifactKind::Bundle
            && artifact.path == record.install_path
            && artifact.allocated > 0
            && cache.last_known(path).is_none()
        {
            continue;
        } else {
            pending.push(path.to_path_buf());
        }
    }
    if pending.is_empty() {
        recompute_totals(record);
        record.sizes_pending = false;
        return;
    }
    let measured = measure_paths(&pending);
    for (path, allocated) in pending.iter().zip(measured) {
        if let Some(allocated) = allocated {
            cache.insert(path, allocated);
        }
        let display = path.display().to_string();
        for artifact in &mut record.artifacts {
            if artifact.path == display {
                artifact.allocated = allocated.unwrap_or(0);
                artifact.unmeasured = allocated.is_none();
            }
        }
    }
    recompute_totals(record);
    record.sizes_pending = false;
}

/// Bring one app's record up to date after an action changed it on disk:
/// artifacts that are gone are dropped and the rest measured again. `None`
/// when `uninstalled` and the app's bundle is gone, so the app leaves the
/// list without the whole inventory being rebuilt.
pub fn refresh_app_record(
    mut record: InstalledAppRecord,
    cache: &mut AppSizeCache,
    uninstalled: bool,
) -> Option<InstalledAppRecord> {
    let install = record.install_path.trim();
    if uninstalled && (install.is_empty() || std::fs::symlink_metadata(install).is_err()) {
        return None;
    }
    let exists = |path: &str| std::fs::symlink_metadata(path).is_ok();
    record.artifacts.retain_mut(|artifact| {
        if artifact.members.is_empty() {
            return exists(&artifact.path);
        }
        artifact.members.retain(|member| {
            decode_path(member).is_some_and(|path| std::fs::symlink_metadata(path).is_ok())
        });
        !artifact.members.is_empty()
    });
    let singles: Vec<PathBuf> = record
        .artifacts
        .iter()
        .filter(|artifact| artifact.members.is_empty())
        .map(|artifact| PathBuf::from(&artifact.path))
        .collect();
    let mut sizes = measure_paths(&singles).into_iter();
    for artifact in &mut record.artifacts {
        if artifact.members.is_empty() {
            let size = sizes.next().flatten();
            if let Some(size) = size {
                cache.insert(Path::new(&artifact.path), size);
            }
            artifact.allocated = size.unwrap_or(0);
            artifact.unmeasured = size.is_none();
        } else {
            let members: Vec<PathBuf> = artifact
                .members
                .iter()
                .filter_map(|m| decode_path(m))
                .collect();
            let sizes = measure_paths(&members);
            artifact.unmeasured = sizes.iter().any(Option::is_none);
            artifact.allocated = sizes
                .iter()
                .fold(0u64, |total, size| total.saturating_add(size.unwrap_or(0)));
        }
    }
    recompute_totals(&mut record);
    record.sizes_pending = false;
    Some(record)
}

/// Copy the sizes a background pass measured into the current records,
/// leaving any record the pass did not see, or that changed since, as it is.
pub fn merge_measured_sizes(current: &mut [InstalledAppRecord], measured: &[InstalledAppRecord]) {
    let by_id: HashMap<&str, &InstalledAppRecord> = measured
        .iter()
        .map(|record| (record.id.as_str(), record))
        .collect();
    for record in current.iter_mut() {
        if !record.sizes_pending {
            continue;
        }
        let Some(source) = by_id.get(record.id.as_str()) else {
            continue;
        };
        let sizes: HashMap<&str, (u64, bool)> = source
            .artifacts
            .iter()
            .map(|artifact| {
                (
                    artifact.path.as_str(),
                    (artifact.allocated, artifact.unmeasured),
                )
            })
            .collect();
        for artifact in &mut record.artifacts {
            if let Some(&(allocated, unmeasured)) = sizes.get(artifact.path.as_str()) {
                artifact.allocated = allocated;
                artifact.unmeasured = unmeasured;
            }
        }
        recompute_totals(record);
        record.sizes_pending = source.sizes_pending;
    }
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
            members: artifact.members.clone(),
            unmeasured: artifact.unmeasured,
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
    execute_app_actions_batch(environment, &[(app, plan)], mode, confirmed, data_dir)
}

/// Validate and execute one or more stored app action plans in a single batched
/// filesystem and elevation pass so bulk uninstalls share one Finder Trash
/// operation, one admin prompt, and one journal entry.
pub fn execute_app_actions_batch(
    environment: &AppEnvironment,
    entries: &[(&InstalledAppRecord, &AppActionPlan)],
    mode: DeleteMode,
    confirmed: bool,
    data_dir: &Path,
) -> Result<CleanupResult> {
    if mode == DeleteMode::Permanent && !confirmed {
        return Err(Error::safety("permanent deletion was not confirmed"));
    }
    if entries.is_empty() {
        return Ok(CleanupResult {
            token: uuid::Uuid::now_v7().to_string(),
            removed: 0,
            failed: 0,
            bytes: 0,
            errors: Vec::new(),
            finished_at: crate::now_rfc3339(),
        });
    }
    for (app, _) in entries {
        check_app_action(app)?;
    }

    let token = if entries.len() == 1 {
        entries[0].1.token.clone()
    } else {
        uuid::Uuid::now_v7().to_string()
    };
    let mut items = Vec::new();
    let mut warnings = Vec::new();
    let mut pref_domains = Vec::new();
    let mut journal_items = Vec::new();
    let mut total_allocated = 0u64;

    for (app, plan) in entries {
        #[cfg(not(any(windows, target_os = "linux")))]
        let _ = app;
        #[cfg(windows)]
        let native_uninstalled = if plan.mode == AppActionMode::Uninstall {
            run_windows_native_uninstall(app)
        } else {
            false
        };
        #[cfg(target_os = "linux")]
        let native_uninstalled = if plan.mode == AppActionMode::Uninstall {
            if let Some(cmd) = linux_uninstall_command(app) {
                run_linux_native_uninstall(&cmd)?;
                true
            } else {
                false
            }
        } else {
            false
        };
        #[cfg(not(any(windows, target_os = "linux")))]
        let native_uninstalled = false;

        let roots = action_roots(environment, plan);
        for item in &plan.items {
            if !item.members.is_empty() {
                for encoded in &item.members {
                    let Some(path) = decode_path(encoded) else {
                        return Err(Error::safety("a grouped selection has an unreadable path"));
                    };
                    if !path.exists() {
                        continue;
                    }
                    if environment.platform == PlatformKind::Linux
                        && is_linux_managed_system_path(&path)
                    {
                        continue;
                    }
                    validate_app_uninstall_path(&path, &roots, data_dir)?;
                    let metadata = std::fs::symlink_metadata(&path).ok();
                    items.push(CleanupPlanItem {
                        node_id: 0,
                        path: path.display().to_string(),
                        path_b64: encoded.clone(),
                        resolved_b64: String::new(),
                        category: CleanupCategory::AppLeftovers,
                        safety: item.safety,
                        allocated: allocated_size(&path),
                        is_dir: metadata.is_none_or(|metadata| metadata.is_dir()),
                    });
                }
                continue;
            }
            let path = plan_item_path(item);
            if environment.platform == PlatformKind::Linux && is_linux_managed_system_path(&path) {
                continue;
            }
            if native_uninstalled && !path.exists() {
                continue;
            }
            validate_app_uninstall_path(&path, &roots, data_dir)?;
            items.push(CleanupPlanItem {
                node_id: 0,
                path: item.path.clone(),
                path_b64: item.path_b64.clone(),
                resolved_b64: String::new(),
                category: CleanupCategory::AppLeftovers,
                safety: item.safety,
                allocated: item.allocated,
                is_dir: std::fs::symlink_metadata(&path)
                    .map(|metadata| metadata.is_dir())
                    .unwrap_or(true),
            });
        }
        bootout_launch_agents(plan);
        for domain in preference_domains(&plan.items) {
            if !pref_domains.contains(&domain) {
                pref_domains.push(domain);
            }
        }
        total_allocated = total_allocated.saturating_add(plan.total_allocated);
        warnings.extend(plan.warnings.iter().cloned());
        journal_items.extend(plan.items.iter().cloned());
    }

    let (user_items, elevated_items): (Vec<CleanupPlanItem>, Vec<CleanupPlanItem>) = items
        .into_iter()
        .partition(|item| !requires_macos_elevation(&cleanup_item_path(item)));
    let user_plan = CleanupPlan {
        token: token.clone(),
        scan_id: String::new(),
        items: user_items,
        total_allocated,
        warnings: warnings.clone(),
        blocked: Vec::new(),
    };
    let mut result = if user_plan.items.is_empty() {
        CleanupResult {
            token: user_plan.token.clone(),
            removed: 0,
            failed: 0,
            bytes: 0,
            errors: Vec::new(),
            finished_at: crate::now_rfc3339(),
        }
    } else {
        match mode {
            DeleteMode::Trash => trash_paths(&user_plan),
            DeleteMode::Permanent => delete_paths_permanently(&user_plan),
        }
    };
    if !elevated_items.is_empty() {
        let elevated_result = remove_macos_elevated_items(&user_plan.token, &elevated_items);
        result.removed += elevated_result.removed;
        result.failed += elevated_result.failed;
        result.bytes = result.bytes.saturating_add(elevated_result.bytes);
        result.errors.extend(elevated_result.errors);
    }
    if !pref_domains.is_empty() {
        flush_cfprefsd(&pref_domains);
    }
    #[cfg(windows)]
    for (app, plan) in entries {
        if plan.mode == AppActionMode::Uninstall {
            cleanup_windows_registry_remnants(app);
        }
    }
    let journal_plan = AppActionPlan {
        token,
        app_id: if entries.len() == 1 {
            entries[0].1.app_id.clone()
        } else {
            format!("batch:{}", entries.len())
        },
        mode: entries[0].1.mode,
        items: journal_items,
        total_allocated,
        warnings,
    };
    if let Err(err) = append_action_journal(data_dir, &journal_plan, mode, &result) {
        tracing::warn!(?err, "cannot write app action journal entry");
    }
    Ok(result)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowsUninstallCommand {
    pub program: String,
    pub args: Vec<String>,
}

/// Parse a Windows registry `QuietUninstallString` or `UninstallString` into an
/// executable path and argument vector without invoking `cmd.exe`. Rejects
/// strings containing shell metacharacters.
pub fn parse_windows_uninstall_command(
    quiet: Option<&str>,
    standard: Option<&str>,
) -> Option<WindowsUninstallCommand> {
    let (raw, is_quiet) = match quiet.map(str::trim).filter(|s| !s.is_empty()) {
        Some(q) => (q, true),
        None => (standard.map(str::trim).filter(|s| !s.is_empty())?, false),
    };
    if raw
        .bytes()
        .any(|b| matches!(b, b'&' | b'|' | b';' | b'>' | b'<' | b'`' | b'\r' | b'\n'))
    {
        return None;
    }

    let (program, rest) = split_windows_command_head(raw)?;
    let mut args = split_windows_args(rest);

    let prog_lower = program
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(&program)
        .to_ascii_lowercase();
    if prog_lower == "msiexec" || prog_lower == "msiexec.exe" {
        for arg in &mut args {
            let upper = arg.to_ascii_uppercase();
            if upper == "/I" || upper == "-I" {
                *arg = "/X".to_owned();
            } else if let Some(rest_guid) = upper.strip_prefix("/I{") {
                *arg = format!("/X{{{}", &arg[3..3 + rest_guid.len()]);
            }
        }
        if !args
            .iter()
            .any(|arg| arg.to_ascii_lowercase().starts_with("/q"))
        {
            args.push("/qn".to_owned());
        }
        if !args
            .iter()
            .any(|arg| arg.eq_ignore_ascii_case("/norestart"))
        {
            args.push("/norestart".to_owned());
        }
    } else if !is_quiet && args.is_empty() {
        let lower_prog = program.to_ascii_lowercase();
        if lower_prog.ends_with("unins000.exe") || lower_prog.ends_with("unins001.exe") {
            args.push("/VERYSILENT".to_owned());
            args.push("/NORESTART".to_owned());
        }
    }

    Some(WindowsUninstallCommand { program, args })
}

fn split_windows_command_head(raw: &str) -> Option<(String, &str)> {
    let trimmed = raw.trim();
    if let Some(after_quote) = trimmed.strip_prefix('"') {
        let end = after_quote.find('"')?;
        let program = after_quote[..end].trim();
        if program.is_empty() {
            return None;
        }
        return Some((program.to_owned(), after_quote[end + 1..].trim()));
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(pos) = lower.find(".exe") {
        let end = pos + 4;
        if end == trimmed.len() || trimmed.as_bytes()[end].is_ascii_whitespace() {
            return Some((trimmed[..end].trim().to_owned(), trimmed[end..].trim()));
        }
    }
    let mut parts = trimmed.splitn(2, char::is_whitespace);
    let program = parts.next()?.trim();
    if program.is_empty() {
        return None;
    }
    Some((program.to_owned(), parts.next().unwrap_or("").trim()))
}

fn split_windows_args(rest: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    for ch in rest.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            c if c.is_whitespace() && !in_quotes => {
                if !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        args.push(current);
    }
    args
}

/// Candidate `HKCU\Software\...` / `HKLM\Software\...` registry keys to clean
/// after uninstalling a Windows application. Generic vendor names are skipped.
pub fn windows_registry_remnant_keys(app: &InstalledAppRecord) -> Vec<String> {
    const GENERIC_VENDORS: &[&str] = &[
        "microsoft",
        "microsoft corporation",
        "windows",
        "system",
        "default",
        "unknown",
    ];
    let name = app.name.trim();
    if name.len() < 3 || name.contains(['\\', '/', '"', '\0']) {
        return Vec::new();
    }
    let mut keys = Vec::new();
    if let Some(publisher) = app.publisher.as_deref().map(str::trim)
        && publisher.len() >= 3
        && !publisher.contains(['\\', '/', '"', '\0'])
        && !GENERIC_VENDORS
            .iter()
            .any(|v| publisher.eq_ignore_ascii_case(v))
    {
        keys.push(format!(r"HKCU\Software\{publisher}\{name}"));
        keys.push(format!(r"HKLM\Software\{publisher}\{name}"));
    }
    if !GENERIC_VENDORS.iter().any(|v| name.eq_ignore_ascii_case(v)) {
        keys.push(format!(r"HKCU\Software\{name}"));
    }
    keys
}

#[cfg(windows)]
fn run_windows_native_uninstall(app: &InstalledAppRecord) -> bool {
    if app.source == "msix" {
        let family = app.id.trim();
        if family.is_empty()
            || !family
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        {
            return false;
        }
        let escaped = family.replace('\'', "''");
        let script = format!(
            "Get-AppxPackage -ErrorAction SilentlyContinue | Where-Object {{ $_.PackageFamilyName -eq '{escaped}' -or $_.Name -eq '{escaped}' }} | Remove-AppxPackage -ErrorAction SilentlyContinue"
        );
        let mut command = crate::process::command("powershell.exe");
        command.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
        return command
            .status()
            .map(|status| status.success())
            .unwrap_or(false);
    }
    if app.source == "win_installer" {
        let Some(cmd) = parse_windows_uninstall_command(
            app.quiet_uninstall_string.as_deref(),
            app.uninstall_string.as_deref(),
        ) else {
            return false;
        };
        let mut command = crate::process::command(&cmd.program);
        command.args(&cmd.args);
        return command
            .status()
            .map(|status| status.success())
            .unwrap_or(false);
    }
    false
}

#[cfg(windows)]
fn cleanup_windows_registry_remnants(app: &InstalledAppRecord) {
    for key in windows_registry_remnant_keys(app) {
        let mut query = crate::process::command("reg.exe");
        query.args(["query", &key]);
        if query.output().is_ok_and(|out| out.status.success()) {
            let mut del = crate::process::command("reg.exe");
            del.args(["delete", &key, "/f"]);
            let _ = del.status();
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinuxUninstallCommand {
    pub program: String,
    pub args: Vec<String>,
    pub package_manager: String,
}

fn valid_linux_package_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 200
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-' | '+' | ':'))
        && !value.starts_with('-')
}

/// Paths owned by Linux package managers or squashfs mounts that DustBunny must
/// never delete directly from the filesystem.
pub fn is_linux_managed_system_path(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    let normalized = raw.trim_end_matches('/');
    [
        "/usr",
        "/snap",
        "/var/lib/flatpak",
        "/var/lib/snapd",
        "/bin",
        "/sbin",
        "/lib",
        "/lib64",
    ]
    .iter()
    .any(|prefix| normalized == *prefix || normalized.starts_with(&format!("{prefix}/")))
}

/// Build the native Linux uninstall invocation (`flatpak`, `snap`, `apt-get`,
/// `dnf`, or `pacman`) for an installed app record.
pub fn linux_uninstall_command(app: &InstalledAppRecord) -> Option<LinuxUninstallCommand> {
    let target = app
        .uninstall_string
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| app.id.trim());
    if !valid_linux_package_id(target) {
        return None;
    }
    match app.source.as_str() {
        "flatpak" => Some(LinuxUninstallCommand {
            program: "flatpak".to_owned(),
            args: vec![
                "uninstall".to_owned(),
                "-y".to_owned(),
                "--delete-data".to_owned(),
                target.to_owned(),
            ],
            package_manager: "flatpak".to_owned(),
        }),
        "snap" => Some(LinuxUninstallCommand {
            program: "pkexec".to_owned(),
            args: vec!["snap".to_owned(), "remove".to_owned(), target.to_owned()],
            package_manager: "snap".to_owned(),
        }),
        "dpkg" => Some(LinuxUninstallCommand {
            program: "pkexec".to_owned(),
            args: vec![
                "apt-get".to_owned(),
                "remove".to_owned(),
                "-y".to_owned(),
                target.to_owned(),
            ],
            package_manager: "dpkg".to_owned(),
        }),
        "rpm" => Some(LinuxUninstallCommand {
            program: "pkexec".to_owned(),
            args: vec![
                "dnf".to_owned(),
                "remove".to_owned(),
                "-y".to_owned(),
                target.to_owned(),
            ],
            package_manager: "rpm".to_owned(),
        }),
        "pacman" => Some(LinuxUninstallCommand {
            program: "pkexec".to_owned(),
            args: vec![
                "pacman".to_owned(),
                "-R".to_owned(),
                "--noconfirm".to_owned(),
                target.to_owned(),
            ],
            package_manager: "pacman".to_owned(),
        }),
        _ => None,
    }
}

pub fn parse_flatpak_list(output: &str) -> Vec<(String, String, Option<String>)> {
    let mut out = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split('\t');
        let Some(app_id) = parts.next().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let name = parts
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(app_id);
        let version = parts
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        out.push((app_id.to_owned(), name.to_owned(), version));
    }
    out
}

pub fn parse_snap_list(output: &str) -> Vec<(String, Option<String>)> {
    const SYSTEM_SNAPS: &[&str] = &[
        "bare",
        "core",
        "core18",
        "core20",
        "core22",
        "core24",
        "snapd",
        "gtk-common-themes",
        "mesa-2404",
    ];
    let mut out = Vec::new();
    for (idx, line) in output.lines().enumerate() {
        if idx == 0 && line.to_ascii_lowercase().starts_with("name") {
            continue;
        }
        let cols: Vec<&str> = line.split_whitespace().collect();
        let Some(&name) = cols.first() else {
            continue;
        };
        if SYSTEM_SNAPS.contains(&name)
            || name.starts_with("gnome-")
            || name.starts_with("kde-frameworks-")
        {
            continue;
        }
        let version = cols.get(1).map(|v| (*v).to_owned());
        out.push((name.to_owned(), version));
    }
    out
}

pub fn parse_dpkg_owner(output: &str) -> Option<String> {
    let first = output.lines().next()?.trim();
    let (pkg, _) = first.split_once(':')?;
    let pkg = pkg.split(':').next()?.trim();
    valid_linux_package_id(pkg).then(|| pkg.to_owned())
}

pub fn parse_rpm_owner(output: &str) -> Option<String> {
    let first = output.lines().next()?.trim();
    if first.contains("not owned") || first.is_empty() {
        return None;
    }
    valid_linux_package_id(first).then(|| first.to_owned())
}

pub fn parse_pacman_owner(output: &str) -> Option<String> {
    let first = output.lines().next()?.trim();
    let (_, rest) = first.split_once("is owned by ")?;
    let pkg = rest.split_whitespace().next()?.trim();
    valid_linux_package_id(pkg).then(|| pkg.to_owned())
}

#[cfg(target_os = "linux")]
fn run_linux_native_uninstall(cmd: &LinuxUninstallCommand) -> Result<()> {
    let output = crate::process::command(&cmd.program)
        .args(&cmd.args)
        .output()
        .map_err(|err| {
            Error::Io(std::io::Error::new(
                err.kind(),
                format!(
                    "could not launch {} uninstaller: {err}",
                    cmd.package_manager
                ),
            ))
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let lower = stderr.to_ascii_lowercase();
        if lower.contains("dismissed") || lower.contains("cancel") {
            return Err(Error::Canceled);
        }
        return Err(Error::internal(if stderr.is_empty() {
            format!(
                "{} uninstall failed with status {}",
                cmd.package_manager,
                output.status.code().unwrap_or(-1)
            )
        } else {
            format!("{} uninstall failed: {stderr}", cmd.package_manager)
        }));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn detect_linux_distro_package(binary: &str) -> Option<(String, String)> {
    if binary.is_empty() || !binary.starts_with('/') {
        return None;
    }
    if let Ok(out) = crate::process::command("dpkg")
        .args(["-S", binary])
        .output()
        && out.status.success()
        && let Some(pkg) = parse_dpkg_owner(&String::from_utf8_lossy(&out.stdout))
    {
        return Some(("dpkg".to_owned(), pkg));
    }
    if let Ok(out) = crate::process::command("rpm")
        .args(["-qf", "--qf", "%{NAME}\n", binary])
        .output()
        && out.status.success()
        && let Some(pkg) = parse_rpm_owner(&String::from_utf8_lossy(&out.stdout))
    {
        return Some(("rpm".to_owned(), pkg));
    }
    if let Ok(out) = crate::process::command("pacman")
        .args(["-Qo", binary])
        .output()
        && out.status.success()
        && let Some(pkg) = parse_pacman_owner(&String::from_utf8_lossy(&out.stdout))
    {
        return Some(("pacman".to_owned(), pkg));
    }
    None
}

pub fn preference_domains(items: &[AppPlanItem]) -> Vec<String> {
    let mut domains = Vec::new();
    let mut seen = HashSet::new();
    let mut push_path = |path: &Path| {
        if let Some(name) = path.file_name().and_then(OsStr::to_str)
            && let Some(stem) = name.strip_suffix(".plist")
            && !stem.is_empty()
            && seen.insert(stem.to_owned())
        {
            domains.push(stem.to_owned());
        }
    };
    for item in items {
        if item.kind != AppArtifactKind::Preferences {
            continue;
        }
        if !item.members.is_empty() {
            for encoded in &item.members {
                if let Some(path) = decode_path(encoded) {
                    push_path(&path);
                }
            }
        } else {
            push_path(&plan_item_path(item));
        }
    }
    domains
}

fn bootout_launch_agents(plan: &AppActionPlan) {
    #[cfg(target_os = "macos")]
    {
        let uid = current_uid();
        let target_domain = format!("gui/{uid}");
        for item in &plan.items {
            if item.kind != AppArtifactKind::LaunchAgent {
                continue;
            }
            let path = plan_item_path(item);
            if path.extension().and_then(OsStr::to_str) != Some("plist") {
                continue;
            }
            let _ = crate::process::command("/bin/launchctl")
                .args(["bootout", &target_domain])
                .arg(&path)
                .status();
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = plan;
    }
}

fn flush_cfprefsd(domains: &[String]) {
    #[cfg(target_os = "macos")]
    {
        for domain in domains {
            if domain.is_empty() || domain.starts_with('-') {
                continue;
            }
            let _ = crate::process::command("/usr/bin/defaults")
                .args(["delete", domain])
                .status();
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = domains;
    }
}

#[cfg(target_os = "macos")]
fn current_uid() -> u32 {
    unsafe { libc::geteuid() }
}

#[cfg(any(target_os = "windows", test))]
fn matching_pids<'a>(
    install_path: &str,
    processes: impl IntoIterator<Item = (u32, &'a Path)>,
) -> Vec<u32> {
    let install_path = install_path.trim();
    if install_path.is_empty() {
        return Vec::new();
    }
    let install = Path::new(install_path);
    processes
        .into_iter()
        .filter(|(_, exe)| path_is_under(exe, install))
        .map(|(pid, _)| pid)
        .collect()
}

#[cfg(target_os = "windows")]
fn running_pids_under(install_path: &str) -> Vec<u32> {
    use sysinfo::{ProcessRefreshKind, RefreshKind, UpdateKind};
    let system = sysinfo::System::new_with_specifics(
        RefreshKind::nothing()
            .with_processes(ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet)),
    );
    matching_pids(
        install_path,
        system
            .processes()
            .iter()
            .filter_map(|(pid, process)| Some((pid.as_u32(), process.exe()?))),
    )
}

#[cfg(target_os = "windows")]
fn taskkill_pids(pids: &[u32], force: bool) {
    if pids.is_empty() {
        return;
    }
    let mut command = crate::process::command("taskkill");
    if force {
        command.arg("/F");
    }
    command.arg("/T");
    for pid in pids {
        command.arg("/PID").arg(pid.to_string());
    }
    let _ = command.status();
}

/// Ask a running app to quit gracefully, force-closing it if it stays running.
pub fn quit_app(app: &InstalledAppRecord) -> Result<bool> {
    if !app.running {
        return Ok(true);
    }
    #[cfg(target_os = "macos")]
    {
        let escaped_id = app.id.replace('\\', "\\\\").replace('"', "\\\"");
        let by_id = crate::process::command("/usr/bin/osascript")
            .args([
                "-e",
                &format!("tell application id \"{escaped_id}\" to quit"),
            ])
            .status();
        if !by_id.is_ok_and(|status| status.success()) {
            let escaped_name = app.name.replace('\\', "\\\\").replace('"', "\\\"");
            let _ = crate::process::command("/usr/bin/osascript")
                .args([
                    "-e",
                    &format!("tell application \"{escaped_name}\" to quit"),
                ])
                .status();
        }
    }
    #[cfg(target_os = "windows")]
    {
        let pids = running_pids_under(&app.install_path);
        taskkill_pids(&pids, false);
    }
    #[cfg(target_os = "linux")]
    {
        let _ = crate::process::command("pkill")
            .args(["-TERM", "-f", &app.install_path])
            .status();
    }
    for _ in 0..6 {
        std::thread::sleep(std::time::Duration::from_millis(250));
        if !RunningApps::discover().is_running(&app.install_path) {
            return Ok(true);
        }
    }
    #[cfg(target_os = "windows")]
    {
        let remaining = running_pids_under(&app.install_path);
        taskkill_pids(&remaining, true);
    }
    #[cfg(target_os = "linux")]
    {
        let _ = crate::process::command("pkill")
            .args(["-KILL", "-f", &app.install_path])
            .status();
    }
    for _ in 0..6 {
        std::thread::sleep(std::time::Duration::from_millis(250));
        if !RunningApps::discover().is_running(&app.install_path) {
            return Ok(true);
        }
    }
    Ok(!RunningApps::discover().is_running(&app.install_path))
}

pub fn is_valid_cask_token(token: &str) -> bool {
    !token.is_empty()
        && !token.starts_with('-')
        && token.bytes().all(|b| {
            b.is_ascii_lowercase()
                || b.is_ascii_digit()
                || matches!(b, b'-' | b'_' | b'@' | b'.' | b'+')
        })
}

pub fn discover_homebrew_casks_in(caskroom_roots: &[PathBuf]) -> HashMap<String, String> {
    let mut by_app_name = HashMap::new();
    for root in caskroom_roots {
        let Ok(casks) = std::fs::read_dir(root) else {
            continue;
        };
        for cask_entry in casks.flatten() {
            let cask_path = cask_entry.path();
            if !cask_path.is_dir() {
                continue;
            }
            let Some(cask_token) = cask_entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if cask_token.starts_with('.') || !is_valid_cask_token(&cask_token) {
                continue;
            }
            let Ok(versions) = std::fs::read_dir(&cask_path) else {
                continue;
            };
            for ver_entry in versions.flatten() {
                let ver_path = ver_entry.path();
                if !ver_path.is_dir() {
                    continue;
                }
                if ver_entry.file_name().to_str() == Some(".metadata") {
                    continue;
                }
                if let Ok(items) = std::fs::read_dir(&ver_path) {
                    for item in items.flatten() {
                        let name = item.file_name();
                        if let Some(name_str) = name.to_str()
                            && name_str.ends_with(".app")
                        {
                            by_app_name
                                .entry(name_str.to_ascii_lowercase())
                                .or_insert_with(|| cask_token.clone());
                        }
                    }
                }
            }
        }
    }
    by_app_name
}

pub fn uninstall_homebrew_cask(cask: &str) -> Result<String> {
    if !is_valid_cask_token(cask) {
        return Err(Error::safety(format!(
            "invalid Homebrew cask token: {cask}"
        )));
    }
    let brew = [
        PathBuf::from("/opt/homebrew/bin/brew"),
        PathBuf::from("/usr/local/bin/brew"),
    ]
    .into_iter()
    .find(|path| path.is_file())
    .unwrap_or_else(|| PathBuf::from("brew"));
    let output = crate::process::command(brew)
        .args(["uninstall", "--cask", cask])
        .output()
        .map_err(|err| Error::internal(format!("cannot run brew: {err}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(Error::internal(if stderr.is_empty() {
            format!("brew uninstall --cask {cask} failed")
        } else {
            stderr
        }));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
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
    let user_data_parents = [environment.home.as_deref(), environment.library.as_deref()];
    for item in &plan.items {
        let path = plan_item_path(item);
        let Some(parent) = path.parent() else {
            continue;
        };
        let allowed = match item.kind {
            AppArtifactKind::Bundle => true,
            AppArtifactKind::UserData => user_data_parents.contains(&Some(parent)),
            _ => false,
        };
        if allowed {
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
    environment.system_library = Some(PathBuf::from("/Library"));
    environment.receipts_dir = Some(PathBuf::from("/var/db/receipts"));
    environment.user_cache = darwin_user_dir(DarwinUserDir::Cache);
    environment.user_temp = darwin_user_dir(DarwinUserDir::Temp);
}

/// The folder beside the per-user cache where macOS keeps the copies it
/// makes of an app while checking its signature.
fn code_sign_clones(user_cache: &Path) -> Option<PathBuf> {
    Some(user_cache.parent()?.join("X"))
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
enum DarwinUserDir {
    Cache,
    Temp,
}

#[cfg(target_os = "macos")]
fn darwin_user_dir(which: DarwinUserDir) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let name = match which {
        DarwinUserDir::Cache => libc::_CS_DARWIN_USER_CACHE_DIR,
        DarwinUserDir::Temp => libc::_CS_DARWIN_USER_TEMP_DIR,
    };
    let mut buffer = vec![0u8; libc::PATH_MAX as usize];
    let length = unsafe { libc::confstr(name, buffer.as_mut_ptr().cast(), buffer.len()) };
    if length == 0 || length > buffer.len() {
        return None;
    }
    buffer.truncate(length - 1);
    std::fs::canonicalize(PathBuf::from(std::ffi::OsString::from_vec(buffer))).ok()
}

#[cfg(not(target_os = "macos"))]
fn darwin_user_dir(_which: DarwinUserDir) -> Option<PathBuf> {
    None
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
    if let Some(roaming) = environment.config.as_deref() {
        environment.start_menu_dirs.push(
            roaming
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
        );
    }
    if let Some(program_data) = environment.program_data.as_deref() {
        environment.start_menu_dirs.push(
            program_data
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
        );
    }
    if let Some(home) = environment.home.as_deref() {
        environment.desktop_dir = Some(home.join("Desktop"));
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
    let owners = MacOwners::new(bundles.iter().map(MacOwner::new).collect());
    let mut companions: Vec<Vec<AppArtifact>> = vec![Vec::new(); bundles.len()];
    let library = environment.library.as_deref();
    if let Some(library) = library {
        for directory in MAC_COMPANION_DIRS {
            let mut path = library.to_path_buf();
            for part in directory.relative {
                path.push(part);
            }
            collect_companions(&path, directory, &owners, &mut companions);
        }
    }
    if let Some(sys_lib) = environment.system_library.as_deref() {
        for directory in MAC_SYSTEM_COMPANION_DIRS {
            let mut path = sys_lib.to_path_buf();
            for part in directory.relative {
                path.push(part);
            }
            let before_lens: Vec<usize> = companions.iter().map(Vec::len).collect();
            collect_companions(&path, directory, &owners, &mut companions);
            if matches!(
                directory.relative,
                ["Frameworks"] | ["PrivilegedHelperTools"] | ["LaunchDaemons"]
            ) {
                for (items, prev) in companions.iter_mut().zip(before_lens) {
                    for artifact in &mut items[prev..] {
                        artifact.default_selected = false;
                    }
                }
            }
        }
    }
    if let Some(receipts_dir) = environment.receipts_dir.as_deref() {
        collect_receipt_bom_artifacts(receipts_dir, &bundles, &mut companions);
    }
    if let Some(user_cache) = environment.user_cache.as_deref() {
        collect_companions(user_cache, &MAC_USER_CACHE_DIR, &owners, &mut companions);
        if let Some(clones) = code_sign_clones(user_cache) {
            collect_companions(&clones, &MAC_USER_CACHE_DIR, &owners, &mut companions);
        }
    }
    if let Some(user_temp) = environment.user_temp.as_deref() {
        collect_temp_files(user_temp, &owners, &bundles, &mut companions);
    }
    if let Some(library) = library {
        collect_crash_reports(
            &library.join("Logs").join("DiagnosticReports"),
            &owners,
            &mut companions,
        );
    }
    if let Some(home) = environment.home.as_deref() {
        collect_user_data(home, true, &owners, &mut companions);
    }
    if let Some(library) = library {
        collect_user_data(library, false, &owners, &mut companions);
    }
    let group_containers = library
        .map(|library| directory_names(&library.join("Group Containers")))
        .unwrap_or_default();
    let launch_agents = library
        .map(|library| directory_names(&library.join("LaunchAgents")))
        .unwrap_or_default();
    let homebrew_casks = discover_homebrew_casks_in(&[
        PathBuf::from("/opt/homebrew/Caskroom"),
        PathBuf::from("/usr/local/Caskroom"),
    ]);
    let mut records = Vec::with_capacity(bundles.len());
    for (bundle, found) in bundles.iter().zip(companions) {
        let mut artifacts = Vec::new();
        push_artifact(
            &mut artifacts,
            install_folder(bundle, environment, &bundles).unwrap_or_else(|| bundle.path.clone()),
            AppArtifactKind::Bundle,
            Vec::new(),
        );
        artifacts.extend(found);
        if let Some(library) = library {
            for container in &group_containers {
                if !bundle_id_in_name(container, &bundle.id) {
                    continue;
                }
                let shared_with: Vec<String> = installed
                    .iter()
                    .filter(|(id, _)| id != &bundle.id && bundle_id_in_name(container, id))
                    .map(|(_, name)| name.clone())
                    .collect();
                push_artifact(
                    &mut artifacts,
                    library.join("Group Containers").join(container),
                    AppArtifactKind::Container,
                    shared_with,
                );
            }
            for agent in &launch_agents {
                let stem = agent.strip_suffix(".plist").unwrap_or(agent);
                if stem == bundle.id || stem.starts_with(&bundle.id) {
                    push_artifact(
                        &mut artifacts,
                        library.join("LaunchAgents").join(agent),
                        AppArtifactKind::LaunchAgent,
                        Vec::new(),
                    );
                }
            }
        }
        let cask_name = bundle
            .path
            .file_name()
            .and_then(OsStr::to_str)
            .and_then(|name| homebrew_casks.get(&name.to_ascii_lowercase()))
            .cloned();
        let source = if cask_name.is_some() {
            "homebrew_cask".to_owned()
        } else {
            "app_bundle".to_owned()
        };
        records.push(InstalledAppRecord {
            id: bundle.id.clone(),
            name: bundle.name.clone(),
            version: bundle.version.clone(),
            publisher: None,
            install_path: bundle.path.display().to_string(),
            source,
            cask_name,
            uninstall_string: None,
            quiet_uninstall_string: None,
            registry_key: None,
            last_used: None,
            bundle_bytes: 0,
            data_bytes: 0,
            review_bytes: 0,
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

/// A Library folder searched for an app's companions. `names` also matches
/// entries named after the app and looks one level into vendor folders.
struct MacCompanionDir {
    relative: &'static [&'static str],
    kind: AppArtifactKind,
    names: bool,
}

const MAC_COMPANION_DIRS: &[MacCompanionDir] = &[
    MacCompanionDir {
        relative: &["Application Support"],
        kind: AppArtifactKind::Support,
        names: true,
    },
    MacCompanionDir {
        relative: &["Application Scripts"],
        kind: AppArtifactKind::Support,
        names: false,
    },
    MacCompanionDir {
        relative: &["Caches"],
        kind: AppArtifactKind::Cache,
        names: true,
    },
    MacCompanionDir {
        relative: &["HTTPStorages"],
        kind: AppArtifactKind::Cache,
        names: false,
    },
    MacCompanionDir {
        relative: &["WebKit"],
        kind: AppArtifactKind::Cache,
        names: false,
    },
    MacCompanionDir {
        relative: &["Cookies"],
        kind: AppArtifactKind::Cache,
        names: false,
    },
    MacCompanionDir {
        relative: &["Containers"],
        kind: AppArtifactKind::Container,
        names: false,
    },
    MacCompanionDir {
        relative: &["Preferences"],
        kind: AppArtifactKind::Preferences,
        names: true,
    },
    MacCompanionDir {
        relative: &["Preferences", "ByHost"],
        kind: AppArtifactKind::Preferences,
        names: false,
    },
    MacCompanionDir {
        relative: &["Saved Application State"],
        kind: AppArtifactKind::SavedState,
        names: false,
    },
    MacCompanionDir {
        relative: &["Logs"],
        kind: AppArtifactKind::Logs,
        names: true,
    },
    MacCompanionDir {
        relative: &["Audio", "Plug-Ins"],
        kind: AppArtifactKind::Other,
        names: true,
    },
    MacCompanionDir {
        relative: &["PreferencePanes"],
        kind: AppArtifactKind::Other,
        names: true,
    },
    MacCompanionDir {
        relative: &["QuickLook"],
        kind: AppArtifactKind::Other,
        names: true,
    },
    MacCompanionDir {
        relative: &["Internet Plug-Ins"],
        kind: AppArtifactKind::Other,
        names: true,
    },
    MacCompanionDir {
        relative: &["Screen Savers"],
        kind: AppArtifactKind::Other,
        names: true,
    },
    MacCompanionDir {
        relative: &["Services"],
        kind: AppArtifactKind::Other,
        names: true,
    },
];

const MAC_SYSTEM_COMPANION_DIRS: &[MacCompanionDir] = &[
    MacCompanionDir {
        relative: &["Application Support"],
        kind: AppArtifactKind::Support,
        names: true,
    },
    MacCompanionDir {
        relative: &["Caches"],
        kind: AppArtifactKind::Cache,
        names: true,
    },
    MacCompanionDir {
        relative: &["Preferences"],
        kind: AppArtifactKind::Preferences,
        names: false,
    },
    MacCompanionDir {
        relative: &["LaunchAgents"],
        kind: AppArtifactKind::LaunchAgent,
        names: false,
    },
    MacCompanionDir {
        relative: &["LaunchDaemons"],
        kind: AppArtifactKind::LaunchAgent,
        names: false,
    },
    MacCompanionDir {
        relative: &["PrivilegedHelperTools"],
        kind: AppArtifactKind::Other,
        names: false,
    },
    MacCompanionDir {
        relative: &["Frameworks"],
        kind: AppArtifactKind::Other,
        names: true,
    },
    MacCompanionDir {
        relative: &["Audio", "Plug-Ins"],
        kind: AppArtifactKind::Other,
        names: true,
    },
    MacCompanionDir {
        relative: &["PreferencePanes"],
        kind: AppArtifactKind::Other,
        names: true,
    },
    MacCompanionDir {
        relative: &["QuickLook"],
        kind: AppArtifactKind::Other,
        names: true,
    },
    MacCompanionDir {
        relative: &["Internet Plug-Ins"],
        kind: AppArtifactKind::Other,
        names: true,
    },
];

fn requires_macos_elevation(path: &Path) -> bool {
    cfg!(target_os = "macos")
        && crate::cleanup::is_allowed_macos_system_library_subpath(path)
        && std::fs::metadata(path)
            .ok()
            .and_then(|_| path.parent().map(|parent| !is_dir_writable(parent)))
            .unwrap_or(true)
}

#[cfg(unix)]
fn is_dir_writable(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(cstr) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else {
        return false;
    };
    unsafe { libc::access(cstr.as_ptr(), libc::W_OK) == 0 }
}

#[cfg(not(unix))]
fn is_dir_writable(_dir: &Path) -> bool {
    true
}

/// Join the item commands for the single administrator shell script.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn join_elevated_commands(commands: &[String]) -> String {
    commands.join("; ")
}

/// Report one administrator removal per targeted item: a path that is gone
/// afterwards was removed, and anything still present is a failure.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn summarize_elevated_removal(
    token: &str,
    items: &[&CleanupPlanItem],
    failure_message: &str,
    exists: impl Fn(&Path) -> bool,
) -> CleanupResult {
    let mut removed = 0usize;
    let mut bytes = 0u64;
    let mut errors = Vec::new();
    for item in items {
        let path = cleanup_item_path(item);
        if exists(&path) {
            errors.push(CleanupFailure {
                path: path.display().to_string(),
                message: failure_message.to_owned(),
            });
        } else {
            removed += 1;
            bytes = bytes.saturating_add(item.allocated);
        }
    }
    CleanupResult {
        token: token.to_owned(),
        removed,
        failed: errors.len(),
        bytes,
        errors,
        finished_at: crate::now_rfc3339(),
    }
}

fn remove_macos_elevated_items(token: &str, items: &[CleanupPlanItem]) -> CleanupResult {
    #[cfg(target_os = "macos")]
    {
        let mut commands = Vec::new();
        let mut targeted: Vec<&CleanupPlanItem> = Vec::new();
        for item in items {
            let path = cleanup_item_path(item);
            if !crate::cleanup::is_allowed_macos_system_library_subpath(&path) {
                continue;
            }
            // AppleScript carries text, so a path that is not text cannot be
            // passed to the shell without risking a different file.
            let Some(text) = path.to_str() else {
                continue;
            };
            let quoted = shell_single_quote(text);
            if text.starts_with("/Library/LaunchDaemons/") && text.ends_with(".plist") {
                commands.push(format!(
                    "/bin/launchctl bootout system {quoted} 2>/dev/null || true"
                ));
            }
            commands.push(format!("/bin/rm -rf -- {quoted}"));
            targeted.push(item);
        }
        if commands.is_empty() {
            return CleanupResult {
                token: token.to_owned(),
                removed: 0,
                failed: 0,
                bytes: 0,
                errors: Vec::new(),
                finished_at: crate::now_rfc3339(),
            };
        }
        let script = join_elevated_commands(&commands);
        let apple_script = format!(
            "do shell script \"{}\" with administrator privileges",
            script.replace('\\', "\\\\").replace('"', "\\\"")
        );
        let status = crate::process::command("/usr/bin/osascript")
            .args(["-e", &apple_script])
            .output();
        let message = match &status {
            Ok(out) if out.status.success() => {
                "the item is still present after an administrator removal".to_owned()
            }
            Ok(out) => {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                if err.is_empty() {
                    "Administrator removal of system Library files failed".to_owned()
                } else {
                    err
                }
            }
            Err(err) => err.to_string(),
        };
        summarize_elevated_removal(token, &targeted, &message, |path| path.exists())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = items;
        CleanupResult {
            token: token.to_owned(),
            removed: 0,
            failed: 0,
            bytes: 0,
            errors: Vec::new(),
            finished_at: crate::now_rfc3339(),
        }
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn shell_single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// Parse `lsbom -f -l -s` output against `install_prefix`, returning top-level
/// candidate file/folder paths belonging to a `.pkg` installation while
/// skipping protected system roots.
pub fn parse_lsbom_paths(output: &str, install_prefix: &Path) -> Vec<PathBuf> {
    let mut resolved = Vec::new();
    let mut seen = HashSet::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed == "." {
            continue;
        }
        let rel = trimmed
            .strip_prefix("./")
            .unwrap_or(trimmed)
            .trim_start_matches('/');
        if rel.is_empty() || rel.contains("..") {
            continue;
        }
        let full = install_prefix.join(rel);
        let top = collapse_receipt_path(&full);
        if let Some(candidate) = top
            && seen.insert(candidate.clone())
        {
            resolved.push(candidate);
        }
    }
    resolved.sort();
    resolved
}

fn collapse_receipt_path(path: &Path) -> Option<PathBuf> {
    let text = path.to_string_lossy();
    if text.starts_with("/System/")
        || text.starts_with("/usr/bin/")
        || text.starts_with("/usr/lib/")
        || text.starts_with("/bin/")
        || text.starts_with("/sbin/")
    {
        return None;
    }
    if let Some(rest) = text.strip_prefix("/Library/") {
        let mut parts = rest.split('/');
        let category = parts.next()?;
        let item = parts.next()?;
        if category == "Audio" && item == "Plug-Ins" {
            let sub = parts.next()?;
            let plugin = parts.next()?;
            return Some(PathBuf::from(format!(
                "/Library/Audio/Plug-Ins/{sub}/{plugin}"
            )));
        }
        let candidate = PathBuf::from(format!("/Library/{category}/{item}"));
        if crate::cleanup::is_allowed_macos_system_library_subpath(&candidate) {
            return Some(candidate);
        }
        return None;
    }
    None
}

fn collect_receipt_bom_artifacts(
    receipts_dir: &Path,
    bundles: &[MacBundle],
    companions: &mut [Vec<AppArtifact>],
) {
    let Ok(entries) = std::fs::read_dir(receipts_dir) else {
        return;
    };
    let bom_files: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(OsStr::to_str) != Some("bom") {
                return None;
            }
            let stem = path
                .file_stem()
                .and_then(OsStr::to_str)?
                .to_ascii_lowercase();
            if stem.starts_with("com.apple.") {
                return None;
            }
            Some((stem, path))
        })
        .collect();
    if bom_files.is_empty() {
        return;
    }
    let mut receipts: Vec<(usize, &Path)> = Vec::new();
    for (index, bundle) in bundles.iter().enumerate() {
        let id_lower = bundle.id.to_ascii_lowercase();
        if id_lower.is_empty() || id_lower.starts_with("com.apple.") {
            continue;
        }
        for (stem, bom_path) in &bom_files {
            let matches = *stem == id_lower
                || stem
                    .strip_prefix(&id_lower)
                    .is_some_and(|rest| rest.starts_with('.'));
            if matches {
                receipts.push((index, bom_path.as_path()));
            }
        }
    }
    let runner = crate::runtimes::runner::system_timed_runner();
    let listed = crate::runtimes::map_bounded(&receipts, |(_, bom_path)| {
        receipt_paths(runner.as_ref(), bom_path)
    });
    for ((index, _), paths) in receipts.iter().zip(listed) {
        for path in paths {
            let kind = if path.starts_with("/Library/LaunchDaemons")
                || path.starts_with("/Library/LaunchAgents")
            {
                AppArtifactKind::LaunchAgent
            } else if path.starts_with("/Library/Caches") {
                AppArtifactKind::Cache
            } else if path.starts_with("/Library/Preferences") {
                AppArtifactKind::Preferences
            } else if path.starts_with("/Library/Application Support") {
                AppArtifactKind::Support
            } else {
                AppArtifactKind::Other
            };
            push_artifact(&mut companions[*index], path, kind, Vec::new());
            if let Some(last) = companions[*index].last_mut() {
                last.default_selected = false;
            }
        }
    }
}

/// How long `lsbom` may read one receipt.
const LSBOM_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// The installed top-level paths one receipt's bill of materials names that
/// still exist.
fn receipt_paths(
    runner: &dyn crate::runtimes::runner::TimedRunner,
    bom_path: &Path,
) -> Vec<PathBuf> {
    let prefix = receipt_install_prefix(&bom_path.with_extension("plist"))
        .unwrap_or_else(|| PathBuf::from("/"));
    let args = [
        "-f".to_owned(),
        "-l".to_owned(),
        "-s".to_owned(),
        bom_path.display().to_string(),
    ];
    match runner.run(Path::new("/usr/bin/lsbom"), &args, LSBOM_TIMEOUT) {
        Ok(output) if output.success => parse_lsbom_paths(&output.stdout, &prefix)
            .into_iter()
            .filter(|path| path.exists())
            .collect(),
        Ok(_) => Vec::new(),
        Err(err) => {
            tracing::debug!(?err, receipt = %bom_path.display(), "lsbom did not answer");
            Vec::new()
        }
    }
}

fn receipt_install_prefix(plist_path: &Path) -> Option<PathBuf> {
    let value = plist::Value::from_file(plist_path).ok()?;
    let dict = value.as_dictionary()?;
    let prefix = dict.get("InstallPrefixPath")?.as_string()?.trim();
    if prefix.is_empty() || prefix == "." {
        Some(PathBuf::from("/"))
    } else if prefix.starts_with('/') {
        Some(PathBuf::from(prefix))
    } else {
        Some(PathBuf::from("/").join(prefix))
    }
}

/// Discover companion artifacts left behind for an app bundle that was just
/// dropped into `~/.Trash` (Smart Delete).
pub fn find_companions_for_trashed_app(
    environment: &AppEnvironment,
    bundle_id: &str,
    app_name: &str,
    trashed_path: &Path,
) -> Vec<AppArtifact> {
    let bundle = MacBundle {
        id: bundle_id.to_owned(),
        name: app_name.to_owned(),
        version: None,
        path: trashed_path.to_path_buf(),
    };
    let owners = MacOwners::new(vec![MacOwner::new(&bundle)]);
    let mut companions = vec![Vec::new()];
    if let Some(library) = environment.library.as_deref() {
        for directory in MAC_COMPANION_DIRS {
            let mut path = library.to_path_buf();
            for part in directory.relative {
                path.push(part);
            }
            collect_companions(&path, directory, &owners, &mut companions);
        }
        for container in directory_names(&library.join("Group Containers")) {
            if bundle_id_in_name(&container, bundle_id) {
                push_artifact(
                    &mut companions[0],
                    library.join("Group Containers").join(container),
                    AppArtifactKind::Container,
                    Vec::new(),
                );
            }
        }
        for agent in directory_names(&library.join("LaunchAgents")) {
            let stem = agent.strip_suffix(".plist").unwrap_or(&agent);
            if stem == bundle_id || stem.starts_with(bundle_id) {
                push_artifact(
                    &mut companions[0],
                    library.join("LaunchAgents").join(agent),
                    AppArtifactKind::LaunchAgent,
                    Vec::new(),
                );
            }
        }
    }
    let mut found = companions.pop().unwrap_or_default();
    for artifact in &mut found {
        artifact.allocated = allocated_size(Path::new(&artifact.path));
    }
    found.sort_by_key(|a| std::cmp::Reverse(a.allocated));
    found
}

/// Inspect a macOS `.app` bundle for optional space-saving tools: Universal
/// Binary Mach-O architecture thinning and unused `.lproj` localization dirs.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AppSpaceToolsReport {
    pub app_id: String,
    pub app_name: String,
    pub host_arch: String,
    pub universal_binaries: usize,
    pub universal_reclaimable_bytes: u64,
    pub code_signature_warning: String,
    pub localizations: Vec<AppLocalizationItem>,
    pub localizations_reclaimable_bytes: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppLocalizationItem {
    pub code: String,
    pub path: String,
    pub bytes: u64,
    pub protected: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SpaceToolResult {
    pub processed: usize,
    pub failed: usize,
    pub bytes_reclaimed: u64,
    pub errors: Vec<String>,
}

const FAT_MAGIC_BE: u32 = 0xCAFE_BABE;
const FAT_MAGIC_64_BE: u32 = 0xCAFE_BABF;
const CPU_TYPE_X86_64: u32 = 0x0100_0007;
const CPU_TYPE_ARM64: u32 = 0x0100_000C;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UniversalSliceInfo {
    pub arches: Vec<&'static str>,
    pub reclaimable_bytes: u64,
}

/// Inspect a Mach-O fat binary header without invoking external processes.
/// Returns `Some` when the file contains both `arm64` and `x86_64` slices.
pub fn inspect_macho_universal(path: &Path, keep_arch: &str) -> Option<UniversalSliceInfo> {
    use std::io::Read as _;
    let mut file = std::fs::File::open(path).ok()?;
    let mut header = [0u8; 4096];
    let n = file.read(&mut header).ok()?;
    if n < 8 {
        return None;
    }
    let magic = u32::from_be_bytes(header[0..4].try_into().ok()?);
    let (entry_size, is_64) = match magic {
        FAT_MAGIC_BE => (20usize, false),
        FAT_MAGIC_64_BE => (32usize, true),
        _ => return None,
    };
    let count = u32::from_be_bytes(header[4..8].try_into().ok()?) as usize;
    if !(2..=8).contains(&count) || 8 + count * entry_size > n {
        return None;
    }
    let mut arches = Vec::with_capacity(count);
    let mut keep_size = 0u64;
    let mut total_slices = 0u64;
    for i in 0..count {
        let base = 8 + i * entry_size;
        let cpu_type = u32::from_be_bytes(header[base..base + 4].try_into().ok()?);
        let slice_size = if is_64 {
            u64::from_be_bytes(header[base + 16..base + 24].try_into().ok()?)
        } else {
            u64::from(u32::from_be_bytes(
                header[base + 12..base + 16].try_into().ok()?,
            ))
        };
        let label = match cpu_type {
            CPU_TYPE_ARM64 => "arm64",
            CPU_TYPE_X86_64 => "x86_64",
            _ => continue,
        };
        arches.push(label);
        total_slices = total_slices.saturating_add(slice_size);
        if label == keep_arch {
            keep_size = slice_size;
        }
    }
    if !arches.contains(&"arm64") || !arches.contains(&"x86_64") || keep_size == 0 {
        return None;
    }
    Some(UniversalSliceInfo {
        arches,
        reclaimable_bytes: total_slices.saturating_sub(keep_size),
    })
}

pub fn host_macos_arch() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    }
}

fn find_universal_binaries_in_bundle(app_path: &Path, keep_arch: &str) -> Vec<(PathBuf, u64)> {
    let contents = app_path.join("Contents");
    if !contents.is_dir() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut stack = vec![contents];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(path);
                continue;
            }
            if !meta.is_file() || meta.len() < 4096 {
                continue;
            }
            if let Some(info) = inspect_macho_universal(&path, keep_arch) {
                out.push((path, info.reclaimable_bytes));
            }
        }
    }
    out
}

pub fn discover_bundle_localizations(app_path: &Path) -> Vec<AppLocalizationItem> {
    let resources = app_path.join("Contents").join("Resources");
    let Ok(entries) = std::fs::read_dir(&resources) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(OsStr::to_str) else {
            continue;
        };
        let Some(code) = name.strip_suffix(".lproj") else {
            continue;
        };
        let lower = code.to_ascii_lowercase();
        let protected = matches!(lower.as_str(), "base" | "en" | "english");
        items.push(AppLocalizationItem {
            code: code.to_owned(),
            path: path.display().to_string(),
            bytes: allocated_size(&path),
            protected,
        });
    }
    items.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.code.cmp(&b.code)));
    items
}

pub fn inspect_app_space_tools(app: &InstalledAppRecord) -> Result<AppSpaceToolsReport> {
    let app_path = Path::new(&app.install_path);
    if !app_path.is_dir() {
        return Err(Error::NotFound(format!(
            "application bundle not found: {}",
            app.install_path
        )));
    }
    let keep_arch = host_macos_arch();
    let universal = find_universal_binaries_in_bundle(app_path, keep_arch);
    let universal_reclaimable_bytes = universal
        .iter()
        .fold(0u64, |acc, (_, bytes)| acc.saturating_add(*bytes));
    let localizations = discover_bundle_localizations(app_path);
    let localizations_reclaimable_bytes = localizations
        .iter()
        .filter(|loc| !loc.protected)
        .fold(0u64, |acc, loc| acc.saturating_add(loc.bytes));
    Ok(AppSpaceToolsReport {
        app_id: app.id.clone(),
        app_name: app.name.clone(),
        host_arch: keep_arch.to_owned(),
        universal_binaries: universal.len(),
        universal_reclaimable_bytes,
        code_signature_warning: "Thinning Universal Binaries modifies the app executable and invalidates its original code signature. Mac App Store and notarized apps with hardened runtime may refuse to launch afterward.".to_owned(),
        localizations,
        localizations_reclaimable_bytes,
    })
}

pub fn thin_app_binaries(
    app: &InstalledAppRecord,
    keep_arch: &str,
    confirmed: bool,
) -> Result<SpaceToolResult> {
    check_app_action(app)?;
    if !confirmed {
        return Err(Error::safety(
            "Universal Binary thinning requires explicit code-signature confirmation",
        ));
    }
    if !matches!(keep_arch, "arm64" | "x86_64") {
        return Err(Error::safety(format!(
            "unsupported architecture: {keep_arch}"
        )));
    }
    let app_path = Path::new(&app.install_path);
    let targets = find_universal_binaries_in_bundle(app_path, keep_arch);
    let mut processed = 0usize;
    let mut failed = 0usize;
    let mut bytes_reclaimed = 0u64;
    let mut errors = Vec::new();
    for (bin_path, _) in targets {
        let before = allocated_size(&bin_path);
        let temp = bin_path.with_file_name(format!(
            ".{}.thin.{}",
            bin_path
                .file_name()
                .and_then(OsStr::to_str)
                .unwrap_or("bin"),
            uuid::Uuid::now_v7()
        ));
        let status = crate::process::command("/usr/bin/lipo")
            .arg(&bin_path)
            .args(["-thin", keep_arch, "-output"])
            .arg(&temp)
            .output();
        match status {
            Ok(out) if out.status.success() => {
                if let Ok(meta) = std::fs::metadata(&bin_path) {
                    let _ = std::fs::set_permissions(&temp, meta.permissions());
                }
                match std::fs::rename(&temp, &bin_path) {
                    Ok(()) => {
                        let after = allocated_size(&bin_path);
                        processed += 1;
                        bytes_reclaimed =
                            bytes_reclaimed.saturating_add(before.saturating_sub(after));
                    }
                    Err(err) => {
                        let _ = std::fs::remove_file(&temp);
                        failed += 1;
                        errors.push(format!("{}: {err}", bin_path.display()));
                    }
                }
            }
            Ok(out) => {
                let _ = std::fs::remove_file(&temp);
                failed += 1;
                let msg = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                errors.push(format!("{}: {msg}", bin_path.display()));
            }
            Err(err) => {
                let _ = std::fs::remove_file(&temp);
                failed += 1;
                errors.push(format!("{}: {err}", bin_path.display()));
            }
        }
    }
    Ok(SpaceToolResult {
        processed,
        failed,
        bytes_reclaimed,
        errors,
    })
}

pub fn strip_app_localizations(
    app: &InstalledAppRecord,
    keep_codes: &[String],
    mode: DeleteMode,
    confirmed: bool,
    data_dir: &Path,
) -> Result<SpaceToolResult> {
    check_app_action(app)?;
    if !confirmed {
        return Err(Error::safety(
            "Localization stripping requires explicit confirmation",
        ));
    }
    let app_path = Path::new(&app.install_path);
    let resources = app_path.join("Contents").join("Resources");
    let keep_lower: HashSet<String> = keep_codes
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .chain(["base".to_owned(), "en".to_owned(), "english".to_owned()])
        .collect();
    let localizations = discover_bundle_localizations(app_path);
    let mut plan_items = Vec::new();
    for loc in localizations {
        if loc.protected || keep_lower.contains(&loc.code.to_ascii_lowercase()) {
            continue;
        }
        let path = PathBuf::from(&loc.path);
        validate_app_uninstall_path(&path, std::slice::from_ref(&resources), data_dir)?;
        plan_items.push(CleanupPlanItem {
            node_id: 0,
            path: loc.path,
            path_b64: encode_path(&path),
            resolved_b64: String::new(),
            category: CleanupCategory::AppLeftovers,
            safety: SafetyLevel::Review,
            allocated: loc.bytes,
            is_dir: true,
        });
    }
    let plan = CleanupPlan {
        token: uuid::Uuid::now_v7().to_string(),
        scan_id: String::new(),
        total_allocated: plan_items
            .iter()
            .fold(0u64, |acc, item| acc.saturating_add(item.allocated)),
        items: plan_items,
        warnings: Vec::new(),
        blocked: Vec::new(),
    };
    let result = match mode {
        DeleteMode::Trash => trash_paths(&plan),
        DeleteMode::Permanent => delete_paths_permanently(&plan),
    };
    Ok(SpaceToolResult {
        processed: result.removed,
        failed: result.failed,
        bytes_reclaimed: result.bytes,
        errors: result
            .errors
            .into_iter()
            .map(|err| format!("{}: {}", err.path, err.message))
            .collect(),
    })
}

const MAC_USER_CACHE_DIR: MacCompanionDir = MacCompanionDir {
    relative: &[],
    kind: AppArtifactKind::Cache,
    names: false,
};

const COMPANION_SUFFIXES: &[&str] = &[".plist", ".savedstate", ".binarycookies"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum CompanionMatch {
    Name,
    IdPrefix,
    ExactName,
    Id,
}

/// Lowercased identity of one installed bundle, compared against Library
/// entry names.
struct MacOwner {
    id: String,
    name: String,
    major: Option<String>,
    compact: String,
    short: Option<String>,
    vendor: Option<String>,
    keywords: Vec<String>,
}

const GENERIC_ID_WORDS: &[&str] = &[
    "app",
    "apps",
    "application",
    "beta",
    "browser",
    "client",
    "community",
    "desktop",
    "editor",
    "free",
    "helper",
    "launcher",
    "lite",
    "mac",
    "macos",
    "main",
    "nightly",
    "osx",
    "player",
    "plus",
    "preview",
    "release",
    "stable",
    "studio",
    "viewer",
];

impl MacOwner {
    fn new(bundle: &MacBundle) -> Self {
        let id = bundle.id.to_lowercase();
        let parts: Vec<&str> = id.split('.').collect();
        let vendor = (parts.len() >= 3 && parts[1].len() >= 3).then(|| parts[1].to_owned());
        let name = bundle.name.trim().to_lowercase();
        let compact = compact_label(&name);
        let major = bundle
            .version
            .as_deref()
            .and_then(leading_digits)
            .map(str::to_owned);
        let mut keywords = Vec::new();
        if compact.len() >= 4 {
            keywords.push(compact.clone());
        }
        if let Some(first) = name.split_whitespace().next()
            && first.len() >= 4
            && parts.iter().skip(2).any(|part| part == &first)
        {
            keywords.push(first.to_owned());
        }
        if parts.len() >= 3
            && let Some(last) = parts.last()
            && last.len() >= 4
            && last.chars().all(|c| c.is_ascii_alphanumeric())
            && !GENERIC_ID_WORDS.contains(last)
        {
            keywords.push((*last).to_owned());
        }
        keywords.sort();
        keywords.dedup();
        let short = vendor.as_deref().and_then(|vendor| {
            let rest = name.strip_prefix(vendor)?.strip_prefix(' ')?;
            let short = compact_label(rest);
            (short.len() >= 4).then_some(short)
        });
        Self {
            name,
            major,
            compact,
            short,
            vendor,
            keywords,
            id,
        }
    }

    /// How an entry name refers to this app, with the length of the matched
    /// identity so a more specific owner wins.
    fn matches(
        &self,
        entry: &EntryKey,
        names: bool,
        vendor_folder: Option<&str>,
    ) -> Option<(CompanionMatch, usize)> {
        if entry.keys().any(|key| bundle_id_in_name(key, &self.id)) {
            return Some((CompanionMatch::Id, self.id.len()));
        }
        if self.id.matches('.').count() >= 2
            && entry.keys().any(|key| {
                key.strip_prefix(self.id.as_str())
                    .and_then(|rest| rest.chars().next())
                    .is_some_and(char::is_alphanumeric)
            })
        {
            return Some((CompanionMatch::IdPrefix, self.id.len()));
        }
        if names && self.name.chars().count() >= 3 && self.names(&entry.stem, &entry.compact) {
            return Some((self.name_class(entry, &self.compact), self.name.len()));
        }
        if names
            && vendor_folder.is_some()
            && vendor_folder == self.vendor.as_deref()
            && let Some(short) = &self.short
            && entry
                .compact
                .strip_prefix(short.as_str())
                .is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphabetic()))
        {
            return Some((self.name_class(entry, short), self.name.len()));
        }
        if let Some(component) = entry.second_component.as_deref()
            && let Some(keyword) = self
                .keywords
                .iter()
                .find(|keyword| keyword.as_str() == component)
        {
            return Some((CompanionMatch::Name, keyword.len()));
        }
        None
    }

    /// Whether a name match is certain: the label is the app's name alone, or
    /// its name followed by the installed major version, as `App 30 Settings`
    /// for App 30.6 or `App2025.2.1` for App 2025.2. Another version, or a
    /// name followed by other words, stays a possible match.
    fn name_class(&self, entry: &EntryKey, base: &str) -> CompanionMatch {
        let label = entry.stem.as_str();
        let Some(rest) = entry.compact.strip_prefix(base) else {
            return CompanionMatch::Name;
        };
        if base.len() < 4 {
            return CompanionMatch::Name;
        }
        if rest.is_empty() {
            return CompanionMatch::ExactName;
        }
        let versioned = !base.contains(|c: char| c.is_ascii_digit())
            && rest.starts_with(|c: char| c.is_ascii_digit())
            && self.major.is_some()
            && label
                .find(|c: char| c.is_ascii_digit())
                .and_then(|at| leading_digits(&label[at..]))
                == self.major.as_deref();
        if versioned {
            CompanionMatch::ExactName
        } else {
            CompanionMatch::Name
        }
    }

    /// An entry named after the app, as `Vendor App 30 Settings` or with
    /// the spaces dropped, as `VendorApp2025.2`, but never `VendorAppKit`.
    /// `compact` is `compact_label(label)`.
    fn names(&self, label: &str, compact: &str) -> bool {
        if label == self.name
            || label
                .strip_prefix(self.name.as_str())
                .is_some_and(|rest| rest.starts_with(' '))
        {
            return true;
        }
        self.compact.len() >= 4
            && compact
                .strip_prefix(self.compact.as_str())
                .is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphabetic()))
    }
}

/// One Library entry name, normalised once so every owner compares against
/// the same lowercased stem instead of rebuilding it.
struct EntryKey {
    /// Lowercased, without a companion suffix such as `.plist`.
    stem: String,
    /// Where the bundle id after a `+` starts in `stem`, as in `TEAM+com.app`.
    plus: Option<usize>,
    compact: String,
    /// The second dot-separated component when there are at least three.
    second_component: Option<String>,
}

impl EntryKey {
    fn new(entry: &str) -> Self {
        let lower = entry.to_lowercase();
        let stem = COMPANION_SUFFIXES
            .iter()
            .find_map(|suffix| lower.strip_suffix(suffix))
            .unwrap_or(&lower)
            .to_owned();
        let plus = stem.rfind('+').map(|at| at + 1);
        let compact = compact_label(&stem);
        let mut components = stem.split('.');
        let second_component = (stem.split('.').count() >= 3)
            .then(|| components.nth(1).map(str::to_owned))
            .flatten();
        Self {
            stem,
            plus,
            compact,
            second_component,
        }
    }

    /// The names an id can appear in: the whole stem and, after a `+`, the
    /// part that follows it.
    fn keys(&self) -> impl Iterator<Item = &str> + Clone {
        std::iter::once(self.stem.as_str()).chain(self.plus.map(|at| &self.stem[at..]))
    }
}

/// The installed bundles with lookups that narrow an entry to the owners that
/// could match it, so a Library folder is not compared with every app.
struct MacOwners {
    owners: Vec<MacOwner>,
    /// By the first two components of the id (`com.vendor`), or the whole id
    /// when it has fewer.
    by_id_prefix: HashMap<String, Vec<usize>>,
    /// By the first three characters of the compact name.
    by_name_prefix: HashMap<String, Vec<usize>>,
    /// Owners whose name is long enough to match but whose compact name is
    /// too short to index.
    short_names: Vec<usize>,
    by_vendor: HashMap<String, Vec<usize>>,
    by_keyword: HashMap<String, Vec<usize>>,
}

fn char_prefix(text: &str, chars: usize) -> Option<&str> {
    let end = text
        .char_indices()
        .nth(chars)
        .map_or(text.len(), |(at, _)| at);
    (text[..end].chars().count() == chars).then(|| &text[..end])
}

fn id_prefix(id: &str) -> &str {
    match id.match_indices('.').nth(1) {
        Some((at, _)) => &id[..at],
        None => id,
    }
}

impl MacOwners {
    fn new(owners: Vec<MacOwner>) -> Self {
        let mut index = Self {
            owners: Vec::new(),
            by_id_prefix: HashMap::new(),
            by_name_prefix: HashMap::new(),
            short_names: Vec::new(),
            by_vendor: HashMap::new(),
            by_keyword: HashMap::new(),
        };
        for (at, owner) in owners.iter().enumerate() {
            if !owner.id.is_empty() {
                index
                    .by_id_prefix
                    .entry(id_prefix(&owner.id).to_owned())
                    .or_default()
                    .push(at);
            }
            if owner.name.chars().count() >= 3 {
                match char_prefix(&owner.compact, 3) {
                    Some(prefix) => index
                        .by_name_prefix
                        .entry(prefix.to_owned())
                        .or_default()
                        .push(at),
                    None => index.short_names.push(at),
                }
            }
            if let (Some(vendor), Some(_)) = (&owner.vendor, &owner.short) {
                index.by_vendor.entry(vendor.clone()).or_default().push(at);
            }
            for keyword in &owner.keywords {
                index
                    .by_keyword
                    .entry(keyword.clone())
                    .or_default()
                    .push(at);
            }
        }
        index.owners = owners;
        index
    }

    fn is_vendor(&self, folder: &str) -> bool {
        self.owners
            .iter()
            .any(|owner| owner.vendor.as_deref() == Some(folder))
    }

    /// Every owner `MacOwner::matches` could accept for `entry`, in order.
    fn candidates(&self, entry: &EntryKey, names: bool, vendor_folder: Option<&str>) -> Vec<usize> {
        let mut found: Vec<usize> = Vec::new();
        for key in entry.keys() {
            let starts = std::iter::once(0).chain(key.match_indices('.').map(|(at, _)| at + 1));
            for start in starts {
                let rest = &key[start..];
                let one = rest.split('.').next().unwrap_or(rest);
                for prefix in [one, id_prefix(rest)] {
                    if let Some(owners) = self.by_id_prefix.get(prefix) {
                        found.extend(owners);
                    }
                }
            }
        }
        if names {
            if let Some(prefix) = char_prefix(&entry.compact, 3)
                && let Some(owners) = self.by_name_prefix.get(prefix)
            {
                found.extend(owners);
            }
            found.extend(&self.short_names);
            if let Some(vendor) = vendor_folder
                && let Some(owners) = self.by_vendor.get(vendor)
            {
                found.extend(owners);
            }
        }
        if let Some(component) = entry.second_component.as_deref()
            && let Some(owners) = self.by_keyword.get(component)
        {
            found.extend(owners);
        }
        found.sort_unstable();
        found.dedup();
        found
    }

    /// Every owner tied for the strongest match of `entry`.
    fn best(
        &self,
        entry: &EntryKey,
        names: bool,
        vendor_folder: Option<&str>,
    ) -> Vec<(usize, (CompanionMatch, usize))> {
        best_owners(
            self.candidates(entry, names, vendor_folder)
                .into_iter()
                .map(|at| (at, &self.owners[at])),
            |owner| owner.matches(entry, names, vendor_folder),
        )
    }
}

impl std::ops::Deref for MacOwners {
    type Target = [MacOwner];

    fn deref(&self) -> &[MacOwner] {
        &self.owners
    }
}

fn leading_digits(text: &str) -> Option<&str> {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    (end > 0).then(|| &text[..end])
}

fn compact_label(label: &str) -> String {
    label.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Folders under `~/Library` that macOS owns, never offered as an app's data.
const MAC_SYSTEM_LIBRARY: &[&str] = &[
    "accounts",
    "application scripts",
    "application support",
    "assistants",
    "audio",
    "autosave information",
    "caches",
    "calendars",
    "cloudstorage",
    "colorpickers",
    "colors",
    "compositions",
    "containers",
    "cookies",
    "daemon containers",
    "developer",
    "dictionaries",
    "favorites",
    "fonts",
    "frameworks",
    "group containers",
    "httpstorages",
    "input methods",
    "internet plug-ins",
    "keyboard layouts",
    "keychains",
    "launchagents",
    "logs",
    "mail",
    "messages",
    "metadata",
    "mobile documents",
    "photos",
    "preferencepanes",
    "preferences",
    "printers",
    "safari",
    "saved application state",
    "screen savers",
    "services",
    "shortcuts",
    "sounds",
    "spelling",
    "suggestions",
    "webkit",
];

/// Data an app keeps outside the Library conventions, such as `~/.android`
/// or `~/Library/Android`. It is matched on the app's own words and always
/// left unselected, since toolchains and SDKs there are often shared.
fn collect_user_data(
    directory: &Path,
    dotted: bool,
    owners: &MacOwners,
    companions: &mut [Vec<AppArtifact>],
) {
    let mut entries = directory_names(directory);
    entries.sort();
    for entry in entries {
        let lower = entry.to_lowercase();
        let key = if dotted {
            match lower.strip_prefix('.') {
                Some(key) => key,
                None => continue,
            }
        } else {
            if lower.starts_with('.') || MAC_SYSTEM_LIBRARY.contains(&lower.as_str()) {
                continue;
            }
            lower.as_str()
        };
        let path = directory.join(&entry);
        if !dotted && !path.is_dir() {
            continue;
        }
        for &index in owners.by_keyword.get(key).into_iter().flatten() {
            push_artifact(
                &mut companions[index],
                path.clone(),
                AppArtifactKind::UserData,
                Vec::new(),
            );
        }
    }
}

fn collect_companions(
    directory: &Path,
    profile: &MacCompanionDir,
    owners: &MacOwners,
    companions: &mut [Vec<AppArtifact>],
) {
    let mut entries = directory_entries(directory);
    entries.sort();
    for (entry, is_dir) in entries {
        let path = directory.join(&entry);
        if profile.names && is_dir {
            let lower = entry.to_lowercase();
            let is_vendor = owners.is_vendor(&lower);
            let is_own_folder = owners.iter().any(|owner| {
                owner.vendor.as_deref() == Some(lower.as_str()) && owner.name == lower
            });
            if is_vendor && !is_own_folder {
                let nested = MacCompanionDir {
                    relative: &[],
                    kind: profile.kind,
                    names: true,
                };
                for child in directory_names(&path) {
                    if owners.is_vendor(&child.to_lowercase()) {
                        continue;
                    }
                    attach_companion(&path, &child, &nested, Some(&lower), owners, companions);
                }
                continue;
            }
        }
        attach_companion(directory, &entry, profile, None, owners, companions);
    }
}

fn attach_companion(
    directory: &Path,
    entry: &str,
    profile: &MacCompanionDir,
    vendor_folder: Option<&str>,
    owners: &MacOwners,
    companions: &mut [Vec<AppArtifact>],
) {
    let found = owners.best(&EntryKey::new(entry), profile.names, vendor_folder);
    let Some(&(_, best)) = found.first() else {
        return;
    };
    let path = directory.join(entry);
    let sole_owner = found.len() == 1;
    for (index, _) in found {
        let selected = match best.0 {
            CompanionMatch::Id => true,
            CompanionMatch::ExactName => sole_owner,
            CompanionMatch::IdPrefix | CompanionMatch::Name => false,
        };
        push_artifact(
            &mut companions[index],
            path.clone(),
            profile.kind,
            Vec::new(),
        );
        if !selected && let Some(artifact) = companions[index].last_mut() {
            artifact.default_selected = false;
        }
    }
}

/// Every owner tied for the strongest match, strongest first.
fn best_owners<'a>(
    owners: impl Iterator<Item = (usize, &'a MacOwner)>,
    rank: impl Fn(&MacOwner) -> Option<(CompanionMatch, usize)>,
) -> Vec<(usize, (CompanionMatch, usize))> {
    let found: Vec<(usize, (CompanionMatch, usize))> = owners
        .filter_map(|(index, owner)| Some((index, rank(owner)?)))
        .collect();
    let Some(best) = found.iter().map(|(_, rank)| *rank).max() else {
        return Vec::new();
    };
    found
        .into_iter()
        .filter(|(_, rank)| *rank == best)
        .collect()
}

/// One artifact standing for several files; a single file stays a plain
/// artifact so its row shows the real path.
fn push_group(
    artifacts: &mut Vec<AppArtifact>,
    pattern: PathBuf,
    kind: AppArtifactKind,
    mut members: Vec<PathBuf>,
    selected: bool,
) {
    members.sort();
    let path = if members.len() == 1 {
        members[0].clone()
    } else {
        pattern
    };
    push_artifact(artifacts, path, kind, Vec::new());
    let Some(artifact) = artifacts.last_mut() else {
        return;
    };
    artifact.default_selected &= selected;
    if members.len() > 1 {
        let sizes = measure_paths(&members);
        artifact.unmeasured = sizes.iter().any(Option::is_none);
        artifact.allocated = sizes
            .iter()
            .fold(0u64, |total, size| total.saturating_add(size.unwrap_or(0)));
        artifact.members = members.iter().map(|member| encode_path(member)).collect();
    }
}

const CRASH_EXTENSIONS: &[&str] = &[".ips", ".crash", ".diag", ".spin", ".hang"];

/// The process a diagnostic report names, from `Process-2026-11-21-004445.ips`
/// or `Process-2026-11-21-004445.0002.ips`.
fn crash_process(file: &str) -> Option<&str> {
    let stem = CRASH_EXTENSIONS
        .iter()
        .find_map(|extension| file.strip_suffix(extension))?;
    let bytes = stem.as_bytes();
    let is_stamp = |at: usize| {
        let rest = &bytes[at..];
        rest.len() >= 10
            && rest.iter().take(10).enumerate().all(|(index, byte)| {
                if index == 4 || index == 7 {
                    *byte == b'-'
                } else {
                    byte.is_ascii_digit()
                }
            })
    };
    (1..bytes.len())
        .rev()
        .find(|&index| bytes[index] == b'-' && is_stamp(index + 1))
        .map(|index| &stem[..index])
}

/// Crash reports, grouped per process, for each app whose name the process
/// carries, such as `App Helper (Renderer)` for `App`.
fn collect_crash_reports(
    directory: &Path,
    owners: &MacOwners,
    companions: &mut [Vec<AppArtifact>],
) {
    let mut groups: std::collections::BTreeMap<(usize, String), Vec<PathBuf>> =
        std::collections::BTreeMap::new();
    for file in directory_names(directory) {
        let Some(process) = crash_process(&file) else {
            continue;
        };
        let lower = process.to_lowercase();
        let compact = compact_label(&lower);
        let candidates = char_prefix(&compact, 3)
            .and_then(|prefix| owners.by_name_prefix.get(prefix))
            .into_iter()
            .flatten()
            .chain(&owners.short_names)
            .map(|&at| (at, &owners[at]));
        let found = best_owners(candidates, |owner| {
            (owner.name.chars().count() >= 3 && owner.names(&lower, &compact))
                .then_some((CompanionMatch::Name, owner.name.len()))
        });
        for (index, _) in found {
            groups
                .entry((index, process.to_owned()))
                .or_default()
                .push(directory.join(&file));
        }
    }
    for ((index, process), members) in groups {
        push_group(
            &mut companions[index],
            directory.join(format!("{process}-*")),
            AppArtifactKind::Logs,
            members,
            true,
        );
    }
}

/// Temporary files an app left in the per-user temp folder, named after its
/// bundle id, grouped into one row per app.
fn collect_temp_files(
    directory: &Path,
    owners: &MacOwners,
    bundles: &[MacBundle],
    companions: &mut [Vec<AppArtifact>],
) {
    let mut groups: Vec<(Vec<PathBuf>, bool)> = vec![(Vec::new(), true); owners.len()];
    for entry in directory_names(directory) {
        let found = owners.best(&EntryKey::new(&entry), false, None);
        for (index, (rank, _)) in found {
            groups[index].0.push(directory.join(&entry));
            groups[index].1 &= rank == CompanionMatch::Id;
        }
    }
    for (index, (members, selected)) in groups.into_iter().enumerate() {
        if members.is_empty() {
            continue;
        }
        push_group(
            &mut companions[index],
            directory.join(format!("{}.*", bundles[index].id)),
            AppArtifactKind::Cache,
            members,
            selected,
        );
    }
}

/// The folder an installer wrapped the bundle in, such as
/// `/Applications/Vendor App 2026/Vendor App.app`: directly inside an
/// application root, named after the app, and holding no other app.
fn install_folder(
    bundle: &MacBundle,
    environment: &AppEnvironment,
    bundles: &[MacBundle],
) -> Option<PathBuf> {
    let parent = bundle.path.parent()?;
    let root = parent.parent()?;
    if !environment
        .app_roots
        .iter()
        .any(|candidate| candidate == root)
    {
        return None;
    }
    let folder = parent.file_name()?.to_str()?.to_lowercase();
    if folder == "utilities" {
        return None;
    }
    let stem = bundle.path.file_stem()?.to_str()?.to_lowercase();
    let named = [bundle.name.trim().to_lowercase(), stem]
        .iter()
        .filter(|label| label.chars().count() >= 3)
        .any(|label| {
            folder == *label
                || folder
                    .strip_prefix(label.as_str())
                    .is_some_and(|rest| rest.starts_with(' '))
        });
    if !named {
        return None;
    }
    if bundles
        .iter()
        .any(|other| other.path != bundle.path && path_is_under(&other.path, parent))
    {
        return None;
    }
    Some(parent.to_path_buf())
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
        collect_windows_shortcuts(
            &entry.folder_names,
            &environment.start_menu_dirs,
            environment.desktop_dir.as_deref(),
            &mut artifacts,
        );
        records.push(InstalledAppRecord {
            id: entry.id.clone(),
            name: entry.name.clone(),
            version: entry.version.clone(),
            publisher: entry.publisher.clone(),
            install_path: entry.install_path.clone(),
            source: entry.source.clone(),
            cask_name: None,
            uninstall_string: entry.uninstall_string.clone(),
            quiet_uninstall_string: entry.quiet_uninstall_string.clone(),
            registry_key: entry.registry_key.clone(),
            last_used: None,
            bundle_bytes: 0,
            data_bytes: 0,
            review_bytes: 0,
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
                cask_name: None,
                uninstall_string: None,
                quiet_uninstall_string: None,
                registry_key: None,
                last_used: None,
                bundle_bytes: 0,
                data_bytes: 0,
                review_bytes: 0,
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

fn collect_windows_shortcuts(
    names: &[String],
    start_menu_dirs: &[PathBuf],
    desktop_dir: Option<&Path>,
    artifacts: &mut Vec<AppArtifact>,
) {
    if names.is_empty() {
        return;
    }
    let mut scan_dir = |dir: &Path, recurse: bool| {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let file_name = entry.file_name().to_string_lossy().into_owned();
            if meta.is_dir() {
                if recurse {
                    if names
                        .iter()
                        .any(|candidate| file_name.eq_ignore_ascii_case(candidate))
                    {
                        push_artifact(artifacts, path, AppArtifactKind::Other, Vec::new());
                    } else if let Ok(sub) = std::fs::read_dir(&path) {
                        for item in sub.flatten() {
                            let sub_path = item.path();
                            if sub_path
                                .extension()
                                .and_then(OsStr::to_str)
                                .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"))
                                && let Some(stem) = sub_path.file_stem().and_then(OsStr::to_str)
                                && names.iter().any(|c| stem.eq_ignore_ascii_case(c))
                            {
                                push_artifact(
                                    artifacts,
                                    sub_path,
                                    AppArtifactKind::Other,
                                    Vec::new(),
                                );
                            }
                        }
                    }
                }
            } else if path
                .extension()
                .and_then(OsStr::to_str)
                .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"))
                && let Some(stem) = path.file_stem().and_then(OsStr::to_str)
                && names.iter().any(|c| stem.eq_ignore_ascii_case(c))
            {
                push_artifact(artifacts, path, AppArtifactKind::Other, Vec::new());
            }
        }
    };
    for dir in start_menu_dirs {
        scan_dir(dir, true);
    }
    if let Some(desktop) = desktop_dir {
        scan_dir(desktop, false);
    }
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
    #[cfg(target_os = "linux")]
    let flatpak_versions: HashMap<String, (String, Option<String>)> =
        crate::process::command("flatpak")
            .args(["list", "--app", "--columns=application,name,version"])
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| {
                parse_flatpak_list(&String::from_utf8_lossy(&out.stdout))
                    .into_iter()
                    .map(|(id, name, ver)| (id, (name, ver)))
                    .collect()
            })
            .unwrap_or_default();
    #[cfg(target_os = "linux")]
    let snap_versions: HashMap<String, Option<String>> = crate::process::command("snap")
        .arg("list")
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| {
            parse_snap_list(&String::from_utf8_lossy(&out.stdout))
                .into_iter()
                .collect()
        })
        .unwrap_or_default();

    for app in apps {
        let mut artifacts = Vec::new();
        let mut install_path = app.install_path.clone();
        #[allow(unused_mut)]
        let mut source = app.source.clone();
        #[allow(unused_mut)]
        let mut version: Option<String> = None;
        let mut uninstall_string: Option<String> = None;
        #[allow(unused_mut)]
        let mut name = app.name.clone();

        if source == "flatpak" {
            uninstall_string = Some(app.id.clone());
            #[cfg(target_os = "linux")]
            if let Some((fp_name, fp_ver)) = flatpak_versions.get(&app.id) {
                if name == app.id {
                    name = fp_name.clone();
                }
                version = fp_ver.clone();
            }
            if let Some(install) = flatpak_install_dir(environment, &app.id) {
                install_path = install.display().to_string();
                push_artifact(&mut artifacts, install, AppArtifactKind::Bundle, Vec::new());
            }
        }
        if source == "snap" {
            uninstall_string = Some(app.id.clone());
            #[cfg(target_os = "linux")]
            if let Some(snap_ver) = snap_versions.get(&app.id) {
                version = snap_ver.clone();
            }
            if let Some(install) = snap_install_path(&app.id) {
                install_path = install.display().to_string();
                push_artifact(&mut artifacts, install, AppArtifactKind::Bundle, Vec::new());
            }
        }
        if install_path.is_empty()
            && let Some(program) = app.exec.as_deref().and_then(exec_program)
        {
            install_path = program;
        }
        #[cfg(target_os = "linux")]
        if source == "desktop"
            && let Some((pkg_mgr, pkg_name)) = detect_linux_distro_package(&install_path)
        {
            source = pkg_mgr;
            uninstall_string = Some(pkg_name);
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
            for candidate_name in [&app.id, &name] {
                let path = root.join(candidate_name);
                if path.exists() {
                    push_artifact(&mut artifacts, path, kind, Vec::new());
                }
            }
        }
        records.push(InstalledAppRecord {
            id: app.id,
            name,
            version,
            publisher: None,
            install_path,
            source,
            cask_name: None,
            uninstall_string,
            quiet_uninstall_string: None,
            registry_key: None,
            last_used: None,
            bundle_bytes: 0,
            data_bytes: 0,
            review_bytes: 0,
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
    let data = |selected: bool| {
        record
            .artifacts
            .iter()
            .filter(|artifact| {
                artifact.kind != AppArtifactKind::Bundle && artifact.default_selected == selected
            })
            .fold(0u64, |total, artifact| {
                total.saturating_add(artifact.allocated)
            })
    };
    record.data_bytes = data(true);
    record.review_bytes = data(false);
    record.total_bytes = record.bundle_bytes.saturating_add(record.data_bytes);
}

/// The still-valid cached size of every companion path, checked side by side:
/// each check lists the folder it is about.
fn cached_companion_sizes(
    records: &[InstalledAppRecord],
    cache: &AppSizeCache,
) -> HashMap<String, Option<u64>> {
    let paths: Vec<&str> = records
        .iter()
        .flat_map(|record| &record.artifacts)
        .filter(|artifact| artifact.members.is_empty() && artifact.kind != AppArtifactKind::Bundle)
        .map(|artifact| artifact.path.as_str())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let sizes = crate::runtimes::map_bounded(&paths, |path| cache.get(Path::new(path)));
    paths.into_iter().map(str::to_owned).zip(sizes).collect()
}

fn finalize_fast(
    mut records: Vec<InstalledAppRecord>,
    environment: &AppEnvironment,
    cache: &AppSizeCache,
    use_spotlight: bool,
    force_remeasure: bool,
) -> FastAppsResult {
    for record in &mut records {
        let mut seen = HashSet::new();
        record
            .artifacts
            .retain(|artifact| seen.insert(artifact.path_b64.clone()));
    }
    let mut seen = HashSet::new();
    records.retain(|record| !record.id.is_empty() && seen.insert(record.id.clone()));

    let (spotlight, cached_sizes) = std::thread::scope(|scope| {
        let cached_sizes = scope.spawn(|| {
            if force_remeasure {
                HashMap::new()
            } else {
                cached_companion_sizes(&records, cache)
            }
        });
        let spotlight = if use_spotlight && environment.platform == PlatformKind::Macos {
            let bundle_paths: Vec<PathBuf> = records
                .iter()
                .map(|record| PathBuf::from(&record.install_path))
                .collect();
            spotlight_bundle_metadata(&bundle_paths)
        } else {
            HashMap::new()
        };
        (spotlight, cached_sizes.join().unwrap_or_default())
    });

    let mut pending_paths = Vec::new();
    let mut pending_seen = HashSet::new();

    for record in &mut records {
        let meta = spotlight.get(&record.install_path).copied();
        let mut any_pending = false;
        for artifact in &mut record.artifacts {
            if !artifact.members.is_empty() {
                continue;
            }
            let path = Path::new(&artifact.path);
            if artifact.kind == AppArtifactKind::Bundle
                && artifact.path == record.install_path
                && let Some(size) = meta.and_then(|entry| entry.physical_size)
            {
                artifact.allocated = size;
            } else if !force_remeasure
                && let Some(cached) = cached_sizes
                    .get(&artifact.path)
                    .copied()
                    .unwrap_or_else(|| cache.get(path))
            {
                artifact.allocated = cached;
            } else {
                if let Some(previous) = cache.last_known(path) {
                    artifact.allocated = previous;
                }
                any_pending = true;
                if pending_seen.insert(artifact.path.clone()) {
                    pending_paths.push(path.to_path_buf());
                }
            }
        }
        record.sizes_pending = any_pending;
        recompute_totals(record);
        record.running = environment.running.is_running(&record.install_path);
        record.protected = is_protected_app_for_source(
            &record.install_path,
            &record.id,
            &record.name,
            &record.source,
        );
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
    is_protected_app_for_source(install_path, id, name, "")
}

fn is_protected_app_for_source(install_path: &str, id: &str, name: &str, source: &str) -> bool {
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
    let linux_pkg_managed = matches!(source, "dpkg" | "rpm" | "pacman");
    for prefix in ["/system", "/usr", "c:/windows"] {
        if prefix == "/usr" && linux_pkg_managed {
            continue;
        }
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
        members: Vec::new(),
        unmeasured: false,
    });
}

fn artifact_safety(kind: AppArtifactKind, shared_with: &[String]) -> (SafetyLevel, bool) {
    if matches!(kind, AppArtifactKind::Other | AppArtifactKind::UserData) {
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

fn cleanup_item_path(item: &CleanupPlanItem) -> PathBuf {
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

/// The allocated size of every path, or `None` for a folder macOS will not
/// list, such as a privacy-protected one without Full Disk Access.
fn measure_paths(paths: &[PathBuf]) -> Vec<Option<u64>> {
    let readable = |path: &Path| {
        let is_dir = std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir());
        !is_dir || std::fs::read_dir(path).is_ok()
    };
    crate::tree_size::tree_sizes(paths, crate::tree_size::SizeMetric::Allocated)
        .into_iter()
        .zip(paths)
        .map(|(size, path)| (size > 0 || readable(path)).then_some(size))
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
        let path = entry.path();
        // macOS exposes some bundles (Safari) as links into a system cryptex:
        // the link is the app the user sees, so inventory its resolved target.
        if file_type.is_symlink() {
            if !is_app_bundle(&path) {
                continue;
            }
            let Ok(target) = std::fs::canonicalize(&path) else {
                continue;
            };
            if target.is_dir() && seen.insert(crate::paths::path_key(&target)) {
                bundles.push(target);
            }
            continue;
        }
        if !file_type.is_dir() {
            continue;
        }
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

/// Whether `id` is one or more whole dot-separated components of `name`.
fn bundle_id_in_name(name: &str, id: &str) -> bool {
    if id.is_empty() || name.is_empty() {
        return false;
    }
    let bytes = name.as_bytes();
    let mut from = 0;
    while let Some(found) = name[from..].find(id) {
        let at = from + found;
        let end = at + id.len();
        if (at == 0 || bytes[at - 1] == b'.') && (end == bytes.len() || bytes[end] == b'.') {
            return true;
        }
        from = at + name[at..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// The names in `directory` and whether each is a folder or a link to one. The
/// listing already carries the type, so only links are looked up.
fn directory_entries(directory: &Path) -> Vec<(String, bool)> {
    let Ok(reader) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    reader
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_str()?.to_owned();
            let is_dir = match entry.file_type() {
                Ok(kind) if !kind.is_symlink() => kind.is_dir(),
                _ => entry.path().is_dir(),
            };
            Some((name, is_dir))
        })
        .collect()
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
        let runner = crate::runtimes::runner::system_timed_runner();
        spotlight_metadata_with(runner.as_ref(), paths)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = paths;
        HashMap::new()
    }
}

/// How long one `mdls` call may take before its chunk is given up.
#[cfg(target_os = "macos")]
const MDLS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

/// Spotlight metadata for `paths`, asked in chunks that run side by side.
#[cfg(target_os = "macos")]
fn spotlight_metadata_with(
    runner: &dyn crate::runtimes::runner::TimedRunner,
    paths: &[PathBuf],
) -> HashMap<String, SpotlightBundleMeta> {
    const CHUNK_SIZE: usize = 200;
    let chunks: Vec<&[PathBuf]> = paths.chunks(CHUNK_SIZE).collect();
    crate::runtimes::map_bounded(&chunks, |chunk| mdls_chunk(runner, chunk))
        .into_iter()
        .flatten()
        .collect()
}

/// One `mdls` call for `chunk`. A reply that does not account for every path
/// cannot be lined up with them, so the chunk is split and each half asked
/// again; only a single path that still fails is left without metadata.
#[cfg(target_os = "macos")]
fn mdls_chunk(
    runner: &dyn crate::runtimes::runner::TimedRunner,
    chunk: &[PathBuf],
) -> Vec<(String, SpotlightBundleMeta)> {
    if chunk.is_empty() {
        return Vec::new();
    }
    let mut args: Vec<String> = [
        "-name",
        "kMDItemLastUsedDate",
        "-name",
        "kMDItemPhysicalSize",
        "-plist",
        "-",
    ]
    .iter()
    .map(|arg| (*arg).to_owned())
    .collect();
    args.extend(chunk.iter().map(|path| path.display().to_string()));
    let parsed = match runner.run(Path::new("/usr/bin/mdls"), &args, MDLS_TIMEOUT) {
        Ok(output) if output.success => parse_mdls_plist(output.stdout.as_bytes()),
        Ok(_) => Vec::new(),
        Err(err) => {
            tracing::debug!(?err, paths = chunk.len(), "mdls did not answer");
            return Vec::new();
        }
    };
    if parsed.len() == chunk.len() {
        return chunk
            .iter()
            .map(|path| path.display().to_string())
            .zip(parsed)
            .collect();
    }
    if chunk.len() == 1 {
        return Vec::new();
    }
    let (left, right) = chunk.split_at(chunk.len() / 2);
    let mut found = mdls_chunk(runner, left);
    found.extend(mdls_chunk(runner, right));
    found
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RegistryApp {
    pub key: String,
    pub display_name: Option<String>,
    pub display_version: Option<String>,
    pub publisher: Option<String>,
    pub install_location: Option<String>,
    pub uninstall_string: Option<String>,
    pub quiet_uninstall_string: Option<String>,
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
            "quietuninstallstring" => app.quiet_uninstall_string = Some(value),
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
        let Ok(output) = crate::process::command("reg")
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
                uninstall_string: app.uninstall_string.clone(),
                quiet_uninstall_string: app.quiet_uninstall_string.clone(),
                registry_key: Some(app.key.clone()),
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

/// Read `(CFBundleIdentifier, display name)` from a macOS `.app` or plugin
/// bundle's `Info.plist`.
pub fn read_bundle_identity(path: &Path) -> Option<(String, String)> {
    let bundle = read_bundle(path)?;
    Some((bundle.id, bundle.name))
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
    fn leftovers_from_a_shared_inventory_match_a_fresh_discovery() {
        let dir = TempDir::new("mac-leftovers");
        let applications = dir.join(&["Applications"]);
        write_app(&applications, "MailMate", "com.acme.mailmate");
        let library = dir.join(&["Library"]);
        write_file(
            &library
                .join("Caches")
                .join("com.acme.mailmate")
                .join("c.bin"),
            8192,
        );
        write_file(
            &library.join("Caches").join("com.gone.widget").join("c.bin"),
            8192,
        );
        let environment = mac_environment(dir.path());
        let inventory = discover_apps_fast_with(&environment, &AppSizeCache::default(), true);

        let shared = crate::macos_extensions::discover_orphaned_leftovers_for(
            &environment,
            &inventory.records,
        );
        let fresh = crate::macos_extensions::discover_orphaned_leftovers(&environment);
        let paths = |groups: &[crate::macos_extensions::OrphanedLeftoverGroup]| {
            groups
                .iter()
                .flat_map(|group| group.items.iter().map(|item| item.path.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(paths(&shared), paths(&fresh));
        assert!(
            paths(&shared)
                .iter()
                .any(|path| path.ends_with("com.gone.widget"))
        );
        assert!(
            !paths(&shared)
                .iter()
                .any(|path| path.ends_with("com.acme.mailmate"))
        );
    }

    #[test]
    fn refreshing_one_app_drops_what_is_gone_and_removes_an_uninstalled_app() {
        let dir = TempDir::new("mac-refresh");
        let applications = dir.join(&["Applications"]);
        write_app(&applications, "MailMate", "com.acme.mailmate");
        let library = dir.join(&["Library"]);
        let support = library
            .join("Application Support")
            .join("com.acme.mailmate");
        write_file(&support.join("data.bin"), 8192);
        let caches = library.join("Caches").join("com.acme.mailmate");
        write_file(&caches.join("cache.bin"), 8192);

        let records = list_apps_with(&mac_environment(dir.path()));
        let record = find(&records, "com.acme.mailmate").clone();
        assert!(
            record
                .artifacts
                .iter()
                .any(|a| a.path == caches.display().to_string())
        );

        std::fs::remove_dir_all(&caches).unwrap();
        let mut cache = AppSizeCache::default();
        let refreshed =
            refresh_app_record(record.clone(), &mut cache, false).expect("still installed");
        assert!(
            !refreshed
                .artifacts
                .iter()
                .any(|a| a.path == caches.display().to_string())
        );
        let support_artifact = refreshed
            .artifacts
            .iter()
            .find(|a| a.path == support.display().to_string())
            .expect("support folder kept");
        assert!(support_artifact.allocated >= 8192);
        assert!(refreshed.total_bytes > 0 || refreshed.review_bytes > 0);

        std::fs::remove_dir_all(&record.install_path).unwrap();
        assert!(refresh_app_record(record, &mut cache, true).is_none());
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
            Path::new(&artifact.path).ends_with("Application Support/com.apple.mail")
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
                .any(|artifact| Path::new(&artifact.path).ends_with("Logs/MailMate"))
        );
        assert!(
            mail.artifacts
                .iter()
                .any(|artifact| Path::new(&artifact.path).ends_with("Logs/Mail"))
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
                .any(|artifact| Path::new(&artifact.path).ends_with("Logs/Mail"))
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
    fn mac_companions_reach_helpers_vendor_folders_and_the_install_folder() {
        let dir = TempDir::new("mac-wide");
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let applications = root.join("Applications");
        let wrapper = applications.join("Vector Pro 2026");
        write_app(&wrapper, "Vector Pro", "com.acme.vector");
        write_file(&wrapper.join("Plug-ins").join("brush.aip"), 4096);
        write_app(&applications, "Vector Lite", "com.acme.vectorlite");
        write_app(&applications.join("Suite"), "Draw", "com.acme.draw");
        write_app(&applications.join("Suite"), "Paint", "com.acme.paint");

        let library = root.join("Library");
        let caches = library.join("Caches");
        write_dir(&caches.join("com.acme.vector"));
        write_dir(&caches.join("com.acme.vector.helper"));
        write_dir(&caches.join("com.acme.VectorDiagnostics"));
        write_dir(&caches.join("com.acme.vectorlite"));
        write_file(
            &library
                .join("HTTPStorages")
                .join("com.acme.vector.binarycookies"),
            64,
        );
        write_file(
            &library
                .join("Preferences")
                .join("ByHost")
                .join("com.acme.vector.0A1B2C.plist"),
            64,
        );
        write_dir(&library.join("Preferences").join("Vector Pro 30 Settings"));
        write_dir(
            &library
                .join("Application Support")
                .join("Acme")
                .join("Vector Pro 30"),
        );
        write_dir(
            &library
                .join("Application Support")
                .join("Vector Professional"),
        );
        write_dir(&library.join("Logs").join("Acme").join("Vector Pro"));
        write_dir(
            &library
                .join("Application Support")
                .join("Acme")
                .join("Vector Pro 1"),
        );
        write_dir(&library.join("Caches").join("Vector Pro Extras"));
        let user_cache = root.join("C");
        write_dir(&user_cache.join("com.acme.vector"));
        write_dir(&user_cache.join("com.apple.WebKit.GPU+com.acme.vector"));

        let environment = AppEnvironment {
            user_cache: Some(user_cache.clone()),
            ..mac_environment(&root)
        };
        let records = list_apps_with(&environment);
        let vector = find(&records, "com.acme.vector");
        let lite = find(&records, "com.acme.vectorlite");
        let selection = |path: &Path| {
            let display = path.display().to_string();
            vector
                .artifacts
                .iter()
                .find(|artifact| artifact.path == display)
                .map(|artifact| artifact.default_selected)
        };

        let bundles: Vec<&AppArtifact> = vector
            .artifacts
            .iter()
            .filter(|artifact| artifact.kind == AppArtifactKind::Bundle)
            .collect();
        assert_eq!(bundles.len(), 1);
        assert_eq!(bundles[0].path, wrapper.display().to_string());
        assert!(vector.bundle_bytes >= 4096);
        for draw in ["com.acme.draw", "com.acme.paint"] {
            assert!(
                find(&records, draw)
                    .artifacts
                    .iter()
                    .any(|artifact| artifact.path.ends_with(".app"))
            );
        }

        for selected in [
            caches.join("com.acme.vector"),
            caches.join("com.acme.vector.helper"),
            library
                .join("HTTPStorages")
                .join("com.acme.vector.binarycookies"),
            library
                .join("Preferences")
                .join("ByHost")
                .join("com.acme.vector.0A1B2C.plist"),
            user_cache.join("com.acme.vector"),
            user_cache.join("com.apple.WebKit.GPU+com.acme.vector"),
            library.join("Logs").join("Acme").join("Vector Pro"),
            library
                .join("Application Support")
                .join("Acme")
                .join("Vector Pro 1"),
        ] {
            assert_eq!(selection(&selected), Some(true), "{}", selected.display());
        }
        for review in [
            caches.join("com.acme.VectorDiagnostics"),
            library.join("Preferences").join("Vector Pro 30 Settings"),
            library
                .join("Application Support")
                .join("Acme")
                .join("Vector Pro 30"),
            library.join("Caches").join("Vector Pro Extras"),
        ] {
            assert_eq!(selection(&review), Some(false), "{}", review.display());
        }
        for absent in [
            caches.join("com.acme.vectorlite"),
            library.join("Application Support").join("Acme"),
            library
                .join("Application Support")
                .join("Vector Professional"),
        ] {
            assert_eq!(selection(&absent), None, "{}", absent.display());
        }
        assert!(lite.artifacts.iter().any(|artifact| {
            Path::new(&artifact.path).ends_with("Caches/com.acme.vectorlite")
                && artifact.default_selected
        }));

        let plan = plan_app_action(vector, AppActionMode::Uninstall, &select_all(vector)).unwrap();
        let data = TempDir::new("data-wide");
        let result = execute_app_action(
            &environment,
            vector,
            &plan,
            DeleteMode::Permanent,
            true,
            data.path(),
        )
        .unwrap();
        assert_eq!(result.failed, 0, "{:?}", result.errors);
        assert!(!wrapper.exists());
        assert!(!user_cache.join("com.acme.vector").exists());
        assert!(library.join("Application Support").join("Acme").exists());
        assert!(applications.join("Vector Lite.app").exists());

        let reset = plan_app_action(vector, AppActionMode::Reset, &select_all(vector)).unwrap();
        assert!(
            reset
                .items
                .iter()
                .all(|item| item.kind != AppArtifactKind::Bundle)
        );
    }

    #[test]
    fn mac_user_data_and_spaceless_names_stay_out_of_the_total() {
        let dir = TempDir::new("mac-user-data");
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let applications = root.join("Applications");
        write_app(&applications, "Droid Studio", "com.acme.droid.studio");
        write_app(&applications, "Droid Kit", "com.other.droidkit");
        let home = root.join("home");
        let library = home.join("Library");
        write_file(&home.join(".droid").join("avd").join("pixel.img"), 8192);
        write_dir(&home.join(".droidstudio"));
        write_dir(&home.join(".studio"));
        write_file(&library.join("Droid").join("sdk").join("platform"), 8192);
        write_dir(&library.join("Logs").join("Droid"));
        write_dir(
            &library
                .join("Caches")
                .join("Acme")
                .join("DroidStudio2025.2.1"),
        );
        write_dir(&library.join("Caches").join("Acme").join("DroidStudioKit"));
        write_file(
            &library.join("Preferences").join("com.droid.Emulator.plist"),
            64,
        );
        write_dir(&library.join("Caches").join("com.acme.droid.studio"));

        let environment = AppEnvironment {
            home: Some(home.clone()),
            library: Some(library.clone()),
            ..mac_environment(&root)
        };
        let records = list_apps_with(&environment);
        let studio = find(&records, "com.acme.droid.studio");
        let state = |path: &Path| {
            let display = path.display().to_string();
            studio
                .artifacts
                .iter()
                .find(|artifact| artifact.path == display)
                .map(|artifact| (artifact.kind, artifact.default_selected))
        };
        assert_eq!(
            state(&home.join(".droid")),
            Some((AppArtifactKind::UserData, false))
        );
        assert_eq!(
            state(&home.join(".droidstudio")),
            Some((AppArtifactKind::UserData, false))
        );
        assert_eq!(
            state(&library.join("Droid")),
            Some((AppArtifactKind::UserData, false))
        );
        assert_eq!(
            state(
                &library
                    .join("Caches")
                    .join("Acme")
                    .join("DroidStudio2025.2.1")
            ),
            Some((AppArtifactKind::Cache, false))
        );
        assert_eq!(
            state(&library.join("Preferences").join("com.droid.Emulator.plist")),
            Some((AppArtifactKind::Preferences, false))
        );
        for absent in [
            home.join(".studio"),
            library.join("Logs"),
            library.join("Caches").join("Acme").join("DroidStudioKit"),
        ] {
            assert_eq!(state(&absent), None, "{}", absent.display());
        }
        assert!(
            !find(&records, "com.other.droidkit")
                .artifacts
                .iter()
                .any(|artifact| artifact.kind == AppArtifactKind::UserData)
        );

        assert!(studio.review_bytes >= 16384);
        assert_eq!(studio.total_bytes, studio.bundle_bytes + studio.data_bytes);
        assert!(studio.data_bytes < studio.review_bytes);

        let plan = plan_app_action(studio, AppActionMode::Uninstall, &select_all(studio)).unwrap();
        let roots = action_roots(&environment, &plan);
        assert!(roots.contains(&home));
        assert!(roots.contains(&library));
        let data = TempDir::new("data-user-data");
        let result = execute_app_action(
            &environment,
            studio,
            &plan,
            DeleteMode::Permanent,
            true,
            data.path(),
        )
        .unwrap();
        assert_eq!(result.failed, 0, "{:?}", result.errors);
        assert!(!home.join(".droid").exists());
        assert!(!library.join("Droid").exists());
        assert!(home.join(".studio").exists());
    }

    #[test]
    fn crash_reports_name_their_process() {
        assert_eq!(
            crash_process("Google Chrome-2026-11-21-004445.ips"),
            Some("Google Chrome")
        );
        assert_eq!(
            crash_process("Google Chrome Helper (Renderer)-2026-11-21-004445.0002.ips"),
            Some("Google Chrome Helper (Renderer)")
        );
        assert_eq!(
            crash_process("Web-Kit-2026-01-02-030405.crash"),
            Some("Web-Kit")
        );
        assert_eq!(crash_process("Google Chrome.ips"), None);
        assert_eq!(crash_process("notes-2026-11-21.txt"), None);
    }

    #[test]
    fn mac_groups_crash_reports_and_temp_files_and_reads_vendor_folders() {
        let dir = TempDir::new("mac-groups");
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let applications = root.join("Applications");
        write_app(&applications, "Acme Browser", "com.acme.Browser");
        write_app(
            &applications,
            "Acme Browser Canary",
            "com.acme.Browser.canary",
        );
        let library = root.join("Library");
        let reports = library.join("Logs").join("DiagnosticReports");
        for file in [
            "Acme Browser-2026-11-20-101010.ips",
            "Acme Browser-2026-11-21-101010.0002.ips",
            "Acme Browser Helper (GPU)-2026-11-21-101010.ips",
            "Acme Browser Helper (GPU)-2026-11-22-101010.ips",
            "Acme Browser Canary-2026-11-22-101010.ips",
            "Acme Browserkit-2026-11-22-101010.ips",
        ] {
            write_file(&reports.join(file), 512);
        }
        let support = library.join("Application Support").join("Acme");
        write_file(
            &support.join("Browser").join("Default").join("History"),
            4096,
        );
        write_dir(&support.join("Browser Canary"));
        write_dir(&support.join("Browser-headless"));
        let user_cache = root.join("C");
        write_dir(&user_cache);
        let clones = root.join("X");
        write_file(
            &clones
                .join("com.acme.Browser.code_sign_clone")
                .join("Browser.app"),
            4096,
        );
        let temp = root.join("T");
        for entry in [
            "com.acme.Browser.a1",
            "com.acme.Browser.b2",
            "com.other.thing",
        ] {
            write_dir(&temp.join(entry));
        }

        let environment = AppEnvironment {
            user_cache: Some(user_cache),
            user_temp: Some(temp.clone()),
            ..mac_environment(&root)
        };
        let records = list_apps_with(&environment);
        let browser = find(&records, "com.acme.Browser");
        let canary = find(&records, "com.acme.Browser.canary");
        let artifact = |path: &Path| {
            let display = path.display().to_string();
            browser
                .artifacts
                .iter()
                .find(|artifact| artifact.path == display)
        };

        let own = artifact(&reports.join("Acme Browser-*")).expect("own reports");
        assert_eq!(own.members.len(), 2);
        assert!(own.default_selected);
        assert_eq!(
            own.allocated,
            own.members.len() as u64
                * allocated_size(&reports.join("Acme Browser-2026-11-20-101010.ips"))
        );
        assert_eq!(
            artifact(&reports.join("Acme Browser Helper (GPU)-*")).map(|a| a.members.len()),
            Some(2)
        );
        assert!(
            browser
                .artifacts
                .iter()
                .all(|a| !a.path.contains("Canary") && !a.path.contains("Browserkit"))
        );
        assert!(canary.artifacts.iter().any(|a| {
            a.path
                .ends_with("Acme Browser Canary-2026-11-22-101010.ips")
        }));

        let profile = artifact(&support.join("Browser")).expect("vendor profile");
        assert!(profile.default_selected);
        assert!(artifact(&support.join("Browser-headless")).is_none());
        assert!(
            canary
                .artifacts
                .iter()
                .any(|a| Path::new(&a.path).ends_with("Acme/Browser Canary"))
        );

        let clone = artifact(&clones.join("com.acme.Browser.code_sign_clone")).expect("clone");
        assert!(clone.default_selected);
        let temp_group = artifact(&temp.join("com.acme.Browser.*")).expect("temp group");
        assert_eq!(temp_group.members.len(), 2);
        assert!(temp_group.default_selected);

        let selected: Vec<String> = browser
            .artifacts
            .iter()
            .filter(|a| a.default_selected)
            .map(|a| a.path_b64.clone())
            .collect();
        let plan = plan_app_action(browser, AppActionMode::Uninstall, &selected).unwrap();
        let data = TempDir::new("data-groups");
        let result = execute_app_action(
            &environment,
            browser,
            &plan,
            DeleteMode::Permanent,
            true,
            data.path(),
        )
        .unwrap();
        assert_eq!(result.failed, 0, "{:?}", result.errors);
        assert!(!reports.join("Acme Browser-2026-11-20-101010.ips").exists());
        assert!(!temp.join("com.acme.Browser.a1").exists());
        assert!(temp.join("com.other.thing").exists());
        assert!(!clones.join("com.acme.Browser.code_sign_clone").exists());
        assert!(
            reports
                .join("Acme Browser Canary-2026-11-22-101010.ips")
                .exists()
        );
        assert!(!support.join("Browser").exists());
        assert!(support.join("Browser Canary").exists());
    }

    #[cfg(unix)]
    #[test]
    fn mac_follows_symlinked_app_bundles() {
        let dir = TempDir::new("mac-symlinked-bundle");
        let applications = dir.join(&["Applications"]);
        write_app(&applications, "Alpha", "com.acme.alpha");
        let cryptex = dir.join(&["System", "Applications"]);
        write_app(&cryptex, "Safari", "com.apple.Safari");
        std::os::unix::fs::symlink(cryptex.join("Safari.app"), applications.join("Safari.app"))
            .expect("link bundle");

        let environment = mac_environment(dir.path());
        let records = list_apps_with(&environment);
        let safari = find(&records, "com.apple.Safari");
        assert_eq!(safari.name, "Safari");
        assert!(safari.protected);
        assert!(
            safari
                .install_path
                .ends_with("System/Applications/Safari.app"),
            "{}",
            safari.install_path
        );
        assert!(safari.bundle_bytes > 0);
        assert_eq!(find(&records, "com.acme.alpha").name, "Alpha");
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_folders_are_unmeasured_and_not_cached() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("mac-unreadable");
        let applications = dir.join(&["Applications"]);
        write_app(&applications, "Locked", "com.acme.locked");
        let locked = dir.join(&["Library", "Caches", "com.acme.locked"]);
        write_file(&locked.join("blob"), 4096);
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        let readable = std::fs::read_dir(&locked).is_ok();

        let environment = mac_environment(dir.path());
        let mut cache = AppSizeCache::default();
        let mut fast = discover_apps_fast_with(&environment, &cache, false);
        finish_pending_sizes(&mut fast.records, &fast.pending_paths, &mut cache);
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        if readable {
            return;
        }

        let app = find(&fast.records, "com.acme.locked");
        let artifact = app
            .artifacts
            .iter()
            .find(|artifact| artifact.path == locked.display().to_string())
            .expect("locked cache");
        assert!(artifact.unmeasured);
        assert_eq!(artifact.allocated, 0);
        assert!(cache.get(&locked).is_none());
        assert!(
            app.artifacts
                .iter()
                .filter(|artifact| artifact.kind == AppArtifactKind::Bundle)
                .all(|artifact| !artifact.unmeasured)
        );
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
                members: Vec::new(),
                unmeasured: false,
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
        assert!(
            bundle_id_in_name("xa.a.a", "a.a"),
            "overlapping occurrences"
        );
        assert!(bundle_id_in_name("café.com.acme.app", "com.acme.app"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mdls_splits_a_chunk_whose_reply_does_not_line_up() {
        use crate::debloat::runner::CommandOutput;
        use crate::runtimes::runner::TimedRunner;

        struct FakeMdls;
        impl TimedRunner for FakeMdls {
            fn run(
                &self,
                _program: &Path,
                args: &[String],
                _timeout: std::time::Duration,
            ) -> crate::Result<CommandOutput> {
                let paths = &args[6..];
                let answered = paths.iter().filter(|path| !path.contains("broken"));
                let mut body =
                    String::from("<?xml version=\"1.0\"?><plist version=\"1.0\"><array>");
                for _ in answered {
                    body.push_str(
                        "<dict><key>kMDItemPhysicalSize</key><integer>4096</integer></dict>",
                    );
                }
                body.push_str("</array></plist>");
                Ok(CommandOutput {
                    success: true,
                    code: 0,
                    stdout: body,
                    stderr: String::new(),
                })
            }
        }

        let mut paths: Vec<PathBuf> = (0..450)
            .map(|index| PathBuf::from(format!("/Applications/App{index}.app")))
            .collect();
        paths[7] = PathBuf::from("/Applications/broken.app");
        let found = spotlight_metadata_with(&FakeMdls, &paths);
        assert_eq!(found.len(), 449);
        assert!(!found.contains_key("/Applications/broken.app"));
        assert_eq!(
            found
                .get("/Applications/App300.app")
                .and_then(|meta| meta.physical_size),
            Some(4096)
        );
    }

    #[test]
    fn indexed_owner_lookup_matches_comparing_every_owner() {
        let bundle = |id: &str, name: &str, version: Option<&str>| MacBundle {
            path: PathBuf::from(format!("/Applications/{name}.app")),
            id: id.to_owned(),
            name: name.to_owned(),
            version: version.map(str::to_owned),
        };
        let bundles = [
            bundle("com.acme.app", "Acme App", Some("30.6")),
            bundle("com.acme.app.helper", "Acme Helper", None),
            bundle("com.acme.studio", "Acme Studio", Some("2025.2")),
            bundle("com.jetbrains.intellij", "IntelliJ IDEA", Some("2025.2.1")),
            bundle("org.videolan.vlc", "VLC", Some("3.0")),
            bundle("io.ab", "Ab", None),
            bundle("solo", "X-Y", None),
            bundle("com.vendor.writer", "Vendor Writer", Some("4")),
            bundle("net.tool.zipper", "Zipper Pro", None),
        ];
        let owners = MacOwners::new(bundles.iter().map(MacOwner::new).collect());
        let entries = [
            "com.acme.app",
            "com.acme.app.plist",
            "com.acme.appx",
            "group.com.acme.app",
            "TEAM+com.acme.app.helper",
            "ABCDE.com.acme.studio.savedState",
            "Acme App",
            "Acme App 30 Settings",
            "AcmeApp2025.2",
            "Acme Studio",
            "IntelliJIdea2025.2",
            "IntelliJ IDEA",
            "VLC",
            "org.videolan.vlc.plist",
            "x.vlc.y",
            "solo",
            "solo.cache",
            "X-Y",
            "Writer 4",
            "Writer",
            "com.zipper.thing",
            "x.intellij.y",
            "Ab",
            "io.ab",
            "unrelated",
            "Zipper Pro.binarycookies",
        ];
        for entry in entries {
            let key = EntryKey::new(entry);
            for names in [true, false] {
                for vendor in [None, Some("vendor"), Some("acme")] {
                    let every = best_owners(owners.iter().enumerate(), |owner| {
                        owner.matches(&key, names, vendor)
                    });
                    assert_eq!(
                        owners.best(&key, names, vendor),
                        every,
                        "{entry} names={names} vendor={vendor:?}"
                    );
                }
            }
        }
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
                uninstall_string: Some(
                    r#""C:\Program Files\Acme Editor\uninstall.exe""#.to_owned(),
                ),
                quiet_uninstall_string: None,
                registry_key: Some("HKEY_LOCAL_MACHINE\\Software\\Acme".to_owned()),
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
                    && Path::new(&artifact.path).ends_with(".cache/org.example.App"))
        );
        assert!(
            example
                .artifacts
                .iter()
                .any(|artifact| artifact.kind == AppArtifactKind::Preferences
                    && Path::new(&artifact.path).ends_with(".config/org.example.App"))
        );
        assert!(
            example
                .artifacts
                .iter()
                .any(|artifact| artifact.kind == AppArtifactKind::SavedState
                    && Path::new(&artifact.path).ends_with(".local/state/org.example.App"))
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
                    && Path::new(&artifact.path).ends_with("flatpak/app/org.example.Flat"))
        );
        assert!(
            flat.artifacts
                .iter()
                .any(|artifact| Path::new(&artifact.path).ends_with(".var/app/org.example.Flat"))
        );

        let firefox = find(&records, "firefox");
        assert_eq!(firefox.source, "snap");
        assert_eq!(firefox.install_path, "/snap/bin/firefox");
        assert!(
            firefox
                .artifacts
                .iter()
                .any(|artifact| artifact.kind == AppArtifactKind::Support
                    && Path::new(&artifact.path).ends_with("snap/firefox"))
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

    #[test]
    fn fast_discovery_keeps_last_known_size_while_changed_folder_remeasures() {
        let dir = TempDir::new("fast-last-known");
        let applications = dir.join(&["Applications"]);
        let library = dir.join(&["Library"]);
        write_app(&applications, "ActiveApp", "com.example.active");
        let app_cache = library.join("Caches/com.example.active");
        write_file(&app_cache.join("a.bin"), 16 * 1024);
        let environment = mac_environment(dir.path());

        let mut cache = AppSizeCache::default();
        let mut first = discover_apps_fast_with(&environment, &cache, false);
        finish_pending_sizes(&mut first.records, &first.pending_paths, &mut cache);
        let initial_data = first.records[0].data_bytes;
        let initial_total = first.records[0].total_bytes;
        assert!(initial_data > 0);

        write_file(&app_cache.join("b.bin"), 64 * 1024);

        let mut second = discover_apps_fast_with(&environment, &cache, false);
        assert!(second.records[0].sizes_pending);
        assert!(!second.pending_paths.is_empty());
        assert_eq!(second.records[0].data_bytes, initial_data);
        assert_eq!(second.records[0].total_bytes, initial_total);

        let mut single_record = second.records[0].clone();
        let mut single_cache = cache.clone();
        measure_single_app(&mut single_record, &mut single_cache);
        assert!(!single_record.sizes_pending);
        assert!(single_record.data_bytes > initial_data);

        finish_pending_sizes(&mut second.records, &second.pending_paths, &mut cache);
        assert!(!second.records[0].sizes_pending);
        assert_eq!(second.records[0].data_bytes, single_record.data_bytes);

        let forced = discover_apps_fast_with_mode(&environment, &cache, false, true);
        assert!(forced.records[0].sizes_pending);
        assert!(!forced.pending_paths.is_empty());
        assert_eq!(forced.records[0].total_bytes, second.records[0].total_bytes);
    }

    #[test]
    fn size_cache_invalidates_when_child_entry_changes() {
        let dir = TempDir::new("cache-nested");
        let root = dir.join(&["Support"]);
        std::fs::create_dir_all(&root).unwrap();
        write_file(&root.join("a.bin"), 4096);

        let mut cache = AppSizeCache::default();
        cache.insert(&root, 4096);
        assert_eq!(cache.get(&root), Some(4096));

        write_file(&root.join("b.bin"), 8192);
        assert_eq!(cache.get(&root), None);
    }

    #[test]
    fn discovers_homebrew_casks_and_extracts_preference_domains() {
        let dir = TempDir::new("brew-cask");
        let cask_app = dir.join(&[
            "Caskroom",
            "visual-studio-code",
            "1.99.0",
            "Visual Studio Code.app",
        ]);
        std::fs::create_dir_all(&cask_app).unwrap();
        let casks = discover_homebrew_casks_in(&[dir.join(&["Caskroom"])]);
        assert_eq!(
            casks.get("visual studio code.app").map(String::as_str),
            Some("visual-studio-code")
        );
        assert!(is_valid_cask_token("visual-studio-code"));
        assert!(!is_valid_cask_token("-bad"));
        assert!(!is_valid_cask_token("bad;rm"));

        let pref_path = "/Users/me/Library/Preferences/com.acme.app.plist";
        let domains = preference_domains(&[AppPlanItem {
            path: pref_path.to_owned(),
            path_b64: encode_path(Path::new(pref_path)),
            kind: AppArtifactKind::Preferences,
            safety: SafetyLevel::Review,
            allocated: 128,
            members: Vec::new(),
            unmeasured: false,
        }]);
        assert_eq!(domains, vec!["com.acme.app".to_owned()]);
    }

    #[test]
    fn parses_windows_uninstall_commands_and_rejects_shell_injection() {
        let msi = parse_windows_uninstall_command(
            None,
            Some("MsiExec.exe /I{11111111-1111-1111-1111-111111111111}"),
        )
        .expect("msi");
        assert_eq!(msi.program, "MsiExec.exe");
        assert!(
            msi.args
                .contains(&"/X{11111111-1111-1111-1111-111111111111}".to_owned())
        );
        assert!(msi.args.contains(&"/qn".to_owned()));
        assert!(msi.args.contains(&"/norestart".to_owned()));

        let quiet = parse_windows_uninstall_command(
            Some(r#""C:\Program Files\Acme\unins000.exe" /SILENT"#),
            Some(r#""C:\Program Files\Acme\unins000.exe""#),
        )
        .expect("quiet");
        assert_eq!(quiet.program, r"C:\Program Files\Acme\unins000.exe");
        assert_eq!(quiet.args, vec!["/SILENT".to_owned()]);

        let unquoted = parse_windows_uninstall_command(
            None,
            Some(r"C:\Program Files\Acme App\uninstall.exe /S"),
        )
        .expect("unquoted");
        assert_eq!(unquoted.program, r"C:\Program Files\Acme App\uninstall.exe");
        assert_eq!(unquoted.args, vec!["/S".to_owned()]);

        assert!(parse_windows_uninstall_command(None, Some(r"uninstall.exe & calc.exe")).is_none());
        assert!(parse_windows_uninstall_command(None, Some(r"uninstall.exe | cmd")).is_none());
    }

    #[test]
    fn discovers_windows_shortcuts_and_safe_registry_remnants() {
        let dir = TempDir::new("win-shortcuts");
        let start_menu = dir.join(&["StartMenu"]);
        let desktop = dir.join(&["Desktop"]);
        let install = dir.join(&["Install", "Acme Editor"]);
        write_dir(&install);
        write_file(&start_menu.join("Acme Editor.lnk"), 512);
        write_file(&desktop.join("Acme Editor.lnk"), 512);
        write_file(&desktop.join("Other App.lnk"), 512);

        let environment = AppEnvironment {
            platform: PlatformKind::Windows,
            start_menu_dirs: vec![start_menu],
            desktop_dir: Some(desktop),
            catalog: vec![AppCatalogEntry {
                id: "acme".to_owned(),
                name: "Acme Editor".to_owned(),
                version: None,
                publisher: Some("Acme Corp".to_owned()),
                install_path: install.display().to_string(),
                source: "win_installer".to_owned(),
                folder_names: vec!["Acme Editor".to_owned()],
                icon_hint: None,
                uninstall_string: None,
                quiet_uninstall_string: None,
                registry_key: None,
            }],
            ..AppEnvironment::default()
        };
        let records = list_apps_with(&environment);
        assert_eq!(records.len(), 1);
        let shortcuts: Vec<&AppArtifact> = records[0]
            .artifacts
            .iter()
            .filter(|a| a.kind == AppArtifactKind::Other)
            .collect();
        assert_eq!(shortcuts.len(), 2);

        let remnants = windows_registry_remnant_keys(&records[0]);
        assert!(remnants.contains(&r"HKCU\Software\Acme Corp\Acme Editor".to_owned()));
        assert!(remnants.contains(&r"HKLM\Software\Acme Corp\Acme Editor".to_owned()));
        assert!(remnants.contains(&r"HKCU\Software\Acme Editor".to_owned()));
    }

    #[test]
    fn parses_lsbom_paths_and_collapses_system_library_targets() {
        let bom = "\
./Library/Application Support/Acme/data.db\n\
./Library/Application Support/Acme/sub/cache.bin\n\
./Library/LaunchDaemons/com.acme.daemon.plist\n\
./Library/Audio/Plug-Ins/Components/AcmeSynth.component/Contents/Info.plist\n\
./System/Library/Extensions/Bad.kext\n\
./usr/bin/forbidden\n";
        let paths = parse_lsbom_paths(bom, Path::new("/"));
        assert_eq!(
            paths,
            vec![
                PathBuf::from("/Library/Application Support/Acme"),
                PathBuf::from("/Library/Audio/Plug-Ins/Components/AcmeSynth.component"),
                PathBuf::from("/Library/LaunchDaemons/com.acme.daemon.plist"),
            ]
        );
    }

    #[test]
    fn inspects_macho_universal_and_strips_unused_localizations() {
        let dir = TempDir::new("space-tools");
        let app = dir.join(&["Acme.app"]);
        let bin = app.join("Contents/MacOS/Acme");
        let resources = app.join("Contents/Resources");
        write_dir(bin.parent().unwrap());
        write_file(&resources.join("Base.lproj/Main.nib"), 4096);
        write_file(&resources.join("en.lproj/Localizable.strings"), 4096);
        write_file(&resources.join("fr.lproj/Localizable.strings"), 8192);
        write_file(&resources.join("de.lproj/Localizable.strings"), 8192);

        let mut fat = vec![0u8; 4096];
        fat[0..4].copy_from_slice(&FAT_MAGIC_BE.to_be_bytes());
        fat[4..8].copy_from_slice(&2u32.to_be_bytes());
        fat[8..12].copy_from_slice(&CPU_TYPE_X86_64.to_be_bytes());
        fat[20..24].copy_from_slice(&12_000_000u32.to_be_bytes());
        fat[28..32].copy_from_slice(&CPU_TYPE_ARM64.to_be_bytes());
        fat[40..44].copy_from_slice(&10_000_000u32.to_be_bytes());
        std::fs::write(&bin, &fat).unwrap();

        let info = inspect_macho_universal(&bin, "arm64").expect("universal");
        assert_eq!(info.arches, vec!["x86_64", "arm64"]);
        assert_eq!(info.reclaimable_bytes, 12_000_000);

        let locs = discover_bundle_localizations(&app);
        assert_eq!(locs.len(), 4);
        assert!(locs.iter().find(|l| l.code == "Base").unwrap().protected);
        assert!(locs.iter().find(|l| l.code == "en").unwrap().protected);
        assert!(!locs.iter().find(|l| l.code == "fr").unwrap().protected);

        let record = InstalledAppRecord {
            id: "com.acme.app".to_owned(),
            name: "Acme".to_owned(),
            version: None,
            publisher: None,
            install_path: app.display().to_string(),
            source: "app_bundle".to_owned(),
            cask_name: None,
            uninstall_string: None,
            quiet_uninstall_string: None,
            registry_key: None,
            last_used: None,
            bundle_bytes: 0,
            data_bytes: 0,
            review_bytes: 0,
            total_bytes: 0,
            running: false,
            protected: false,
            sizes_pending: false,
            icon_hint: None,
            artifacts: Vec::new(),
        };
        let data_dir = dir.join(&["data"]);
        write_dir(&data_dir);
        let stripped = strip_app_localizations(
            &record,
            &["fr".to_owned()],
            DeleteMode::Permanent,
            true,
            &data_dir,
        )
        .unwrap();
        assert_eq!(stripped.processed, 1);
        assert!(resources.join("Base.lproj").exists());
        assert!(resources.join("en.lproj").exists());
        assert!(resources.join("fr.lproj").exists());
        assert!(!resources.join("de.lproj").exists());
    }

    #[test]
    fn linux_native_uninstaller_parsers_commands_and_system_guards() {
        let flatpaks = parse_flatpak_list(
            "org.mozilla.firefox\tFirefox\t126.0\ncom.spotify.Client\tSpotify\t1.2.3\n",
        );
        assert_eq!(flatpaks.len(), 2);
        assert_eq!(
            flatpaks[0],
            (
                "org.mozilla.firefox".to_owned(),
                "Firefox".to_owned(),
                Some("126.0".to_owned())
            )
        );

        let snaps = parse_snap_list(
            "Name               Version    Rev    Tracking\nbare               1.0        5      latest/stable\ncore22             20240101   1122   latest/stable\ngnome-42-2204      0+git      141    latest/stable\nfirefox            126.0      4200   latest/stable\n",
        );
        assert_eq!(
            snaps,
            vec![("firefox".to_owned(), Some("126.0".to_owned()))]
        );

        assert_eq!(
            parse_dpkg_owner("firefox: /usr/bin/firefox\n"),
            Some("firefox".to_owned())
        );
        assert_eq!(parse_rpm_owner("gimp\n"), Some("gimp".to_owned()));
        assert_eq!(
            parse_rpm_owner("file /tmp/foo is not owned by any package\n"),
            None
        );
        assert_eq!(
            parse_pacman_owner("/usr/bin/vlc is owned by vlc 3.0.20-1\n"),
            Some("vlc".to_owned())
        );

        assert!(is_linux_managed_system_path(Path::new("/usr/bin/firefox")));
        assert!(is_linux_managed_system_path(Path::new("/snap/firefox")));
        assert!(is_linux_managed_system_path(Path::new(
            "/var/lib/flatpak/app/org.mozilla.firefox"
        )));
        assert!(!is_linux_managed_system_path(Path::new(
            "/home/alex/.var/app/org.mozilla.firefox"
        )));
        assert!(!is_linux_managed_system_path(Path::new(
            "/home/alex/.config/firefox"
        )));

        let base = |id: &str, source: &str, uninstall: Option<&str>| InstalledAppRecord {
            id: id.to_owned(),
            name: id.to_owned(),
            version: None,
            publisher: None,
            install_path: "/usr/bin/app".to_owned(),
            source: source.to_owned(),
            cask_name: None,
            uninstall_string: uninstall.map(str::to_owned),
            quiet_uninstall_string: None,
            registry_key: None,
            last_used: None,
            bundle_bytes: 0,
            data_bytes: 0,
            review_bytes: 0,
            total_bytes: 0,
            running: false,
            protected: false,
            sizes_pending: false,
            icon_hint: None,
            artifacts: Vec::new(),
        };

        let fp = linux_uninstall_command(&base("org.mozilla.firefox", "flatpak", None)).unwrap();
        assert_eq!(fp.program, "flatpak");
        assert_eq!(
            fp.args,
            vec!["uninstall", "-y", "--delete-data", "org.mozilla.firefox"]
        );

        let sp = linux_uninstall_command(&base("firefox", "snap", None)).unwrap();
        assert_eq!(sp.program, "pkexec");
        assert_eq!(sp.args, vec!["snap", "remove", "firefox"]);

        let dp = linux_uninstall_command(&base("vlc", "dpkg", Some("vlc"))).unwrap();
        assert_eq!(dp.program, "pkexec");
        assert_eq!(dp.args, vec!["apt-get", "remove", "-y", "vlc"]);

        let rp = linux_uninstall_command(&base("gimp", "rpm", Some("gimp"))).unwrap();
        assert_eq!(rp.args, vec!["dnf", "remove", "-y", "gimp"]);

        let pm = linux_uninstall_command(&base("htop", "pacman", Some("htop"))).unwrap();
        assert_eq!(pm.args, vec!["pacman", "-R", "--noconfirm", "htop"]);

        assert!(linux_uninstall_command(&base("bad; rm -rf /", "flatpak", None)).is_none());
        assert!(!is_protected_app_for_source(
            "/usr/bin/vlc",
            "vlc",
            "VLC",
            "dpkg"
        ));
        assert!(is_protected_app_for_source(
            "/usr/bin/vlc",
            "vlc",
            "VLC",
            "desktop"
        ));
    }

    #[test]
    fn elevated_removal_commands_do_not_short_circuit() {
        let commands = vec![
            "/bin/rm -rf -- '/Library/LaunchDaemons/acme.plist'".to_owned(),
            "/bin/rm -rf -- '/Library/Application Support/Acme'".to_owned(),
        ];
        let script = join_elevated_commands(&commands);
        assert_eq!(
            script,
            "/bin/rm -rf -- '/Library/LaunchDaemons/acme.plist'; \
             /bin/rm -rf -- '/Library/Application Support/Acme'"
        );
        assert!(
            !script.contains("&&"),
            "one failed command must not skip the rest: {script}"
        );
    }

    fn cleanup_item_for(path: &Path, allocated: u64) -> CleanupPlanItem {
        CleanupPlanItem {
            node_id: 0,
            path: path.display().to_string(),
            path_b64: encode_path(path),
            resolved_b64: String::new(),
            category: CleanupCategory::AppLeftovers,
            safety: SafetyLevel::Safe,
            allocated,
            is_dir: true,
        }
    }

    #[test]
    fn elevated_removal_reports_each_item_by_what_is_left() {
        let gone = Path::new("/Library/Application Support/Gone");
        let kept = Path::new("/Library/Application Support/Kept");
        let items = [cleanup_item_for(gone, 4096), cleanup_item_for(kept, 8192)];
        let targets: Vec<&CleanupPlanItem> = items.iter().collect();
        let result = summarize_elevated_removal(
            "token",
            &targets,
            "the item is still present after an administrator removal",
            |path| path == kept,
        );
        assert_eq!(result.token, "token");
        assert_eq!(result.removed, 1);
        assert_eq!(result.failed, 1);
        assert_eq!(result.bytes, 4096);
        assert_eq!(result.errors.len(), 1);
        assert_eq!(result.errors[0].path, kept.display().to_string());
        assert_eq!(
            result.errors[0].message,
            "the item is still present after an administrator removal"
        );
    }

    #[test]
    fn matching_pids_selects_only_processes_under_install_dir() {
        let dir = Path::new(r"C:\Program Files\Google\Chrome\Application");
        let chrome = dir.join("chrome.exe");
        let helper = dir.join("130.0").join("elevation_service.exe");
        let other = Path::new(r"C:\Program Files\Mozilla Firefox\firefox.exe");
        let found = matching_pids(
            &dir.display().to_string(),
            [
                (101, chrome.as_path()),
                (102, helper.as_path()),
                (200, other),
            ],
        );
        assert_eq!(found, vec![101, 102]);
        assert!(matching_pids("", [(101, chrome.as_path())]).is_empty());
    }
}
