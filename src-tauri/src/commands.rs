use crate::hotkey::{self, ShortcutStatus};
use crate::open;
#[cfg(target_os = "macos")]
use crate::quick_look;
use crate::shell_integration::{self, ShellIntegrationStatus};
use crate::state::{
    AppState, CleanupCache, CloudConnectJob, IndexData, IndexStatus, ScanView, SshChallenge,
    StartupLaunch,
};
use crate::window_chrome;
use dustbunny_core::apps::{
    AppActionMode, AppActionPlan, AppEnvironment, AppSizeCache, InstalledAppRecord,
    discover_apps_fast, discover_apps_fast_forced, execute_app_action, execute_app_actions_batch,
    finish_pending_sizes, list_apps, list_apps_with, measure_single_app, plan_app_action, quit_app,
    refresh_app_record, refresh_app_status, uninstall_homebrew_cask,
};
use dustbunny_core::automation::{
    HygieneRule, HygieneRulePreview, HygieneRuleRunResult, evaluate_hygiene_rule,
    execute_hygiene_rule,
};
use dustbunny_core::cleanup::{
    CleanupActivity, CleanupCategory, CleanupJournalEntry, CleanupJournalPage, CleanupPlan,
    CleanupResult, CleanupScan, CleanupSummaryRecord, CleanupThresholds, CleanupValidator,
    DeleteProgress, DuplicateOptions, RemovalOutline, SafetyLevel, TrashProgress,
    apply_structural_clutter, clear_summary, delete_paths_permanently_with_progress,
    journal_page_from_entries, plan_from_selection, read_journal_entries, read_summary,
    removal_outline, scan_tree_for_cleanup_with_thresholds, select_plan_nodes, summarize_entries,
    trash_paths_with_progress, write_summary,
};
use dustbunny_core::cleanup_env::path_is_under;
use dustbunny_core::coverage::{CoverageReport, RootCoverage, VolumeSpaceDetails};
use dustbunny_core::domain_cleaners::{
    DomainCleanResult, DomainCleanSelection, DomainCleanerScan, execute_domain_clean,
    finish_domain_sizes, scan_domain_cleaners_fast,
};
use dustbunny_core::duplicates::{
    DeduplicateMode, DuplicateCandidates, DuplicateKeepRule, DuplicatePhase, DuplicateProgress,
    DuplicateScanResult, SimilarMediaOptions, ZeroLossDeduplicateResult, apply_keep_rule,
    collect_candidates_for_env, deduplicate_group_zero_loss, is_similar_extension,
    prune_removed_members, scan_groups_with_options, structural_clutter, thumbnail_data_url,
};
use dustbunny_core::export::{
    ExportFormat, ExportOptions, ExportStats, collect_scan_export, export_cleanup_report,
    export_comparison, write_scan_export,
};
use dustbunny_core::filetypes::{
    ExtSubtreeTotals, ExtensionBreakdown, ExtensionFilesPage, ExtensionGroupFiles,
    compute_ext_subtree_totals, extension_file_ids, extension_files_page, group_files_by_extension,
    summarize_extensions,
};
use dustbunny_core::index::{IndexMeta, IndexStore, meta_from_outcome};
use dustbunny_core::platform::EntryKind;
use dustbunny_core::remote::rclone;
use dustbunny_core::remote::ssh::{self, SshProbe, SshRequest};
use dustbunny_core::runtimes::projects::{
    ProjectSweepResult, clean_project_artifacts, default_project_roots,
    sweep_project_artifacts_with_progress,
};
use dustbunny_core::runtimes::{
    RuntimeEnvironment, RuntimeExecuteResult, RuntimeGroup, RuntimePlan, RuntimeProbe, SizeMode,
};
use dustbunny_core::scan::{
    ScanOptions, ScanProgress, ScanRequest, ScanStatus, prepare_remote_scan, prepare_scan, run_scan,
};
use dustbunny_core::settings::{DeleteMode, Settings};
use dustbunny_core::source::{
    CloudTarget, RemoteSpec, ScanOrigin, SshAuthKind, SshConnect, SshSecret,
};
use dustbunny_core::storage_hidden;
use dustbunny_core::store::{CoverageSummary, LiveStateMeta, SnapshotMeta, SnapshotTotals};
use dustbunny_core::trash_ops::{
    self, TrashEmptyResult, TrashInfo, TrashOverview, TrashRestoreResult,
};
use dustbunny_core::tree::{ChildSort, NodeId, Tree};
use dustbunny_core::volumes::VolumeInfo;
use dustbunny_core::{Error, ErrorKind};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_updater::UpdaterExt;

#[derive(Debug, Serialize)]
pub struct ApiError {
    pub code: String,
    pub message: String,
}

impl From<Error> for ApiError {
    fn from(err: Error) -> Self {
        Self {
            code: err.kind().code().to_owned(),
            message: err.to_string(),
        }
    }
}

impl From<std::io::Error> for ApiError {
    fn from(err: std::io::Error) -> Self {
        let code = match err.kind() {
            std::io::ErrorKind::NotFound => "not_found",
            std::io::ErrorKind::PermissionDenied => "permission_denied",
            std::io::ErrorKind::WouldBlock => "busy",
            _ => "io",
        };
        Self {
            code: code.to_owned(),
            message: err.to_string(),
        }
    }
}

impl From<String> for ApiError {
    fn from(message: String) -> Self {
        Self {
            code: "internal".to_owned(),
            message,
        }
    }
}

pub(crate) type ApiResult<T> = Result<T, ApiError>;

/// Run tree or disk work off the webview's main thread. Tauri executes
/// synchronous commands on that thread, so a slow walk or a lock wait there
/// freezes the whole window instead of one pending view.
pub(crate) async fn off_thread<T, F>(task: &'static str, work: F) -> ApiResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> ApiResult<T> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|err| ApiError::from(format!("{task} task failed: {err}")))?
}

#[derive(Debug, Serialize)]
pub struct AppInfo {
    pub name: String,
    pub version: String,
    pub data_dir: String,
    pub home_dir: Option<String>,
    pub common_dirs: Vec<dustbunny_core::volumes::CommonDir>,
    pub snapshot_count: usize,
    pub snapshot_bytes: u64,
    pub platform: String,
    pub arch: String,
    pub debug: bool,
    pub window_material: String,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Totals {
    pub logical: u64,
    pub allocated: u64,
    pub files: u32,
    pub dirs: u32,
}

impl From<&Tree> for Totals {
    fn from(tree: &Tree) -> Self {
        Self {
            logical: tree.total_logical,
            allocated: tree.total_allocated,
            files: tree.total_files,
            dirs: tree.total_dirs,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct NodeSummary {
    pub id: NodeId,
    pub parent_id: NodeId,
    pub name: String,
    pub path: String,
    pub kind: &'static str,
    pub size: u64,
    pub allocated: u64,
    pub mtime: i64,
    pub file_count: u32,
    pub dir_count: u32,
    pub flags: u16,
    pub is_dir: bool,
    pub is_root: bool,
}

#[derive(Debug, Serialize)]
pub struct LayoutNode {
    pub id: NodeId,
    pub name: String,
    pub kind: &'static str,
    pub size: u64,
    pub allocated: u64,
    pub mtime: i64,
    pub file_count: u32,
    pub dir_count: u32,
    pub flags: u16,
    pub is_dir: bool,
    pub is_other: bool,
    pub other_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ext_group: Option<String>,
    pub children: Vec<LayoutNode>,
}

#[derive(Debug, Serialize)]
pub struct LayoutResponse {
    pub scan_id: String,
    pub revision: u64,
    pub status: ScanStatus,
    pub focus: LayoutNode,
    pub ancestors: Vec<NodeSummary>,
    pub totals: Totals,
    pub truncated: bool,
    pub metric: String,
}

#[derive(Debug, Serialize)]
pub struct NodeRow {
    pub id: NodeId,
    pub name: String,
    pub path: String,
    pub kind: &'static str,
    pub size: u64,
    pub allocated: u64,
    pub mtime: i64,
    pub file_count: u32,
    pub flags: u16,
    pub is_dir: bool,
}

#[derive(Debug, Serialize)]
pub struct ChildrenPage {
    pub scan_id: String,
    pub node_id: NodeId,
    pub total: usize,
    /// Metric bytes across every match `total` counts; set for filtered pages.
    pub total_bytes: Option<u64>,
    pub offset: usize,
    pub limit: usize,
    pub has_more: bool,
    pub rows: Vec<NodeRow>,
}

#[derive(Debug, Serialize)]
pub struct ScanSummary {
    pub id: String,
    pub status: ScanStatus,
    pub roots: Vec<RootCoverage>,
    pub progress: Option<ScanProgress>,
    pub totals: Totals,
    pub meta: Option<SnapshotMeta>,
    pub coverage_summary: Option<CoverageSummary>,
    pub error: Option<String>,
    /// The `ErrorKind` code of `error`, so the UI words it without matching text.
    pub error_code: Option<String>,
    pub live: LiveStateMeta,
    pub saved: bool,
    pub created_at: Option<String>,
    pub origin: ScanOrigin,
}

#[derive(Debug, Deserialize)]
pub struct CleanupSelection {
    pub node_id: u32,
    #[serde(default = "default_cleanup_category")]
    pub category: CleanupCategory,
    #[serde(default = "default_safety")]
    pub safety: SafetyLevel,
}

fn default_cleanup_category() -> CleanupCategory {
    CleanupCategory::DeveloperArtifacts
}

fn default_safety() -> SafetyLevel {
    SafetyLevel::Review
}

#[derive(Debug, Deserialize)]
pub struct CleanupPreviewRequest {
    pub scan_id: String,
    pub items: Vec<CleanupSelection>,
}

#[derive(Debug, Deserialize)]
pub struct CleanupExecuteRequest {
    pub token: String,
    pub mode: String,
    #[serde(default)]
    pub confirmed: bool,
}

#[derive(Debug, Deserialize)]
pub struct IndexBuildRequest {
    #[serde(default)]
    pub roots: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
pub struct StartScanRequest {
    #[serde(default)]
    pub roots: Vec<String>,
    pub include_hidden: Option<bool>,
    pub cross_filesystems: Option<bool>,
    pub exclude_patterns: Option<Vec<String>>,
    pub live_updates: Option<bool>,
    #[serde(default)]
    pub privileged: Option<bool>,
    #[serde(default = "default_save")]
    pub save: bool,
    #[serde(default)]
    pub source: Option<StartSource>,
}

fn default_save() -> bool {
    true
}

fn default_ssh_port() -> u16 {
    22
}

#[derive(Debug, Deserialize, Clone)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StartSource {
    Ssh(SshConnectRequest),
    Cloud(CloudConnectRequest),
}

#[derive(Debug, Deserialize, Clone)]
pub struct SshConnectRequest {
    pub host: String,
    #[serde(default = "default_ssh_port")]
    pub port: u16,
    pub user: String,
    #[serde(default)]
    pub root: String,
    #[serde(flatten)]
    pub auth: SshAuthRequest,
}

#[derive(Debug, Deserialize, Clone)]
#[serde(tag = "method", rename_all = "snake_case")]
pub enum SshAuthRequest {
    Agent,
    Key {
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        passphrase: Option<String>,
    },
    Password {
        password: String,
    },
}

#[derive(Debug, Deserialize, Clone)]
pub struct CloudConnectRequest {
    pub remote: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub provider: Option<String>,
}

impl SshConnectRequest {
    fn auth_parts(&self) -> (SshAuthKind, Option<String>, Option<String>) {
        match &self.auth {
            SshAuthRequest::Agent => (SshAuthKind::Agent, None, None),
            SshAuthRequest::Key { path, passphrase } => (
                SshAuthKind::Key,
                path.clone().filter(|value| !value.is_empty()),
                passphrase.clone().filter(|value| !value.is_empty()),
            ),
            SshAuthRequest::Password { password } => {
                (SshAuthKind::Password, None, Some(password.clone()))
            }
        }
    }

    fn probe_request(&self) -> SshRequest {
        let (auth, key_path, secret) = self.auth_parts();
        SshRequest {
            host: self.host.clone(),
            port: self.port,
            user: self.user.clone(),
            root: self.root.clone(),
            auth,
            key_path,
            secret,
        }
    }

    fn checked(&self) -> ApiResult<(SshAuthKind, Option<String>, Option<String>)> {
        dustbunny_core::source::validate_ssh_host(&self.host)?;
        dustbunny_core::source::validate_ssh_user(&self.user)?;
        dustbunny_core::source::validate_ssh_root(&self.root)?;
        dustbunny_core::source::validate_ssh_port(self.port)?;
        Ok(self.auth_parts())
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum SshProbeResponse {
    Ok {
        home_dir: String,
        resolved_root: String,
        banner: Option<String>,
    },
    HostKeyUnknown {
        token: String,
        host: String,
        port: u16,
        algorithm: String,
        fingerprint: String,
        public_key: String,
    },
    HostKeyMismatch {
        host: String,
        port: u16,
        presented: String,
        presented_fingerprint: String,
        expected: Vec<String>,
    },
    PassphraseRequired,
    AuthFailed {
        message: String,
    },
    Unreachable {
        message: String,
    },
    NoSftp {
        message: String,
    },
}

#[derive(Debug, Serialize)]
pub struct SshDirsResponse {
    pub path: String,
    pub dirs: Vec<ssh::SshDir>,
}

#[derive(Debug, Deserialize)]
pub struct SshDirsRequest {
    #[serde(flatten)]
    pub connection: SshConnectRequest,
    #[serde(default)]
    pub directory: String,
}

#[derive(Debug, Serialize)]
pub struct UpdateInfo {
    pub current_version: String,
    pub version: String,
    pub date: Option<String>,
    pub body: Option<String>,
}

#[tauri::command]
pub async fn update_check(app: AppHandle) -> ApiResult<Option<UpdateInfo>> {
    let updater = app
        .updater()
        .map_err(|err| ApiError::from(format!("updater is not configured: {err}")))?;
    let update = updater
        .check()
        .await
        .map_err(|err| ApiError::from(format!("could not check for updates: {err}")))?;
    Ok(update.map(|update| UpdateInfo {
        current_version: update.current_version,
        version: update.version,
        date: update.date.map(|date| date.to_string()),
        body: update.body,
    }))
}

static UPDATE_INSTALLING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct InstallGuard;

impl Drop for InstallGuard {
    fn drop(&mut self) {
        UPDATE_INSTALLING.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

#[tauri::command]
pub async fn update_install(app: AppHandle) -> ApiResult<()> {
    if UPDATE_INSTALLING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return Err(ApiError::from(
            "an update is already being downloaded".to_owned(),
        ));
    }
    let _guard = InstallGuard;
    let updater = app
        .updater()
        .map_err(|err| ApiError::from(format!("updater is not configured: {err}")))?;
    let update = updater
        .check()
        .await
        .map_err(|err| ApiError::from(format!("could not check for updates: {err}")))?
        .ok_or_else(|| ApiError::from("DustBunny is already up to date".to_owned()))?;
    let version = update.version.clone();
    let version_for_progress = version.clone();
    let app_for_progress = app.clone();
    let mut downloaded = 0usize;
    let mut last_emit = std::time::Instant::now() - std::time::Duration::from_secs(1);
    let _ = app.emit(
        "update-progress",
        json!({ "state": "starting", "version": version, "downloaded": 0, "total": null }),
    );
    update
        .download_and_install(
            move |chunk, total| {
                downloaded += chunk;
                let done = total.is_some_and(|expected| downloaded as u64 >= expected);
                if done || last_emit.elapsed() >= std::time::Duration::from_millis(100) {
                    last_emit = std::time::Instant::now();
                    let _ = app_for_progress.emit(
                        "update-progress",
                        json!({
                            "state": "downloading",
                            "version": version_for_progress,
                            "downloaded": downloaded,
                            "total": total,
                        }),
                    );
                }
            },
            || {},
        )
        .await
        .map_err(|err| ApiError::from(format!("could not install the update: {err}")))?;
    let _ = app.emit(
        "update-progress",
        json!({ "state": "installed", "version": version }),
    );
    Ok(())
}

#[tauri::command]
pub fn update_restart(app: AppHandle) {
    app.restart();
}

#[tauri::command]
pub async fn app_info(app: AppHandle) -> AppInfo {
    let (store, data_dir) = {
        let state = app.state::<AppState>();
        (
            state.store.clone(),
            state.store.paths.root.display().to_string(),
        )
    };
    let fallback_dir = data_dir.clone();

    off_thread("app info", move || {
        let (snapshot_count, snapshot_bytes) = store.usage().unwrap_or((0, 0));
        Ok(AppInfo {
            name: dustbunny_core::APP_NAME.to_owned(),
            version: dustbunny_core::APP_VERSION.to_owned(),
            data_dir: data_dir.clone(),
            home_dir: dustbunny_core::volumes::home_dir().map(|path| path.display().to_string()),
            common_dirs: dustbunny_core::volumes::common_dirs(),
            snapshot_count,
            snapshot_bytes,
            platform: std::env::consts::OS.to_owned(),
            arch: std::env::consts::ARCH.to_owned(),
            debug: cfg!(debug_assertions),
            window_material: window_chrome::material().to_owned(),
        })
    })
    .await
    .unwrap_or_else(|err| {
        tracing::warn!(?err, "cannot read app info");
        AppInfo {
            name: dustbunny_core::APP_NAME.to_owned(),
            version: dustbunny_core::APP_VERSION.to_owned(),
            data_dir: fallback_dir,
            home_dir: None,
            common_dirs: Vec::new(),
            snapshot_count: 0,
            snapshot_bytes: 0,
            platform: std::env::consts::OS.to_owned(),
            arch: std::env::consts::ARCH.to_owned(),
            debug: cfg!(debug_assertions),
            window_material: window_chrome::material().to_owned(),
        }
    })
}

/// What this launch was asked to do. It is handed out once, so a page that
/// mounts again does not replay a startup scan.
#[tauri::command]
pub fn startup_consume(state: State<'_, AppState>) -> StartupLaunch {
    state.take_startup()
}

#[tauri::command]
pub fn index_status(state: State<'_, AppState>) -> IndexStatus {
    state.index_status()
}

enum IndexBuildAdoption {
    Adopted,
    Canceled,
}

/// Persist a finished index build and make it the readable index. A build the
/// user cancelled first leaves the previous index in place, so a rebuild that
/// stopped midway never replaces what search reads.
fn adopt_index_build(
    index_store: &IndexStore,
    index: &Mutex<Option<Arc<IndexData>>>,
    tree: &Arc<RwLock<Tree>>,
    meta: &IndexMeta,
    cancel: &AtomicBool,
) -> dustbunny_core::Result<IndexBuildAdoption> {
    if cancel.load(Ordering::Relaxed) {
        return Ok(IndexBuildAdoption::Canceled);
    }
    {
        let guard = tree
            .read()
            .map_err(|_| dustbunny_core::Error::internal("index tree lock poisoned"))?;
        index_store.save(meta, &guard)?;
    }
    if let Ok(mut slot) = index.lock() {
        *slot = Some(Arc::new(IndexData {
            tree: Arc::clone(tree),
        }));
    }
    Ok(IndexBuildAdoption::Adopted)
}

/// The status of a rebuild that stopped before it replaced anything: the
/// previous index's figures stay, and the state says why it did not change.
fn canceled_index_status(previous: &IndexStatus) -> IndexStatus {
    IndexStatus {
        state: "canceled".to_owned(),
        enabled: true,
        built_at: previous.built_at.clone(),
        updated_at: previous.updated_at.clone(),
        live_state: "off".to_owned(),
        roots: previous.roots.clone(),
        totals: previous.totals.clone(),
        progress: None,
        error: None,
    }
}

#[tauri::command]
pub async fn index_build(app: AppHandle, request: IndexBuildRequest) -> ApiResult<IndexStatus> {
    off_thread("index build", move || {
        let state = app.state::<AppState>();
        if state.index_status().state == "building"
            || state
                .index_busy
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return Err(ApiError::from("the index is already building".to_owned()));
        }
        let release_busy = |state: &AppState| {
            state.index_busy.store(false, Ordering::Release);
        };
        let _claim = match state.index_build_lock.try_lock() {
            Ok(claim) => claim,
            Err(_) => {
                release_busy(&state);
                return Err(ApiError::from("the index is already building".to_owned()));
            }
        };
        let mut settings = state.settings();
        let roots: Vec<PathBuf> = request
            .roots
            .unwrap_or_else(|| settings.index_roots.clone())
            .into_iter()
            .map(PathBuf::from)
            .filter(|path| !path.as_os_str().is_empty())
            .collect();
        let roots = if roots.is_empty() {
            dustbunny_core::volumes::home_dir()
                .map(|home| vec![home])
                .unwrap_or_default()
        } else {
            roots
        };
        if roots.is_empty() {
            release_busy(&state);
            return Err(ApiError::from(
                "choose at least one location for the index".to_owned(),
            ));
        }
        settings.index_enabled = true;
        settings.index_roots = roots
            .iter()
            .map(|root| root.display().to_string())
            .collect();
        let options = settings.to_index_scan_options();
        let prepared = match prepare_scan(ScanRequest { roots, options }) {
            Ok(prepared) => Arc::new(prepared),
            Err(err) => {
                release_busy(&state);
                return Err(ApiError::from(err));
            }
        };
        if let Err(err) = state.update_settings(|current| {
            current.index_enabled = true;
            current.index_roots = settings.index_roots.clone();
        }) {
            release_busy(&state);
            return Err(ApiError::from(err));
        }
        crate::index_live::stop(&state, false);
        let previous_status = state.index_status();
        let root_coverages = prepared.scope.roots.clone();
        let initial = IndexStatus {
            state: "building".to_owned(),
            enabled: true,
            built_at: None,
            updated_at: None,
            live_state: "off".to_owned(),
            roots: root_coverages.clone(),
            totals: None,
            progress: Some(prepared.progress_snapshot()),
            error: None,
        };
        state.set_index_status(initial.clone());
        if let Ok(mut slot) = state.index_cancel.lock() {
            *slot = Some(Arc::clone(&prepared.cancel));
        }
        let store = state.store.clone();
        let app_handle = app.clone();
        let prepared_for_thread = Arc::clone(&prepared);
        let cancel = Arc::clone(&prepared.cancel);
        let progress_roots = root_coverages;
        let spawned = std::thread::Builder::new()
            .name("dustbunny-index-build".to_owned())
            .spawn(move || {
                let progress_app = app_handle.clone();
                let outcome = run_scan(&prepared_for_thread, move |progress| {
                    let _ = progress_app.emit(
                        "index-status",
                        json!({
                            "state": "building",
                            "enabled": true,
                            "built_at": null,
                            "updated_at": null,
                            "live_state": "off",
                            "roots": progress_roots,
                            "totals": null,
                            "progress": progress,
                            "error": null,
                        }),
                    );
                });
                let state = app_handle.state::<AppState>();
                match outcome {
                    Ok(outcome) => {
                        let tree_arc = Arc::clone(&prepared_for_thread.tree);
                        let totals = match tree_arc.read() {
                            Ok(tree) => SnapshotTotals {
                                logical: tree.total_logical,
                                allocated: tree.total_allocated,
                                files: tree.total_files,
                                dirs: tree.total_dirs,
                            },
                            Err(_) => {
                                let mut status = state.index_status();
                                status.state = "error".to_owned();
                                status.error = Some("index tree lock poisoned".to_owned());
                                status.progress = None;
                                status.live_state = "off".to_owned();
                                state.set_index_status(status.clone());
                                if let Ok(mut slot) = state.index_cancel.lock() {
                                    *slot = None;
                                }
                                state.index_busy.store(false, Ordering::Release);
                                let _ = app_handle.emit("index-status", status);
                                return;
                            }
                        };
                        let meta = meta_from_outcome(
                            &outcome,
                            prepared_for_thread.scope.roots.clone(),
                            prepared_for_thread.options.clone(),
                            totals.clone(),
                        );
                        let index_store = match IndexStore::open(&store.paths.root) {
                            Ok(index_store) => index_store,
                            Err(err) => {
                                let mut status = state.index_status();
                                status.state = "error".to_owned();
                                status.error = Some(err.to_string());
                                status.progress = None;
                                status.live_state = "off".to_owned();
                                state.set_index_status(status.clone());
                                if let Ok(mut slot) = state.index_cancel.lock() {
                                    *slot = None;
                                }
                                state.index_busy.store(false, Ordering::Release);
                                let _ = app_handle.emit("index-status", status);
                                return;
                            }
                        };
                        let status = match adopt_index_build(
                            &index_store,
                            &state.index,
                            &tree_arc,
                            &meta,
                            &cancel,
                        ) {
                            Ok(IndexBuildAdoption::Adopted) => {
                                state.index_dirty.store(false, Ordering::Release);
                                IndexStatus {
                                    state: "ready".to_owned(),
                                    enabled: true,
                                    built_at: Some(meta.built_at.clone()),
                                    updated_at: meta.updated_at.clone(),
                                    live_state: "off".to_owned(),
                                    roots: meta.roots.clone(),
                                    totals: Some(meta.totals.clone()),
                                    progress: None,
                                    error: None,
                                }
                            }
                            Ok(IndexBuildAdoption::Canceled) => {
                                canceled_index_status(&previous_status)
                            }
                            Err(err) => {
                                let mut status = state.index_status();
                                status.state = "error".to_owned();
                                status.error = Some(err.to_string());
                                status.progress = None;
                                status.live_state = "off".to_owned();
                                status
                            }
                        };
                        let auto_sync = state.settings().index_auto_sync;
                        let ready = status.state == "ready";
                        state.set_index_status(status.clone());
                        if let Ok(mut slot) = state.index_cancel.lock() {
                            *slot = None;
                        }
                        state.index_busy.store(false, Ordering::Release);
                        let _ = app_handle.emit("index-status", status);
                        if ready && auto_sync {
                            crate::index_live::start(app_handle);
                        }
                    }
                    Err(err) => {
                        let mut status = state.index_status();
                        status.state = "error".to_owned();
                        status.error = Some(err.to_string());
                        status.progress = None;
                        status.live_state = "off".to_owned();
                        state.set_index_status(status.clone());
                        if let Ok(mut slot) = state.index_cancel.lock() {
                            *slot = None;
                        }
                        state.index_busy.store(false, Ordering::Release);
                        let _ = app_handle.emit("index-status", status);
                    }
                }
            });
        if let Err(err) = spawned {
            let message = format!("cannot start index build: {err}");
            let mut status = state.index_status();
            status.state = "error".to_owned();
            status.error = Some(message.clone());
            status.progress = None;
            status.live_state = "off".to_owned();
            state.set_index_status(status);
            if let Ok(mut slot) = state.index_cancel.lock() {
                *slot = None;
            }
            release_busy(&state);
            return Err(ApiError::from(message));
        }
        Ok(initial)
    })
    .await
}

#[tauri::command]
pub fn index_cancel(state: State<'_, AppState>) -> ApiResult<bool> {
    let cancel = state.index_cancel.lock().ok().and_then(|slot| slot.clone());
    if let Some(cancel) = cancel {
        cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        Ok(true)
    } else {
        Ok(false)
    }
}

#[tauri::command]
pub async fn index_clear(app: AppHandle) -> ApiResult<IndexStatus> {
    off_thread("index clear", move || {
        let state = app.state::<AppState>();
        if state.index_status().state == "building" || state.index_busy.load(Ordering::Acquire) {
            return Err(ApiError::from("cancel the index build first".to_owned()));
        }
        crate::index_live::stop(&state, false);
        IndexStore::open(&state.store.paths.root)?.clear()?;
        if let Ok(mut slot) = state.index.lock() {
            *slot = None;
        }
        state.index_dirty.store(false, Ordering::Release);
        let status = IndexStatus::empty(state.settings().index_enabled);
        state.set_index_status(status.clone());
        let _ = app.emit("index-status", status.clone());
        Ok(status)
    })
    .await
}

#[tauri::command]
pub async fn index_search(
    app: AppHandle,
    query: String,
    limit: Option<usize>,
) -> ApiResult<dustbunny_core::search::SearchResponse> {
    off_thread("index search", move || {
        let state = app.state::<AppState>();
        let limit = limit.unwrap_or(100).clamp(1, 500);
        let generation = state.index_search_generation.fetch_add(1, Ordering::AcqRel) + 1;
        let data = crate::index_live::ensure_loaded(&state)?;
        let tree = data
            .tree
            .read()
            .map_err(|_| ApiError::from("index tree lock poisoned".to_owned()))?;
        dustbunny_core::search::search_tree_until(&tree, &query, limit, false, &|| {
            state.index_search_generation.load(Ordering::Acquire) != generation
        })
        .ok_or_else(superseded)
    })
    .await
}

#[tauri::command]
pub async fn volumes_list() -> Vec<VolumeInfo> {
    tauri::async_runtime::spawn_blocking(dustbunny_core::volumes::list_volumes_with_disks)
        .await
        .unwrap_or_else(|err| {
            tracing::warn!(?err, "cannot list volumes");
            Vec::new()
        })
}

#[tauri::command]
pub async fn space_forecasts(
    app: AppHandle,
) -> ApiResult<Vec<dustbunny_core::forecast::SpaceForecast>> {
    off_thread("space forecast", move || {
        let volumes = dustbunny_core::volumes::list_volume_capacity();
        let now = crate::alerts::now_unix();
        Ok(app.state::<AppState>().space_forecasts(&volumes, now, true))
    })
    .await
}

#[tauri::command]
pub async fn disks_health(
    state: State<'_, AppState>,
) -> ApiResult<Vec<dustbunny_core::disk_health::DiskHealth>> {
    if !state.settings().disk_health_enabled {
        return Ok(Vec::new());
    }
    Ok(
        tauri::async_runtime::spawn_blocking(dustbunny_core::disk_health::probe_disks_health)
            .await
            .unwrap_or_else(|err| {
                tracing::warn!(?err, "cannot probe disk health");
                Vec::new()
            }),
    )
}

#[tauri::command]
pub async fn snapshots_list(mount: String) -> ApiResult<VolumeSpaceDetails> {
    off_thread("snapshots list", move || {
        Ok(storage_hidden::volume_space_details(&mount))
    })
    .await
}

#[tauri::command]
pub async fn snapshot_delete(mount: String, snapshot_id: String) -> ApiResult<VolumeSpaceDetails> {
    off_thread("snapshot delete", move || {
        storage_hidden::delete_local_snapshot(&mount, &snapshot_id)?;
        Ok(storage_hidden::volume_space_details(&mount))
    })
    .await
}

#[tauri::command]
pub async fn snapshots_thin(mount: String, target_bytes: u64) -> ApiResult<VolumeSpaceDetails> {
    off_thread("snapshot thin", move || {
        storage_hidden::thin_local_snapshots(&mount, target_bytes)?;
        Ok(storage_hidden::volume_space_details(&mount))
    })
    .await
}

#[tauri::command]
pub async fn pick_folder(app: AppHandle, title: Option<String>) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || {
        use tauri_plugin_dialog::DialogExt;
        app.dialog()
            .file()
            .set_title(title.unwrap_or_else(|| "Choose a folder or volume to scan".to_owned()))
            .blocking_pick_folder()
            .and_then(|path| path.into_path().ok())
            .map(|path| path.display().to_string())
    })
    .await
    .ok()
    .flatten()
}

#[tauri::command]
pub async fn pick_file(app: AppHandle, title: Option<String>) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || {
        use tauri_plugin_dialog::DialogExt;
        app.dialog()
            .file()
            .set_title(title.unwrap_or_else(|| "Choose a private key".to_owned()))
            .blocking_pick_file()
            .and_then(|path| path.into_path().ok())
            .map(|path| path.display().to_string())
    })
    .await
    .ok()
    .flatten()
}

#[tauri::command]
pub async fn pick_save_file(
    app: AppHandle,
    title: Option<String>,
    default_name: Option<String>,
    extension: Option<String>,
) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || {
        use tauri_plugin_dialog::DialogExt;
        let mut builder = app
            .dialog()
            .file()
            .set_title(title.unwrap_or_else(|| "Export report".to_owned()));
        if let Some(name) = default_name {
            builder = builder.set_file_name(name);
        }
        if let Some(ext) = extension {
            builder = builder.add_filter(ext.to_uppercase(), &[ext.as_str()]);
        }
        builder
            .blocking_save_file()
            .and_then(|path| path.into_path().ok())
            .map(|path| path.display().to_string())
    })
    .await
    .ok()
    .flatten()
}

