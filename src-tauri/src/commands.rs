use crate::open;
use crate::state::{AppState, IndexData, IndexStatus, ScanView};
use crate::window_chrome;
use dustbunny_core::Error;
use dustbunny_core::cleanup::{
    CleanupCategory, CleanupPlan, CleanupResult, CleanupScan, DuplicateOptions, SafetyLevel,
    apply_duplicates, collect_duplicate_candidates, delete_paths_permanently, find_duplicates,
    plan_from_nodes, scan_tree_for_cleanup, trash_paths, validate_path_for_cleanup,
};
use dustbunny_core::coverage::{CoverageReport, RootCoverage};
use dustbunny_core::index::{IndexStore, meta_from_outcome};
use dustbunny_core::platform::EntryKind;
use dustbunny_core::scan::{
    ScanOptions, ScanProgress, ScanRequest, ScanStatus, prepare_scan, run_scan,
};
use dustbunny_core::settings::Settings;
use dustbunny_core::store::{CoverageSummary, LiveStateMeta, SnapshotMeta, SnapshotTotals};
use dustbunny_core::tree::{ChildSort, NodeId, Tree};
use dustbunny_core::volumes::VolumeInfo;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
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
        Self {
            code: "io".to_owned(),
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

type ApiResult<T> = Result<T, ApiError>;

#[derive(Debug, Serialize)]
pub struct AppInfo {
    pub name: String,
    pub version: String,
    pub data_dir: String,
    pub home_dir: Option<String>,
    pub startup_scan: Option<String>,
    pub startup_path: Option<String>,
    pub startup_tab: Option<String>,
    pub startup_search: bool,
    pub startup_search_query: Option<String>,
    pub startup_route: Option<String>,
    pub snapshot_count: usize,
    pub snapshot_bytes: u64,
    pub platform: String,
    pub arch: String,
    pub debug: bool,
    pub window_material: String,
}

#[derive(Debug, Serialize)]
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
    pub kind: String,
    pub size: u64,
    pub allocated: u64,
    pub mtime: i64,
    pub child_count: u32,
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
    pub kind: String,
    pub size: u64,
    pub allocated: u64,
    pub mtime: i64,
    pub child_count: u32,
    pub file_count: u32,
    pub dir_count: u32,
    pub flags: u16,
    pub is_dir: bool,
    pub is_other: bool,
    pub other_count: u32,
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
    pub kind: String,
    pub size: u64,
    pub allocated: u64,
    pub mtime: i64,
    pub child_count: u32,
    pub file_count: u32,
    pub flags: u16,
    pub is_dir: bool,
}

#[derive(Debug, Serialize)]
pub struct ChildrenPage {
    pub scan_id: String,
    pub node_id: NodeId,
    pub total: usize,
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
    pub live: LiveStateMeta,
    pub saved: bool,
    pub created_at: Option<String>,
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
    pub roots: Vec<String>,
    pub include_hidden: Option<bool>,
    pub cross_filesystems: Option<bool>,
    pub exclude_patterns: Option<Vec<String>>,
    pub live_updates: Option<bool>,
    #[serde(default = "default_save")]
    pub save: bool,
}