#[tauri::command]
pub async fn url_open(url: String) -> ApiResult<()> {
    off_thread("open url", move || {
        if !url.starts_with("https://") {
            return Err(ApiError {
                code: "invalid_url".to_owned(),
                message: "only https links can be opened".to_owned(),
            });
        }
        open::open_url(&url).map_err(ApiError::from)
    })
    .await
}

#[tauri::command]
pub async fn remote_ssh_test(
    app: AppHandle,
    request: SshConnectRequest,
) -> ApiResult<SshProbeResponse> {
    off_thread("ssh test", move || {
        let state = app.state::<AppState>();
        request.checked()?;
        let probe = ssh::probe(&request.probe_request());
        Ok(match probe {
            SshProbe::Ok {
                home_dir,
                resolved_root,
                banner,
            } => SshProbeResponse::Ok {
                home_dir,
                resolved_root,
                banner,
            },
            SshProbe::HostKeyUnknown {
                host,
                port,
                algorithm,
                fingerprint,
                public_key,
            } => {
                let token = uuid::Uuid::now_v7().to_string();
                if let Ok(mut challenges) = state.ssh_challenges.lock() {
                    challenges.retain(|_, challenge| {
                        challenge.created.elapsed() < Duration::from_secs(300)
                    });
                    challenges.insert(
                        token.clone(),
                        SshChallenge {
                            host: host.clone(),
                            port,
                            public_key: public_key.clone(),
                            created: Instant::now(),
                        },
                    );
                }
                SshProbeResponse::HostKeyUnknown {
                    token,
                    host,
                    port,
                    algorithm,
                    fingerprint,
                    public_key,
                }
            }
            SshProbe::HostKeyMismatch {
                host,
                port,
                presented,
                presented_fingerprint,
                expected,
            } => SshProbeResponse::HostKeyMismatch {
                host,
                port,
                presented,
                presented_fingerprint,
                expected,
            },
            SshProbe::PassphraseRequired => SshProbeResponse::PassphraseRequired,
            SshProbe::AuthFailed { message } => SshProbeResponse::AuthFailed { message },
            SshProbe::Unreachable { message } => SshProbeResponse::Unreachable { message },
            SshProbe::NoSftp { message } => SshProbeResponse::NoSftp { message },
        })
    })
    .await
}

#[tauri::command]
pub async fn remote_ssh_trust(app: AppHandle, token: String) -> ApiResult<()> {
    off_thread("ssh trust", move || {
        let state = app.state::<AppState>();
        let challenge = state
            .ssh_challenges
            .lock()
            .ok()
            .and_then(|mut challenges| challenges.remove(&token));
        let Some(challenge) = challenge else {
            return Err(ApiError {
                code: "ssh_host_key".to_owned(),
                message: "the host-key request expired; test the connection again".to_owned(),
            });
        };
        if challenge.created.elapsed() >= Duration::from_secs(300) {
            return Err(ApiError {
                code: "ssh_host_key".to_owned(),
                message: "the host-key request expired; test the connection again".to_owned(),
            });
        }
        ssh::trust_host(&challenge.host, challenge.port, &challenge.public_key)?;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn remote_ssh_dirs(request: SshDirsRequest) -> ApiResult<SshDirsResponse> {
    off_thread("ssh dirs", move || {
        request.connection.checked()?;
        let probe = request.connection.probe_request();
        let requested = request.directory.trim().to_owned();
        let dirs = ssh::list_dirs(&probe, &requested)?;
        Ok(SshDirsResponse {
            path: if requested.is_empty() {
                "~".to_owned()
            } else {
                requested
            },
            dirs,
        })
    })
    .await
}

#[tauri::command]
pub async fn remote_cloud_status() -> ApiResult<rclone::CloudStatus> {
    tauri::async_runtime::spawn_blocking(rclone::status)
        .await
        .map_err(|err| ApiError::from(format!("cloud status task failed: {err}")))
}

#[tauri::command]
pub async fn remote_cloud_browse(remote: String, path: String) -> ApiResult<Vec<rclone::CloudDir>> {
    tauri::async_runtime::spawn_blocking(move || {
        dustbunny_core::source::validate_cloud_remote(&remote)?;
        dustbunny_core::source::validate_cloud_path(&path)?;
        let bin = rclone::detect().ok_or_else(|| {
            ApiError::from("rclone is not installed or is not on PATH".to_owned())
        })?;
        rclone::browse(&bin, &remote, &path).map_err(ApiError::from)
    })
    .await
    .map_err(|err| ApiError::from(format!("cloud browse task failed: {err}")))?
}

#[derive(Clone, Debug, Serialize)]
pub struct CloudConnectStart {
    pub started: bool,
    pub remote: String,
}

#[tauri::command]
pub async fn remote_cloud_connect(
    app: AppHandle,
    provider: String,
) -> ApiResult<CloudConnectStart> {
    let (remote, args) = match provider.as_str() {
        "google_drive" => (
            "dustbunny-gdrive",
            rclone::connect_args("dustbunny-gdrive", "google_drive"),
        ),
        "onedrive" => (
            "dustbunny-onedrive",
            rclone::connect_args("dustbunny-onedrive", "onedrive"),
        ),
        "dropbox" => (
            "dustbunny-dropbox",
            rclone::connect_args("dustbunny-dropbox", "dropbox"),
        ),
        _ => ("", None),
    };
    let (Some(args), true) = (args, !remote.is_empty()) else {
        return Err(ApiError {
            code: "cloud_provider".to_owned(),
            message: "configure this provider with rclone config, then choose Check again"
                .to_owned(),
        });
    };
    let remote = remote.to_owned();
    off_thread("cloud connect", move || {
        let state = app.state::<AppState>();
        {
            let slot = state
                .cloud_connect
                .lock()
                .map_err(|_| ApiError::from("cloud connection lock poisoned".to_owned()))?;
            if slot.is_some() {
                return Err(ApiError {
                    code: "busy".to_owned(),
                    message: "a cloud connection is already waiting for the browser".to_owned(),
                });
            }
        }
        let bin = rclone::detect().ok_or_else(|| {
            ApiError::from("rclone is not installed or is not on PATH".to_owned())
        })?;
        if rclone::remote_exists(&bin, &remote)? {
            return Ok(CloudConnectStart {
                started: false,
                remote,
            });
        }
        let job = Arc::new(CloudConnectJob {
            cancel: Arc::new(AtomicBool::new(false)),
        });
        {
            let mut slot = state
                .cloud_connect
                .lock()
                .map_err(|_| ApiError::from("cloud connection lock poisoned".to_owned()))?;
            if slot.is_some() {
                return Err(ApiError {
                    code: "busy".to_owned(),
                    message: "a cloud connection is already waiting for the browser".to_owned(),
                });
            }
            *slot = Some(Arc::clone(&job));
        }

        let remote_for_thread = remote.clone();
        let provider_for_thread = provider.clone();
        let app_for_thread = app.clone();
        let job_for_thread = Arc::clone(&job);
        if let Err(err) = std::thread::Builder::new()
            .name("dustbunny-cloud-connect".to_owned())
            .spawn(move || {
                run_cloud_connect(
                    app_for_thread,
                    job_for_thread,
                    bin,
                    remote_for_thread,
                    provider_for_thread,
                    args,
                );
            })
        {
            clear_cloud_job(&app, &job);
            return Err(ApiError::from(format!(
                "cannot start the rclone connection: {err}"
            )));
        }
        Ok(CloudConnectStart {
            started: true,
            remote,
        })
    })
    .await
}

#[tauri::command]
pub fn remote_cloud_connect_cancel(state: State<'_, AppState>) -> ApiResult<bool> {
    let job = state
        .cloud_connect
        .lock()
        .ok()
        .and_then(|slot| slot.clone());
    if let Some(job) = job {
        job.cancel.store(true, Ordering::Relaxed);
        Ok(true)
    } else {
        Ok(false)
    }
}

fn run_cloud_connect(
    app: AppHandle,
    job: Arc<CloudConnectJob>,
    bin: PathBuf,
    remote: String,
    provider: String,
    args: Vec<String>,
) {
    let emit = |state: &str, url: Option<String>, message: Option<String>| {
        let _ = app.emit(
            "cloud-connect",
            json!({
                "provider": provider,
                "state": state,
                "remote": remote,
                "url": url,
                "message": message,
            }),
        );
    };
    emit("starting", None, None);
    let mut command = rclone::command(&bin);
    command
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = command.spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(err) => {
            emit("failed", None, Some(format!("cannot start rclone: {err}")));
            clear_cloud_job(&app, &job);
            return;
        }
    };
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let stderr_lines: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let mut readers = Vec::new();
    if let Some(stdout) = stdout {
        let app = app.clone();
        let remote = remote.clone();
        let provider = provider.clone();
        readers.push(std::thread::spawn(move || {
            for line in BufReader::new(stdout)
                .lines()
                .map_while(std::result::Result::ok)
            {
                if let Some(url) = authorization_url(&line) {
                    let _ = app.emit(
                        "cloud-connect",
                        json!({
                            "provider": provider,
                            "state": "authorizing",
                            "remote": remote,
                            "url": url,
                            "message": null,
                        }),
                    );
                }
            }
        }));
    }
    if let Some(stderr) = stderr {
        let lines = Arc::clone(&stderr_lines);
        let app = app.clone();
        let remote = remote.clone();
        let provider = provider.clone();
        readers.push(std::thread::spawn(move || {
            for line in BufReader::new(stderr)
                .lines()
                .map_while(std::result::Result::ok)
            {
                if let Some(url) = authorization_url(&line) {
                    let _ = app.emit(
                        "cloud-connect",
                        json!({
                            "provider": provider,
                            "state": "authorizing",
                            "remote": remote,
                            "url": url,
                            "message": null,
                        }),
                    );
                }
                if let Ok(mut slot) = lines.lock() {
                    if slot.len() >= 20 {
                        slot.remove(0);
                    }
                    slot.push(redact(&line));
                }
            }
        }));
    }

    let started = Instant::now();
    let mut canceled = false;
    let mut timed_out = false;
    let status = loop {
        if job.cancel.load(Ordering::Relaxed) {
            canceled = true;
            let _ = child.kill();
            break child.wait();
        }
        if started.elapsed() > Duration::from_secs(300) {
            timed_out = true;
            let _ = child.kill();
            break child.wait();
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => std::thread::sleep(Duration::from_millis(200)),
            Err(err) => break Err(err),
        }
    };
    for reader in readers {
        let _ = reader.join();
    }
    clear_cloud_job(&app, &job);
    if canceled {
        emit(
            "canceled",
            None,
            Some("the browser authorization was canceled".into()),
        );
        return;
    }
    if timed_out {
        emit(
            "failed",
            None,
            Some("the browser authorization timed out".into()),
        );
        return;
    }
    match status {
        Ok(status) if status.success() => emit("finished", None, None),
        Ok(status) => {
            let message = if let Ok(lines) = stderr_lines.lock() {
                lines
                    .iter()
                    .rev()
                    .take(2)
                    .cloned()
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect::<Vec<_>>()
                    .join(" ")
            } else {
                String::new()
            };
            emit(
                "failed",
                None,
                Some(if message.is_empty() {
                    format!("rclone exited with {}", status.code().unwrap_or(-1))
                } else {
                    message
                }),
            );
        }
        Err(err) => emit(
            "failed",
            None,
            Some(format!("cannot wait for rclone: {err}")),
        ),
    }
    let _ = provider;
}

fn clear_cloud_job(app: &AppHandle, job: &Arc<CloudConnectJob>) {
    let state = app.state::<AppState>();
    if let Ok(mut slot) = state.cloud_connect.lock()
        && slot
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, job))
    {
        *slot = None;
    }
}

fn authorization_url(line: &str) -> Option<String> {
    let start = line.find("https://")?;
    let url = line[start..]
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .trim_end_matches(['.', ',', ')', ']']);
    if url.len() > 16 {
        Some(url.to_owned())
    } else {
        None
    }
}

fn redact(line: &str) -> String {
    let lower = line.to_lowercase();
    if ["token", "pass", "secret", "private", "key_file"]
        .iter()
        .any(|needle| lower.contains(needle))
    {
        "[redacted]".to_owned()
    } else {
        line.trim().to_owned()
    }
}

#[tauri::command]
pub async fn scan_start(app: AppHandle, request: StartScanRequest) -> ApiResult<ScanSummary> {
    off_thread("scan start", move || {
        let state = app.state::<AppState>();
        start_scan(&app, &state, request)
    })
    .await
}

fn start_scan(
    app: &AppHandle,
    state: &AppState,
    request: StartScanRequest,
) -> ApiResult<ScanSummary> {
    let settings = state.settings();
    let mut options = settings.to_scan_options();
    if let Some(include_hidden) = request.include_hidden {
        options.include_hidden = include_hidden;
    }
    if let Some(cross_filesystems) = request.cross_filesystems {
        options.cross_filesystems = cross_filesystems;
    }
    if let Some(exclude_patterns) = request.exclude_patterns {
        options.exclude_patterns.extend(exclude_patterns);
    }
    if let Some(live_updates) = request.live_updates {
        options.live_updates = live_updates;
    }
    if let Some(privileged) = request.privileged {
        options.privileged = privileged;
    }
    if options.privileged && request.source.is_some() {
        return Err(ApiError::from(
            "privileged scan is only supported for local volumes and folders".to_owned(),
        ));
    }
    let prepared = match request.source {
        Some(StartSource::Ssh(connection)) => {
            let (auth, key_path, secret) = connection.checked()?;
            let (resolved_root, session) =
                ssh::connect_for_scan(&connection.probe_request()).map_err(ssh_probe_error)?;
            let origin = ScanOrigin::Ssh {
                host: connection.host.clone(),
                port: connection.port,
                user: connection.user.clone(),
                root: resolved_root.clone(),
                auth,
                key_path: key_path.clone(),
            };
            let secret = secret.map(|value| {
                if auth == SshAuthKind::Password {
                    SshSecret::Password(value)
                } else {
                    SshSecret::KeyPassphrase(value)
                }
            });
            let target = SshConnect::new(
                connection.host,
                connection.port,
                connection.user,
                resolved_root,
                auth,
                key_path,
                secret,
            );
            target.set_preconnected(session);
            Arc::new(prepare_remote_scan(
                origin,
                RemoteSpec::Ssh(target),
                options,
            )?)
        }
        Some(StartSource::Cloud(connection)) => {
            dustbunny_core::source::validate_cloud_remote(&connection.remote)?;
            dustbunny_core::source::validate_cloud_path(&connection.path)?;
            let bin = rclone::detect().ok_or_else(|| {
                ApiError::from("rclone is not installed or is not on PATH".to_owned())
            })?;
            if !rclone::remote_exists(&bin, &connection.remote)? {
                return Err(ApiError::from(format!(
                    "the rclone remote {} is not configured",
                    connection.remote
                )));
            }
            let provider = connection.provider.clone().or_else(|| {
                rclone::list_remotes(&bin).ok().and_then(|remotes| {
                    remotes
                        .into_iter()
                        .find(|remote| remote.name == connection.remote)
                        .map(|remote| remote.provider)
                })
            });
            let origin = ScanOrigin::Cloud {
                remote: connection.remote.clone(),
                path: connection.path.clone(),
                provider: provider.clone(),
            };
            Arc::new(prepare_remote_scan(
                origin,
                RemoteSpec::Cloud(CloudTarget::new(
                    connection.remote,
                    connection.path,
                    provider,
                )),
                options,
            )?)
        }
        None => {
            let roots: Vec<PathBuf> = request.roots.into_iter().map(PathBuf::from).collect();
            Arc::new(prepare_scan(ScanRequest::new(roots).with_options(options))?)
        }
    };
    if let Some(running) = running_scan_like(state, &prepared, request.save) {
        return Ok(summary_from_view(&running, false));
    }
    state.stop_all_live();
    let view = Arc::new(ScanView::active(Arc::clone(&prepared)));
    view.set_save(request.save);
    state.remember(Arc::clone(&view));
    let scan_id = view.id.clone();
    let store = state.store.clone();
    let app_handle = app.clone();
    let view_for_thread = Arc::clone(&view);
    let spawned = std::thread::Builder::new()
        .name(format!("dustbunny-scan-{scan_id}"))
        .spawn(move || {
            let progress_view = Arc::clone(&view_for_thread);
            let progress_app = app_handle.clone();
            let on_progress = move |progress: &ScanProgress| {
                progress_view.set_progress(progress.clone());
                let _ = progress_app.emit(
                    "scan-progress",
                    json!({
                        "scan_id": progress_view.id,
                        "progress": progress,
                    }),
                );
            };
            let outcome = if prepared.options.privileged {
                run_privileged_scan(&prepared, on_progress, |targets| {
                    scan_elevated(&prepared, targets)
                })
            } else {
                run_scan(&prepared, on_progress)
            };
            match outcome.and_then(|outcome| require_readable(&prepared, outcome)) {
                Ok(outcome) => {
                    view_for_thread.set_progress(outcome.progress.clone());
                    view_for_thread.set_status(outcome.status);
                    if let Ok(mut slot) = view_for_thread.coverage.lock() {
                        *slot = Some(outcome.coverage.clone());
                    }
                    view_for_thread.bump_revision();
                    let _ = app_handle.emit(
                        "scan-saving",
                        json!({
                            "scan_id": scan_id,
                            "status": outcome.status,
                            "progress": outcome.progress,
                        }),
                    );
                    let saved = if request.save {
                        let finished = dustbunny_core::now_rfc3339();
                        match store.save_record(&prepared, &outcome, &finished) {
                            Ok(meta) => {
                                view_for_thread.set_meta(meta);
                                true
                            }
                            Err(err) => {
                                view_for_thread.set_failure(err.kind().code(), err.to_string());
                                false
                            }
                        }
                    } else {
                        false
                    };
                    if view_for_thread.live().enabled {
                        let state = app_handle.state::<AppState>();
                        state.stop_other_live_watchers(&scan_id);
                        let live_config = crate::live::config_from_prepared(&prepared);
                        if let Err(err) = crate::live::start(
                            app_handle.clone(),
                            Arc::clone(&view_for_thread),
                            store.clone(),
                            live_config,
                        ) {
                            tracing::warn!(?err, "could not start live monitoring");
                        }
                    }
                    let summary = summary_from_view(&view_for_thread, saved);
                    let _ = app_handle.emit(
                        "scan-finished",
                        json!({
                            "scan_id": scan_id,
                            "saved": saved,
                            "summary": summary,
                        }),
                    );
                }
                Err(err) => {
                    let (status, failure) = scan_error_outcome(&err);
                    view_for_thread.set_status(status);
                    if let Some((code, message)) = failure {
                        view_for_thread.set_failure(code, message);
                    }
                    view_for_thread.bump_revision();
                    let summary = summary_from_view(&view_for_thread, false);
                    let _ = app_handle.emit(
                        "scan-finished",
                        json!({
                            "scan_id": scan_id,
                            "saved": false,
                            "summary": summary,
                        }),
                    );
                }
            }
        });
    if let Err(err) = spawned {
        let message = format!("cannot start scanner thread: {err}");
        view.set_status(ScanStatus::Failed);
        view.set_failure(ErrorKind::Internal.code(), message.clone());
        state.remove(&view.id);
        return Err(ApiError::from(message));
    }
    Ok(summary_from_view(&view, false))
}

/// A scan still running over the same source, roots and listing options, so a
/// second request for it joins that run instead of walking the disk again.
fn running_scan_like(
    state: &AppState,
    prepared: &dustbunny_core::scan::PreparedScan,
    save: bool,
) -> Option<Arc<ScanView>> {
    let scans = state.scans.lock().ok()?;
    scans
        .values()
        .find(|view| same_scan(view, prepared, save))
        .cloned()
}

/// Whether a running view walks the same source with the same listing options
/// and the same recording intent.
fn same_scan(view: &ScanView, prepared: &dustbunny_core::scan::PreparedScan, save: bool) -> bool {
    if view.status() != ScanStatus::Scanning || view.saves_record() != save {
        return false;
    }
    let Some(running) = view.prepared.lock().ok().and_then(|slot| slot.clone()) else {
        return false;
    };
    running.origin == prepared.origin
        && running.options.include_hidden == prepared.options.include_hidden
        && running.options.cross_filesystems == prepared.options.cross_filesystems
        && running.options.privileged == prepared.options.privileged
        && running.options.live_updates == prepared.options.live_updates
        && running.options.exclude_patterns == prepared.options.exclude_patterns
        && running
            .roots
            .iter()
            .map(|root| root.path.as_path())
            .eq(prepared.roots.iter().map(|root| root.path.as_path()))
}

fn ssh_probe_error(probe: SshProbe) -> ApiError {
    match probe {
        SshProbe::Ok { .. } => ApiError {
            code: "ssh".to_owned(),
            message: "the SSH probe succeeded unexpectedly".to_owned(),
        },
        SshProbe::HostKeyUnknown { fingerprint, .. } => ApiError {
            code: "ssh_host_key".to_owned(),
            message: format!(
                "the server host key is not trusted ({fingerprint}); test the connection and trust it first"
            ),
        },
        SshProbe::HostKeyMismatch {
            presented_fingerprint,
            ..
        } => ApiError {
            code: "ssh_host_key_mismatch".to_owned(),
            message: format!(
                "the server host key changed ({presented_fingerprint}); refusing to connect"
            ),
        },
        SshProbe::PassphraseRequired => ApiError {
            code: "ssh_passphrase_required".to_owned(),
            message: "the private key needs a passphrase".to_owned(),
        },
        SshProbe::AuthFailed { message } => ApiError {
            code: "ssh_auth".to_owned(),
            message,
        },
        SshProbe::Unreachable { message } => ApiError {
            code: "ssh_unreachable".to_owned(),
            message,
        },
        SshProbe::NoSftp { message } => ApiError {
            code: "ssh_no_sftp".to_owned(),
            message,
        },
    }
}

#[tauri::command]
pub async fn scan_cancel(app: AppHandle, scan_id: String) -> ApiResult<bool> {
    off_thread("scan cancel", move || {
        let state = app.state::<AppState>();
        let Some(view) = state.get_loaded(&scan_id) else {
            return Ok(false);
        };
        Ok(view.cancel())
    })
    .await
}

/// Drop a completed session-only scan from memory. Saved records and running
/// scans are left alone.
#[tauri::command]
pub async fn scan_release(app: AppHandle, scan_id: String) -> ApiResult<bool> {
    off_thread("scan release", move || {
        let state = app.state::<AppState>();
        let Some(view) = state.get_loaded(&scan_id) else {
            return Ok(false);
        };
        if view.status() == ScanStatus::Scanning {
            return Err(ApiError::from(
                "cannot release a scan while it is running".to_owned(),
            ));
        }
        let saved = view.meta.lock().map(|slot| slot.is_some()).unwrap_or(true);
        if saved {
            return Ok(false);
        }
        view.stop_live();
        let removed = state.remove(&scan_id).is_some();
        if removed {
            state.invalidate_duplicates(&scan_id);
        }
        Ok(removed)
    })
    .await
}

/// What a live toggle on a loaded scan does right away. A scan still walking
/// its roots mouths a tree that is being written, so its watcher waits for the
/// scan to finish instead of starting now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LiveToggle {
    Start,
    Pending,
    Stop,
}

fn live_toggle_action(scanning: bool, enabled: bool) -> LiveToggle {
    match (enabled, scanning) {
        (true, true) => LiveToggle::Pending,
        (true, false) => LiveToggle::Start,
        (false, _) => LiveToggle::Stop,
    }
}

#[tauri::command]
pub async fn scan_set_live(
    app: AppHandle,
    scan_id: String,
    enabled: bool,
) -> ApiResult<ScanSummary> {
    off_thread("scan live", move || {
        let state = app.state::<AppState>();
        let view = state.get_or_load(&scan_id)?;
        if view.is_remote() {
            return Err(ApiError {
                code: "remote_read_only".to_owned(),
                message: "live updates are not available for remote scans".to_owned(),
            });
        }
        match live_toggle_action(view.status() == ScanStatus::Scanning, enabled) {
            LiveToggle::Pending => {
                let mut live = view.live();
                live.enabled = true;
                live.state = "pending".to_owned();
                view.set_live(live);
            }
            LiveToggle::Start => {
                let prepared = view.prepared.lock().ok().and_then(|slot| slot.clone());
                if let Some(prepared) = prepared {
                    let config = crate::live::config_from_prepared(&prepared);
                    crate::live::start(
                        app.clone(),
                        Arc::clone(&view),
                        state.store.clone(),
                        config,
                    )?;
                } else {
                    crate::live::start_loaded(app.clone(), Arc::clone(&view), state.store.clone())?;
                }
            }
            LiveToggle::Stop => view.stop_live(),
        }
        Ok(summary_from_view(&view, true))
    })
    .await
}

#[tauri::command]
pub async fn scan_get(app: AppHandle, scan_id: String) -> ApiResult<ScanSummary> {
    off_thread("scan read", move || {
        let state = app.state::<AppState>();
        let view = state.get_or_load(&scan_id)?;
        Ok(summary_from_view(&view, true))
    })
    .await
}