fn default_save() -> bool {
    true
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

#[tauri::command]
pub async fn update_install(app: AppHandle) -> ApiResult<()> {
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
    let _ = app.emit(
        "update-progress",
        json!({ "state": "starting", "version": version, "downloaded": 0, "total": null }),
    );
    update
        .download_and_install(
            move |chunk, total| {
                downloaded += chunk;
                let _ = app_for_progress.emit(
                    "update-progress",
                    json!({
                        "state": "downloading",
                        "version": version_for_progress,
                        "downloaded": downloaded,
                        "total": total,
                    }),
                );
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
pub fn app_info(state: State<'_, AppState>) -> AppInfo {
    AppInfo {
        name: dustbunny_core::APP_NAME.to_owned(),
        version: dustbunny_core::APP_VERSION.to_owned(),
        data_dir: state.store.paths.root.display().to_string(),
        home_dir: dustbunny_core::volumes::home_dir().map(|path| path.display().to_string()),
        startup_scan: state.startup_scan.clone(),
        startup_path: state.startup_path.clone(),
        startup_tab: state.startup_tab.clone(),
        startup_search: state.startup_search,
        startup_search_query: state.startup_search_query.clone(),
        startup_route: state.startup_route.clone(),
        snapshot_count: state.store.list().map(|list| list.len()).unwrap_or(0),
        snapshot_bytes: state.store.total_bytes(),
        platform: std::env::consts::OS.to_owned(),
        arch: std::env::consts::ARCH.to_owned(),
        debug: cfg!(debug_assertions),
        window_material: window_chrome::material().to_owned(),
    }
}

#[tauri::command]
pub fn index_status(state: State<'_, AppState>) -> IndexStatus {
    state.index_status()
}

#[tauri::command]
pub fn index_build(
    app: AppHandle,
    state: State<'_, AppState>,
    request: IndexBuildRequest,
) -> ApiResult<IndexStatus> {
    if state.index_status().state == "building" {
        return Err(ApiError::from("the index is already building".to_owned()));
    }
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
        return Err(ApiError::from(
            "choose at least one location for the index".to_owned(),
        ));
    }
    settings.index_enabled = true;
    settings.index_roots = roots
        .iter()
        .map(|root| root.display().to_string())
        .collect();
    settings.save(&state.store.paths.settings_file)?;
    if let Ok(mut slot) = state.settings.write() {
        *slot = settings.clone();
    }
    let mut options = settings.to_scan_options();
    options.live_updates = false;
    options.exclude_app_data = true;
    let prepared = Arc::new(prepare_scan(ScanRequest { roots, options })?);
    let root_coverages = prepared.scope.roots.clone();
    let initial = IndexStatus {
        state: "building".to_owned(),
        enabled: true,
        built_at: None,
        roots: root_coverages,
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
    std::thread::Builder::new()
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
                        "roots": [],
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
                    let tree = match tree_arc.read() {
                        Ok(tree) => tree,
                        Err(_) => {
                            let mut status = state.index_status();
                            status.state = "error".to_owned();
                            status.error = Some("index tree lock poisoned".to_owned());
                            status.progress = None;
                            state.set_index_status(status.clone());
                            let _ = app_handle.emit("index-status", status);
                            return;
                        }
                    };
                    let totals = SnapshotTotals {
                        logical: tree.total_logical,
                        allocated: tree.total_allocated,
                        files: tree.total_files,
                        dirs: tree.total_dirs,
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
                            state.set_index_status(status.clone());
                            let _ = app_handle.emit("index-status", status);
                            return;
                        }
                    };
                    if let Err(err) = index_store.save(&meta, &tree) {
                        let mut status = state.index_status();
                        status.state = "error".to_owned();
                        status.error = Some(err.to_string());
                        status.progress = None;
                        state.set_index_status(status.clone());
                        let _ = app_handle.emit("index-status", status);
                        return;
                    }
                    drop(tree);
                    if let Ok(mut slot) = state.index.lock() {
                        *slot = Some(Arc::new(IndexData { tree: tree_arc }));
                    }
                    let status = IndexStatus {
                        state: if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                            "canceled".to_owned()
                        } else {
                            "ready".to_owned()
                        },
                        enabled: true,
                        built_at: Some(meta.built_at.clone()),
                        roots: meta.roots.clone(),
                        totals: Some(meta.totals.clone()),
                        progress: Some(outcome.progress.clone()),
                        error: None,
                    };
                    state.set_index_status(status.clone());
                    if let Ok(mut slot) = state.index_cancel.lock() {
                        *slot = None;
                    }
                    let _ = app_handle.emit("index-status", status);
                }
                Err(err) => {
                    let mut status = state.index_status();
                    status.state = "error".to_owned();
                    status.error = Some(err.to_string());
                    status.progress = None;
                    state.set_index_status(status.clone());
                    if let Ok(mut slot) = state.index_cancel.lock() {
                        *slot = None;
                    }
                    let _ = app_handle.emit("index-status", status);
                }
            }
        })
        .map_err(|err| ApiError::from(format!("cannot start index build: {err}")))?;
    Ok(initial)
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
pub fn index_clear(state: State<'_, AppState>) -> ApiResult<IndexStatus> {
    if state.index_status().state == "building" {
        return Err(ApiError::from("cancel the index build first".to_owned()));
    }
    IndexStore::open(&state.store.paths.root)?.clear()?;
    if let Ok(mut slot) = state.index.lock() {
        *slot = None;
    }
    let status = IndexStatus::empty(state.settings().index_enabled);
    state.set_index_status(status.clone());
    Ok(status)
}

#[tauri::command]
pub fn index_search(
    state: State<'_, AppState>,
    query: String,
    limit: Option<usize>,
) -> ApiResult<dustbunny_core::search::SearchResponse> {
    if let Some(data) = state.index.lock().ok().and_then(|slot| slot.clone()) {
        let tree = data
            .tree
            .read()
            .map_err(|_| ApiError::from("index tree lock poisoned".to_owned()))?;
        return Ok(dustbunny_core::search::search_tree(
            &tree,
            &query,
            limit.unwrap_or(100).clamp(1, 500),
        ));
    }
    let index_store = IndexStore::open(&state.store.paths.root)?;
    let _meta = index_store
        .meta()?
        .ok_or_else(|| ApiError::from("the Dust Index has not been built".to_owned()))?;
    let tree = index_store
        .load_tree()?
        .ok_or_else(|| ApiError::from("the Dust Index tree is missing".to_owned()))?;
    let response =
        dustbunny_core::search::search_tree(&tree, &query, limit.unwrap_or(100).clamp(1, 500));
    if let Ok(mut slot) = state.index.lock() {
        *slot = Some(Arc::new(IndexData {
            tree: Arc::new(std::sync::RwLock::new(tree)),
        }));
    }
    Ok(response)
}

#[tauri::command]
pub fn volumes_list() -> Vec<VolumeInfo> {
    dustbunny_core::volumes::list_volumes()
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
pub fn scan_start(
    app: AppHandle,
    state: State<'_, AppState>,
    request: StartScanRequest,
) -> ApiResult<ScanSummary> {
    let roots: Vec<PathBuf> = request.roots.into_iter().map(PathBuf::from).collect();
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
    let prepared = Arc::new(prepare_scan(ScanRequest::new(roots).with_options(options))?);
    state.stop_all_live();
    let view = Arc::new(ScanView::active(Arc::clone(&prepared)));
    state.remember(Arc::clone(&view));
    let scan_id = view.id.clone();
    let store = state.store.clone();
    let app_handle = app.clone();
    let view_for_thread = Arc::clone(&view);
    std::thread::Builder::new()
        .name(format!("dustbunny-scan-{scan_id}"))
        .spawn(move || {
            let progress_view = Arc::clone(&view_for_thread);
            let progress_app = app_handle.clone();
            let outcome = run_scan(&prepared, move |progress| {
                progress_view.set_progress(progress.clone());
                let _ = progress_app.emit(
                    "scan-progress",
                    json!({
                        "scan_id": progress_view.id,
                        "progress": progress,
                    }),
                );
            });
            match outcome {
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
                                view_for_thread.set_error(err.to_string());
                                false
                            }
                        }
                    } else {
                        false
                    };
                    if view_for_thread.live().enabled {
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
                    view_for_thread.set_status(ScanStatus::Failed);
                    view_for_thread.set_error(err.to_string());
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
        })
        .map_err(|err| ApiError::from(format!("cannot start scanner thread: {err}")))?;
    Ok(summary_from_view(&view, false))
}