/// The scans still walking their roots, so other pages can show them.
#[tauri::command]
pub async fn scans_running(app: AppHandle) -> ApiResult<Vec<ScanSummary>> {
    off_thread("running scans", move || {
        let state = app.state::<AppState>();
        let views: Vec<Arc<ScanView>> = state
            .scans
            .lock()
            .map(|scans| {
                scans
                    .values()
                    .filter(|view| view.status() == ScanStatus::Scanning)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        Ok(views
            .iter()
            .map(|view| summary_from_view(view, false))
            .collect())
    })
    .await
}

#[cfg(feature = "e2e-testing")]
static LAYOUT_CALLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn scan_get_layout(
    app: AppHandle,
    scan_id: String,
    focus: Option<NodeId>,
    depth: Option<u32>,
    max_children: Option<u32>,
    metric: Option<String>,
    ext_filter: Option<String>,
    group_by: Option<String>,
) -> ApiResult<LayoutResponse> {
    #[cfg(feature = "e2e-testing")]
    LAYOUT_CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    off_thread("scan layout", move || {
        let state = app.state::<AppState>();
        scan_layout(
            &state,
            scan_id,
            focus,
            depth,
            max_children,
            metric,
            ext_filter,
            group_by,
        )
    })
    .await
}

#[tauri::command]
pub async fn scan_get_extensions(
    app: AppHandle,
    scan_id: String,
    focus: Option<NodeId>,
    metric: Option<String>,
    limit: Option<usize>,
) -> ApiResult<ExtensionBreakdown> {
    off_thread("scan extensions", move || {
        let state = app.state::<AppState>();
        let view = state.get_or_load(&scan_id)?;
        let by_logical = metric.as_deref() == Some("logical");
        let limit = limit.unwrap_or(200);
        let rev = view.cache_revision();
        let tree = view
            .tree
            .read()
            .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
        let focus = tree.fit_to_root(focus);
        Ok(cached(
            &view.ext_summary_cache,
            rev,
            (focus, by_logical, limit),
            16,
            || summarize_extensions(&tree, focus, by_logical, limit),
        ))
    })
    .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn scan_get_extension_files(
    app: AppHandle,
    scan_id: String,
    focus: Option<NodeId>,
    ext: String,
    sort: Option<String>,
    metric: Option<String>,
    offset: Option<usize>,
    limit: Option<usize>,
    filter: Option<String>,
) -> ApiResult<ExtensionFilesPage> {
    off_thread("scan extension files", move || {
        let state = app.state::<AppState>();
        let view = state.get_or_load(&scan_id)?;
        let posix = view.is_remote();
        let tree = view
            .tree
            .read()
            .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
        let focus = tree.fit_to_root(focus);
        let by_logical = metric.as_deref() == Some("logical");
        let sort = sort.unwrap_or_else(|| "size".to_owned());
        let filter = filter
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        let ext_key = ext.trim().trim_start_matches('.').to_ascii_lowercase();
        let matched = cached(
            &view.ext_files_cache,
            view.cache_revision(),
            (focus, ext_key, sort.clone(), by_logical, filter.clone()),
            16,
            || {
                Arc::new(extension_file_ids(
                    &tree,
                    focus,
                    &ext,
                    &sort,
                    by_logical,
                    filter.as_deref(),
                    posix,
                ))
            },
        );
        Ok(extension_files_page(
            &tree,
            focus,
            &matched,
            offset.unwrap_or(0),
            limit.unwrap_or(100),
            posix,
        ))
    })
    .await
}

/// How many layouts this run built; the native probe uses it to prove the
/// chart is event-driven and not polled.
#[tauri::command]
pub fn dev_layout_calls() -> ApiResult<u64> {
    require_e2e()?;
    #[cfg(feature = "e2e-testing")]
    {
        Ok(LAYOUT_CALLS.load(std::sync::atomic::Ordering::Relaxed))
    }
    #[cfg(not(feature = "e2e-testing"))]
    {
        Ok(0)
    }
}

/// A long read gave up because a newer request of the same kind replaced it.
fn superseded() -> ApiError {
    ApiError {
        code: "superseded".to_owned(),
        message: "a newer request replaced this one".to_owned(),
    }
}

/// Look `key` up in a revision-keyed cache, computing and keeping it on a miss.
/// Without a revision the result is computed and not kept.
fn cached<K: Eq + std::hash::Hash, V: Clone>(
    slot: &Mutex<(u64, std::collections::HashMap<K, V>)>,
    revision: Option<u64>,
    key: K,
    capacity: usize,
    compute: impl FnOnce() -> V,
) -> V {
    let Some(revision) = revision else {
        return compute();
    };
    if let Ok(cache) = slot.lock()
        && cache.0 == revision
        && let Some(hit) = cache.1.get(&key)
    {
        return hit.clone();
    }
    let value = compute();
    if let Ok(mut cache) = slot.lock() {
        if cache.0 != revision || cache.1.len() >= capacity {
            cache.0 = revision;
            cache.1.clear();
        }
        cache.1.insert(key, value.clone());
    }
    value
}

/// A running scan rebuilds the chart every few hundred milliseconds. A few
/// hundred nodes keeps each response small while the shape grows; the finished
/// scan gets the full budget.
const SCANNING_LAYOUT_BUDGET: usize = 800;
const FULL_LAYOUT_BUDGET: usize = 5000;

#[allow(clippy::too_many_arguments)]
fn scan_layout(
    state: &AppState,
    scan_id: String,
    focus: Option<NodeId>,
    depth: Option<u32>,
    max_children: Option<u32>,
    metric: Option<String>,
    ext_filter: Option<String>,
    group_by: Option<String>,
) -> ApiResult<LayoutResponse> {
    let view = state.get_or_load(&scan_id)?;
    let tree = view
        .tree
        .read()
        .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
    let focus = tree.fit_to_root(focus);
    let posix = view.is_remote();
    let depth = depth.unwrap_or(4).clamp(1, 7);
    let max_children = max_children.unwrap_or(12).clamp(2, 60) as usize;
    let by_logical = metric.as_deref() == Some("logical");
    let metric_label = if by_logical { "logical" } else { "allocated" };
    let sort = if by_logical {
        ChildSort::SizeDesc
    } else {
        ChildSort::AllocatedDesc
    };
    let mut budget = if view.status() == ScanStatus::Scanning {
        SCANNING_LAYOUT_BUDGET
    } else {
        FULL_LAYOUT_BUDGET
    };
    let mut truncated = false;
    let focus_node = if let Some(ext) = ext_filter.as_deref() {
        let ext_key = ext.trim().trim_start_matches('.').to_ascii_lowercase();
        let ext_totals = cached(
            &view.ext_totals_cache,
            view.cache_revision(),
            (focus, ext_key),
            8,
            || Arc::new(compute_ext_subtree_totals(&tree, focus, ext)),
        );
        build_ext_layout_node(
            &tree,
            focus,
            depth,
            max_children,
            by_logical,
            &mut budget,
            &mut truncated,
            &ext_totals,
        )
    } else if group_by.as_deref() == Some("extension") {
        let top = if depth >= 2 { max_children } else { 0 };
        let groups = cached(
            &view.ext_groups_cache,
            view.cache_revision(),
            (focus, by_logical, top),
            8,
            || Arc::new(group_files_by_extension(&tree, focus, by_logical, top)),
        );
        build_extensions_overview_layout_node(
            &tree,
            focus,
            &groups,
            depth,
            max_children,
            &mut budget,
            &mut truncated,
        )
    } else {
        build_layout_node(
            &tree,
            focus,
            depth,
            max_children,
            sort,
            &mut budget,
            &mut truncated,
        )
    };
    let mut ancestors = Vec::new();
    let mut current = tree
        .nodes
        .get(focus as usize)
        .map(|node| node.parent)
        .unwrap_or(tree.root_id);
    while current != tree.root_id && (current as usize) < tree.nodes.len() {
        ancestors.push(node_summary(&tree, current, posix));
        let next = tree.nodes[current as usize].parent;
        if next == current {
            break;
        }
        current = next;
    }
    ancestors.reverse();
    Ok(LayoutResponse {
        scan_id: view.id.clone(),
        revision: view.revision(),
        status: view.status(),
        focus: focus_node,
        ancestors,
        totals: Totals::from(&*tree),
        truncated,
        metric: metric_label.to_owned(),
    })
}

#[tauri::command]
pub async fn scan_get_children(
    app: AppHandle,
    scan_id: String,
    node: NodeId,
    sort: Option<String>,
    offset: Option<usize>,
    limit: Option<usize>,
    filter: Option<String>,
) -> ApiResult<ChildrenPage> {
    off_thread("scan children", move || {
        let state = app.state::<AppState>();
        scan_children(&state, scan_id, node, sort, offset, limit, filter)
    })
    .await
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn scan_children_filtered(
    app: AppHandle,
    scan_id: String,
    node: NodeId,
    clauses: Vec<dustbunny_core::filter::FilterClause>,
    metric: dustbunny_core::filter::FilterMetric,
    sort: Option<String>,
    offset: Option<usize>,
    limit: Option<usize>,
) -> ApiResult<ChildrenPage> {
    off_thread("filtered children", move || {
        let state = app.state::<AppState>();
        let view = state.get_or_load(&scan_id)?;
        let tree = view
            .tree
            .read()
            .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
        let sort = match sort.as_deref() {
            Some("size") => ChildSort::SizeDesc,
            Some("name") => ChildSort::NameAsc,
            Some("mtime") => ChildSort::MtimeDesc,
            _ => ChildSort::AllocatedDesc,
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs() as i64)
            .unwrap_or(0);
        children_page_by_clauses(
            &tree,
            &view.id,
            node,
            sort,
            offset,
            limit,
            &clauses,
            metric,
            now,
            view.is_remote(),
        )
    })
    .await
}

fn scan_children(
    state: &AppState,
    scan_id: String,
    node: NodeId,
    sort: Option<String>,
    offset: Option<usize>,
    limit: Option<usize>,
    filter: Option<String>,
) -> ApiResult<ChildrenPage> {
    let view = state.get_or_load(&scan_id)?;
    let tree = view
        .tree
        .read()
        .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
    let sort = match sort.as_deref() {
        Some("size") => ChildSort::SizeDesc,
        Some("name") => ChildSort::NameAsc,
        Some("mtime") => ChildSort::MtimeDesc,
        _ => ChildSort::AllocatedDesc,
    };
    let filter = filter
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    let first_page =
        offset.unwrap_or(0) == 0 && tree.child_count(node) <= limit.unwrap_or(200).clamp(1, 500);
    let ordered = match view.cache_revision() {
        Some(revision) if !first_page && tree.is_dir(node) => Some(cached(
            &view.children_cache,
            Some(revision),
            (node, sort, filter.clone()),
            32,
            || Arc::new(ordered_children(&tree, node, sort, filter.as_deref())),
        )),
        _ => None,
    };
    children_page(
        &tree,
        &view.id,
        node,
        sort,
        offset,
        limit,
        filter.as_deref(),
        ordered.as_deref().map(Vec::as_slice),
        view.is_remote(),
    )
}

/// Every live child of `node` in `sort` order, narrowed to names containing
/// `filter` when one is given.
fn ordered_children(
    tree: &Tree,
    node: NodeId,
    sort: ChildSort,
    filter: Option<&str>,
) -> Vec<NodeId> {
    match filter {
        Some(filter) => {
            tree.filtered_children_page(node, sort, filter, usize::MAX)
                .0
        }
        None => tree.children_sorted(node, sort),
    }
}

#[allow(clippy::too_many_arguments)]
fn children_page(
    tree: &Tree,
    scan_id: &str,
    node: NodeId,
    sort: ChildSort,
    offset: Option<usize>,
    limit: Option<usize>,
    filter: Option<&str>,
    ordered: Option<&[NodeId]>,
    posix: bool,
) -> ApiResult<ChildrenPage> {
    if node as usize >= tree.nodes.len() || tree.nodes[node as usize].dead {
        return Err(ApiError::from("node no longer exists".to_owned()));
    }
    let filter = filter.map(str::trim).filter(|value| !value.is_empty());
    let offset = offset.unwrap_or(0);
    let limit = limit.unwrap_or(200).clamp(1, 500);
    // An unfiltered page needs the best `offset + limit` rows, not every row of
    // the folder ordered; a filter still has to look at all of them. A cached
    // ordering serves any page by slicing.
    let (ids, total) = match (ordered, filter) {
        (Some(ordered), _) => {
            let end = offset.saturating_add(limit).min(ordered.len());
            (ordered[..end].to_vec(), ordered.len())
        }
        (None, Some(filter)) => {
            let end = offset.saturating_add(limit);
            tree.filtered_children_page(node, sort, filter, end)
        }
        (None, None) => {
            let total = tree.child_count(node);
            let end = offset.saturating_add(limit).min(total);
            (tree.top_children(node, sort, end), total)
        }
    };
    let offset = offset.min(total);
    let end = offset.saturating_add(limit).min(total);
    // Every row shares the page's parent, so its path is built once.
    let parent_path = tree.display_path_for(node, posix);
    let rows = ids[offset..end]
        .iter()
        .map(|id| node_row(tree, &parent_path, *id, posix))
        .collect();
    Ok(ChildrenPage {
        scan_id: scan_id.to_owned(),
        node_id: node,
        total,
        total_bytes: None,
        offset,
        limit,
        has_more: end < total,
        rows,
    })
}

#[allow(clippy::too_many_arguments)]
fn children_page_by_clauses(
    tree: &Tree,
    scan_id: &str,
    node: NodeId,
    sort: ChildSort,
    offset: Option<usize>,
    limit: Option<usize>,
    clauses: &[dustbunny_core::filter::FilterClause],
    metric: dustbunny_core::filter::FilterMetric,
    now_secs: i64,
    posix: bool,
) -> ApiResult<ChildrenPage> {
    if node as usize >= tree.nodes.len() || tree.nodes[node as usize].dead {
        return Err(ApiError::from("node no longer exists".to_owned()));
    }
    let offset = offset.unwrap_or(0);
    let limit = limit.unwrap_or(200).clamp(1, 500);
    let mut ids = dustbunny_core::filter::matched_children(tree, node, clauses, metric, now_secs);
    let total = ids.len();
    let bytes = |id: NodeId| match metric {
        dustbunny_core::filter::FilterMetric::Allocated => tree.nodes[id as usize].allocated,
        dustbunny_core::filter::FilterMetric::Logical => tree.nodes[id as usize].size,
    };
    let total_bytes: u64 = ids.iter().map(|id| bytes(*id)).sum();
    match sort {
        ChildSort::NameAsc => {
            ids.sort_unstable_by_key(|id| tree.name(*id));
        }
        ChildSort::MtimeDesc => {
            ids.sort_unstable_by_key(|id| std::cmp::Reverse(tree.nodes[*id as usize].mtime));
        }
        ChildSort::AllocatedDesc | ChildSort::SizeDesc => {
            ids.sort_unstable_by_key(|id| std::cmp::Reverse(bytes(*id)));
        }
    }
    let offset = offset.min(total);
    let end = offset.saturating_add(limit).min(total);
    let parent_path = tree.display_path_for(node, posix);
    let rows = ids[offset..end]
        .iter()
        .map(|id| node_row(tree, &parent_path, *id, posix))
        .collect();
    Ok(ChildrenPage {
        scan_id: scan_id.to_owned(),
        node_id: node,
        total,
        total_bytes: Some(total_bytes),
        offset,
        limit,
        has_more: end < total,
        rows,
    })
}

#[tauri::command]
pub async fn scan_get_node(
    app: AppHandle,
    scan_id: String,
    node: NodeId,
) -> ApiResult<NodeSummary> {
    off_thread("scan node", move || {
        let state = app.state::<AppState>();
        let view = state.get_or_load(&scan_id)?;
        let tree = view
            .tree
            .read()
            .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
        if node as usize >= tree.nodes.len() || tree.nodes[node as usize].dead {
            return Err(ApiError::from("node no longer exists".to_owned()));
        }
        Ok(node_summary(&tree, node, view.is_remote()))
    })
    .await
}

#[derive(Debug, Serialize)]
pub struct HistoryEntry {
    #[serde(flatten)]
    pub meta: SnapshotMeta,
    /// True while this run is still loaded in memory, so the app can open it
    /// instead of scanning again.
    pub available: bool,
}

#[derive(Debug, Serialize)]
pub struct HistoryComparisonResponse {
    #[serde(flatten)]
    pub comparison: dustbunny_core::diff::HistoryComparison,
    pub base_available: bool,
    pub target_available: bool,
}

fn compute_history_comparison(
    state: &AppState,
    base_id: &str,
    target_id: &str,
) -> ApiResult<HistoryComparisonResponse> {
    let base_view = state.get_loaded(base_id);
    let target_view = state.get_loaded(target_id);
    let base_rev = base_view
        .as_ref()
        .map_or(0, |view| view.revision.load(Ordering::Relaxed));
    let target_rev = target_view
        .as_ref()
        .map_or(0, |view| view.revision.load(Ordering::Relaxed));
    let base_available = base_view.is_some() || state.store.keeps_tree(base_id);
    let target_available = target_view.is_some() || state.store.keeps_tree(target_id);
    let cache_key = (
        base_id.to_owned(),
        base_rev,
        target_id.to_owned(),
        target_rev,
    );
    if let Ok(cache) = state.comparison_cache.lock()
        && let Some(cached) = cache.get(&cache_key)
    {
        return Ok(HistoryComparisonResponse {
            comparison: cached.clone(),
            base_available,
            target_available,
        });
    }

    let base = state.store.load_meta(base_id)?;
    let target = state.store.load_meta(target_id)?;
    let base_disk = if base_view.is_none() && state.store.keeps_tree(base_id) {
        state.store.load(base_id).ok().map(|snap| snap.tree)
    } else {
        None
    };
    let target_disk = if target_view.is_none() && state.store.keeps_tree(target_id) {
        state.store.load(target_id).ok().map(|snap| snap.tree)
    } else {
        None
    };

    let comparison = match (&base_view, &base_disk, &target_view, &target_disk) {
        (Some(bv), _, Some(tv), _) => match (bv.tree.read(), tv.tree.read()) {
            (Ok(bt), Ok(tt)) => {
                dustbunny_core::diff::compare_history_with_trees(&base, &bt, &target, &tt)
            }
            _ => dustbunny_core::diff::compare_history(&base, &target),
        },
        (Some(bv), _, None, Some(tt)) => match bv.tree.read() {
            Ok(bt) => dustbunny_core::diff::compare_history_with_trees(&base, &bt, &target, tt),
            _ => dustbunny_core::diff::compare_history(&base, &target),
        },
        (None, Some(bt), Some(tv), _) => match tv.tree.read() {
            Ok(tt) => dustbunny_core::diff::compare_history_with_trees(&base, bt, &target, &tt),
            _ => dustbunny_core::diff::compare_history(&base, &target),
        },
        (None, Some(bt), None, Some(tt)) => {
            dustbunny_core::diff::compare_history_with_trees(&base, bt, &target, tt)
        }
        _ => dustbunny_core::diff::compare_history(&base, &target),
    };

    if let Ok(mut cache) = state.comparison_cache.lock() {
        if cache.len() >= 16 {
            cache.clear();
        }
        cache.insert(cache_key, comparison.clone());
    }

    Ok(HistoryComparisonResponse {
        comparison,
        base_available: base_view.is_some() || base_disk.is_some(),
        target_available: target_view.is_some() || target_disk.is_some(),
    })
}

#[tauri::command]
pub async fn history_compare(
    app: AppHandle,
    base_id: String,
    target_id: String,
) -> ApiResult<HistoryComparisonResponse> {
    off_thread("history compare", move || {
        let state = app.state::<AppState>();
        compute_history_comparison(&state, &base_id, &target_id)
    })
    .await
}

#[tauri::command]
pub async fn comparison_export(
    app: AppHandle,
    base_id: String,
    target_id: String,
    dest_path: String,
    format: ExportFormat,
) -> ApiResult<ExportStats> {
    off_thread("comparison export", move || {
        let state = app.state::<AppState>();
        let response = compute_history_comparison(&state, &base_id, &target_id)?;
        let file =
            std::fs::File::create(&dest_path).map_err(|err| ApiError::from(Error::Io(err)))?;
        export_comparison(&response.comparison, format, file, &dest_path).map_err(ApiError::from)
    })
    .await
}

#[tauri::command]
pub async fn export_chart_png(dest_path: String, png_base64: String) -> ApiResult<u64> {
    off_thread("export chart png", move || {
        use base64::Engine;
        let payload = png_base64
            .strip_prefix("data:image/png;base64,")
            .unwrap_or(&png_base64);
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(payload)
            .map_err(|err| ApiError::from(format!("invalid PNG payload: {err}")))?;
        if bytes.len() < 8 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
            return Err(ApiError::from("invalid PNG image header".to_owned()));
        }
        std::fs::write(&dest_path, &bytes).map_err(|err| ApiError::from(Error::Io(err)))?;
        Ok(bytes.len() as u64)
    })
    .await
}

#[tauri::command]
pub async fn scan_export(
    app: AppHandle,
    scan_id: String,
    dest_path: String,
    options: ExportOptions,
) -> ApiResult<ExportStats> {
    off_thread("scan export", move || {
        let state = app.state::<AppState>();
        let view = state.get_or_load(&scan_id)?;
        let meta = view.meta.lock().ok().and_then(|slot| slot.clone());
        let posix = view.is_remote();
        let export = {
            let tree = view
                .tree
                .read()
                .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
            collect_scan_export(&tree, posix, &options)
        };
        let file =
            std::fs::File::create(&dest_path).map_err(|err| ApiError::from(Error::Io(err)))?;
        write_scan_export(&export, meta.as_ref(), &options, file, &dest_path)
            .map_err(ApiError::from)
    })
    .await
}

#[tauri::command]
pub async fn cleanup_export(
    app: AppHandle,
    scan_id: String,
    dest_path: String,
    format: ExportFormat,
) -> ApiResult<ExportStats> {
    off_thread("cleanup export", move || {
        let state = app.state::<AppState>();
        let cached = state
            .cleanup_cache
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
            .filter(|cache| cache.scan_id == scan_id);
        let scan = if let Some(cache) = cached {
            cache.scan.clone()
        } else {
            let view = state.get_or_load(&scan_id)?;
            let thresholds = CleanupThresholds::from_settings(&state.settings());
            let environment = state.cleanup_environment();
            let tree = view
                .tree
                .read()
                .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
            scan_tree_for_cleanup_with_thresholds(&tree, &view.id, &environment, thresholds)
        };
        let file =
            std::fs::File::create(&dest_path).map_err(|err| ApiError::from(Error::Io(err)))?;
        export_cleanup_report(&scan, format, file, &dest_path).map_err(ApiError::from)
    })
    .await
}

#[tauri::command]
pub async fn cleanup_scan(app: AppHandle, scan_id: String) -> ApiResult<CleanupScan> {
    off_thread("cleanup scan", move || {
        let state = app.state::<AppState>();
        let view = state.get_or_load(&scan_id)?;
        if view.is_remote() {
            return Err(ApiError {
                code: "remote_read_only".to_owned(),
                message: "cleanup is not available for remote scans".to_owned(),
            });
        }
        if view.is_read_only_volume() {
            return Err(ApiError {
                code: "read_only_volume".to_owned(),
                message: "cleanup is not available for read-only volumes".to_owned(),
            });
        }
        let revision = view.revision();
        let (allocated, files) = {
            let tree = view
                .tree
                .read()
                .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
            (tree.total_allocated, tree.total_files)
        };
        if let Ok(slot) = state.cleanup_cache.lock()
            && let Some(cached) = slot.as_ref()
            && cached.scan_id == view.id
            && cached.revision == revision
            && cached.allocated == allocated
            && cached.files == files
        {
            return Ok(cached.scan.clone());
        }
        let thresholds = CleanupThresholds::from_settings(&state.settings());
        let environment = state.cleanup_environment();
        let scan = {
            let tree = view
                .tree
                .read()
                .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
            let mut scan =
                scan_tree_for_cleanup_with_thresholds(&tree, &view.id, &environment, thresholds);
            let clutter = structural_clutter(&tree, view.status());
            apply_structural_clutter(&tree, &mut scan, clutter, &environment);
            scan
        };
        let scope = view
            .meta
            .lock()
            .ok()
            .and_then(|meta| {
                meta.as_ref().map(|meta| {
                    meta.roots
                        .iter()
                        .map(|root| root.display_path.clone())
                        .collect()
                })
            })
            .unwrap_or_default();
        let record = CleanupSummaryRecord::from_scan(&scan, scope);
        if let Err(err) = write_summary(&cleanup_summary_path(&state), &record) {
            tracing::warn!(?err, scan_id = %scan.scan_id, "cannot write cleanup summary");
        }
        if let Ok(mut slot) = state.cleanup_cache.lock() {
            *slot = Some(Arc::new(CleanupCache {
                scan_id: view.id.clone(),
                revision,
                allocated,
                files,
                scan: scan.clone(),
            }));
        }
        Ok(scan)
    })
    .await
}

const MAX_THUMBNAIL_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// A duplicate search caches its groups only when it ran to completion and no
/// newer search for the scan started while it ran.
fn keeps_duplicates_result(cancelled: bool, current: bool) -> bool {
    !cancelled && current
}

/// Recompute the exact duplicate groups for a scan and, when asked, cluster its
/// near-duplicate images. Candidates are collected under the scan-tree lock;
/// content is read after it is released.
#[tauri::command]
pub async fn duplicates_scan(
    app: AppHandle,
    scan_id: String,
    include_similar: bool,
    keep_rule: DuplicateKeepRule,
    prefer_folder: Option<String>,
    similar_options: Option<SimilarMediaOptions>,
) -> ApiResult<DuplicateScanResult> {
    off_thread("duplicates scan", move || {
        let state = app.state::<AppState>();
        let view = state.get_or_load(&scan_id)?;
        if view.is_remote() {
            return Err(ApiError {
                code: "remote_read_only".to_owned(),
                message: "duplicates are not available for remote scans".to_owned(),
            });
        }
        if view.is_read_only_volume() {
            return Err(ApiError {
                code: "read_only_volume".to_owned(),
                message: "duplicates are not available for read-only volumes".to_owned(),
            });
        }
        let revision = view.revision();
        let run = state.begin_duplicates_run(&view.id);
        let cancel = Arc::new(AtomicBool::new(false));
        if let Ok(mut slot) = state.duplicates_cancels.lock() {
            slot.insert(view.id.clone(), Arc::clone(&cancel));
        }
        let options = DuplicateOptions::default();
        let candidates: DuplicateCandidates = {
            let environment = state.cleanup_environment();
            let tree = view
                .tree
                .read()
                .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
            collect_candidates_for_env(&tree, &options, &environment)
        };
        let effective_similar =
            similar_options.unwrap_or_else(|| state.settings().similar_media_options);
        let prefer_prefix = prefer_folder.as_deref().map(Path::new);
        let last_emit = Mutex::new(None::<(Instant, DuplicatePhase)>);
        let emit_progress = |progress: DuplicateProgress| {
            let Ok(mut last) = last_emit.lock() else {
                return;
            };
            let finished = progress.total > 0 && progress.done >= progress.total;
            let due = match *last {
                Some((at, phase)) => {
                    phase != progress.phase
                        || finished
                        || at.elapsed() >= Duration::from_millis(100)
                }
                None => true,
            };
            if due {
                *last = Some((Instant::now(), progress.phase));
                let _ = app.emit(
                    "duplicates-progress",
                    DuplicatesProgressEvent {
                        scan_id: view.id.clone(),
                        progress,
                    },
                );
            }
        };
        let result = scan_groups_with_options(
            &view.id,
            candidates,
            &options,
            include_similar,
            effective_similar,
            keep_rule,
            prefer_prefix,
            &cancel,
            &emit_progress,
        );
        if keeps_duplicates_result(
            cancel.load(Ordering::Relaxed),
            state.duplicates_run_is_current(&view.id, run),
        ) {
            if let Ok(mut slot) = state.duplicates_scans.lock() {
                slot.insert(view.id.clone(), Arc::new(result.clone()));
            }
            if let Ok(mut slot) = state.duplicates_revisions.lock() {
                slot.insert(view.id.clone(), revision);
            }
        }
        if let Ok(mut slot) = state.duplicates_cancels.lock()
            && slot
                .get(&view.id)
                .is_some_and(|entry| Arc::ptr_eq(entry, &cancel))
        {
            slot.remove(&view.id);
        }
        Ok(result)
    })
    .await
}

#[derive(Clone, Serialize)]
struct DuplicatesProgressEvent {
    scan_id: String,
    #[serde(flatten)]
    progress: DuplicateProgress,
}

/// The last duplicate search for a scan, while the scan has not changed since.
#[tauri::command]
pub async fn duplicates_cached(
    app: AppHandle,
    scan_id: String,
) -> ApiResult<Option<DuplicateScanResult>> {
    off_thread("duplicates cached", move || {
        let state = app.state::<AppState>();
        let view = state.get_or_load(&scan_id)?;
        let revision = view.revision();
        let current = state
            .duplicates_revisions
            .lock()
            .ok()
            .and_then(|slot| slot.get(&view.id).copied());
        if current != Some(revision) {
            return Ok(None);
        }
        Ok(state
            .duplicates_scans
            .lock()
            .ok()
            .and_then(|slot| slot.get(&view.id).map(|result| (**result).clone())))
    })
    .await
}

#[tauri::command]
pub async fn duplicates_deduplicate_zero_loss(
    app: AppHandle,
    scan_id: String,
    kept_path_b64: String,
    target_path_b64s: Vec<String>,
    mode: DeduplicateMode,
) -> ApiResult<ZeroLossDeduplicateResult> {
    off_thread("zero-loss deduplicate", move || {
        let state = app.state::<AppState>();
        let view = state.get_or_load(&scan_id)?;
        if view.is_remote() || view.is_read_only_volume() {
            return Err(ApiError {
                code: "read_only".to_owned(),
                message: "zero-loss deduplication requires a writable local scan".to_owned(),
            });
        }
        let scope_roots = cleanup_scope_roots(&view);
        let kept_path =
            dustbunny_core::store::decode_path(&kept_path_b64).map_err(ApiError::from)?;
        if !scope_roots
            .iter()
            .any(|root| path_is_under(&kept_path, root))
        {
            return Err(ApiError::from(Error::safety(format!(
                "{} is outside the active scan",
                kept_path.display()
            ))));
        }
        let mut targets = Vec::with_capacity(target_path_b64s.len());
        for encoded in &target_path_b64s {
            targets.push(dustbunny_core::store::decode_path(encoded).map_err(ApiError::from)?);
        }
        let user_protected: Vec<PathBuf> = state
            .settings()
            .protect_user_paths
            .into_iter()
            .map(PathBuf::from)
            .collect();
        let result = deduplicate_group_zero_loss(
            &kept_path,
            &targets,
            mode,
            &scope_roots,
            &state.store.paths.root,
            &user_protected,
        )
        .map_err(ApiError::from)?;
        if result.replaced > 0 {
            let _ = append_pro_cleanup_journal(
                &state.store.paths.root,
                "zero_loss_dedup",
                &scan_id,
                result.replaced,
                result.failed,
                result.bytes_reclaimed,
                &result.finished_at,
            );
            state.invalidate_duplicates(&scan_id);
            state.invalidate_cleanup_caches();
        }
        Ok(result)
    })
    .await
}

/// Re-elect the kept copy of every cached group. No file is read or hashed, so
/// the answer is immediate.
#[tauri::command]
pub async fn duplicates_apply_rule(
    app: AppHandle,
    scan_id: String,
    keep_rule: DuplicateKeepRule,
    prefer_folder: Option<String>,
) -> ApiResult<DuplicateScanResult> {
    off_thread("duplicates rule", move || {
        let state = app.state::<AppState>();
        let cached = state
            .duplicates_scans
            .lock()
            .ok()
            .and_then(|slot| slot.get(&scan_id).cloned())
            .ok_or_else(|| {
                ApiError::from(Error::NotFound(format!("duplicates scan for {scan_id}")))
            })?;
        let stored_revision = state
            .duplicates_revisions
            .lock()
            .ok()
            .and_then(|slot| slot.get(&scan_id).copied());
        if let (Some(view), Some(stored_revision)) = (state.get_loaded(&scan_id), stored_revision)
            && view.revision() != stored_revision
        {
            state.invalidate_duplicates(&scan_id);
            return Err(ApiError::from(Error::NotFound(format!(
                "duplicates scan for {scan_id} is stale"
            ))));
        }
        let run = state.duplicates_run(&scan_id);
        let mut result = (*cached).clone();
        let prefer_prefix = prefer_folder.as_deref().map(Path::new);
        apply_keep_rule(&mut result.groups, keep_rule, prefer_prefix);
        result.reclaimed_bytes = result
            .groups
            .iter()
            .map(|group| group.reclaimable_bytes)
            .sum();
        if run.is_some_and(|run| state.duplicates_run_is_current(&scan_id, run))
            && let Ok(mut slot) = state.duplicates_scans.lock()
        {
            slot.insert(scan_id, Arc::new(result.clone()));
        }
        Ok(result)
    })
    .await
}

#[tauri::command]
pub async fn duplicates_cancel(app: AppHandle, scan_id: String) -> ApiResult<()> {
    off_thread("duplicates cancel", move || {
        let state = app.state::<AppState>();
        if let Ok(slot) = state.duplicates_cancels.lock()
            && let Some(cancel) = slot.get(&scan_id)
        {
            cancel.store(true, Ordering::Relaxed);
        }
        state.invalidate_duplicates(&scan_id);
        Ok(())
    })
    .await
}

/// A downscaled PNG preview for a duplicate group row. The path must sit inside
/// a loaded scan scope, so a crafted request cannot read arbitrary files.
#[tauri::command]
pub async fn media_thumbnail(app: AppHandle, path_b64: String, max_px: u32) -> ApiResult<String> {
    off_thread("media thumbnail", move || {
        let state = app.state::<AppState>();
        let max_px = max_px.clamp(16, 1024);
        let cache_key = format!("{path_b64}:{max_px}");
        if let Ok(mut cache) = state.duplicates_thumbnails.lock()
            && let Some(data) = cache.get(&cache_key)
        {
            return Ok(data);
        }
        let path = dustbunny_core::store::decode_path(&path_b64).map_err(ApiError::from)?;
        if !path_in_active_scan(&state, &path) {
            return Err(ApiError::from(Error::safety(format!(
                "{} is outside the active scan",
                path.display()
            ))));
        }
        let metadata = std::fs::metadata(&path).map_err(|err| ApiError::from(Error::Io(err)))?;
        if !metadata.is_file() || !is_thumbnail_extension(&path) {
            return Err(ApiError::from(Error::UnsupportedFormat(format!(
                "not a previewable image: {}",
                path.display()
            ))));
        }
        if metadata.len() > MAX_THUMBNAIL_FILE_BYTES {
            return Err(ApiError::from(Error::UnsupportedFormat(format!(
                "image is too large for a preview: {}",
                path.display()
            ))));
        }
        let data = thumbnail_data_url(&path, max_px).map_err(ApiError::from)?;
        if let Ok(mut cache) = state.duplicates_thumbnails.lock() {
            cache.insert(cache_key, data.clone());
        }
        Ok(data)
    })
    .await
}

fn path_in_active_scan(state: &AppState, path: &Path) -> bool {
    let Ok(scans) = state.scans.lock() else {
        return false;
    };
    let views: Vec<Arc<ScanView>> = scans.values().cloned().collect();
    drop(scans);
    views.iter().any(|view| {
        cleanup_scope_roots(view)
            .iter()
            .any(|root| path_is_under(path, root))
    })
}

fn is_thumbnail_extension(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    is_similar_extension(name.as_bytes())
        || path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("gif"))
}

#[tauri::command]
pub async fn cleanup_last_summary(app: AppHandle) -> ApiResult<Option<CleanupSummaryRecord>> {
    off_thread("cleanup summary", move || {
        let state = app.state::<AppState>();
        Ok(read_summary(&cleanup_summary_path(&state)))
    })
    .await
}

fn journal_entries(data_root: &Path) -> Vec<CleanupJournalEntry> {
    let path = data_root.join("cleanup").join("journal.jsonl");
    match std::fs::File::open(path) {
        Ok(file) => read_journal_entries(std::io::BufReader::new(file)),
        Err(_) => Vec::new(),
    }
}

fn scoped_journal(data_root: &Path, roots: &[String]) -> Vec<CleanupJournalEntry> {
    let roots: Vec<PathBuf> = roots
        .iter()
        .map(|root| root.trim())
        .filter(|root| !root.is_empty())
        .map(PathBuf::from)
        .collect();
    dustbunny_core::cleanup::filter_journal_entries(journal_entries(data_root), &roots)
}

#[tauri::command]
pub async fn cleanup_activity(
    app: AppHandle,
    roots: Option<Vec<String>>,
) -> ApiResult<CleanupActivity> {
    off_thread("cleanup activity", move || {
        let state = app.state::<AppState>();
        let entries = scoped_journal(&state.store.paths.root, &roots.unwrap_or_default());
        Ok(summarize_entries(&entries))
    })
    .await
}

#[tauri::command]
pub async fn cleanup_receipts(
    app: AppHandle,
    roots: Option<Vec<String>>,
) -> ApiResult<dustbunny_core::receipts::CleanupReceipts> {
    off_thread("cleanup receipts", move || {
        let state = app.state::<AppState>();
        let entries = scoped_journal(&state.store.paths.root, &roots.unwrap_or_default());
        let mut receipts = dustbunny_core::receipts::analyze(
            &entries,
            dustbunny_core::receipts::REFILL_LIMIT,
            dustbunny_core::receipts::MIN_REFILL_BYTES,
        );
        for candidate in &mut receipts.refills {
            candidate.present_now = std::path::Path::new(&candidate.path).exists();
        }
        Ok(receipts)
    })
    .await
}

#[tauri::command]
pub async fn cleanup_journal(
    app: AppHandle,
    offset: Option<usize>,
    limit: Option<usize>,
    roots: Option<Vec<String>>,
) -> ApiResult<CleanupJournalPage> {
    off_thread("cleanup journal", move || {
        let state = app.state::<AppState>();
        let entries = scoped_journal(&state.store.paths.root, &roots.unwrap_or_default());
        Ok(journal_page_from_entries(
            entries,
            offset.unwrap_or(0),
            limit.unwrap_or(30),
        ))
    })
    .await
}

#[tauri::command]
pub async fn cleanup_journal_export(
    app: AppHandle,
    dest_path: String,
    format: ExportFormat,
    roots: Option<Vec<String>>,
) -> ApiResult<ExportStats> {
    off_thread("cleanup journal export", move || {
        use std::io::Write;
        let state = app.state::<AppState>();
        let mut entries = scoped_journal(&state.store.paths.root, &roots.unwrap_or_default());
        entries.reverse();
        let mut out = Vec::new();
        match format {
            ExportFormat::Json => {
                serde_json::to_writer_pretty(&mut out, &entries)
                    .map_err(|err| ApiError::from(err.to_string()))?;
                let _ = writeln!(out);
            }
            ExportFormat::Csv => {
                let _ = writeln!(out, "at,mode,category,removed,failed,bytes,paths");
                for entry in &entries {
                    let paths = entry
                        .items
                        .iter()
                        .map(|item| item.path.as_str())
                        .collect::<Vec<_>>()
                        .join("; ")
                        .replace('"', "\"\"");
                    let category = entry.category.as_deref().unwrap_or("");
                    let _ = writeln!(
                        out,
                        "\"{}\",\"{}\",\"{}\",{},{},{},\"{}\"",
                        entry.at.replace('"', "\"\""),
                        entry.mode.replace('"', "\"\""),
                        category.replace('"', "\"\""),
                        entry.removed,
                        entry.failed,
                        entry.bytes,
                        paths
                    );
                }
            }
            ExportFormat::Markdown => {
                let _ = writeln!(out, "# DustBunny Cleanup History\n");
                let _ = writeln!(out, "| When | Mode | Category | Removed | Bytes |");
                let _ = writeln!(out, "| --- | --- | --- | ---: | ---: |");
                for entry in &entries {
                    let _ = writeln!(
                        out,
                        "| {} | {} | {} | {} | {} |",
                        entry.at,
                        entry.mode,
                        entry.category.as_deref().unwrap_or("—"),
                        entry.removed,
                        entry.bytes
                    );
                }
            }
        }
        std::fs::write(&dest_path, &out).map_err(|err| ApiError::from(Error::Io(err)))?;
        Ok(ExportStats {
            rows: entries.len(),
            bytes_written: out.len() as u64,
            format,
            path: dest_path,
        })
    })
    .await
}

#[tauri::command]
pub async fn cleanup_ignore_add(app: AppHandle, path: String) -> ApiResult<Settings> {
    off_thread("cleanup ignore add", move || {
        let state = app.state::<AppState>();
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return Err(ApiError {
                code: "invalid_input".to_owned(),
                message: "path cannot be empty".to_owned(),
            });
        }
        let settings = state.update_settings(|settings| {
            if !settings
                .protect_user_paths
                .iter()
                .any(|existing| existing == trimmed)
            {
                settings.protect_user_paths.push(trimmed.to_owned());
            }
        })?;
        state.invalidate_cleanup_caches();
        Ok(settings)
    })
    .await
}

#[tauri::command]
pub async fn cleanup_ignore_remove(app: AppHandle, path: String) -> ApiResult<Settings> {
    off_thread("cleanup ignore remove", move || {
        let state = app.state::<AppState>();
        let trimmed = path.trim();
        let settings = state.update_settings(|settings| {
            settings
                .protect_user_paths
                .retain(|existing| existing != trimmed);
        })?;
        state.invalidate_cleanup_caches();
        Ok(settings)
    })
    .await
}

fn cleanup_summary_path(state: &AppState) -> PathBuf {
    state
        .store
        .paths
        .root
        .join("cleanup")
        .join("last-summary.json")
}

#[tauri::command]
pub async fn cleanup_preview(
    app: AppHandle,
    request: CleanupPreviewRequest,
) -> ApiResult<CleanupPlan> {
    off_thread("cleanup preview", move || {
        let state = app.state::<AppState>();
        cleanup_plan(&state, request)
    })
    .await
}

fn cleanup_plan(state: &AppState, request: CleanupPreviewRequest) -> ApiResult<CleanupPlan> {
    let view = state.get_or_load(&request.scan_id)?;
    if view.is_remote() {
        return Err(ApiError {
            code: "remote_read_only".to_owned(),
            message: "cleanup is not available for remote scans".to_owned(),
        });
    }
    if view.is_read_only_volume() {
        return Err(ApiError {
            code: "read_only_volume".to_owned(),
            message: "cleanup is not available for read-only volumes".to_owned(),
        });
    }
    let scope_roots = cleanup_scope_roots(&view);
    let user_protected: Vec<PathBuf> = state
        .settings()
        .protect_user_paths
        .into_iter()
        .map(PathBuf::from)
        .collect();
    let selection = {
        let tree = view
            .tree
            .read()
            .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
        select_plan_nodes(
            &tree,
            request.items.iter().map(|item| item.node_id).collect(),
        )?
    };
    let validator = CleanupValidator::new(&scope_roots, &state.store.paths.root, &user_protected);
    let mut plan = plan_from_selection(&view.id, selection, &validator)?;
    let selection: std::collections::HashMap<u32, (CleanupCategory, SafetyLevel)> = request
        .items
        .iter()
        .map(|item| (item.node_id, (item.category, item.safety)))
        .collect();
    for item in &mut plan.items {
        if let Some((category, safety)) = selection.get(&item.node_id) {
            item.category = *category;
            item.safety = *safety;
        }
    }
    let plan = Arc::new(plan);
    if let Ok(mut slot) = state.cleanup_plans.lock() {
        slot.retain(|_, existing| existing.scan_id != plan.scan_id);
        slot.insert(plan.token.clone(), Arc::clone(&plan));
    }
    Ok((*plan).clone())
}

/// The roots a cleanup plan is validated against: the saved record when there
/// is one, otherwise the live prepared scan behind a session-only scan.
fn cleanup_scope_roots(view: &ScanView) -> Vec<PathBuf> {
    view.meta
        .lock()
        .ok()
        .and_then(|slot| slot.clone())
        .map(|meta| {
            meta.roots
                .into_iter()
                .map(|root| PathBuf::from(root.display_path))
                .collect::<Vec<_>>()
        })
        .or_else(|| {
            view.prepared
                .lock()
                .ok()
                .and_then(|slot| slot.clone())
                .map(|prepared| {
                    prepared
                        .roots
                        .iter()
                        .map(|root| root.path.clone())
                        .collect()
                })
        })
        .unwrap_or_default()
}

#[tauri::command]
pub async fn cleanup_execute(
    app: AppHandle,
    request: CleanupExecuteRequest,
) -> ApiResult<CleanupResult> {
    off_thread("cleanup execute", move || {
        let state = app.state::<AppState>();
        let token = request.token.clone();
        let trash_token = token.clone();
        let (result, removed_paths) = execute_cleanup(
            &state,
            request,
            |progress| {
                let _ = app.emit(
                    "cleanup-progress",
                    json!({
                        "token": trash_token,
                        "done": progress.done,
                        "total": progress.total,
                        "unit": "items",
                    }),
                );
            },
            |progress| {
                let _ = app.emit(
                    "cleanup-progress",
                    json!({
                        "token": token,
                        "done": progress.done,
                        "total": progress.total,
                        "unit": "entries",
                    }),
                );
            },
        )?;
        crate::index_live::apply_cleanup_removals(&app, &removed_paths);
        Ok(result)
    })
    .await
}

fn restore_cleanup_plan(state: &AppState, plan: &Arc<CleanupPlan>) {
    if let Ok(mut slot) = state.cleanup_plans.lock() {
        slot.insert(plan.token.clone(), Arc::clone(plan));
    }
}

fn execute_cleanup(
    state: &AppState,
    request: CleanupExecuteRequest,
    mut on_trash_progress: impl FnMut(TrashProgress),
    mut on_delete_progress: impl FnMut(DeleteProgress),
) -> ApiResult<(CleanupResult, Vec<PathBuf>)> {
    let plan = state
        .cleanup_plans
        .lock()
        .ok()
        .and_then(|mut slot| slot.remove(&request.token))
        .ok_or_else(|| ApiError::from("cleanup plan expired; review again".to_owned()))?;
    let permanent = request.mode == "permanent";
    if permanent && !request.confirmed {
        restore_cleanup_plan(state, &plan);
        return Err(ApiError::from(
            "permanent deletion was not confirmed".to_owned(),
        ));
    }
    let view = match state.get_or_load(&plan.scan_id) {
        Ok(view) => view,
        Err(err) => {
            restore_cleanup_plan(state, &plan);
            return Err(ApiError::from(err));
        }
    };
    let scan_roots = cleanup_scope_roots(&view);
    let user_protected: Vec<PathBuf> = state
        .settings()
        .protect_user_paths
        .into_iter()
        .map(PathBuf::from)
        .collect();
    let validator = CleanupValidator::new(&scan_roots, &state.store.paths.root, &user_protected);
    for item in &plan.items {
        let target = dustbunny_core::store::decode_path(&item.path_b64)?;
        if let Err(err) = validator.validate(&target) {
            restore_cleanup_plan(state, &plan);
            return Err(ApiError::from(err));
        }
    }
    let revision_before = view.revision();
    let result = if permanent {
        let outlines: Vec<RemovalOutline> = match view.tree.read() {
            Ok(tree) => plan
                .items
                .iter()
                .map(|item| removal_outline(&tree, item.node_id))
                .collect(),
            Err(_) => Vec::new(),
        };
        delete_paths_permanently_with_progress(&plan, &outlines, &mut on_delete_progress)
    } else {
        trash_paths_with_progress(&plan, &mut on_trash_progress)
    };
    let gone_items: Vec<(NodeId, PathBuf)> = plan
        .items
        .iter()
        .filter_map(|item| {
            let path = dustbunny_core::store::decode_path(&item.path_b64).ok()?;
            std::fs::symlink_metadata(&path)
                .is_err()
                .then_some((item.node_id, path))
        })
        .collect();
    let removed_paths: Vec<PathBuf> = gone_items.iter().map(|(_, path)| path.clone()).collect();
    let updated_live = {
        let mut tree = view
            .tree
            .write()
            .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
        let before = (tree.total_allocated, tree.total_files, tree.total_dirs);
        let gone_ids: Vec<NodeId> = gone_items.iter().map(|(id, _)| *id).collect();
        tree.remove_nodes(&gone_ids);
        let removed = (before.1.saturating_sub(tree.total_files)
            + before.2.saturating_sub(tree.total_dirs)) as u64;
        if removed > 0 || tree.total_allocated != before.0 {
            let mut live = view.live();
            live.removed = live.removed.saturating_add(removed);
            live.net_allocated = live
                .net_allocated
                .saturating_add(tree.total_allocated as i64 - before.0 as i64);
            live.updated_at = Some(dustbunny_core::now_rfc3339());
            view.set_live(live.clone());
            Some(live)
        } else {
            None
        }
    };
    if let Some(live) = updated_live {
        let saved = view.meta.lock().map(|slot| slot.is_some()).unwrap_or(true);
        if saved {
            let persist_result = if state.store.keeps_tree(&view.id) {
                let encoded = match view.tree.read() {
                    Ok(tree) => dustbunny_core::store::encode_tree(&tree),
                    Err(_) => Err(dustbunny_core::Error::internal("scan tree lock poisoned")),
                };
                encoded.and_then(|encoded| {
                    state
                        .store
                        .persist_live_state(&view.id, &live, Some(&encoded))
                })
            } else {
                state.store.persist_live_state(&view.id, &live, None)
            };
            if let Err(err) = persist_result {
                tracing::warn!(?err, scan_id = %view.id, "cannot persist cleanup result");
            }
        }
    }
    let revision = view.bump_revision();
    prune_cached_duplicates(state, &view, revision_before, revision);
    let mode = if permanent { "permanent" } else { "trash" };
    if let Err(err) = append_cleanup_journal(&state.store.paths.root, mode, &plan, &result) {
        tracing::warn!(?err, "cannot write cleanup journal");
    }
    clear_summary(&cleanup_summary_path(state));
    Ok((result, removed_paths))
}

/// Carry the scan's last duplicate search across a cleanup by dropping the
/// members it removed, so the panel does not hash every candidate again. Only
/// a search taken at `from` is carried to `to`.
fn prune_cached_duplicates(state: &AppState, view: &ScanView, from: u64, to: u64) {
    let stamped = state
        .duplicates_revisions
        .lock()
        .ok()
        .and_then(|slot| slot.get(&view.id).copied());
    if stamped != Some(from) {
        return;
    }
    let Some(cached) = state
        .duplicates_scans
        .lock()
        .ok()
        .and_then(|slot| slot.get(&view.id).cloned())
    else {
        return;
    };
    let mut result = (*cached).clone();
    {
        let Ok(tree) = view.tree.read() else {
            return;
        };
        prune_removed_members(
            &mut result,
            |id| tree.nodes.get(id as usize).is_none_or(|node| node.dead),
            state.settings().duplicate_keep_rule,
        );
    }
    if let Ok(mut slot) = state.duplicates_scans.lock() {
        slot.insert(view.id.clone(), Arc::new(result));
    }
    if let Ok(mut slot) = state.duplicates_revisions.lock() {
        slot.insert(view.id.clone(), to);
    }
}

fn load_apps(state: &AppState) -> Vec<InstalledAppRecord> {
    if let Some(apps) = state.cached_apps() {
        return apps;
    }
    let apps = list_apps();
    state.store_apps(apps.clone());
    apps
}

/// Serializes inventory builds: a caller that arrives while one is being built
/// waits for it and reads the result instead of building another.
static APPS_LIST_GATE: Mutex<()> = Mutex::new(());
/// Set while the background size pass runs.
static APPS_SIZING: AtomicBool = AtomicBool::new(false);
/// The newest inventory still waiting for its sizes; a pass picks it up.
static APPS_SIZE_JOB: Mutex<Option<AppsSizeJob>> = Mutex::new(None);

struct AppsSizeJob {
    generation: u64,
    records: Vec<InstalledAppRecord>,
    pending: Vec<PathBuf>,
    cache: AppSizeCache,
}

#[tauri::command]
pub async fn apps_list(app: AppHandle, force: Option<bool>) -> ApiResult<Vec<InstalledAppRecord>> {
    off_thread("apps list", move || {
        Ok(apps_inventory(&app, force.unwrap_or(false)))
    })
    .await
}

/// The installed-apps inventory every feature shares: the cached one while it
/// is fresh, otherwise a fast build whose missing sizes a background pass
/// fills in (`apps-updated`). Blocking; call it off the main thread.
fn apps_inventory(app: &AppHandle, forced: bool) -> Vec<InstalledAppRecord> {
    let state = app.state::<AppState>();
    let _building = APPS_LIST_GATE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if !forced && let Some(apps) = state.cached_apps() {
        return apps;
    }
    let generation = state.next_apps_generation();
    let previous_cache = state.load_apps_size_cache();
    let fast = if forced {
        discover_apps_fast_forced(&previous_cache)
    } else {
        discover_apps_fast(&previous_cache)
    };
    let job_cache = if forced {
        AppSizeCache::default()
    } else {
        previous_cache
    };
    let records = fast.records;
    state.store_apps(records.clone());
    if !fast.pending_paths.is_empty() {
        if let Ok(mut job) = APPS_SIZE_JOB.lock() {
            *job = Some(AppsSizeJob {
                generation,
                records: records.clone(),
                pending: fast.pending_paths,
                cache: job_cache,
            });
        }
        start_apps_sizing(app.clone());
    }
    records
}

/// Run the queued size pass on one background thread. A list built while a
/// pass runs replaces the queued job, and the running pass takes it next.
fn start_apps_sizing(app: AppHandle) {
    if APPS_SIZING.load(Ordering::Acquire) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("dustbunny-apps-size".to_owned())
        .spawn(move || {
            loop {
                let Some(running) = InFlight::claim(&APPS_SIZING) else {
                    return;
                };
                while let Some(job) = APPS_SIZE_JOB.lock().ok().and_then(|mut slot| slot.take()) {
                    let AppsSizeJob {
                        generation,
                        mut records,
                        pending,
                        mut cache,
                    } = job;
                    finish_pending_sizes(&mut records, &pending, &mut cache);
                    let state = app.state::<AppState>();
                    state.store_apps_size_cache(cache);
                    if state.apps_generation() == generation
                        && let Some(apps) = state.merge_app_sizes(&records)
                    {
                        let _ = app.emit("apps-updated", &apps);
                    }
                }
                drop(running);
                if APPS_SIZE_JOB.lock().map_or(true, |slot| slot.is_none()) {
                    return;
                }
            }
        });
}

/// Bring the cached inventory in line after an action on one app, keeping
/// every other app and its icon.
fn refresh_cached_app(state: &AppState, app_id: &str, uninstalled: bool) {
    let Some(record) = state.find_cached_app(app_id) else {
        return;
    };
    let mut cache = state.load_apps_size_cache();
    match refresh_app_record(record, &mut cache, uninstalled) {
        Some(record) => state.update_cached_app(&record),
        None => state.remove_cached_app(app_id),
    }
    state.store_apps_size_cache(cache);
}

#[tauri::command]
pub async fn apps_icon(
    app: AppHandle,
    app_id: String,
    size_px: Option<u32>,
) -> ApiResult<Option<String>> {
    off_thread("apps icon", move || {
        let state = app.state::<AppState>();
        let size = size_px.unwrap_or(64).clamp(16, 256);
        let cache_key = format!("{app_id}:{size}");
        if let Ok(cache) = state.app_icons.lock()
            && let Some(cached) = cache.get(&cache_key)
        {
            return Ok(cached.clone());
        }
        let Some(record) = state.find_cached_app(&app_id) else {
            return Ok(None);
        };
        if record.install_path.trim().is_empty() && record.icon_hint.is_none() {
            return Ok(None);
        }
        let icon = crate::app_icon::icon_data_url_for_app(
            Path::new(&record.install_path),
            record.icon_hint.as_deref(),
            size,
        );
        if let Ok(mut cache) = state.app_icons.lock() {
            cache.insert(cache_key, icon.clone());
        }
        Ok(icon)
    })
    .await
}

#[tauri::command]
pub async fn apps_plan(
    app: AppHandle,
    app_id: String,
    mode: AppActionMode,
    selected_paths_b64: Vec<String>,
) -> ApiResult<AppActionPlan> {
    off_thread("apps plan", move || {
        let state = app.state::<AppState>();
        let mut record = state
            .find_cached_app(&app_id)
            .or_else(|| {
                load_apps(&state)
                    .into_iter()
                    .find(|record| record.id == app_id)
            })
            .ok_or_else(|| ApiError {
                code: "not_found".to_owned(),
                message: format!("application {app_id} is not installed"),
            })?;
        if record.sizes_pending {
            let mut size_cache = state.load_apps_size_cache();
            measure_single_app(&mut record, &mut size_cache);
            state.store_apps_size_cache(size_cache);
            state.update_cached_app(&record);
        }
        let plan = Arc::new(plan_app_action(&record, mode, &selected_paths_b64)?);
        if let Ok(mut slot) = state.app_plans.lock() {
            slot.retain(|_, existing| existing.app_id != plan.app_id);
            slot.insert(plan.token.clone(), Arc::clone(&plan));
        }
        Ok((*plan).clone())
    })
    .await
}

fn restore_app_plan(state: &AppState, plan: &Arc<AppActionPlan>) {
    if let Ok(mut slot) = state.app_plans.lock() {
        slot.insert(plan.token.clone(), Arc::clone(plan));
    }
}

#[tauri::command]
pub async fn apps_quit(app: AppHandle, app_id: String) -> ApiResult<InstalledAppRecord> {
    off_thread("apps quit", move || {
        let state = app.state::<AppState>();
        let mut record = match state.find_cached_app(&app_id) {
            Some(cached) => cached,
            None => list_apps()
                .into_iter()
                .find(|record| record.id == app_id)
                .ok_or_else(|| ApiError::from(format!("application {app_id} not found")))?,
        };
        refresh_app_status(&mut record);
        if record.running {
            let _ = quit_app(&record)?;
            refresh_app_status(&mut record);
        }
        state.update_cached_app(&record);
        Ok(record)
    })
    .await
}

#[tauri::command]
pub async fn apps_uninstall_cask(app: AppHandle, app_id: String) -> ApiResult<String> {
    off_thread("apps uninstall cask", move || {
        let state = app.state::<AppState>();
        let mut record = match state.find_cached_app(&app_id) {
            Some(cached) => cached,
            None => list_apps()
                .into_iter()
                .find(|record| record.id == app_id)
                .ok_or_else(|| ApiError::from(format!("application {app_id} not found")))?,
        };
        refresh_app_status(&mut record);
        if record.protected {
            return Err(ApiError::from(format!(
                "{} is a protected system application",
                record.name
            )));
        }
        if record.running {
            return Err(ApiError::from(format!(
                "{} is running; quit it before uninstalling",
                record.name
            )));
        }
        let cask = record.cask_name.as_deref().ok_or_else(|| {
            ApiError::from(format!("{} is not managed by Homebrew Cask", record.name))
        })?;
        let output = uninstall_homebrew_cask(cask)?;
        state.invalidate_cleanup_caches();
        refresh_cached_app(&state, &app_id, true);
        Ok(output)
    })
    .await
}

#[tauri::command]
pub async fn apps_orphaned_leftovers(
    app: AppHandle,
) -> ApiResult<Vec<dustbunny_core::macos_extensions::OrphanedLeftoverGroup>> {
    off_thread("apps orphaned leftovers", move || {
        // Owned paths come from the shared inventory the Apps list already
        // built, instead of discovering every app a second time.
        let apps = apps_inventory(&app, false);
        let env = dustbunny_core::apps::AppEnvironment::discover();
        Ok(dustbunny_core::macos_extensions::discover_orphaned_leftovers_for(&env, &apps))
    })
    .await
}

#[tauri::command]
pub async fn apps_clean_orphaned_leftovers(
    app: AppHandle,
    paths: Vec<String>,
    mode: DeleteMode,
    confirmed: bool,
) -> ApiResult<CleanupResult> {
    off_thread("apps clean orphaned leftovers", move || {
        let state = app.state::<AppState>();
        let env = dustbunny_core::apps::AppEnvironment::discover();
        let user_protected: Vec<std::path::PathBuf> = state
            .settings()
            .protect_user_paths
            .into_iter()
            .map(std::path::PathBuf::from)
            .collect();
        let result = dustbunny_core::macos_extensions::clean_orphaned_leftovers(
            &env,
            &paths,
            mode,
            confirmed,
            &state.store.paths.root,
            &user_protected,
        )?;
        if result.removed > 0 {
            let mode_str = if mode == DeleteMode::Permanent {
                "permanent"
            } else {
                "trash"
            };
            let _ = append_pro_cleanup_journal(
                &state.store.paths.root,
                mode_str,
                "apps_leftovers",
                result.removed,
                result.failed,
                result.bytes,
                &result.finished_at,
            );
        }
        state.invalidate_cleanup_caches();
        Ok(result)
    })
    .await
}

#[tauri::command]
pub async fn apps_extensions_list()
-> ApiResult<Vec<dustbunny_core::macos_extensions::SystemExtensionItem>> {
    off_thread("apps extensions list", || {
        Ok(dustbunny_core::macos_extensions::list_system_extensions())
    })
    .await
}

#[tauri::command]
pub async fn apps_login_items_list()
-> ApiResult<Vec<dustbunny_core::macos_extensions::SystemExtensionItem>> {
    off_thread("apps login items list", || {
        Ok(dustbunny_core::macos_extensions::list_login_items()?)
    })
    .await
}

#[tauri::command]
pub async fn apps_extension_toggle(id: String, enabled: bool) -> ApiResult<()> {
    off_thread("apps extension toggle", move || {
        dustbunny_core::macos_extensions::toggle_system_extension(&id, enabled)?;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn apps_extension_remove(
    app: AppHandle,
    path: String,
    mode: DeleteMode,
    confirmed: bool,
) -> ApiResult<CleanupResult> {
    off_thread("apps extension remove", move || {
        let state = app.state::<AppState>();
        let user_protected: Vec<std::path::PathBuf> = state
            .settings()
            .protect_user_paths
            .into_iter()
            .map(std::path::PathBuf::from)
            .collect();
        let result = dustbunny_core::macos_extensions::remove_system_extension(
            &path,
            mode,
            confirmed,
            &state.store.paths.root,
            &user_protected,
        )?;
        if result.removed > 0 {
            let mode_str = if mode == DeleteMode::Permanent {
                "permanent"
            } else {
                "trash"
            };
            let _ = append_pro_cleanup_journal(
                &state.store.paths.root,
                mode_str,
                "apps_extensions",
                result.removed,
                result.failed,
                result.bytes,
                &result.finished_at,
            );
        }
        state.invalidate_cleanup_caches();
        Ok(result)
    })
    .await
}

#[tauri::command]
pub async fn apps_space_tools_inspect(
    app: AppHandle,
    app_id: String,
) -> ApiResult<dustbunny_core::apps::AppSpaceToolsReport> {
    off_thread("apps space tools inspect", move || {
        let state = app.state::<AppState>();
        let record = match state.find_cached_app(&app_id) {
            Some(cached) => cached,
            None => list_apps()
                .into_iter()
                .find(|record| record.id == app_id)
                .ok_or_else(|| ApiError::from(format!("application {app_id} not found")))?,
        };
        Ok(dustbunny_core::apps::inspect_app_space_tools(&record)?)
    })
    .await
}

#[tauri::command]
pub async fn apps_thin_binaries(
    app: AppHandle,
    app_id: String,
    keep_arch: String,
    confirmed: bool,
) -> ApiResult<dustbunny_core::apps::SpaceToolResult> {
    off_thread("apps thin binaries", move || {
        let state = app.state::<AppState>();
        let mut record = match state.find_cached_app(&app_id) {
            Some(cached) => cached,
            None => list_apps()
                .into_iter()
                .find(|record| record.id == app_id)
                .ok_or_else(|| ApiError::from(format!("application {app_id} not found")))?,
        };
        refresh_app_status(&mut record);
        let result = dustbunny_core::apps::thin_app_binaries(&record, &keep_arch, confirmed)?;
        if result.processed > 0 {
            let _ = append_pro_cleanup_journal(
                &state.store.paths.root,
                "permanent",
                "apps_thin_binaries",
                result.processed,
                result.failed,
                result.bytes_reclaimed,
                &dustbunny_core::now_rfc3339(),
            );
            state.invalidate_cleanup_caches();
            refresh_cached_app(&state, &app_id, false);
        }
        Ok(result)
    })
    .await
}

#[tauri::command]
pub async fn apps_strip_localizations(
    app: AppHandle,
    app_id: String,
    keep_codes: Vec<String>,
    mode: DeleteMode,
    confirmed: bool,
) -> ApiResult<dustbunny_core::apps::SpaceToolResult> {
    off_thread("apps strip localizations", move || {
        let state = app.state::<AppState>();
        let mut record = match state.find_cached_app(&app_id) {
            Some(cached) => cached,
            None => list_apps()
                .into_iter()
                .find(|record| record.id == app_id)
                .ok_or_else(|| ApiError::from(format!("application {app_id} not found")))?,
        };
        refresh_app_status(&mut record);
        let result = dustbunny_core::apps::strip_app_localizations(
            &record,
            &keep_codes,
            mode,
            confirmed,
            &state.store.paths.root,
        )?;
        if result.processed > 0 {
            let mode_str = if mode == DeleteMode::Permanent {
                "permanent"
            } else {
                "trash"
            };
            let _ = append_pro_cleanup_journal(
                &state.store.paths.root,
                mode_str,
                "apps_localizations",
                result.processed,
                result.failed,
                result.bytes_reclaimed,
                &dustbunny_core::now_rfc3339(),
            );
            state.invalidate_cleanup_caches();
            refresh_cached_app(&state, &app_id, false);
        }
        Ok(result)
    })
    .await
}

#[tauri::command]
pub async fn apps_execute(
    app: AppHandle,
    plan_token: String,
    mode: DeleteMode,
    confirmed: bool,
) -> ApiResult<CleanupResult> {
    off_thread("apps execute", move || {
        let state = app.state::<AppState>();
        let plan = state
            .app_plans
            .lock()
            .ok()
            .and_then(|mut slot| slot.remove(&plan_token))
            .ok_or_else(|| ApiError::from("app action plan expired; review again".to_owned()))?;
        match execute_app_plan(&state, &plan, mode, confirmed) {
            Ok(result) => {
                state.invalidate_cleanup_caches();
                refresh_cached_app(&state, &plan.app_id, plan.mode == AppActionMode::Uninstall);
                Ok(result)
            }
            Err(err) => {
                restore_app_plan(&state, &plan);
                Err(ApiError::from(err))
            }
        }
    })
    .await
}

#[tauri::command]
pub async fn apps_execute_batch(
    app: AppHandle,
    plan_tokens: Vec<String>,
    mode: DeleteMode,
    confirmed: bool,
) -> ApiResult<CleanupResult> {
    off_thread("apps execute batch", move || {
        let state = app.state::<AppState>();
        let mut plans = Vec::with_capacity(plan_tokens.len());
        {
            let mut slot = state
                .app_plans
                .lock()
                .map_err(|_| ApiError::from("app plan store lock poisoned".to_owned()))?;
            for token in &plan_tokens {
                match slot.remove(token) {
                    Some(plan) => plans.push(plan),
                    None => {
                        for taken in plans {
                            slot.insert(taken.token.clone(), taken);
                        }
                        return Err(ApiError::from(
                            "app action plan expired; review again".to_owned(),
                        ));
                    }
                }
            }
        }
        match execute_app_plans_batch(&state, &plans, mode, confirmed) {
            Ok(result) => {
                state.invalidate_cleanup_caches();
                for plan in &plans {
                    refresh_cached_app(&state, &plan.app_id, plan.mode == AppActionMode::Uninstall);
                }
                Ok(result)
            }
            Err(err) => {
                for plan in &plans {
                    restore_app_plan(&state, plan);
                }
                Err(ApiError::from(err))
            }
        }
    })
    .await
}

fn execute_app_plans_batch(
    state: &AppState,
    plans: &[Arc<AppActionPlan>],
    mode: DeleteMode,
    confirmed: bool,
) -> dustbunny_core::Result<CleanupResult> {
    let environment = AppEnvironment::discover();
    let mut fallback_inventory: Option<Vec<dustbunny_core::apps::InstalledAppRecord>> = None;
    let mut records = Vec::with_capacity(plans.len());
    for plan in plans {
        let mut record = match state.find_cached_app(&plan.app_id) {
            Some(cached) => cached,
            None => {
                let inventory =
                    fallback_inventory.get_or_insert_with(|| list_apps_with(&environment));
                inventory
                    .iter()
                    .find(|record| record.id == plan.app_id)
                    .cloned()
                    .ok_or_else(|| {
                        dustbunny_core::Error::NotFound(format!("application {}", plan.app_id))
                    })?
            }
        };
        refresh_app_status(&mut record);
        records.push(record);
    }
    let pairs: Vec<(&dustbunny_core::apps::InstalledAppRecord, &AppActionPlan)> =
        records.iter().zip(plans.iter().map(Arc::as_ref)).collect();
    execute_app_actions_batch(
        &environment,
        &pairs,
        mode,
        confirmed,
        &state.store.paths.root,
    )
}

fn execute_app_plan(
    state: &AppState,
    plan: &AppActionPlan,
    mode: DeleteMode,
    confirmed: bool,
) -> dustbunny_core::Result<CleanupResult> {
    let environment = AppEnvironment::discover();
    let mut record = match state.find_cached_app(&plan.app_id) {
        Some(cached) => cached,
        None => list_apps_with(&environment)
            .into_iter()
            .find(|record| record.id == plan.app_id)
            .ok_or_else(|| {
                dustbunny_core::Error::NotFound(format!("application {}", plan.app_id))
            })?,
    };
    refresh_app_status(&mut record);
    execute_app_action(
        &environment,
        &record,
        plan,
        mode,
        confirmed,
        &state.store.paths.root,
    )
}

#[tauri::command]
pub async fn search_scan(
    app: AppHandle,
    scan_id: String,
    query: String,
    limit: Option<usize>,
) -> ApiResult<dustbunny_core::search::SearchResponse> {
    off_thread("scan search", move || {
        let state = app.state::<AppState>();
        let view = state.get_or_load(&scan_id)?;
        let generation = view.search_generation.fetch_add(1, Ordering::AcqRel) + 1;
        let tree = view
            .tree
            .read()
            .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
        dustbunny_core::search::search_tree_until(
            &tree,
            &query,
            limit.unwrap_or(100).clamp(1, 500),
            view.is_remote(),
            &|| view.search_generation.load(Ordering::Acquire) != generation,
        )
        .ok_or_else(superseded)
    })
    .await
}

#[tauri::command]
pub async fn scan_filter(
    app: AppHandle,
    scan_id: String,
    node: NodeId,
    clauses: Vec<dustbunny_core::filter::FilterClause>,
    metric: dustbunny_core::filter::FilterMetric,
    limit: Option<usize>,
) -> ApiResult<dustbunny_core::filter::FilterResponse> {
    off_thread("scan filter", move || {
        let state = app.state::<AppState>();
        let view = state.get_or_load(&scan_id)?;
        let tree = view
            .tree
            .read()
            .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs() as i64)
            .unwrap_or(0);
        Ok(dustbunny_core::filter::filter_subtree(
            &tree,
            node,
            &clauses,
            metric,
            now,
            limit.unwrap_or(2_000).clamp(1, 5_000),
            view.is_remote(),
        ))
    })
    .await
}

#[tauri::command]
pub async fn coverage_get(app: AppHandle, scan_id: String) -> ApiResult<CoverageReport> {
    off_thread("coverage read", move || {
        let state = app.state::<AppState>();
        let view = state.get_or_load(&scan_id)?;
        if let Some(coverage) = view.coverage.lock().ok().and_then(|slot| slot.clone()) {
            return Ok(coverage);
        }
        Err(ApiError::from("coverage is not available yet".to_owned()))
    })
    .await
}

#[tauri::command]
pub async fn history_list(app: AppHandle) -> ApiResult<Vec<HistoryEntry>> {
    off_thread("history list", move || {
        let state = app.state::<AppState>();
        let loaded = state.loaded_live_states();
        let mut mount_cache = std::collections::HashMap::new();
        Ok(state
            .store
            .list()?
            .into_iter()
            .map(|mut meta| {
                dustbunny_core::volumes::stamp_read_only_mounts_cached(
                    &mut meta.roots,
                    &mut mount_cache,
                );
                dustbunny_core::volumes::stamp_read_only_mounts_cached(
                    &mut meta.scope.roots,
                    &mut mount_cache,
                );
                let live = loaded.get(&meta.id);
                if let Some(live) = live {
                    meta.live = live.clone();
                }
                HistoryEntry {
                    available: live.is_some() || state.store.keeps_tree(&meta.id),
                    meta,
                }
            })
            .collect())
    })
    .await
}

#[tauri::command]
pub async fn growth_report(
    app: AppHandle,
    window_days: Option<u32>,
) -> ApiResult<dustbunny_core::growth::GrowthReport> {
    let store = app.state::<AppState>().store.clone();
    let window_days = window_days.unwrap_or(7).clamp(1, 365);
    off_thread("growth report", move || {
        let metas = store.list()?;
        Ok(dustbunny_core::growth::report(&metas, window_days, 5))
    })
    .await
}

#[tauri::command]
pub async fn history_delete(app: AppHandle, scan_id: String) -> ApiResult<()> {
    off_thread("history delete", move || {
        let state = app.state::<AppState>();
        if let Some(view) = state.get_loaded(&scan_id)
            && view.status() == ScanStatus::Scanning
        {
            return Err(ApiError::from(
                "cannot delete a scan while it is running".to_owned(),
            ));
        }
        state.store.delete(&scan_id)?;
        state.remove(&scan_id);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn history_delete_location(app: AppHandle, roots: Vec<String>) -> ApiResult<usize> {
    off_thread("history delete location", move || {
        let state = app.state::<AppState>();
        let key = dustbunny_core::store::location_key(roots.iter().map(String::as_str))
            .ok_or_else(|| ApiError::from("a location needs at least one path".to_owned()))?;
        let scanning = state
            .scans
            .lock()
            .map(|scans| {
                scans.values().any(|view| {
                    view.status() == ScanStatus::Scanning
                        && dustbunny_core::store::location_key(
                            summary_from_view(view, false)
                                .roots
                                .iter()
                                .map(|root| root.display_path.as_str()),
                        )
                        .as_deref()
                            == Some(key.as_str())
                })
            })
            .unwrap_or(false);
        if scanning {
            return Err(ApiError::from(
                "cannot delete a location while it is being scanned".to_owned(),
            ));
        }
        let ids: Vec<String> = state
            .store
            .list()?
            .into_iter()
            .filter(|meta| meta.location_key().as_deref() == Some(key.as_str()))
            .map(|meta| meta.id)
            .collect();
        for id in &ids {
            state.store.delete(id)?;
            state.remove(id);
        }
        Ok(ids.len())
    })
    .await
}

#[tauri::command]
pub async fn history_clear(app: AppHandle) -> ApiResult<usize> {
    off_thread("history clear", move || {
        let state = app.state::<AppState>();
        let metas = state.store.list()?;
        for meta in &metas {
            if let Some(view) = state.get_loaded(&meta.id)
                && view.status() == ScanStatus::Scanning
            {
                return Err(ApiError::from(
                    "cannot clear history while a scan is running".to_owned(),
                ));
            }
        }
        let mut removed = 0;
        for meta in metas {
            state.store.delete(&meta.id)?;
            state.remove(&meta.id);
            removed += 1;
        }
        Ok(removed)
    })
    .await
}

#[tauri::command]
pub async fn history_pin(app: AppHandle, scan_id: String, pinned: bool) -> ApiResult<SnapshotMeta> {
    off_thread("history pin", move || {
        let state = app.state::<AppState>();
        let meta = state.store.set_pinned(&scan_id, pinned)?;
        if let Some(view) = state.get_loaded(&scan_id) {
            view.set_meta(meta.clone());
        }
        Ok(meta)
    })
    .await
}

#[tauri::command]
pub async fn settings_get(app: AppHandle) -> ApiResult<Settings> {
    off_thread("settings read", move || {
        let state = app.state::<AppState>();
        Ok(state.settings())
    })
    .await
}

#[tauri::command]
pub async fn settings_set(app: AppHandle, settings: Settings) -> ApiResult<Settings> {
    off_thread("settings save", move || {
        let state = app.state::<AppState>();
        let prev = state.settings();
        let settings = state.update_settings(|current| {
            let stored = current.clone();
            *current = settings;
            current.keep_run_stamps_from(&stored);
        })?;
        if prev.protect_user_paths != settings.protect_user_paths {
            state.invalidate_cleanup_caches();
        } else if prev.cleanup_large_file_mb != settings.cleanup_large_file_mb
            || prev.cleanup_old_file_days != settings.cleanup_old_file_days
            || prev.cleanup_old_download_days != settings.cleanup_old_download_days
        {
            state.invalidate_cleanup_scan();
        }
        if prev.index_auto_sync != settings.index_auto_sync {
            if settings.index_auto_sync {
                crate::index_live::start(app.clone());
            } else {
                crate::index_live::stop(&state, false);
                let mut status = state.index_status();
                if status.live_state != "off" {
                    status.live_state = "off".to_owned();
                    state.set_index_status(status.clone());
                    let _ = app.emit("index-status", status);
                }
            }
        }
        crate::tray::sync(&app);
        if prev.launch_at_login != settings.launch_at_login
            && let Err(err) = apply_autostart(&app, settings.launch_at_login)
        {
            tracing::warn!(?err, "cannot apply launch at login");
        }
        Ok(settings)
    })
    .await
}

#[tauri::command]
pub fn tray_status(app: AppHandle) -> bool {
    crate::tray::status(&app)
}

#[tauri::command]
pub async fn notifications_status(app: AppHandle) -> ApiResult<String> {
    off_thread("notification status", move || {
        Ok(crate::alerts::notification_status(&app))
    })
    .await
}

#[tauri::command]
pub async fn notification_request_permission(app: AppHandle) -> ApiResult<String> {
    off_thread("notification permission", move || {
        crate::alerts::request_notification_permission(&app)
    })
    .await
}

#[tauri::command]
pub async fn notification_test(app: AppHandle) -> ApiResult<()> {
    off_thread("test notification", move || {
        crate::alerts::send_test_notification(&app)
    })
    .await
}

/// Apply the launch-at-login setting to the OS, creating or removing the login
/// item only when it differs from what the platform already has.
pub fn apply_autostart(app: &AppHandle, enabled: bool) -> ApiResult<bool> {
    use tauri_plugin_autostart::ManagerExt as _;
    let autolaunch = app.autolaunch();
    let current = autolaunch.is_enabled().map_err(autostart_error)?;
    if current != enabled {
        let applied = if enabled {
            autolaunch.enable()
        } else {
            autolaunch.disable()
        };
        applied.map_err(autostart_error)?;
    }
    autolaunch.is_enabled().map_err(autostart_error)
}

fn autostart_error(err: tauri_plugin_autostart::Error) -> ApiError {
    ApiError {
        code: "autostart".to_owned(),
        message: err.to_string(),
    }
}

#[tauri::command]
pub async fn autostart_status(app: AppHandle) -> ApiResult<bool> {
    off_thread("autostart status", move || {
        use tauri_plugin_autostart::ManagerExt as _;
        app.autolaunch().is_enabled().map_err(autostart_error)
    })
    .await
}

#[tauri::command]
pub async fn autostart_set(app: AppHandle, enabled: bool) -> ApiResult<bool> {
    off_thread("autostart set", move || {
        let applied = apply_autostart(&app, enabled)?;
        let state = app.state::<AppState>();
        if state.settings().launch_at_login != applied {
            state.update_settings(|settings| settings.launch_at_login = applied)?;
        }
        Ok(applied)
    })
    .await
}

#[tauri::command]
pub async fn shortcut_status(app: AppHandle) -> ApiResult<ShortcutStatus> {
    off_thread("shortcut status", move || {
        let state = app.state::<AppState>();
        Ok(hotkey::current_status(
            state.settings().global_search_shortcut,
        ))
    })
    .await
}

#[tauri::command]
pub async fn shortcut_set(app: AppHandle, chord: Option<String>) -> ApiResult<ShortcutStatus> {
    off_thread("shortcut set", move || {
        let status = hotkey::apply_shortcut(&app, chord);
        if status.error.is_none() {
            let state = app.state::<AppState>();
            state.update_settings(|settings| {
                settings.global_search_shortcut = status.chord.clone();
            })?;
        }
        Ok(status)
    })
    .await
}

#[tauri::command]
pub async fn shell_integration_status() -> ApiResult<ShellIntegrationStatus> {
    off_thread("shell integration status", move || {
        Ok(shell_integration::status())
    })
    .await
}

#[tauri::command]
pub async fn shell_integration_set(
    app: AppHandle,
    enabled: bool,
) -> ApiResult<ShellIntegrationStatus> {
    off_thread("shell integration set", move || {
        let status = shell_integration::set_enabled(enabled)?;
        let state = app.state::<AppState>();
        state.update_settings(|settings| settings.os_context_menu_enabled = status.enabled)?;
        Ok(status)
    })
    .await
}

#[tauri::command]
pub async fn path_open(path: String) -> ApiResult<()> {
    record_action("open", &path);
    off_thread("open path", move || {
        open::open_path(&PathBuf::from(path)).map_err(ApiError::from)
    })
    .await
}

#[tauri::command]
pub async fn path_reveal(path: String) -> ApiResult<()> {
    record_action("reveal", &path);
    off_thread("reveal path", move || {
        open::reveal_path(&PathBuf::from(path)).map_err(ApiError::from)
    })
    .await
}

#[tauri::command]
pub async fn quick_look(app: AppHandle, paths: Vec<String>, index: usize) -> ApiResult<()> {
    let current = paths
        .get(index)
        .or_else(|| paths.first())
        .cloned()
        .unwrap_or_default();
    record_action("quicklook", &current);
    #[cfg(target_os = "macos")]
    {
        off_thread("quick look", move || {
            let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
            quick_look::present(&app, &paths, index).map_err(ApiError::from)
        })
        .await
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, paths, index);
        Err(ApiError {
            code: "unsupported".to_owned(),
            message: "Quick Look is available on macOS only".to_owned(),
        })
    }
}

#[tauri::command]
pub async fn runtimes_sweep_projects(
    app: AppHandle,
    roots: Option<Vec<String>>,
) -> ApiResult<ProjectSweepResult> {
    off_thread("sweep project artifacts", move || {
        let state = app.state::<AppState>();
        let cancel = Arc::new(AtomicBool::new(false));
        if let Ok(mut slot) = state.project_sweep_cancel.lock()
            && let Some(prev) = slot.replace(cancel.clone())
        {
            prev.store(true, Ordering::Relaxed);
        }
        let search_roots: Vec<PathBuf> = match roots {
            Some(list) if !list.is_empty() => list
                .into_iter()
                .map(PathBuf::from)
                .filter(|p| p.is_dir())
                .collect(),
            _ => {
                let home = dustbunny_core::volumes::home_dir()
                    .ok_or_else(|| ApiError::from("cannot resolve home directory".to_owned()))?;
                default_project_roots(&home)
            }
        };
        let progress_app = app.clone();
        let result = sweep_project_artifacts_with_progress(
            &search_roots,
            Some(&state.runtime_sizes),
            Some(&cancel),
            |progress| {
                let _ = progress_app.emit("project-artifacts-progress", progress);
            },
        );
        if let Ok(mut slot) = state.project_sweep_cancel.lock()
            && slot
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, &cancel))
        {
            *slot = None;
        }
        Ok(result)
    })
    .await
}

#[tauri::command]
pub fn runtimes_cancel_project_sweep(state: State<'_, AppState>) -> bool {
    if let Ok(slot) = state.project_sweep_cancel.lock()
        && let Some(flag) = slot.as_ref()
    {
        flag.store(true, Ordering::Relaxed);
        return true;
    }
    false
}

/// Drop the cached artifact sizes a cleanup removed. A rejected or failed
/// cleanup leaves every measured folder in place, so the cache stays valid.
fn invalidate_removed_project_sizes(
    sizes: &dustbunny_core::runtimes::SharedSizeCache,
    removed: usize,
    targets: &[PathBuf],
) {
    if removed == 0 {
        return;
    }
    if let Ok(mut sizes) = sizes.lock() {
        sizes.remove_under(targets);
    }
}

#[tauri::command]
pub async fn runtimes_clean_project_artifacts(
    app: AppHandle,
    paths: Vec<String>,
    mode: DeleteMode,
    confirmed: bool,
) -> ApiResult<CleanupResult> {
    off_thread("clean project artifacts", move || {
        let state = app.state::<AppState>();
        let home = dustbunny_core::volumes::home_dir()
            .ok_or_else(|| ApiError::from("cannot resolve home directory".to_owned()))?;
        let user_protected: Vec<PathBuf> = state
            .settings()
            .protect_user_paths
            .into_iter()
            .map(PathBuf::from)
            .collect();
        let target_paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
        let result = clean_project_artifacts(
            &target_paths,
            &[home],
            mode,
            confirmed,
            &state.store.paths.root,
            &user_protected,
        )
        .map_err(ApiError::from)?;
        if result.removed > 0 {
            invalidate_removed_project_sizes(&state.runtime_sizes, result.removed, &target_paths);
            let mode_str = if mode == DeleteMode::Permanent {
                "permanent"
            } else {
                "trash"
            };
            let _ = append_pro_cleanup_journal(
                &state.store.paths.root,
                mode_str,
                "project_artifacts",
                result.removed,
                result.failed,
                result.bytes,
                &result.finished_at,
            );
            state.invalidate_cleanup_caches();
        }
        Ok(result)
    })
    .await
}

#[tauri::command]
pub async fn trash_open() -> ApiResult<()> {
    off_thread("open trash", move || {
        open::open_trash().map_err(ApiError::from)
    })
    .await
}

#[tauri::command]
pub async fn trash_info() -> ApiResult<TrashInfo> {
    off_thread("trash info", move || Ok(trash_ops::inspect_trash())).await
}

#[tauri::command]
pub async fn trash_overview() -> ApiResult<TrashOverview> {
    off_thread("trash overview", move || {
        Ok(trash_ops::inspect_trash_overview())
    })
    .await
}

#[tauri::command]
pub async fn trash_restore(
    app: AppHandle,
    path_b64: String,
    destination_override: Option<String>,
) -> ApiResult<TrashRestoreResult> {
    off_thread("trash restore", move || {
        let dest = destination_override.as_deref().map(Path::new);
        let result = trash_ops::restore_trash_entry(&path_b64, dest).map_err(ApiError::from)?;
        app.state::<AppState>().invalidate_cleanup_caches();
        Ok(result)
    })
    .await
}

#[tauri::command]
pub async fn trash_delete(
    app: AppHandle,
    paths_b64: Vec<String>,
    confirmed: bool,
) -> ApiResult<CleanupResult> {
    off_thread("trash delete", move || {
        if !confirmed {
            return Err(ApiError {
                code: "confirmation_required".to_owned(),
                message: "deleting from the Trash requires explicit confirmation".to_owned(),
            });
        }
        let result = trash_ops::delete_trash_entries(&paths_b64);
        let state = app.state::<AppState>();
        let entry = json!({
            "at": result.finished_at,
            "scan_id": "",
            "token": "",
            "items": [],
            "mode": "permanent",
            "removed": result.removed,
            "failed": result.failed,
            "bytes": result.bytes,
            "errors": result.errors,
        });
        if let Err(err) = append_journal_line(&state.store.paths.root, &entry) {
            tracing::warn!(?err, "cannot write trash delete journal entry");
        }
        state.invalidate_cleanup_caches();
        Ok(result)
    })
    .await
}

#[tauri::command]
pub async fn trash_empty(app: AppHandle, confirmed: bool) -> ApiResult<TrashEmptyResult> {
    trash_empty_volume(app, None, confirmed).await
}

#[tauri::command]
pub async fn trash_empty_volume(
    app: AppHandle,
    volume_mount: Option<String>,
    confirmed: bool,
) -> ApiResult<TrashEmptyResult> {
    off_thread("empty trash", move || {
        if !confirmed {
            return Err(ApiError {
                code: "confirmation_required".to_owned(),
                message: "emptying Trash requires explicit confirmation".to_owned(),
            });
        }
        let result = trash_ops::empty_trash_volume(volume_mount.as_deref())?;
        let state = app.state::<AppState>();
        if let Err(err) = append_trash_empty_journal(&state.store.paths.root, &result) {
            tracing::warn!(?err, "cannot write trash empty journal entry");
        }
        state.invalidate_cleanup_caches();
        Ok(result)
    })
    .await
}

/// Set while the background junk size pass runs.
static DOMAIN_SIZING: AtomicBool = AtomicBool::new(false);
/// Junk lists still waiting for their sizes, at most one per
/// `include_system_wide` value; a pass picks them up.
static DOMAIN_SIZE_JOBS: Mutex<Vec<DomainSizeJob>> = Mutex::new(Vec::new());

struct DomainSizeJob {
    include_system_wide: bool,
    generation: u64,
    scan: DomainCleanerScan,
    pending: Vec<PathBuf>,
}

#[derive(Clone, Serialize)]
struct DomainCleanersUpdated {
    include_system_wide: bool,
    scan: DomainCleanerScan,
}

/// List App & System Junk at once from cached folder sizes. Folders that
/// changed or were never measured come back with `sizes_pending` and their
/// last known size, and a background pass measures them and emits
/// `domain-cleaners-updated`, the way the Apps page sizes apps.
#[tauri::command]
pub async fn domain_cleaners_scan(
    app: AppHandle,
    include_system_wide: bool,
    force: Option<bool>,
) -> ApiResult<DomainCleanerScan> {
    let app_for_sizes = app.clone();
    off_thread("domain cleaners scan", move || {
        let state = app.state::<AppState>();
        let generation = state.domain_generation[usize::from(include_system_wide)]
            .fetch_add(1, Ordering::SeqCst)
            + 1;
        let cache = state.load_domain_size_cache();
        let fast = scan_domain_cleaners_fast(include_system_wide, &cache, force.unwrap_or(false));
        if !fast.pending_paths.is_empty() {
            if let Ok(mut jobs) = DOMAIN_SIZE_JOBS.lock()
                && !jobs.iter().any(|job| {
                    job.include_system_wide == include_system_wide && job.generation > generation
                })
            {
                jobs.retain(|job| job.include_system_wide != include_system_wide);
                jobs.push(DomainSizeJob {
                    include_system_wide,
                    generation,
                    scan: fast.scan.clone(),
                    pending: fast.pending_paths,
                });
            }
            start_domain_sizing(app_for_sizes);
        }
        Ok(fast.scan)
    })
    .await
}

/// Run queued junk size passes on one background thread. A list built while
/// a pass runs replaces its queued job, and the running pass takes it next.
fn start_domain_sizing(app: AppHandle) {
    if DOMAIN_SIZING.load(Ordering::Acquire) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("dustbunny-junk-size".to_owned())
        .spawn(move || {
            loop {
                let Some(running) = InFlight::claim(&DOMAIN_SIZING) else {
                    return;
                };
                while let Some(job) = DOMAIN_SIZE_JOBS.lock().ok().and_then(|mut jobs| jobs.pop()) {
                    let DomainSizeJob {
                        include_system_wide,
                        generation,
                        mut scan,
                        pending,
                    } = job;
                    let state = app.state::<AppState>();
                    let mut cache = state.load_domain_size_cache();
                    finish_domain_sizes(&mut scan, &pending, &mut cache);
                    state.store_domain_size_cache(cache);
                    let current = state.domain_generation[usize::from(include_system_wide)]
                        .load(Ordering::SeqCst);
                    if current == generation {
                        let _ = app.emit(
                            "domain-cleaners-updated",
                            DomainCleanersUpdated {
                                include_system_wide,
                                scan,
                            },
                        );
                    }
                }
                drop(running);
                if DOMAIN_SIZE_JOBS.lock().map_or(true, |jobs| jobs.is_empty()) {
                    return;
                }
            }
        });
}

#[tauri::command]
pub async fn domain_cleaners_execute(
    app: AppHandle,
    selections: Vec<DomainCleanSelection>,
    permanent: bool,
    confirmed: bool,
) -> ApiResult<DomainCleanResult> {
    off_thread("domain cleaners execute", move || {
        if !confirmed {
            return Err(ApiError {
                code: "confirmation_required".to_owned(),
                message: "executing domain cleanup requires confirmation".to_owned(),
            });
        }
        let state = app.state::<AppState>();
        let user_protected: Vec<PathBuf> = state
            .settings()
            .protect_user_paths
            .into_iter()
            .map(PathBuf::from)
            .collect();
        let result = execute_domain_clean(
            &selections,
            permanent,
            &state.store.paths.root,
            &user_protected,
        )
        .map_err(ApiError::from)?;
        if result.cleaned > 0 {
            let mode = if permanent { "permanent" } else { "trash" };
            let _ = append_pro_cleanup_journal(
                &state.store.paths.root,
                mode,
                "domain_cleaners",
                result.cleaned,
                result.failed,
                result.bytes_reclaimed,
                &result.finished_at,
            );
            state.invalidate_cleanup_caches();
        }
        Ok(result)
    })
    .await
}

#[tauri::command]
pub async fn hygiene_rule_preview(
    app: AppHandle,
    rule: HygieneRule,
) -> ApiResult<HygieneRulePreview> {
    off_thread("hygiene rule preview", move || {
        let state = app.state::<AppState>();
        let user_protected: Vec<PathBuf> = state
            .settings()
            .protect_user_paths
            .into_iter()
            .map(PathBuf::from)
            .collect();
        evaluate_hygiene_rule(
            &rule,
            &state.store.paths.root,
            &user_protected,
            dustbunny_core::automation::now_unix(),
        )
        .map_err(ApiError::from)
    })
    .await
}

#[tauri::command]
pub async fn hygiene_rule_run(
    app: AppHandle,
    rule: HygieneRule,
    dry_run: bool,
) -> ApiResult<HygieneRuleRunResult> {
    off_thread("hygiene rule run", move || {
        let state = app.state::<AppState>();
        run_hygiene_rule_now(&state, &rule, dry_run)
    })
    .await
}

fn run_hygiene_rule_now(
    state: &AppState,
    rule: &HygieneRule,
    dry_run: bool,
) -> ApiResult<HygieneRuleRunResult> {
    // The manual run and the scheduled pass share one rule set; both walking
    // the same folder would trash one set of files twice.
    let _running = if dry_run {
        None
    } else {
        Some(
            InFlight::claim(&state.hygiene_running).ok_or_else(|| ApiError {
                code: "busy".to_owned(),
                message: "a hygiene rule run is already in progress".to_owned(),
            })?,
        )
    };
    let user_protected: Vec<PathBuf> = state
        .settings()
        .protect_user_paths
        .into_iter()
        .map(PathBuf::from)
        .collect();
    let now = dustbunny_core::automation::now_unix();
    let result = execute_hygiene_rule(rule, &state.store.paths.root, &user_protected, dry_run, now)
        .map_err(ApiError::from)?;
    if !dry_run && result.trashed > 0 {
        let _ = append_pro_cleanup_journal(
            &state.store.paths.root,
            "trash",
            &format!("rule:{}", rule.id),
            result.trashed,
            result.failed,
            result.bytes,
            &result.ran_at,
        );
        let _ = state.update_settings(|settings| {
            if let Some(existing) = settings.hygiene_rules.iter_mut().find(|r| r.id == rule.id) {
                existing.last_run_at = Some(now);
            }
        });
        state.invalidate_cleanup_caches();
    }
    Ok(result)
}

#[tauri::command]
pub async fn scheduled_scan_run_now(app: AppHandle) -> ApiResult<SnapshotMeta> {
    off_thread("scheduled scan", move || run_scheduled_scan_sync(&app)).await
}

/// Clears an in-flight flag when the job holding it ends, however it ends.
pub(crate) struct InFlight<'a>(&'a AtomicBool);

impl<'a> InFlight<'a> {
    pub(crate) fn claim(flag: &'a AtomicBool) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self(flag))
    }
}

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Run the scheduled scan once. The run is stamped when it starts, so a scan
/// that fails waits for its next slot instead of retrying every minute, and it
/// uses half the workers so it stays out of the way of whatever the user does.
pub fn run_scheduled_scan_sync(app: &AppHandle) -> ApiResult<SnapshotMeta> {
    let state = app.state::<AppState>();
    let Some(_running) = InFlight::claim(&state.scheduled_scan_running) else {
        return Err(ApiError {
            code: "busy".to_owned(),
            message: "a scheduled scan is already running".to_owned(),
        });
    };
    let settings = state
        .update_settings(|settings| {
            settings.scheduled_scan.last_run_at = Some(dustbunny_core::automation::now_unix());
        })
        .map_err(ApiError::from)?;
    let roots: Vec<PathBuf> = if settings.scheduled_scan.roots.is_empty() {
        vec![
            dustbunny_core::volumes::home_dir()
                .ok_or_else(|| ApiError::from("cannot resolve home directory".to_owned()))?,
        ]
    } else {
        settings
            .scheduled_scan
            .roots
            .iter()
            .map(PathBuf::from)
            .filter(|p| p.exists())
            .collect()
    };
    if roots.is_empty() {
        return Err(ApiError::from(
            "no valid roots configured for scheduled scan".to_owned(),
        ));
    }
    let mut options = settings.to_scan_options();
    options.live_updates = false;
    options.workers = (options.workers / 2).max(1);
    let request = ScanRequest { roots, options };
    let prepared = prepare_scan(request).map_err(ApiError::from)?;
    let outcome = run_scan(&prepared, |_| {}).map_err(ApiError::from)?;
    let finished = dustbunny_core::now_rfc3339();
    let meta = state
        .store
        .save_record(&prepared, &outcome, &finished)
        .map_err(ApiError::from)?;
    let _ = app.emit("scheduled-scan-finished", &meta);
    crate::alerts::check_growth_after_scan(app, &meta);
    Ok(meta)
}

pub(crate) fn append_pro_cleanup_journal(
    data_root: &Path,
    mode: &str,
    scan_id: &str,
    removed: usize,
    failed: usize,
    bytes: u64,
    at: &str,
) -> std::io::Result<()> {
    let entry = json!({
        "at": at,
        "scan_id": scan_id,
        "token": "",
        "items": [],
        "mode": mode,
        "removed": removed,
        "failed": failed,
        "bytes": bytes,
        "errors": [],
    });
    append_journal_line(data_root, &entry)
}

fn append_trash_empty_journal(data_root: &Path, result: &TrashEmptyResult) -> std::io::Result<()> {
    let entry = json!({
        "at": result.finished_at,
        "scan_id": "",
        "token": "",
        "items": [],
        "mode": "trash_empty",
        "removed": result.removed,
        "failed": 0,
        "bytes": result.bytes,
        "errors": [],
    });
    append_journal_line(data_root, &entry)
}

/// Serialises journal appends within the process.
static CLEANUP_JOURNAL_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Append one journal entry as a single write. A formatted write can reach the
/// file in several pieces, which interleave with another cleanup's entry.
pub(crate) fn append_journal_line(
    data_root: &Path,
    entry: &serde_json::Value,
) -> std::io::Result<()> {
    use std::io::Write;

    let dir = data_root.join("cleanup");
    std::fs::create_dir_all(&dir)?;
    let mut line = entry.to_string();
    line.push('\n');
    let _guard = CLEANUP_JOURNAL_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("journal.jsonl"))?;
    file.write_all(line.as_bytes())
}

/// A stop is not a failure: a scan canceled before it produced a result ends
/// as canceled with no error, everything else fails with its kind's code.
fn scan_error_outcome(err: &Error) -> (ScanStatus, Option<(&'static str, String)>) {
    match err.kind() {
        ErrorKind::Canceled => (ScanStatus::Canceled, None),
        kind => (ScanStatus::Failed, Some((kind.code(), err.to_string()))),
    }
}

fn summary_from_view(view: &ScanView, saved: bool) -> ScanSummary {
    let prepared = view.prepared.lock().ok().and_then(|slot| slot.clone());
    let progress = view.progress.lock().ok().and_then(|slot| slot.clone());
    let meta = view.meta.lock().ok().and_then(|slot| slot.clone());
    let roots = view.scope_roots();
    let totals = view_totals(view, progress.as_ref());
    let coverage_summary = meta.as_ref().map(|meta| meta.coverage.clone());
    let live = view.live();
    ScanSummary {
        id: view.id.clone(),
        status: view.status(),
        roots,
        progress,
        totals,
        meta: meta.clone(),
        coverage_summary,
        error: view.error(),
        error_code: view.error_code(),
        live,
        saved: saved && meta.is_some(),
        created_at: meta
            .as_ref()
            .map(|meta| meta.created_at.clone())
            .or_else(|| {
                prepared.as_ref().map(|prepared| {
                    prepared
                        .started_at
                        .format(&time::format_description::well_known::Rfc3339)
                        .unwrap_or_else(|_| dustbunny_core::now_rfc3339())
                })
            }),
        origin: meta
            .as_ref()
            .map(|meta| meta.origin.clone())
            .or_else(|| prepared.as_ref().map(|prepared| prepared.origin.clone()))
            .unwrap_or_default(),
    }
}

/// The tree's totals without waiting on its lock: a summary is polled while a
/// scan or a live batch writes, and a reader queued behind that writer would
/// park every other command with it. A busy tree answers with the last totals
/// read, or the scan's progress.
fn view_totals(view: &ScanView, progress: Option<&ScanProgress>) -> Totals {
    if let Ok(tree) = view.tree.try_read() {
        let totals = Totals::from(&*tree);
        if let Ok(mut slot) = view.known_totals.lock() {
            *slot = Some((totals.logical, totals.allocated, totals.files, totals.dirs));
        }
        return totals;
    }
    let known = view.known_totals.lock().ok().and_then(|slot| *slot);
    match (progress, known) {
        (Some(progress), _) if view.status() == ScanStatus::Scanning => Totals {
            logical: progress.logical,
            allocated: progress.allocated,
            files: progress.total_files,
            dirs: progress.total_dirs,
        },
        (_, Some((logical, allocated, files, dirs))) => Totals {
            logical,
            allocated,
            files,
            dirs,
        },
        _ => view
            .tree
            .read()
            .map(|tree| Totals::from(&*tree))
            .unwrap_or(Totals {
                logical: 0,
                allocated: 0,
                files: 0,
                dirs: 0,
            }),
    }
}

fn kind_label(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Directory => "dir",
        EntryKind::File => "file",
        EntryKind::Symlink => "symlink",
        EntryKind::Other => "other",
    }
}

fn node_summary(tree: &Tree, id: NodeId, posix: bool) -> NodeSummary {
    let node = &tree.nodes[id as usize];
    NodeSummary {
        id,
        parent_id: node.parent,
        name: if id == tree.root_id {
            String::new()
        } else {
            tree.name(id)
        },
        path: if id == tree.root_id {
            String::new()
        } else {
            tree.display_path_for(id, posix)
        },
        kind: kind_label(node.kind),
        size: node.size,
        allocated: node.allocated,
        mtime: node.mtime,
        file_count: node.file_count,
        dir_count: node.dir_count,
        flags: node.flags,
        is_dir: node.kind == EntryKind::Directory,
        is_root: tree.is_root(id),
    }
}

/// Join a page's parent path and a row's name without rebuilding the row's
/// whole ancestor chain. The virtual root has no path, so its children keep
/// their own absolute scan root name.
fn child_path(parent_path: &str, name: &str, id: NodeId, tree: &Tree, posix: bool) -> String {
    if parent_path.is_empty() {
        return tree.display_path_for(id, posix);
    }
    let separator = if posix || !cfg!(windows) { '/' } else { '\\' };
    let mut path = String::with_capacity(parent_path.len() + name.len() + 1);
    path.push_str(parent_path);
    if !parent_path.ends_with(separator) {
        path.push(separator);
    }
    path.push_str(name);
    path
}

fn node_row(tree: &Tree, parent_path: &str, id: NodeId, posix: bool) -> NodeRow {
    let node = &tree.nodes[id as usize];
    let name = tree.name(id);
    NodeRow {
        id,
        path: child_path(parent_path, &name, id, tree, posix),
        name,
        kind: kind_label(node.kind),
        size: node.size,
        allocated: node.allocated,
        mtime: node.mtime,
        file_count: node.file_count,
        flags: node.flags,
        is_dir: node.kind == EntryKind::Directory,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_layout_node(
    tree: &Tree,
    id: NodeId,
    depth: u32,
    max_children: usize,
    sort: ChildSort,
    budget: &mut usize,
    truncated: &mut bool,
) -> LayoutNode {
    let node = &tree.nodes[id as usize];
    let mut children = Vec::new();
    if depth > 0 && node.kind == EntryKind::Directory && *budget > 0 {
        let total = tree.child_count(id);
        let capacity = if total > max_children {
            max_children.saturating_sub(1)
        } else {
            total
        };
        let ranked = tree.top_children(id, sort, capacity.min(*budget).max(1));
        let mut shown_count = 0usize;
        let mut shown_size = 0u64;
        let mut shown_allocated = 0u64;
        let mut shown_files = 0u32;
        for child in ranked {
            if *budget == 0 {
                *truncated = true;
                break;
            }
            if shown_count >= capacity {
                break;
            }
            *budget -= 1;
            shown_count += 1;
            let child_node = &tree.nodes[child as usize];
            shown_size = shown_size.saturating_add(child_node.size);
            shown_allocated = shown_allocated.saturating_add(child_node.allocated);
            shown_files = shown_files.saturating_add(child_node.file_count);
            children.push(build_layout_node(
                tree,
                child,
                depth - 1,
                max_children,
                sort,
                budget,
                truncated,
            ));
        }
        if total > shown_count {
            let hidden = (total - shown_count) as u32;
            let other = LayoutNode {
                id: u32::MAX - 1,
                name: String::new(),
                kind: "other",
                size: node.size.saturating_sub(shown_size),
                allocated: node.allocated.saturating_sub(shown_allocated),
                mtime: 0,
                file_count: node.file_count.saturating_sub(shown_files),
                dir_count: 0,
                flags: 0,
                is_dir: false,
                is_other: true,
                other_count: hidden,
                ext_group: None,
                children: Vec::new(),
            };
            children.push(other);
            *truncated = true;
        }
    }
    LayoutNode {
        id,
        name: if id == tree.root_id {
            String::new()
        } else {
            tree.name(id)
        },
        kind: kind_label(node.kind),
        size: node.size,
        allocated: node.allocated,
        mtime: node.mtime,
        file_count: node.file_count,
        dir_count: node.dir_count,
        flags: node.flags,
        is_dir: node.kind == EntryKind::Directory,
        is_other: false,
        other_count: 0,
        ext_group: None,
        children,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_ext_layout_node(
    tree: &Tree,
    id: NodeId,
    depth: u32,
    max_children: usize,
    by_logical: bool,
    budget: &mut usize,
    truncated: &mut bool,
    ext_totals: &std::collections::HashMap<NodeId, ExtSubtreeTotals>,
) -> LayoutNode {
    let node = &tree.nodes[id as usize];
    let totals = ext_totals.get(&id).copied().unwrap_or_default();
    let mut children = Vec::new();
    if depth > 0 && node.kind == EntryKind::Directory && *budget > 0 {
        let mut ranked: Vec<NodeId> = tree
            .children(id)
            .iter()
            .copied()
            .filter(|child| !tree.nodes[*child as usize].dead && ext_totals.contains_key(child))
            .collect();
        ranked.sort_by(|left, right| {
            let a = ext_totals.get(left).copied().unwrap_or_default();
            let b = ext_totals.get(right).copied().unwrap_or_default();
            let a_key = if by_logical { a.logical } else { a.allocated };
            let b_key = if by_logical { b.logical } else { b.allocated };
            b_key
                .cmp(&a_key)
                .then_with(|| b.files.cmp(&a.files))
                .then_with(|| tree.name(*left).cmp(&tree.name(*right)))
        });
        let total = ranked.len();
        let capacity = if total > max_children {
            max_children.saturating_sub(1)
        } else {
            total
        };
        let mut shown_count = 0usize;
        let mut shown_size = 0u64;
        let mut shown_allocated = 0u64;
        let mut shown_files = 0u32;
        for child in ranked {
            if *budget == 0 {
                *truncated = true;
                break;
            }
            if shown_count >= capacity {
                break;
            }
            *budget -= 1;
            shown_count += 1;
            let child_totals = ext_totals.get(&child).copied().unwrap_or_default();
            shown_size = shown_size.saturating_add(child_totals.logical);
            shown_allocated = shown_allocated.saturating_add(child_totals.allocated);
            shown_files = shown_files.saturating_add(child_totals.files);
            children.push(build_ext_layout_node(
                tree,
                child,
                depth - 1,
                max_children,
                by_logical,
                budget,
                truncated,
                ext_totals,
            ));
        }
        if total > shown_count {
            let hidden = (total - shown_count) as u32;
            children.push(LayoutNode {
                id: u32::MAX - 1,
                name: String::new(),
                kind: "other",
                size: totals.logical.saturating_sub(shown_size),
                allocated: totals.allocated.saturating_sub(shown_allocated),
                mtime: 0,
                file_count: totals.files.saturating_sub(shown_files),
                dir_count: 0,
                flags: 0,
                is_dir: false,
                is_other: true,
                other_count: hidden,
                ext_group: None,
                children: Vec::new(),
            });
            *truncated = true;
        }
    }
    LayoutNode {
        id,
        name: if id == tree.root_id {
            String::new()
        } else {
            tree.name(id)
        },
        kind: kind_label(node.kind),
        size: totals.logical,
        allocated: totals.allocated,
        mtime: node.mtime,
        file_count: totals.files,
        dir_count: totals.dirs,
        flags: node.flags,
        is_dir: node.kind == EntryKind::Directory,
        is_other: false,
        other_count: 0,
        ext_group: None,
        children,
    }
}

const EXT_GROUP_ID_BASE: NodeId = 0x7000_0000;

#[allow(clippy::too_many_arguments)]
fn build_extensions_overview_layout_node(
    tree: &Tree,
    focus_id: NodeId,
    groups: &[ExtensionGroupFiles],
    depth: u32,
    max_children: usize,
    budget: &mut usize,
    truncated: &mut bool,
) -> LayoutNode {
    let focus_node = &tree.nodes[focus_id as usize];
    let mut total_size = 0u64;
    let mut total_allocated = 0u64;
    let mut total_files = 0u32;
    for group in groups {
        total_size = total_size.saturating_add(group.logical);
        total_allocated = total_allocated.saturating_add(group.allocated);
        total_files = total_files.saturating_add(group.file_count as u32);
    }

    let mut children = Vec::new();
    if depth > 0 && *budget > 0 {
        let total_groups = groups.len();
        let capacity = if total_groups > max_children {
            max_children.saturating_sub(1)
        } else {
            total_groups
        };
        let mut shown_groups = 0usize;
        let mut shown_size = 0u64;
        let mut shown_allocated = 0u64;
        let mut shown_files = 0u32;

        for (index, group) in groups.iter().enumerate() {
            if *budget == 0 {
                *truncated = true;
                break;
            }
            if shown_groups >= capacity {
                break;
            }
            *budget -= 1;
            shown_groups += 1;
            shown_size = shown_size.saturating_add(group.logical);
            shown_allocated = shown_allocated.saturating_add(group.allocated);
            shown_files = shown_files.saturating_add(group.file_count as u32);

            let mut file_children = Vec::new();
            if depth >= 2 && *budget > 0 {
                let file_total = group.file_count as usize;
                let file_cap = if file_total > max_children {
                    max_children.saturating_sub(1)
                } else {
                    file_total
                };
                let mut shown_file_count = 0usize;
                let mut shown_file_size = 0u64;
                let mut shown_file_allocated = 0u64;
                for &file_id in &group.files {
                    if *budget == 0 {
                        *truncated = true;
                        break;
                    }
                    if shown_file_count >= file_cap {
                        break;
                    }
                    *budget -= 1;
                    shown_file_count += 1;
                    let file_node = &tree.nodes[file_id as usize];
                    shown_file_size = shown_file_size.saturating_add(file_node.size);
                    shown_file_allocated = shown_file_allocated.saturating_add(file_node.allocated);
                    file_children.push(LayoutNode {
                        id: file_id,
                        name: tree.name(file_id),
                        kind: kind_label(file_node.kind),
                        size: file_node.size,
                        allocated: file_node.allocated,
                        mtime: file_node.mtime,
                        file_count: 1,
                        dir_count: 0,
                        flags: file_node.flags,
                        is_dir: false,
                        is_other: false,
                        other_count: 0,
                        ext_group: None,
                        children: Vec::new(),
                    });
                }
                if file_total > shown_file_count {
                    file_children.push(LayoutNode {
                        id: u32::MAX - 1,
                        name: String::new(),
                        kind: "other",
                        size: group.logical.saturating_sub(shown_file_size),
                        allocated: group.allocated.saturating_sub(shown_file_allocated),
                        mtime: 0,
                        file_count: (file_total - shown_file_count) as u32,
                        dir_count: 0,
                        flags: 0,
                        is_dir: false,
                        is_other: true,
                        other_count: (file_total - shown_file_count) as u32,
                        ext_group: None,
                        children: Vec::new(),
                    });
                    *truncated = true;
                }
            }

            children.push(LayoutNode {
                id: EXT_GROUP_ID_BASE.saturating_add(index as u32),
                name: if group.ext.is_empty() {
                    "(no extension)".to_owned()
                } else {
                    format!(".{}", group.ext)
                },
                kind: "dir",
                size: group.logical,
                allocated: group.allocated,
                mtime: 0,
                file_count: group.file_count as u32,
                dir_count: 0,
                flags: 0,
                is_dir: true,
                is_other: false,
                other_count: 0,
                ext_group: Some(group.ext.clone()),
                children: file_children,
            });
        }

        if total_groups > shown_groups {
            let hidden = (total_groups - shown_groups) as u32;
            children.push(LayoutNode {
                id: u32::MAX - 1,
                name: String::new(),
                kind: "other",
                size: total_size.saturating_sub(shown_size),
                allocated: total_allocated.saturating_sub(shown_allocated),
                mtime: 0,
                file_count: total_files.saturating_sub(shown_files),
                dir_count: 0,
                flags: 0,
                is_dir: false,
                is_other: true,
                other_count: hidden,
                ext_group: None,
                children: Vec::new(),
            });
            *truncated = true;
        }
    }

    LayoutNode {
        id: focus_id,
        name: if focus_id == tree.root_id {
            String::new()
        } else {
            tree.name(focus_id)
        },
        kind: kind_label(focus_node.kind),
        size: total_size,
        allocated: total_allocated,
        mtime: focus_node.mtime,
        file_count: total_files,
        dir_count: focus_node.dir_count,
        flags: focus_node.flags,
        is_dir: focus_node.kind == EntryKind::Directory,
        is_other: false,
        other_count: 0,
        ext_group: None,
        children,
    }
}

trait ScanRequestExt {
    fn with_options(self, options: ScanOptions) -> Self;
}

impl ScanRequestExt for ScanRequest {
    fn with_options(mut self, options: ScanOptions) -> Self {
        self.options = options;
        self
    }
}

fn append_cleanup_journal(
    data_root: &Path,
    mode: &str,
    plan: &CleanupPlan,
    result: &CleanupResult,
) -> std::io::Result<()> {
    let entry = json!({
        "at": dustbunny_core::now_rfc3339(),
        "scan_id": plan.scan_id,
        "token": plan.token,
        "items": plan.items,
        "mode": mode,
        "removed": result.removed,
        "failed": result.failed,
        "bytes": result.bytes,
        "errors": result.errors,
    });
    append_journal_line(data_root, &entry)
}

#[derive(Debug, Serialize)]
pub struct DevWindowInfo {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
    pub visible: bool,
    pub theme: Option<String>,
    pub scale_factor: f64,
}

/// One entry per caller holding the quit guard. A page that starts destructive
/// work adds its key and removes it when it finishes, so an unrelated page
/// finishing cannot release someone else's hold.
#[derive(Default)]
struct BusyHolders {
    keys: std::collections::BTreeSet<String>,
}

impl BusyHolders {
    fn set(&mut self, key: &str, busy: bool) {
        if busy {
            self.keys.insert(key.to_owned());
        } else {
            self.keys.remove(key);
        }
    }

    fn is_busy(&self) -> bool {
        !self.keys.is_empty()
    }

    fn clear(&mut self) {
        self.keys.clear();
    }
}

static BUSY: Mutex<BusyHolders> = Mutex::new(BusyHolders {
    keys: std::collections::BTreeSet::new(),
});

fn busy_holders() -> std::sync::MutexGuard<'static, BusyHolders> {
    BUSY.lock().unwrap_or_else(|err| err.into_inner())
}

/// Destructive work is in flight; quitting now would stop it mid-way. The key
/// names the caller holding it, so only that caller can release it.
#[tauri::command]
pub fn set_busy(key: String, busy: bool) -> ApiResult<()> {
    busy_holders().set(&key, busy);
    Ok(())
}

pub fn is_busy() -> bool {
    busy_holders().is_busy()
}

/// Release every hold: quitting cannot be stopped by a page that never
/// finished its own destructive work.
pub fn clear_busy() {
    busy_holders().clear();
}

#[tauri::command]
pub fn quit_now(app: AppHandle) -> ApiResult<()> {
    clear_busy();
    app.exit(0);
    Ok(())
}

fn require_e2e() -> ApiResult<()> {
    if cfg!(feature = "e2e-testing") {
        Ok(())
    } else {
        Err(ApiError {
            code: "e2e".to_owned(),
            message: "this command is only available with the e2e-testing feature".to_owned(),
        })
    }
}

/// OS-level side effects the native probe can observe, in order.
#[cfg(feature = "e2e-testing")]
static ACTION_LOG: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

fn record_action(kind: &str, path: &str) {
    #[cfg(feature = "e2e-testing")]
    {
        if let Ok(mut log) = ACTION_LOG.lock() {
            log.push((kind.to_owned(), path.to_owned()));
        }
    }
    #[cfg(not(feature = "e2e-testing"))]
    {
        let _ = (kind, path);
    }
}

/// The OS side effects this run performed; the native probe uses it to prove a
/// row click stays inside the app and that a preview reaches the platform.
#[tauri::command]
pub fn dev_action_log(clear: Option<bool>) -> ApiResult<Vec<serde_json::Value>> {
    require_e2e()?;
    #[cfg(feature = "e2e-testing")]
    {
        let mut log = ACTION_LOG.lock().map_err(|_| ApiError {
            code: "e2e".to_owned(),
            message: "the action log is poisoned".to_owned(),
        })?;
        let records: Vec<serde_json::Value> = log
            .iter()
            .map(|(kind, path)| json!({ "kind": kind, "path": path }))
            .collect();
        if clear.unwrap_or(false) {
            log.clear();
        }
        Ok(records)
    }
    #[cfg(not(feature = "e2e-testing"))]
    {
        let _ = clear;
        Ok(Vec::new())
    }
}

#[tauri::command]
pub fn dev_set_window_size(window: tauri::WebviewWindow, width: f64, height: f64) -> ApiResult<()> {
    require_e2e()?;
    window
        .set_size(tauri::LogicalSize::new(width, height))
        .map_err(|err| ApiError {
            code: "window".to_owned(),
            message: err.to_string(),
        })
}

#[tauri::command]
pub fn dev_window_info(window: tauri::WebviewWindow) -> ApiResult<DevWindowInfo> {
    require_e2e()?;
    let position = window.outer_position().map_err(|err| ApiError {
        code: "window".to_owned(),
        message: err.to_string(),
    })?;
    let size = window.outer_size().map_err(|err| ApiError {
        code: "window".to_owned(),
        message: err.to_string(),
    })?;
    Ok(DevWindowInfo {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
        maximized: window.is_maximized().unwrap_or(false),
        visible: window.is_visible().unwrap_or(false),
        theme: window.theme().ok().map(|theme| match theme {
            tauri::Theme::Dark => "dark".to_owned(),
            tauri::Theme::Light => "light".to_owned(),
            _ => "system".to_owned(),
        }),
        scale_factor: window.scale_factor().unwrap_or(1.0),
    })
}

#[tauri::command]
pub fn dev_request_close(window: tauri::WebviewWindow) -> ApiResult<()> {
    require_e2e()?;
    window.close().map_err(|err| ApiError {
        code: "window".to_owned(),
        message: err.to_string(),
    })
}

#[tauri::command]
pub fn dev_show_window(window: tauri::WebviewWindow) -> ApiResult<()> {
    require_e2e()?;
    window.show().map_err(|err| ApiError {
        code: "window".to_owned(),
        message: err.to_string(),
    })?;
    window.set_focus().map_err(|err| ApiError {
        code: "window".to_owned(),
        message: err.to_string(),
    })
}

#[tauri::command]
pub fn set_window_theme(window: tauri::WebviewWindow, theme: String) -> ApiResult<()> {
    use dustbunny_core::settings::Theme;
    let theme = match theme.as_str() {
        "dark" => Theme::Dark,
        "light" => Theme::Light,
        _ => Theme::System,
    };
    window_chrome::apply_theme(&window, theme);
    Ok(())
}

#[tauri::command]
pub fn app_ready(window: tauri::WebviewWindow) -> ApiResult<()> {
    if crate::quick_search::launched_for_panel() {
        return Ok(());
    }
    window.show().map_err(|err| ApiError {
        code: "window".to_owned(),
        message: err.to_string(),
    })?;
    let _ = window.set_focus();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use dustbunny_core::tree::NewEntry;

    fn ranked_tree(count: usize) -> (Tree, NodeId) {
        let mut tree = Tree::new();
        let root = tree.add_scan_root(Path::new("/tmp/example"), 0, 0, 1);
        for index in 0..count {
            let allocated = (index as u64 + 1) * 100;
            tree.insert_entry(
                root,
                NewEntry {
                    name: format!("entry-{index:02}").into_bytes(),
                    kind: EntryKind::File,
                    flags: 0,
                    size: allocated,
                    allocated,
                    mtime: 1,
                },
            )
            .unwrap();
        }
        (tree, root)
    }

    #[test]
    fn a_rejected_project_cleanup_keeps_the_size_cache() {
        let cache = dustbunny_core::runtimes::shared_size_cache();
        let folder = std::env::temp_dir().join(format!(
            "dustbunny-project-cache-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("artifact.bin"), vec![1u8; 64]).unwrap();
        let stamp = dustbunny_core::runtimes::SizeCache::mtime_stamp(&folder);
        cache.lock().unwrap().insert(&folder, stamp, 4096);
        assert_eq!(cache.lock().unwrap().get(&folder), Some(4096));

        invalidate_removed_project_sizes(&cache, 0, std::slice::from_ref(&folder));
        assert_eq!(
            cache.lock().unwrap().get(&folder),
            Some(4096),
            "a cleanup that removed nothing leaves the measured size valid"
        );

        invalidate_removed_project_sizes(&cache, 1, std::slice::from_ref(&folder));
        assert_eq!(cache.lock().unwrap().get(&folder), None);
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn joining_a_running_scan_respects_save_and_live_updates() {
        let root = std::env::temp_dir().join(format!(
            "dustbunny-join-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.txt"), b"hello").unwrap();

        let first = prepare_scan(ScanRequest::new(vec![root.clone()])).unwrap();
        let view = Arc::new(ScanView::active(Arc::new(first.clone())));
        let with_live = {
            let mut options = first.options.clone();
            options.live_updates = !options.live_updates;
            prepare_scan(ScanRequest::new(vec![root.clone()]).with_options(options)).unwrap()
        };
        let same = prepare_scan(ScanRequest::new(vec![root.clone()])).unwrap();

        assert!(
            same_scan(&view, &same, true),
            "the same source and options join the running scan"
        );
        assert!(
            !same_scan(&view, &same, false),
            "a request that wants a record does not join one that skips it"
        );
        assert!(
            !same_scan(&view, &with_live, true),
            "a request that wants live updates does not join a run without them"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_manual_hygiene_run_takes_the_scheduled_guard() {
        let data = std::env::temp_dir().join(format!(
            "dustbunny-hygiene-claim-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&data).unwrap();
        let state = AppState::from_store(
            dustbunny_core::store::SnapshotStore::open(Some(data.clone())).unwrap(),
        );
        let folder = data.join("inbox");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("old.log"), vec![1u8; 4096]).unwrap();
        let rule = HygieneRule {
            id: "manual".to_owned(),
            name: "Old logs".to_owned(),
            enabled: true,
            folder: folder.display().to_string(),
            min_age_days: 0,
            extensions: vec!["log".to_owned()],
            action: dustbunny_core::automation::RuleAction::PreviewOnly,
            ..HygieneRule::default()
        };

        state.hygiene_running.store(true, Ordering::SeqCst);
        let err = run_hygiene_rule_now(&state, &rule, false)
            .expect_err("a manual run must wait for the scheduled pass");
        assert_eq!(err.code, "busy");
        assert!(
            run_hygiene_rule_now(&state, &rule, true).is_ok(),
            "a dry run changes nothing, so it does not need the guard"
        );
        state.hygiene_running.store(false, Ordering::SeqCst);

        run_hygiene_rule_now(&state, &rule, false).unwrap();
        assert!(
            !state.hygiene_running.load(Ordering::SeqCst),
            "the guard must be released when the run ends"
        );
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn concurrent_journal_appends_write_whole_lines() {
        let data_root = std::env::temp_dir().join(format!(
            "dustbunny-journal-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let workers = 8;
        let per_worker = 60;
        std::thread::scope(|scope| {
            for worker in 0..workers {
                let data_root = &data_root;
                scope.spawn(move || {
                    for line in 0..per_worker {
                        let entry = json!({
                            "at": "2026-01-01T00:00:00Z",
                            "worker": worker,
                            "line": line,
                            "mode": "cleanup",
                            "errors": [],
                        });
                        append_journal_line(data_root, &entry).unwrap();
                    }
                });
            }
        });

        let journal = std::fs::read_to_string(data_root.join("cleanup/journal.jsonl")).unwrap();
        let lines: Vec<&str> = journal.lines().collect();
        assert_eq!(lines.len(), workers * per_worker);
        for line in lines {
            serde_json::from_str::<serde_json::Value>(line)
                .unwrap_or_else(|err| panic!("torn journal line {line:?}: {err}"));
        }
        let _ = std::fs::remove_dir_all(data_root);
    }

    #[test]
    fn cleanup_scope_falls_back_to_the_live_scan() {
        let root = std::env::temp_dir().join(format!(
            "dustbunny-cleanup-scope-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let prepared = Arc::new(prepare_scan(ScanRequest::new(vec![root.clone()])).unwrap());
        let expected = prepared.roots[0].path.clone();
        let view = ScanView::active(prepared);
        assert_eq!(cleanup_scope_roots(&view), vec![expected]);
        drop(view);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn child_paths_join_without_a_double_separator() {
        let tree = Tree::new();
        assert_eq!(
            child_path("/Users/x", "docs", 0, &tree, true),
            "/Users/x/docs"
        );
        assert_eq!(child_path("/", "bin", 0, &tree, true), "/bin");
        assert_eq!(
            child_path("/Users/x/", "docs", 0, &tree, true),
            "/Users/x/docs"
        );
    }

    #[test]
    fn layout_shows_the_largest_children_and_folds_the_rest() {
        let (tree, root) = ranked_tree(20);
        let mut budget = 5000;
        let mut truncated = false;
        let node = build_layout_node(
            &tree,
            root,
            1,
            6,
            ChildSort::AllocatedDesc,
            &mut budget,
            &mut truncated,
        );
        assert_eq!(node.children.len(), 6);
        let shown: Vec<u64> = node.children[..5]
            .iter()
            .map(|child| child.allocated)
            .collect();
        assert_eq!(shown, [2000, 1900, 1800, 1700, 1600]);
        let other = node.children.last().unwrap();
        assert!(other.is_other);
        assert_eq!(other.other_count, 15);
        assert_eq!(other.allocated, (1..=15).sum::<u64>() * 100);
        assert_eq!(other.size, other.allocated);
        assert_eq!(other.file_count, 15);
        assert!(truncated);

        // The fold keeps every byte: nothing is double counted or dropped.
        let folded: u64 = node.children.iter().map(|child| child.allocated).sum();
        assert_eq!(folded, node.allocated);
    }

    #[test]
    fn layout_lists_every_child_when_they_fit() {
        let (tree, root) = ranked_tree(3);
        let mut budget = 5000;
        let mut truncated = false;
        let node = build_layout_node(
            &tree,
            root,
            1,
            12,
            ChildSort::AllocatedDesc,
            &mut budget,
            &mut truncated,
        );
        assert_eq!(node.children.len(), 3);
        assert!(node.children.iter().all(|child| !child.is_other));
        assert!(!truncated);
        assert_eq!(budget, 4997);
    }

    #[test]
    fn children_page_ranks_pages_and_filters() {
        let (tree, root) = ranked_tree(20);
        let page = children_page(
            &tree,
            "scan",
            root,
            ChildSort::AllocatedDesc,
            Some(0),
            Some(5),
            None,
            None,
            false,
        )
        .unwrap();
        assert_eq!(page.total, 20);
        assert_eq!(page.total_bytes, None);
        assert_eq!(page.rows.len(), 5);
        assert_eq!(page.rows[0].name, "entry-19");
        assert!(page.has_more);

        let page = children_page(
            &tree,
            "scan",
            root,
            ChildSort::AllocatedDesc,
            Some(18),
            Some(5),
            None,
            None,
            false,
        )
        .unwrap();
        assert_eq!(page.rows.len(), 2);
        assert_eq!(page.offset, 18);
        assert!(!page.has_more);
        assert_eq!(page.rows[0].name, "entry-01");

        let page = children_page(
            &tree,
            "scan",
            root,
            ChildSort::AllocatedDesc,
            None,
            None,
            Some("entry-1"),
            None,
            false,
        )
        .unwrap();
        assert_eq!(page.total, 10);
        assert_eq!(page.rows.len(), 10);

        let page = children_page(
            &tree,
            "scan",
            root,
            ChildSort::AllocatedDesc,
            Some(99),
            Some(5),
            None,
            None,
            false,
        )
        .unwrap();
        assert!(page.rows.is_empty());
        assert!(!page.has_more);

        let ordered = ordered_children(&tree, root, ChildSort::AllocatedDesc, None);
        let page = children_page(
            &tree,
            "scan",
            root,
            ChildSort::AllocatedDesc,
            Some(18),
            Some(5),
            None,
            Some(&ordered),
            false,
        )
        .unwrap();
        assert_eq!(page.total, 20);
        assert_eq!(page.rows.len(), 2);
        assert_eq!(page.rows[0].name, "entry-01");

        assert!(
            children_page(
                &tree,
                "scan",
                9_999,
                ChildSort::AllocatedDesc,
                None,
                None,
                None,
                None,
                false,
            )
            .is_err()
        );
    }

    #[test]
    fn filtered_children_page_sums_every_match() {
        let (tree, root) = ranked_tree(20);
        let page = children_page_by_clauses(
            &tree,
            "scan",
            root,
            ChildSort::AllocatedDesc,
            Some(0),
            Some(5),
            &[dustbunny_core::filter::FilterClause::Glob {
                negated: false,
                pattern: "entry-1".to_owned(),
            }],
            dustbunny_core::filter::FilterMetric::Allocated,
            1,
            false,
        )
        .unwrap();
        assert_eq!(page.total, 10);
        assert_eq!(page.rows.len(), 5);
        assert!(page.has_more);
        let matched: u64 = (10..20).map(|index| (index as u64 + 1) * 100).sum();
        assert_eq!(page.total_bytes, Some(matched));
    }

    #[test]
    fn layout_stops_at_the_budget() {
        let (tree, root) = ranked_tree(20);
        let mut budget = 2;
        let mut truncated = false;
        let node = build_layout_node(
            &tree,
            root,
            1,
            12,
            ChildSort::AllocatedDesc,
            &mut budget,
            &mut truncated,
        );
        assert_eq!(budget, 0);
        assert!(truncated);
        assert_eq!(node.children.len(), 3, "two rows and the folded remainder");
        assert!(node.children.last().unwrap().is_other);
        let folded: u64 = node.children.iter().map(|child| child.allocated).sum();
        assert_eq!(folded, node.allocated);
    }

    #[test]
    fn layout_leaves_the_virtual_root_unnamed_for_the_ui() {
        let (tree, _) = ranked_tree(2);
        let mut budget = 10;
        let mut truncated = false;
        let node = build_layout_node(
            &tree,
            tree.root_id,
            1,
            12,
            ChildSort::AllocatedDesc,
            &mut budget,
            &mut truncated,
        );
        assert!(node.name.is_empty());
    }

    #[test]
    fn extensions_overview_layout_groups_by_extension_on_level_one() {
        let mut tree = Tree::new();
        let root = tree.add_scan_root(Path::new("/tmp/ext-layout"), 0, 0, 0);
        let sub = tree
            .insert_entry(
                root,
                dustbunny_core::tree::NewEntry {
                    name: b"nested".to_vec(),
                    kind: EntryKind::Directory,
                    size: 0,
                    allocated: 0,
                    mtime: 0,
                    flags: 0,
                },
            )
            .unwrap();
        let iso = tree
            .insert_entry(
                sub,
                dustbunny_core::tree::NewEntry {
                    name: b"ubuntu.iso".to_vec(),
                    kind: EntryKind::File,
                    size: 5000,
                    allocated: 8192,
                    mtime: 0,
                    flags: 0,
                },
            )
            .unwrap();
        let pdf = tree
            .insert_entry(
                root,
                dustbunny_core::tree::NewEntry {
                    name: b"doc.pdf".to_vec(),
                    kind: EntryKind::File,
                    size: 1000,
                    allocated: 4096,
                    mtime: 0,
                    flags: 0,
                },
            )
            .unwrap();

        let mut budget = 500;
        let mut truncated = false;
        let groups = group_files_by_extension(&tree, root, false, 12);
        let layout = build_extensions_overview_layout_node(
            &tree,
            root,
            &groups,
            2,
            12,
            &mut budget,
            &mut truncated,
        );
        assert!(!truncated);
        assert_eq!(layout.allocated, 8192 + 4096);
        assert_eq!(layout.children.len(), 2);
        assert_eq!(layout.children[0].name, ".iso");
        assert_eq!(layout.children[0].ext_group.as_deref(), Some("iso"));
        assert_eq!(layout.children[0].children.len(), 1);
        assert_eq!(layout.children[0].children[0].id, iso);
        assert_eq!(layout.children[1].name, ".pdf");
        assert_eq!(layout.children[1].ext_group.as_deref(), Some("pdf"));
        assert_eq!(layout.children[1].children[0].id, pdf);
    }

    #[test]
    fn io_errors_keep_their_kind_as_the_api_code() {
        let missing = ApiError::from(std::io::Error::from(std::io::ErrorKind::NotFound));
        assert_eq!(missing.code, "not_found");
        let denied = ApiError::from(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        assert_eq!(denied.code, "permission_denied");
        let busy = ApiError::from(std::io::Error::from(std::io::ErrorKind::WouldBlock));
        assert_eq!(busy.code, "busy");
        let other = ApiError::from(std::io::Error::other("boom"));
        assert_eq!(other.code, "io");
    }

    fn test_index_meta(built_at: &str, files: u32) -> IndexMeta {
        IndexMeta {
            format: dustbunny_core::index::INDEX_FORMAT_VERSION,
            built_at: built_at.to_owned(),
            updated_at: Some(built_at.to_owned()),
            roots: Vec::new(),
            totals: SnapshotTotals {
                logical: u64::from(files),
                allocated: u64::from(files),
                files,
                dirs: 0,
            },
            options: ScanOptions::default(),
            duration_ms: 0,
            status: ScanStatus::Complete,
            coverage_completeness: 1.0,
            issue_count: 0,
        }
    }

    fn test_index_dir(name: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!(
            "dustbunny-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        root
    }

    #[test]
    fn a_canceled_index_build_keeps_the_previous_index() {
        let root = test_index_dir("index-cancel");
        let index_store = IndexStore::open(&root).unwrap();
        let previous = test_index_meta("2026-01-01T00:00:00Z", 10);
        index_store.save(&previous, &Tree::new()).unwrap();
        let slot: Mutex<Option<Arc<IndexData>>> = Mutex::new(None);
        let tree = Arc::new(RwLock::new(Tree::new()));
        let cancel = AtomicBool::new(true);

        let adoption = adopt_index_build(
            &index_store,
            &slot,
            &tree,
            &test_index_meta("2026-02-02T00:00:00Z", 20),
            &cancel,
        )
        .unwrap();

        assert!(matches!(adoption, IndexBuildAdoption::Canceled));
        assert_eq!(
            index_store.meta().unwrap().unwrap().built_at,
            previous.built_at,
            "a canceled build must leave the stored index alone"
        );
        assert!(
            slot.lock().unwrap().is_none(),
            "a canceled build must not become the readable index"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_finished_index_build_replaces_the_index() {
        let root = test_index_dir("index-adopt");
        let index_store = IndexStore::open(&root).unwrap();
        index_store
            .save(&test_index_meta("2026-01-01T00:00:00Z", 10), &Tree::new())
            .unwrap();
        let slot: Mutex<Option<Arc<IndexData>>> = Mutex::new(None);
        let tree = Arc::new(RwLock::new(Tree::new()));
        let cancel = AtomicBool::new(false);
        let next = test_index_meta("2026-02-02T00:00:00Z", 20);

        let adoption = adopt_index_build(&index_store, &slot, &tree, &next, &cancel).unwrap();

        assert!(matches!(adoption, IndexBuildAdoption::Adopted));
        assert_eq!(index_store.meta().unwrap().unwrap().built_at, next.built_at);
        let stored = slot.lock().unwrap().clone().expect("index adopted");
        assert!(Arc::ptr_eq(&stored.tree, &tree));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_canceled_build_reports_the_previous_index_figures() {
        let previous = IndexStatus {
            state: "ready".to_owned(),
            enabled: true,
            built_at: Some("2026-01-01T00:00:00Z".to_owned()),
            updated_at: Some("2026-01-02T00:00:00Z".to_owned()),
            live_state: "watching".to_owned(),
            roots: Vec::new(),
            totals: Some(SnapshotTotals {
                logical: 100,
                allocated: 200,
                files: 3,
                dirs: 4,
            }),
            progress: None,
            error: None,
        };

        let status = canceled_index_status(&previous);

        assert_eq!(status.state, "canceled");
        assert_eq!(status.built_at, previous.built_at);
        assert_eq!(status.updated_at, previous.updated_at);
        assert_eq!(status.totals.map(|totals| totals.files), Some(3));
        assert!(status.progress.is_none());
        assert!(status.error.is_none());
    }

    #[test]
    fn a_live_toggle_waits_for_a_scan_that_is_still_running() {
        assert_eq!(live_toggle_action(true, true), LiveToggle::Pending);
        assert_eq!(live_toggle_action(false, true), LiveToggle::Start);
        assert_eq!(live_toggle_action(true, false), LiveToggle::Stop);
        assert_eq!(live_toggle_action(false, false), LiveToggle::Stop);
    }

    #[test]
    fn a_cancelled_or_superseded_duplicate_search_stays_out_of_the_cache() {
        assert!(keeps_duplicates_result(false, true));
        assert!(!keeps_duplicates_result(true, true));
        assert!(!keeps_duplicates_result(false, false));
        assert!(!keeps_duplicates_result(true, false));
    }

    #[test]
    fn the_quit_guard_releases_only_the_caller_that_holds_it() {
        busy_holders().clear();
        busy_holders().set("cleanup", true);
        busy_holders().set("debloat", true);
        assert!(is_busy());

        busy_holders().set("cleanup", false);
        assert!(
            is_busy(),
            "a page that finishes must not release another page's hold"
        );

        busy_holders().set("debloat", false);
        assert!(!is_busy());
        busy_holders().set("ghost", false);
        assert!(!is_busy());
        busy_holders().clear();
    }
}

#[tauri::command]
pub async fn runtimes_probe(app: AppHandle, force: Option<bool>) -> ApiResult<Vec<RuntimeGroup>> {
    let worker = app.clone();
    off_thread("runtimes probe", move || {
        let state = app.state::<AppState>();
        let environment = RuntimeEnvironment::discover()
            .with_sizes(Arc::clone(&state.runtime_sizes), SizeMode::Cached);
        let probe = Arc::new(dustbunny_core::runtimes::probe(&environment));
        let groups = probe.groups.clone();
        if let Ok(mut slot) = state.runtime_probe.lock()
            && slot.as_ref().is_none_or(|current| !current.is_sized())
        {
            *slot = Some(Arc::clone(&probe));
        }
        if force.unwrap_or(false) || !probe.is_sized() {
            spawn_runtime_size_pass(&worker, force.unwrap_or(false));
        }
        Ok(groups)
    })
    .await
}

/// Measure the stores a cached probe left unmeasured, then tell the UI.
fn spawn_runtime_size_pass(app: &AppHandle, refresh: bool) {
    let state = app.state::<AppState>();
    if refresh {
        state.runtime_refresh.store(true, Ordering::Release);
    }
    if state.runtime_sizing.swap(true, Ordering::AcqRel) {
        return;
    }
    let worker = app.clone();
    let spawned = std::thread::Builder::new()
        .name("dustbunny-runtimes-size".to_owned())
        .spawn(move || {
            let state = worker.state::<AppState>();
            let _sizing = SizingPass(&state.runtime_sizing);
            loop {
                let generation = state.runtime_generation.load(Ordering::Acquire);
                let refresh = state.runtime_refresh.swap(false, Ordering::AcqRel);
                let mode = if refresh {
                    SizeMode::Refresh
                } else {
                    SizeMode::Measure
                };
                let environment = RuntimeEnvironment::discover()
                    .with_sizes(Arc::clone(&state.runtime_sizes), mode);
                let _gate = state
                    .runtime_probe_gate
                    .lock()
                    .unwrap_or_else(|err| err.into_inner());
                let probe = Arc::new(dustbunny_core::runtimes::probe(&environment));
                if state.runtime_generation.load(Ordering::Acquire) == generation {
                    if let Ok(mut slot) = state.runtime_probe.lock() {
                        *slot = Some(Arc::clone(&probe));
                    }
                    if let Ok(sizes) = state.runtime_sizes.lock()
                        && let Err(err) = sizes.save(&state.store.paths.root)
                    {
                        tracing::warn!(?err, "cannot save runtime size cache");
                    }
                    let _ = worker.emit("runtimes-updated", &probe.groups);
                }
                if !state.runtime_refresh.load(Ordering::Acquire) {
                    break;
                }
            }
        });
    if spawned.is_err() {
        state.runtime_sizing.store(false, Ordering::Release);
    }
}

struct SizingPass<'a>(&'a AtomicBool);

impl Drop for SizingPass<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// A probe whose every item size is measured, so a plan never prices an item
/// it has not sized. Waits for a measuring pass already in flight instead of
/// walking the same stores twice.
fn sized_runtime_probe(
    state: &AppState,
    environment: &RuntimeEnvironment,
    ids: &[String],
) -> Arc<RuntimeProbe> {
    let generation = state.runtime_generation.load(Ordering::Acquire);
    let _gate = state
        .runtime_probe_gate
        .lock()
        .unwrap_or_else(|err| err.into_inner());
    if let Some(probe) = state
        .runtime_probe
        .lock()
        .ok()
        .and_then(|slot| slot.as_ref().cloned())
        .filter(|probe| probe.is_sized_for(ids))
    {
        return probe;
    }
    let probe = Arc::new(dustbunny_core::runtimes::probe(environment));
    if state.runtime_generation.load(Ordering::Acquire) == generation
        && let Ok(mut slot) = state.runtime_probe.lock()
    {
        *slot = Some(Arc::clone(&probe));
    }
    probe
}

#[tauri::command]
pub async fn runtimes_plan(app: AppHandle, item_ids: Vec<String>) -> ApiResult<RuntimePlan> {
    off_thread("runtimes plan", move || {
        let state = app.state::<AppState>();
        let environment = RuntimeEnvironment::discover()
            .with_sizes(Arc::clone(&state.runtime_sizes), SizeMode::Measure);
        let probe = sized_runtime_probe(&state, &environment, &item_ids);
        let plan = Arc::new(dustbunny_core::runtimes::plan(
            &environment,
            &probe,
            &item_ids,
        )?);
        if let Ok(mut slot) = state.runtime_plans.lock() {
            slot.retain(|_, existing| !existing.is_expired());
            slot.insert(plan.token.clone(), Arc::clone(&plan));
        }
        Ok((*plan).clone())
    })
    .await
}

#[tauri::command]
pub async fn runtimes_execute(
    app: AppHandle,
    plan_token: String,
    mode: Option<DeleteMode>,
    confirmed: Option<bool>,
) -> ApiResult<RuntimeExecuteResult> {
    off_thread("runtimes execute", move || {
        let state = app.state::<AppState>();
        let plan = state
            .runtime_plans
            .lock()
            .ok()
            .and_then(|mut slot| slot.remove(&plan_token))
            .ok_or_else(|| {
                ApiError::from("runtime cleanup plan expired; review again".to_owned())
            })?;
        let environment = RuntimeEnvironment::discover();
        let progress_app = app.clone();
        // A measuring pass that started before this review must not publish
        // groups that describe what is about to be removed.
        state.runtime_generation.fetch_add(1, Ordering::AcqRel);
        let measured_roots = plan.measured_roots();
        let delete_mode = mode.unwrap_or(DeleteMode::Trash);
        let is_confirmed = confirmed.unwrap_or(delete_mode == DeleteMode::Trash);
        let result = dustbunny_core::runtimes::execute_with_mode(
            &environment,
            &plan,
            delete_mode,
            is_confirmed,
            &state.store.paths.root,
            &mut |event| {
                let _ = progress_app.emit("runtimes-progress", event);
            },
        )?;
        drop_measured_sizes(&state, &measured_roots);
        state.invalidate_cleanup_caches();
        Ok(result)
    })
    .await
}

/// Forget the sizes of stores a cleanup changed, so the next probe measures
/// them again instead of reporting what was just removed.
fn drop_measured_sizes(state: &AppState, roots: &[PathBuf]) {
    state.runtime_generation.fetch_add(1, Ordering::AcqRel);
    if let Ok(mut slot) = state.runtime_probe.lock() {
        *slot = None;
    }
    let _gate = state
        .runtime_probe_gate
        .lock()
        .unwrap_or_else(|err| err.into_inner());
    if let Ok(mut sizes) = state.runtime_sizes.lock() {
        sizes.remove_under(roots);
        if let Err(err) = sizes.save(&state.store.paths.root) {
            tracing::warn!(?err, "cannot save runtime size cache");
        }
    }
}

#[allow(dead_code)]
fn posix_shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn build_privileged_scan_args(
    data_dir: &Path,
    paths_file: &Path,
    options: &ScanOptions,
) -> Vec<String> {
    let mut args = vec![
        "scan".to_owned(),
        "--data-dir".to_owned(),
        data_dir.display().to_string(),
        "--no-progress".to_owned(),
        "--hidden".to_owned(),
        options.include_hidden.to_string(),
    ];
    if options.cross_filesystems {
        args.push("--cross-filesystems".to_owned());
    }
    for pattern in &options.exclude_patterns {
        args.push("--exclude".to_owned());
        args.push(pattern.clone());
    }
    args.push("--paths-from".to_owned());
    args.push(paths_file.display().to_string());
    args
}

#[cfg(not(unix))]
#[allow(dead_code)]
fn hand_back_staging(_staging: &Path) -> Option<String> {
    None
}

/// Give the staging tree the elevated scan fills back to this user, so the app
/// can remove it. The scan's own exit status survives the fixup.
#[cfg(unix)]
#[allow(dead_code)]
fn hand_back_staging(staging: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let owner = std::fs::metadata(staging).ok()?;
    Some(format!(
        "chown -R {}:{} {} 2>/dev/null || true",
        owner.uid(),
        owner.gid(),
        posix_shell_quote(&staging.display().to_string())
    ))
}

/// The file the app creates in the staging folder to stop an elevated scan.
/// The app cannot signal a process running as root, so the root shell that
/// started the scan watches for it and stops the scan itself.
const PRIVILEGED_CANCEL_MARKER: &str = "cancel";

/// How long a cancelled elevated scan gets to stop on its own before the app
/// stops waiting for it.
const PRIVILEGED_CANCEL_GRACE: Duration = Duration::from_secs(5);

#[allow(dead_code)]
fn unix_privileged_command(exe: &Path, args: &[String], staging: &Path) -> String {
    let mut parts = Vec::with_capacity(args.len() + 1);
    parts.push(posix_shell_quote(&exe.display().to_string()));
    for arg in args {
        parts.push(posix_shell_quote(arg));
    }
    let command = parts.join(" ");
    let marker = posix_shell_quote(&staging.join(PRIVILEGED_CANCEL_MARKER).display().to_string());
    let fixup = hand_back_staging(staging)
        .map(|fixup| format!("{fixup}; "))
        .unwrap_or_default();
    format!(
        "[ -e {marker} ] && exit 130; \
         {command} & __dustbunny_pid=$!; \
         while kill -0 $__dustbunny_pid 2>/dev/null; do \
         if [ -e {marker} ]; then kill $__dustbunny_pid 2>/dev/null; fi; \
         sleep 0.2; done; \
         wait $__dustbunny_pid; __dustbunny_status=$?; \
         {fixup}exit $__dustbunny_status"
    )
}

#[allow(dead_code)]
fn macos_privileged_script(exe: &Path, args: &[String], staging: &Path) -> String {
    let escaped = unix_privileged_command(exe, args, staging)
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    format!("do shell script \"{escaped}\" with administrator privileges")
}

/// `Start-Process` joins its argument list with spaces and the child splits it
/// again, so an argument keeps its own boundaries only inside double quotes.
/// The single quotes are PowerShell's, so they are doubled first.
#[allow(dead_code)]
fn windows_argument(arg: &str) -> String {
    format!("'{}'", windows_quoted_argument(arg).replace('\'', "''"))
}

#[allow(dead_code)]
/// Quote one argument so `CommandLineToArgvW` splits it back unchanged.
/// Backslashes are literal except before a double quote, so a run of them
/// before a quote — or before the closing quote, as in `C:\` — is doubled.
fn windows_quoted_argument(arg: &str) -> String {
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        match ch {
            '\\' => backslashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            other => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(other);
                backslashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
    out
}

#[allow(dead_code)]
fn windows_privileged_script(exe: &Path, args: &[String]) -> String {
    let quote_ps = |s: &str| format!("'{}'", s.replace('\'', "''"));
    let arg_list = args
        .iter()
        .map(|a| windows_argument(a))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "$p = Start-Process -FilePath {} -ArgumentList @({arg_list}) -Verb RunAs -PassThru -Wait; exit $p.ExitCode",
        quote_ps(&exe.display().to_string())
    )
}

fn privileged_scan_command(
    exe: &Path,
    args: &[String],
    staging: &Path,
) -> std::io::Result<std::process::Command> {
    #[cfg(target_os = "macos")]
    {
        let mut command = dustbunny_core::process::command("/usr/bin/osascript");
        command.args(["-e", &macos_privileged_script(exe, args, staging)]);
        Ok(command)
    }
    #[cfg(target_os = "linux")]
    {
        let mut command = dustbunny_core::process::command("pkexec");
        command
            .arg("/bin/sh")
            .arg("-c")
            .arg(unix_privileged_command(exe, args, staging));
        Ok(command)
    }
    #[cfg(windows)]
    {
        let _ = staging;
        let mut command = dustbunny_core::process::command("powershell.exe");
        command.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &windows_privileged_script(exe, args),
        ]);
        Ok(command)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        let _ = (exe, args, staging);
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "privileged scan is not supported on this platform",
        ))
    }
}

#[derive(Debug)]
enum PrivilegedWait {
    Finished(std::process::ExitStatus),
    /// The scan was cancelled. `stopped` says whether the elevated process has
    /// exited; when it has not, a background thread waits for it and removes
    /// the staging folder afterwards.
    Canceled {
        stopped: bool,
    },
}

/// Wait for a privileged scan. On cancel, ask the root shell to stop the scan
/// through the marker file, give it `grace` to do so, and never block past
/// that: a process running as root cannot be killed from here, and waiting
/// on it would hold the cancel until the whole scan finished.
fn wait_for_privileged_child(
    mut child: std::process::Child,
    staging: &Path,
    canceled: impl Fn() -> bool,
    grace: Duration,
) -> std::io::Result<PrivilegedWait> {
    const POLL: Duration = Duration::from_millis(100);
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(PrivilegedWait::Finished(status));
        }
        if canceled() {
            break;
        }
        std::thread::sleep(POLL);
    }
    let _ = std::fs::File::create(staging.join(PRIVILEGED_CANCEL_MARKER));
    let deadline = Instant::now() + grace;
    while Instant::now() < deadline {
        if child.try_wait()?.is_some() {
            return Ok(PrivilegedWait::Canceled { stopped: true });
        }
        std::thread::sleep(POLL);
    }
    // Still running: the password prompt may be open, which this process
    // owns and can close. A root process refuses the signal.
    let _ = child.kill();
    std::thread::sleep(POLL);
    if child.try_wait()?.is_some() {
        return Ok(PrivilegedWait::Canceled { stopped: true });
    }
    let staging = staging.to_path_buf();
    std::thread::spawn(move || {
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&staging);
    });
    Ok(PrivilegedWait::Canceled { stopped: false })
}

/// Folders that administrator rights may open. macOS answers `EPERM` for a
/// folder its privacy controls protect, and those refuse root as well.
fn elevation_targets(prepared: &dustbunny_core::scan::PreparedScan) -> Vec<PathBuf> {
    let refused = prepared
        .tree
        .read()
        .map(|tree| dustbunny_core::elevated::refused_dirs(&tree))
        .unwrap_or_default();
    refused
        .into_iter()
        .filter(|path| match std::fs::read_dir(path) {
            Ok(_) => true,
            Err(err) => {
                err.kind() == std::io::ErrorKind::PermissionDenied
                    && !(cfg!(target_os = "macos") && err.raw_os_error() == Some(1))
            }
        })
        .collect()
}

/// Scan as this user, then read only the refused folders with administrator
/// rights. The app holds the Full Disk Access grant and an elevated process
/// does not inherit it, so elevating the whole scan would lose folders.
fn run_privileged_scan(
    prepared: &dustbunny_core::scan::PreparedScan,
    on_progress: impl FnMut(&ScanProgress),
    elevate: impl FnOnce(&[PathBuf]) -> dustbunny_core::Result<dustbunny_core::store::LoadedSnapshot>,
) -> dustbunny_core::Result<dustbunny_core::scan::ScanOutcome> {
    let mut outcome = run_scan(prepared, on_progress)?;
    if outcome.status != ScanStatus::Complete {
        return Ok(outcome);
    }
    let targets = elevation_targets(prepared);
    if targets.is_empty() {
        return Ok(outcome);
    }
    match elevate(&targets) {
        Ok(elevated) => dustbunny_core::elevated::graft(prepared, &mut outcome, &elevated)?,
        Err(Error::Canceled) => {}
        Err(err) => {
            tracing::warn!(?err, "administrator scan failed");
            outcome
                .coverage
                .issues
                .insert(0, elevation_issue(&targets[0], &err));
            outcome.coverage.issue_count += 1;
        }
    }
    Ok(outcome)
}

fn elevation_issue(path: &Path, err: &Error) -> dustbunny_core::coverage::CoverageIssue {
    dustbunny_core::coverage::CoverageIssue {
        path_b64: dustbunny_core::store::encode_path(path),
        display_path: path.display().to_string(),
        kind: dustbunny_core::coverage::IssueKind::Other,
        message: Some(err.to_string()),
    }
}

/// A local scan that was refused every folder it tried has nothing to show,
/// so it failed rather than completed.
fn require_readable(
    prepared: &dustbunny_core::scan::PreparedScan,
    outcome: dustbunny_core::scan::ScanOutcome,
) -> dustbunny_core::Result<dustbunny_core::scan::ScanOutcome> {
    let refused = outcome.status == ScanStatus::Complete
        && !prepared.is_remote()
        && outcome.progress.dirs_visited == 0
        && outcome.progress.dirs_denied > 0;
    if !refused {
        return Ok(outcome);
    }
    let roots: Vec<String> = prepared
        .roots
        .iter()
        .map(|root| root.path.display().to_string())
        .collect();
    Err(Error::Permission(roots.join(", ")))
}

fn scan_elevated(
    prepared: &dustbunny_core::scan::PreparedScan,
    targets: &[PathBuf],
) -> dustbunny_core::Result<dustbunny_core::store::LoadedSnapshot> {
    let exe = std::env::current_exe().map_err(Error::Io)?;
    let staging = std::env::temp_dir().join(format!("dustbunny-privileged-{}", prepared.id));
    std::fs::create_dir_all(&staging).map_err(Error::Io)?;
    let paths_file = staging.join("paths");
    let encoded: Vec<String> = targets
        .iter()
        .map(|path| dustbunny_core::store::encode_path(path))
        .collect();
    std::fs::write(&paths_file, encoded.join("\n")).map_err(Error::Io)?;
    let args = build_privileged_scan_args(&staging, &paths_file, &prepared.options);
    let stdout_path = staging.join("privileged-scan.stdout");
    let stderr_path = staging.join("privileged-scan.stderr");

    let mut command = privileged_scan_command(&exe, &args, &staging).map_err(Error::Io)?;
    command
        .stdout(Stdio::from(
            std::fs::File::create(&stdout_path).map_err(Error::Io)?,
        ))
        .stderr(Stdio::from(
            std::fs::File::create(&stderr_path).map_err(Error::Io)?,
        ));
    let child = command.spawn().map_err(Error::Io)?;
    let status = match wait_for_privileged_child(
        child,
        &staging,
        || prepared.is_canceled(),
        PRIVILEGED_CANCEL_GRACE,
    ) {
        Ok(PrivilegedWait::Finished(status)) => status,
        Ok(PrivilegedWait::Canceled { stopped }) => {
            if stopped {
                let _ = std::fs::remove_dir_all(&staging);
            }
            return Err(Error::Canceled);
        }
        Err(err) => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(Error::Io(err));
        }
    };

    let result = (|| -> dustbunny_core::Result<dustbunny_core::store::LoadedSnapshot> {
        if !status.success() {
            let stderr = std::fs::read_to_string(&stderr_path)
                .unwrap_or_default()
                .trim()
                .to_owned();
            let lower = stderr.to_ascii_lowercase();
            if lower.contains("user canceled")
                || lower.contains("dismissed")
                || lower.contains("-128")
            {
                return Err(Error::Canceled);
            }
            return Err(Error::internal(if stderr.is_empty() {
                format!(
                    "administrator scan exited with status {}",
                    status.code().unwrap_or(-1)
                )
            } else {
                format!("administrator scan failed: {stderr}")
            }));
        }
        let temp_store = dustbunny_core::store::SnapshotStore::open(Some(staging.clone()))?;
        let snapshots = temp_store.list()?;
        let latest = snapshots
            .first()
            .ok_or_else(|| Error::internal("administrator scan produced no snapshot"))?;
        temp_store.load(&latest.id)
    })();

    let _ = std::fs::remove_dir_all(&staging);
    result
}

type ResolvedReclaimNodes = (Vec<(NodeId, PathBuf)>, Vec<PathBuf>);

fn resolve_reclaim_nodes(
    view: &Arc<ScanView>,
    node_ids: &[NodeId],
) -> ApiResult<ResolvedReclaimNodes> {
    if view.is_remote() {
        return Err(ApiError {
            code: "remote_read_only".to_owned(),
            message: "Remote scans are read-only.".to_owned(),
        });
    }
    let scan_roots = cleanup_scope_roots(view);
    let tree = view
        .tree
        .read()
        .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
    let mut resolved = Vec::with_capacity(node_ids.len());
    for &id in node_ids {
        let Some(node) = tree.nodes.get(id as usize) else {
            continue;
        };
        if node.dead {
            continue;
        }
        resolved.push((id, tree.path(id)));
    }
    Ok((resolved, scan_roots))
}

fn reconcile_reclaim_removed(
    app: &AppHandle,
    state: &AppState,
    view: &Arc<ScanView>,
    nodes: &[(NodeId, PathBuf)],
) {
    let gone: Vec<NodeId> = nodes
        .iter()
        .filter(|(_, path)| std::fs::symlink_metadata(path).is_err())
        .map(|(id, _)| *id)
        .collect();
    if gone.is_empty() {
        return;
    }
    if let Ok(mut tree) = view.tree.write() {
        let before = (tree.total_allocated, tree.total_files, tree.total_dirs);
        tree.remove_nodes(&gone);
        let removed = (before.1.saturating_sub(tree.total_files)
            + before.2.saturating_sub(tree.total_dirs)) as u64;
        if removed > 0 || tree.total_allocated != before.0 {
            let mut live = view.live();
            live.removed = live.removed.saturating_add(removed);
            live.net_allocated = live
                .net_allocated
                .saturating_add(tree.total_allocated as i64 - before.0 as i64);
            live.updated_at = Some(dustbunny_core::now_rfc3339());
            view.set_live(live);
        }
    }
    view.bump_revision();
    state.invalidate_cleanup_caches();
    let _ = app.emit("scan-updated", serde_json::json!({ "scan_id": view.id }));
}

#[tauri::command]
pub async fn reclaim_offload(
    app: AppHandle,
    scan_id: String,
    node_ids: Vec<NodeId>,
    dest_dir: String,
    trash_originals: bool,
) -> ApiResult<dustbunny_core::reclaim::ReclaimResult> {
    let op_id = uuid::Uuid::now_v7().to_string();
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let state = app.state::<AppState>();
        if let Ok(mut map) = state.reclaim_cancels.lock() {
            map.insert(op_id.clone(), Arc::clone(&cancel));
        }
    }
    let cleanup_op = op_id.clone();
    let app_for_cleanup = app.clone();
    let res = off_thread("reclaim offload", move || {
        let state = app.state::<AppState>();
        let view = state.get_or_load(&scan_id)?;
        let (nodes, scan_roots) = resolve_reclaim_nodes(&view, &node_ids)?;
        let sources: Vec<PathBuf> = nodes.iter().map(|(_, p)| p.clone()).collect();
        let data_dir = state.store.paths.root.clone();
        let user_protected: Vec<PathBuf> = state
            .settings()
            .protect_user_paths
            .iter()
            .map(PathBuf::from)
            .collect();
        let progress_app = app.clone();
        let result = dustbunny_core::reclaim::offload_paths(
            &op_id,
            &sources,
            Path::new(&dest_dir),
            &scan_roots,
            &data_dir,
            &user_protected,
            trash_originals,
            &cancel,
            move |progress| {
                let _ = progress_app.emit("reclaim-progress", progress);
            },
        )?;
        if result.trashed_originals {
            reconcile_reclaim_removed(&app, &state, &view, &nodes);
            let _ = append_pro_cleanup_journal(
                &data_dir,
                "offload",
                "reclaim_offload",
                nodes.len(),
                0,
                result.bytes_reclaimed,
                &dustbunny_core::now_rfc3339(),
            );
        }
        Ok(result)
    })
    .await;
    if let Ok(mut map) = app_for_cleanup.state::<AppState>().reclaim_cancels.lock() {
        map.remove(&cleanup_op);
    }
    res
}

#[tauri::command]
pub async fn reclaim_archive(
    app: AppHandle,
    scan_id: String,
    node_ids: Vec<NodeId>,
    dest_path: String,
    format: dustbunny_core::reclaim::ArchiveFormat,
    trash_originals: bool,
) -> ApiResult<dustbunny_core::reclaim::ReclaimResult> {
    let op_id = uuid::Uuid::now_v7().to_string();
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let state = app.state::<AppState>();
        if let Ok(mut map) = state.reclaim_cancels.lock() {
            map.insert(op_id.clone(), Arc::clone(&cancel));
        }
    }
    let cleanup_op = op_id.clone();
    let app_for_cleanup = app.clone();
    let res = off_thread("reclaim archive", move || {
        let state = app.state::<AppState>();
        let view = state.get_or_load(&scan_id)?;
        let (nodes, scan_roots) = resolve_reclaim_nodes(&view, &node_ids)?;
        let sources: Vec<PathBuf> = nodes.iter().map(|(_, p)| p.clone()).collect();
        let data_dir = state.store.paths.root.clone();
        let user_protected: Vec<PathBuf> = state
            .settings()
            .protect_user_paths
            .iter()
            .map(PathBuf::from)
            .collect();
        let progress_app = app.clone();
        let result = dustbunny_core::reclaim::archive_paths(
            &op_id,
            &sources,
            Path::new(&dest_path),
            format,
            &scan_roots,
            &data_dir,
            &user_protected,
            trash_originals,
            &cancel,
            move |progress| {
                let _ = progress_app.emit("reclaim-progress", progress);
            },
        )?;
        if result.trashed_originals {
            reconcile_reclaim_removed(&app, &state, &view, &nodes);
            let _ = append_pro_cleanup_journal(
                &data_dir,
                "archive",
                "reclaim_archive",
                nodes.len(),
                0,
                result.bytes_reclaimed,
                &dustbunny_core::now_rfc3339(),
            );
        }
        Ok(result)
    })
    .await;
    if let Ok(mut map) = app_for_cleanup.state::<AppState>().reclaim_cancels.lock() {
        map.remove(&cleanup_op);
    }
    res
}

#[tauri::command]
pub async fn reclaim_evict_cloud(
    app: AppHandle,
    scan_id: String,
    node_ids: Vec<NodeId>,
) -> ApiResult<dustbunny_core::reclaim::ReclaimResult> {
    let op_id = uuid::Uuid::now_v7().to_string();
    off_thread("reclaim evict cloud", move || {
        let state = app.state::<AppState>();
        let view = state.get_or_load(&scan_id)?;
        let (nodes, scan_roots) = resolve_reclaim_nodes(&view, &node_ids)?;
        let paths: Vec<PathBuf> = nodes.iter().map(|(_, p)| p.clone()).collect();
        let data_dir = state.store.paths.root.clone();
        let user_protected: Vec<PathBuf> = state
            .settings()
            .protect_user_paths
            .iter()
            .map(PathBuf::from)
            .collect();
        let result = dustbunny_core::reclaim::evict_cloud_paths(
            &op_id,
            &paths,
            &scan_roots,
            &data_dir,
            &user_protected,
        )?;
        if result.bytes_reclaimed > 0 {
            view.bump_revision();
            state.invalidate_cleanup_caches();
            let _ = app.emit("scan-updated", serde_json::json!({ "scan_id": view.id }));
            let _ = append_pro_cleanup_journal(
                &data_dir,
                "evict",
                "cloud_local_copies",
                nodes.len().saturating_sub(result.warnings.len()),
                result.warnings.len(),
                result.bytes_reclaimed,
                &dustbunny_core::now_rfc3339(),
            );
        }
        Ok(result)
    })
    .await
}

#[tauri::command]
pub async fn reclaim_cancel(state: State<'_, AppState>, op_id: String) -> ApiResult<bool> {
    if let Ok(map) = state.reclaim_cancels.lock()
        && let Some(flag) = map.get(&op_id)
    {
        flag.store(true, Ordering::Relaxed);
        return Ok(true);
    }
    Ok(false)
}

#[cfg(test)]
mod privileged_scan_tests {
    use super::*;

    #[test]
    fn builds_privileged_scan_cli_args_and_escapes_paths() {
        let opts = ScanOptions {
            include_hidden: false,
            cross_filesystems: true,
            exclude_patterns: vec!["*.tmp".to_owned()],
            ..ScanOptions::default()
        };
        let args = build_privileged_scan_args(
            Path::new("/tmp/db data"),
            Path::new("/Users/o'neil/paths"),
            &opts,
        );
        assert_eq!(args[0], "scan");
        assert!(args.contains(&"--data-dir".to_owned()));
        assert!(args.contains(&"--no-progress".to_owned()));
        assert!(args.contains(&"--cross-filesystems".to_owned()));
        assert!(args.contains(&"*.tmp".to_owned()));

        let script = macos_privileged_script(
            Path::new("/Applications/DustBunny.app/dustbunny"),
            &args,
            Path::new("/tmp/db data"),
        );
        assert!(script.contains("with administrator privileges"));
        assert!(script.contains("o'\\\\''neil"));

        let ps = windows_privileged_script(
            Path::new(r"C:\Program Files\DustBunny\dustbunny.exe"),
            &args,
        );
        assert!(ps.contains("-Verb RunAs"));
        assert!(ps.contains("o''neil"));
    }

    #[cfg(unix)]
    #[test]
    fn the_privileged_script_hands_the_staging_tree_back() {
        use std::os::unix::fs::MetadataExt;
        let staging = std::env::temp_dir().join(format!(
            "dustbunny-privileged-script-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&staging).unwrap();
        let args = vec![
            "scan".to_owned(),
            "--data-dir".to_owned(),
            staging.display().to_string(),
        ];

        let command =
            unix_privileged_command(Path::new("/usr/local/bin/dustbunny"), &args, &staging);
        let owner = std::fs::metadata(&staging).unwrap();
        assert!(
            command.contains(&format!("chown -R {}:{} ", owner.uid(), owner.gid())),
            "{command}"
        );
        assert!(command.contains("exit $__dustbunny_status"), "{command}");
        assert!(
            command.contains(&posix_shell_quote(&staging.display().to_string())),
            "{command}"
        );

        let script =
            macos_privileged_script(Path::new("/usr/local/bin/dustbunny"), &args, &staging);
        assert!(script.contains("chown -R"), "{script}");
        assert!(script.contains("with administrator privileges"), "{script}");

        let _ = std::fs::remove_dir_all(&staging);
    }

    fn staging_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "dustbunny-privileged-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
    fn wait_with_deadline(
        child: &mut std::process::Child,
        limit: std::time::Duration,
    ) -> Option<std::process::ExitStatus> {
        let deadline = std::time::Instant::now() + limit;
        while std::time::Instant::now() < deadline {
            if let Some(status) = child.try_wait().unwrap() {
                return Some(status);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let _ = child.kill();
        let _ = child.wait();
        None
    }

    #[cfg(unix)]
    #[test]
    fn the_root_shell_stops_the_scan_when_the_marker_appears() {
        let staging = staging_dir("marker-stop");
        let command =
            unix_privileged_command(Path::new("/bin/sleep"), &["30".to_owned()], &staging);
        let mut shell = dustbunny_core::process::command("/bin/sh")
            .arg("-c")
            .arg(&command)
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let started = std::time::Instant::now();
        std::fs::File::create(staging.join(PRIVILEGED_CANCEL_MARKER)).unwrap();

        let status = wait_with_deadline(&mut shell, std::time::Duration::from_secs(5))
            .expect("the shell stops the scan and exits once the marker appears");

        assert!(
            !status.success(),
            "a stopped scan reports failure: {status}"
        );
        assert!(started.elapsed() < std::time::Duration::from_secs(3));
        let _ = std::fs::remove_dir_all(&staging);
    }

    #[cfg(unix)]
    #[test]
    fn a_marker_left_before_launch_skips_the_scan() {
        let staging = staging_dir("marker-early");
        std::fs::File::create(staging.join(PRIVILEGED_CANCEL_MARKER)).unwrap();
        let started_file = staging.join("started");
        let command = unix_privileged_command(
            Path::new("/usr/bin/touch"),
            &[started_file.display().to_string()],
            &staging,
        );

        let status = dustbunny_core::process::command("/bin/sh")
            .arg("-c")
            .arg(&command)
            .status()
            .unwrap();

        assert_eq!(status.code(), Some(130));
        assert!(!started_file.exists(), "the scan must not start");
        let _ = std::fs::remove_dir_all(&staging);
    }

    #[test]
    fn a_cancelled_admin_scan_returns_without_waiting_for_the_child() {
        #[cfg(unix)]
        let mut command = {
            let mut command = dustbunny_core::process::command("/bin/sleep");
            command.arg("30");
            command
        };
        #[cfg(windows)]
        let mut command = {
            let mut command = dustbunny_core::process::command("cmd.exe");
            command.args(["/C", "ping -n 30 127.0.0.1"]);
            command
        };
        let staging = staging_dir("cancel-wait");
        let child = command.spawn().unwrap();
        let started = std::time::Instant::now();

        let outcome = wait_for_privileged_child(
            child,
            &staging,
            || true,
            std::time::Duration::from_millis(300),
        )
        .unwrap();

        assert!(
            matches!(outcome, PrivilegedWait::Canceled { .. }),
            "{outcome:?}"
        );
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
        assert!(
            staging.join(PRIVILEGED_CANCEL_MARKER).exists(),
            "the cancel asks the root shell to stop through the marker"
        );
        let _ = std::fs::remove_dir_all(&staging);
    }

    #[test]
    fn a_finished_admin_scan_reports_its_status() {
        #[cfg(unix)]
        let mut command = dustbunny_core::process::command("true");
        #[cfg(windows)]
        let mut command = {
            let mut command = dustbunny_core::process::command("cmd.exe");
            command.args(["/C", "exit", "0"]);
            command
        };
        let staging = staging_dir("finished");
        let child = command.spawn().unwrap();

        let outcome =
            wait_for_privileged_child(child, &staging, || false, std::time::Duration::from_secs(1))
                .unwrap();

        match outcome {
            PrivilegedWait::Finished(status) => assert!(status.success()),
            other => panic!("the child finishes on its own: {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&staging);
    }

    #[cfg(unix)]
    struct LockedFixture {
        dir: PathBuf,
        locked: PathBuf,
    }

    #[cfg(unix)]
    impl LockedFixture {
        fn new(label: &str) -> Option<Self> {
            let dir = staging_dir(label);
            let locked = dir.join("locked");
            std::fs::create_dir_all(&locked).unwrap();
            std::fs::write(locked.join("inside.bin"), vec![1u8; 9000]).unwrap();
            std::fs::write(dir.join("open.bin"), vec![1u8; 5000]).unwrap();
            let fixture = Self { dir, locked };
            fixture.lock(0o000);
            std::fs::read_dir(&fixture.locked)
                .is_err()
                .then_some(fixture)
        }

        fn lock(&self, mode: u32) {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&self.locked, std::fs::Permissions::from_mode(mode)).unwrap();
        }
    }

    #[cfg(unix)]
    impl Drop for LockedFixture {
        fn drop(&mut self) {
            self.lock(0o755);
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_admin_scan_reports_progress_and_elevates_only_refused_folders() {
        let Some(fixture) = LockedFixture::new("admin-targets") else {
            return;
        };
        let prepared = prepare_scan(ScanRequest::new(vec![fixture.dir.clone()])).unwrap();
        let mut ticks = 0;
        let mut asked = Vec::new();

        let outcome = run_privileged_scan(
            &prepared,
            |_| ticks += 1,
            |targets| {
                asked = targets.to_vec();
                Err(Error::Canceled)
            },
        )
        .unwrap();

        assert!(ticks > 0);
        assert_eq!(asked.len(), 1);
        assert!(asked[0].ends_with("locked"), "{asked:?}");
        assert_eq!(outcome.status, ScanStatus::Complete);
        assert_eq!(outcome.progress.total_files, 1);
    }

    #[test]
    fn an_admin_scan_with_nothing_refused_never_asks() {
        let dir = staging_dir("admin-open");
        std::fs::write(dir.join("open.bin"), vec![1u8; 5000]).unwrap();
        let prepared = prepare_scan(ScanRequest::new(vec![dir.clone()])).unwrap();

        let outcome =
            run_privileged_scan(&prepared, |_| {}, |_| panic!("nothing needs elevation")).unwrap();

        assert_eq!(outcome.progress.total_files, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_scan_refused_at_its_root_fails_instead_of_completing_empty() {
        let Some(fixture) = LockedFixture::new("admin-refused") else {
            return;
        };
        let prepared = prepare_scan(ScanRequest::new(vec![fixture.locked.clone()])).unwrap();
        let outcome = run_scan(&prepared, |_| {}).unwrap();

        let err = require_readable(&prepared, outcome).unwrap_err();

        assert_eq!(err.kind(), ErrorKind::Permission);
    }

    #[test]
    fn windows_privileged_arguments_keep_their_boundaries() {
        let args = vec![
            "scan".to_owned(),
            r"C:\Users\Wael Abd\My Documents".to_owned(),
            "a\"b".to_owned(),
        ];
        let script = windows_privileged_script(
            Path::new(r"C:\Program Files\DustBunny\dustbunny.exe"),
            &args,
        );

        assert!(
            script.contains("'\"C:\\Users\\Wael Abd\\My Documents\"'"),
            "{script}"
        );
        assert!(script.contains("'\"a\\\"b\"'"), "{script}");
        assert!(script.contains("@('\"scan\"',"), "{script}");
    }

    /// `CommandLineToArgvW`'s rules for one quoted argument: 2n backslashes
    /// before a quote are n literal backslashes, 2n+1 are n plus a literal
    /// quote, and any other backslash is literal.
    fn split_windows_quoted(quoted: &str) -> String {
        let inner = quoted
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'))
            .expect("a double-quoted argument");
        let chars: Vec<char> = inner.chars().collect();
        let mut out = String::new();
        let mut index = 0;
        while index < chars.len() {
            let mut backslashes = 0;
            while index < chars.len() && chars[index] == '\\' {
                backslashes += 1;
                index += 1;
            }
            if index < chars.len() && chars[index] == '"' {
                assert_eq!(backslashes % 2, 1, "an unescaped quote ends the argument");
                out.extend(std::iter::repeat_n('\\', backslashes / 2));
                out.push('"');
                index += 1;
            } else if index == chars.len() {
                assert_eq!(backslashes % 2, 0, "a trailing backslash escapes the close");
                out.extend(std::iter::repeat_n('\\', backslashes / 2));
            } else {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(chars[index]);
                index += 1;
            }
        }
        out
    }

    #[test]
    fn windows_arguments_ending_in_a_backslash_keep_it() {
        assert_eq!(windows_quoted_argument(r"C:\"), r#""C:\\""#);
        assert_eq!(
            windows_quoted_argument(r"C:\Program Files\"),
            r#""C:\Program Files\\""#
        );
        assert_eq!(windows_quoted_argument(r#"a\"b"#), r#""a\\\"b""#);
        assert_eq!(windows_argument(r"C:\"), r#"'"C:\\"'"#);

        for original in [
            r"C:\",
            r"D:\",
            r"C:\Program Files\",
            r"C:\Users\Wael Abd\My Documents",
            r#"a"b"#,
            r#"a\"b"#,
            r#"a\\"b\\"#,
            r"\\server\share\",
            "o'neil",
            "",
        ] {
            assert_eq!(
                split_windows_quoted(&windows_quoted_argument(original)),
                original,
                "{original}"
            );
        }
    }
}

#[cfg(test)]
mod scan_outcome_tests {
    use super::*;

    #[test]
    fn a_stopped_scan_is_canceled_without_an_error() {
        let (status, failure) = scan_error_outcome(&Error::Canceled);
        assert_eq!(status, ScanStatus::Canceled);
        assert!(failure.is_none());
    }

    #[test]
    fn a_failed_scan_keeps_its_kind_code_and_message() {
        let err = Error::Permission("/private/var/db".to_owned());
        let (status, failure) = scan_error_outcome(&err);
        assert_eq!(status, ScanStatus::Failed);
        let (code, message) = failure.expect("a failure");
        assert_eq!(code, "permission_denied");
        assert_eq!(message, "permission denied: /private/var/db");
    }
}