#[tauri::command]
pub fn scan_cancel(state: State<'_, AppState>, scan_id: String) -> ApiResult<bool> {
    let view = state.get_or_load(&scan_id)?;
    Ok(view.cancel())
}

#[tauri::command]
pub fn scan_set_live(
    app: AppHandle,
    state: State<'_, AppState>,
    scan_id: String,
    enabled: bool,
) -> ApiResult<ScanSummary> {
    let view = state.get_or_load(&scan_id)?;
    if enabled {
        let prepared = view.prepared.lock().ok().and_then(|slot| slot.clone());
        if let Some(prepared) = prepared {
            let config = crate::live::config_from_prepared(&prepared);
            crate::live::start(app, Arc::clone(&view), state.store.clone(), config)?;
        } else {
            crate::live::start_loaded(app, Arc::clone(&view), state.store.clone())?;
        }
    } else {
        view.stop_live();
    }
    Ok(summary_from_view(&view, true))
}

#[tauri::command]
pub fn scan_get(state: State<'_, AppState>, scan_id: String) -> ApiResult<ScanSummary> {
    let view = state.get_or_load(&scan_id)?;
    Ok(summary_from_view(&view, true))
}

#[tauri::command]
pub fn scan_get_layout(
    state: State<'_, AppState>,
    scan_id: String,
    focus: Option<NodeId>,
    depth: Option<u32>,
    max_children: Option<u32>,
    metric: Option<String>,
) -> ApiResult<LayoutResponse> {
    let view = state.get_or_load(&scan_id)?;
    let tree = view
        .tree
        .read()
        .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
    let focus = tree.fit_to_root(focus);
    let depth = depth.unwrap_or(4).clamp(1, 7);
    let max_children = max_children.unwrap_or(12).clamp(2, 60) as usize;
    let by_logical = metric.as_deref() == Some("logical");
    let metric_label = if by_logical { "logical" } else { "allocated" };
    let sort = if by_logical {
        ChildSort::SizeDesc
    } else {
        ChildSort::AllocatedDesc
    };
    let mut budget = 5000usize;
    let mut truncated = false;
    let focus_node = build_layout_node(
        &tree,
        focus,
        depth,
        max_children,
        sort,
        &mut budget,
        &mut truncated,
    );
    let mut ancestors = Vec::new();
    let mut current = tree
        .nodes
        .get(focus as usize)
        .map(|node| node.parent)
        .unwrap_or(tree.root_id);
    while current != tree.root_id && (current as usize) < tree.nodes.len() {
        ancestors.push(node_summary(&tree, current));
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
pub fn scan_get_children(
    state: State<'_, AppState>,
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
    if node as usize >= tree.nodes.len() || tree.nodes[node as usize].dead {
        return Err(ApiError::from("node no longer exists".to_owned()));
    }
    let sort = match sort.as_deref() {
        Some("size") => ChildSort::SizeDesc,
        Some("name") => ChildSort::NameAsc,
        Some("mtime") => ChildSort::MtimeDesc,
        _ => ChildSort::AllocatedDesc,
    };
    let mut ids = tree.children_sorted(node, sort);
    if let Some(filter) = filter
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        let needle = filter.to_lowercase();
        ids.retain(|id| tree.name(*id).to_lowercase().contains(&needle));
    }
    let total = ids.len();
    let offset = offset.unwrap_or(0).min(total);
    let limit = limit.unwrap_or(200).clamp(1, 500);
    let end = offset.saturating_add(limit).min(total);
    let rows = ids[offset..end]
        .iter()
        .map(|id| node_row(&tree, *id))
        .collect();
    Ok(ChildrenPage {
        scan_id: view.id.clone(),
        node_id: node,
        total,
        offset,
        limit,
        has_more: end < total,
        rows,
    })
}

#[tauri::command]
pub fn scan_get_node(
    state: State<'_, AppState>,
    scan_id: String,
    node: NodeId,
) -> ApiResult<NodeSummary> {
    let view = state.get_or_load(&scan_id)?;
    let tree = view
        .tree
        .read()
        .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
    if node as usize >= tree.nodes.len() || tree.nodes[node as usize].dead {
        return Err(ApiError::from("node no longer exists".to_owned()));
    }
    Ok(node_summary(&tree, node))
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

#[tauri::command]
pub fn history_compare(
    state: State<'_, AppState>,
    base_id: String,
    target_id: String,
) -> ApiResult<HistoryComparisonResponse> {
    let base = state.store.load_meta(&base_id)?;
    let target = state.store.load_meta(&target_id)?;
    Ok(HistoryComparisonResponse {
        comparison: dustbunny_core::diff::compare_history(&base, &target),
        base_available: state.get_loaded(&base_id).is_some(),
        target_available: state.get_loaded(&target_id).is_some(),
    })
}

#[tauri::command]
pub async fn cleanup_scan(app: AppHandle, scan_id: String) -> ApiResult<CleanupScan> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let view = state.get_or_load(&scan_id)?;
        let options = DuplicateOptions::default();
        let (mut scan, candidates) = {
            let tree = view
                .tree
                .read()
                .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
            (
                scan_tree_for_cleanup(&tree, &view.id),
                collect_duplicate_candidates(&tree, options.min_bytes),
            )
        };
        let duplicates = find_duplicates(candidates, &view.id, &options);
        apply_duplicates(&mut scan, duplicates);
        Ok(scan)
    })
    .await
    .map_err(|err| ApiError::from(format!("cleanup scan task failed: {err}")))?
}

#[tauri::command]
pub fn cleanup_preview(
    state: State<'_, AppState>,
    request: CleanupPreviewRequest,
) -> ApiResult<CleanupPlan> {
    let view = state.get_or_load(&request.scan_id)?;
    let tree = view
        .tree
        .read()
        .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
    let meta_roots = view
        .meta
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
        .unwrap_or_default();
    let mut plan = plan_from_nodes(
        &tree,
        &view.id,
        request.items.iter().map(|item| item.node_id).collect(),
        &meta_roots,
        &state.store.paths.root,
    )?;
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
    if let Ok(mut slot) = state.cleanup_plans.lock() {
        slot.insert(plan.token.clone(), plan.clone());
    }
    Ok(plan)
}

#[tauri::command]
pub fn cleanup_execute(
    state: State<'_, AppState>,
    request: CleanupExecuteRequest,
) -> ApiResult<CleanupResult> {
    let plan = state
        .cleanup_plans
        .lock()
        .ok()
        .and_then(|mut slot| slot.remove(&request.token))
        .ok_or_else(|| ApiError::from("cleanup plan expired; review again".to_owned()))?;
    if request.mode == "permanent" && !request.confirmed {
        if let Ok(mut slot) = state.cleanup_plans.lock() {
            slot.insert(plan.token.clone(), plan.clone());
        }
        return Err(ApiError::from(
            "permanent deletion was not confirmed".to_owned(),
        ));
    }
    let view = state.get_or_load(&plan.scan_id)?;
    let scan_roots = view
        .meta
        .lock()
        .ok()
        .and_then(|slot| slot.clone())
        .map(|meta| {
            meta.roots
                .into_iter()
                .map(|root| PathBuf::from(root.display_path))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    for item in &plan.items {
        validate_path_for_cleanup(
            &PathBuf::from(&item.path),
            &scan_roots,
            &state.store.paths.root,
        )?;
    }
    let result = if request.mode == "permanent" {
        delete_paths_permanently(&plan)
    } else {
        trash_paths(&plan)
    };
    {
        let mut tree = view
            .tree
            .write()
            .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
        for item in &plan.items {
            if !Path::new(&item.path).exists()
                && tree
                    .nodes
                    .get(item.node_id as usize)
                    .is_some_and(|node| !node.dead)
            {
                tree.remove_subtree(item.node_id);
            }
        }
        let totals = SnapshotTotals {
            logical: tree.total_logical,
            allocated: tree.total_allocated,
            files: tree.total_files,
            dirs: tree.total_dirs,
        };
        let live = view.live();
        if let Err(err) = state.store.persist_live(&view.id, &tree, totals, &live) {
            tracing::warn!(?err, scan_id = %view.id, "cannot persist cleanup result");
        }
    }
    view.bump_revision();
    if let Err(err) = append_cleanup_journal(&state.store.paths.root, &plan, &result) {
        tracing::warn!(?err, "cannot write cleanup journal");
    }
    let _ = (&plan, &result);
    Ok(result)
}

#[tauri::command]
pub fn search_scan(
    state: State<'_, AppState>,
    scan_id: String,
    query: String,
    limit: Option<usize>,
) -> ApiResult<dustbunny_core::search::SearchResponse> {
    let view = state.get_or_load(&scan_id)?;
    let tree = view
        .tree
        .read()
        .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
    Ok(dustbunny_core::search::search_tree(
        &tree,
        &query,
        limit.unwrap_or(100).clamp(1, 500),
    ))
}

#[tauri::command]
pub fn coverage_get(state: State<'_, AppState>, scan_id: String) -> ApiResult<CoverageReport> {
    let view = state.get_or_load(&scan_id)?;
    if let Some(coverage) = view.coverage.lock().ok().and_then(|slot| slot.clone()) {
        return Ok(coverage);
    }
    Err(ApiError::from("coverage is not available yet".to_owned()))
}

#[tauri::command]
pub fn history_list(state: State<'_, AppState>) -> ApiResult<Vec<HistoryEntry>> {
    Ok(state
        .store
        .list()?
        .into_iter()
        .map(|meta| HistoryEntry {
            available: state.get_loaded(&meta.id).is_some(),
            meta,
        })
        .collect())
}

#[tauri::command]
pub fn history_delete(state: State<'_, AppState>, scan_id: String) -> ApiResult<()> {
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
}

#[tauri::command]
pub fn history_clear(state: State<'_, AppState>) -> ApiResult<usize> {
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
}

#[tauri::command]
pub fn history_pin(
    state: State<'_, AppState>,
    scan_id: String,
    pinned: bool,
) -> ApiResult<SnapshotMeta> {
    let meta = state.store.set_pinned(&scan_id, pinned)?;
    if let Some(view) = state.get_loaded(&scan_id) {
        view.set_meta(meta.clone());
    }
    Ok(meta)
}

#[tauri::command]
pub fn settings_get(state: State<'_, AppState>) -> Settings {
    state.settings()
}

#[tauri::command]
pub fn settings_set(state: State<'_, AppState>, settings: Settings) -> ApiResult<Settings> {
    let mut settings = settings;
    settings.sanitize();
    settings.save(&state.store.paths.settings_file)?;
    if let Ok(mut slot) = state.settings.write() {
        *slot = settings.clone();
    }
    Ok(settings)
}

#[tauri::command]
pub fn path_open(path: String) -> ApiResult<()> {
    open::open_path(&PathBuf::from(path)).map_err(ApiError::from)
}

#[tauri::command]
pub fn path_reveal(path: String) -> ApiResult<()> {
    open::reveal_path(&PathBuf::from(path)).map_err(ApiError::from)
}

fn summary_from_view(view: &ScanView, saved: bool) -> ScanSummary {
    let prepared = view.prepared.lock().ok().and_then(|slot| slot.clone());
    let progress = view.progress.lock().ok().and_then(|slot| slot.clone());
    let meta = view.meta.lock().ok().and_then(|slot| slot.clone());
    let roots = meta
        .as_ref()
        .map(|meta| meta.scope.roots.clone())
        .or_else(|| {
            prepared
                .as_ref()
                .map(|prepared| prepared.scope.roots.clone())
        })
        .unwrap_or_default();
    let totals = view
        .tree
        .read()
        .map(|tree| Totals::from(&*tree))
        .unwrap_or(Totals {
            logical: 0,
            allocated: 0,
            files: 0,
            dirs: 0,
        });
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

fn node_summary(tree: &Tree, id: NodeId) -> NodeSummary {
    let node = &tree.nodes[id as usize];
    NodeSummary {
        id,
        parent_id: node.parent,
        name: if id == tree.root_id {
            "All locations".to_owned()
        } else {
            tree.name(id)
        },
        path: if id == tree.root_id {
            String::new()
        } else {
            tree.display_path(id)
        },
        kind: kind_label(node.kind).to_owned(),
        size: node.size,
        allocated: node.allocated,
        mtime: node.mtime,
        child_count: tree.child_count(id) as u32,
        file_count: node.file_count,
        dir_count: node.dir_count,
        flags: node.flags,
        is_dir: node.kind == EntryKind::Directory,
        is_root: tree.is_root(id),
    }
}

fn node_row(tree: &Tree, id: NodeId) -> NodeRow {
    let node = &tree.nodes[id as usize];
    NodeRow {
        id,
        name: tree.name(id),
        path: tree.display_path(id),
        kind: kind_label(node.kind).to_owned(),
        size: node.size,
        allocated: node.allocated,
        mtime: node.mtime,
        child_count: tree.child_count(id) as u32,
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
        let ids = tree.children_sorted(id, sort);
        let total = ids.len();
        let take = if total > max_children {
            max_children.saturating_sub(1)
        } else {
            total
        }
        .min(*budget);
        for child in ids.iter().take(take) {
            if *budget == 0 {
                *truncated = true;
                break;
            }
            *budget -= 1;
            children.push(build_layout_node(
                tree,
                *child,
                depth - 1,
                max_children,
                sort,
                budget,
                truncated,
            ));
        }
        if total > take {
            let rest = &ids[take..];
            let mut other = LayoutNode {
                id: u32::MAX - 1,
                name: String::new(),
                kind: "other".to_owned(),
                size: 0,
                allocated: 0,
                mtime: 0,
                child_count: rest.len() as u32,
                file_count: 0,
                dir_count: 0,
                flags: 0,
                is_dir: false,
                is_other: true,
                other_count: rest.len() as u32,
                children: Vec::new(),
            };
            for child in rest {
                let n = &tree.nodes[*child as usize];
                other.size = other.size.saturating_add(n.size);
                other.allocated = other.allocated.saturating_add(n.allocated);
                other.file_count = other.file_count.saturating_add(n.file_count);
            }
            children.push(other);
            *truncated = true;
        }
    }
    LayoutNode {
        id,
        name: if id == tree.root_id {
            "All locations".to_owned()
        } else {
            tree.name(id)
        },
        kind: kind_label(node.kind).to_owned(),
        size: node.size,
        allocated: node.allocated,
        mtime: node.mtime,
        child_count: tree.child_count(id) as u32,
        file_count: node.file_count,
        dir_count: node.dir_count,
        flags: node.flags,
        is_dir: node.kind == EntryKind::Directory,
        is_other: false,
        other_count: 0,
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
    plan: &CleanupPlan,
    result: &CleanupResult,
) -> std::io::Result<()> {
    use std::io::Write;
    let dir = data_root.join("cleanup");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("journal.jsonl");
    let entry = json!({
        "at": dustbunny_core::now_rfc3339(),
        "scan_id": plan.scan_id,
        "token": plan.token,
        "items": plan.items,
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
    window.show().map_err(|err| ApiError {
        code: "window".to_owned(),
        message: err.to_string(),
    })?;
    let _ = window.set_focus();
    Ok(())
}
