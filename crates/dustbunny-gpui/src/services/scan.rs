use super::privileged::{require_readable, run_privileged_scan, scan_elevated};
use super::remote::{CloudConnectRequest, SshConnectRequest, ssh_probe_error};
use super::state::{AppState, ScanView};
use super::{ApiError, ApiResult, Event, Services, live};
use dustbunny_core::coverage::{CoverageReport, RootCoverage};
use dustbunny_core::export::{ExportOptions, ExportStats, collect_scan_export, write_scan_export};
use dustbunny_core::filetypes::{
    ExtSubtreeTotals, ExtensionBreakdown, ExtensionFilesPage, ExtensionGroupFiles,
    compute_ext_subtree_totals, extension_file_ids, extension_files_page, group_files_by_extension,
    summarize_extensions,
};
use dustbunny_core::platform::EntryKind;
use dustbunny_core::remote::{rclone, ssh};
use dustbunny_core::scan::{
    ScanProgress, ScanRequest, ScanStatus, prepare_remote_scan, prepare_scan, run_scan,
};
use dustbunny_core::search::{SearchResponse, search_tree_until};
use dustbunny_core::source::{
    CloudTarget, RemoteSpec, ScanOrigin, SshAuthKind, SshConnect, SshSecret,
};
use dustbunny_core::store::{CoverageSummary, LiveStateMeta, SnapshotMeta};
use dustbunny_core::tree::{ChildSort, NodeId, Tree};
use dustbunny_core::{Error, ErrorKind};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug)]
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

#[derive(Clone, Debug)]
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

#[derive(Clone, Debug)]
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
    pub ext_group: Option<String>,
    pub children: Vec<LayoutNode>,
}

#[derive(Clone, Debug)]
pub struct LayoutResponse {
    pub scan_id: String,
    pub revision: u64,
    pub status: ScanStatus,
    pub focus: LayoutNode,
    pub ancestors: Vec<NodeSummary>,
    pub totals: Totals,
    pub truncated: bool,
}

#[derive(Clone, Debug)]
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

#[derive(Clone, Debug)]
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

#[derive(Clone, Debug)]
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
    pub awaits_permission: bool,
    pub missed_elevation: bool,
}

#[derive(Clone, Debug, Default)]
pub struct StartScanRequest {
    pub roots: Vec<String>,
    pub include_hidden: Option<bool>,
    pub cross_filesystems: Option<bool>,
    pub exclude_patterns: Option<Vec<String>>,
    pub live_updates: Option<bool>,
    pub privileged: Option<bool>,
    /// Keep no record of this run, e.g. for a cleanup sweep.
    pub session_only: bool,
    /// Another machine or a cloud account to read instead of `roots`.
    pub source: Option<StartSource>,
}

#[derive(Clone, Debug)]
pub enum StartSource {
    Ssh(SshConnectRequest),
    Cloud(CloudConnectRequest),
}

pub fn scan_start(app: &Services, request: StartScanRequest) -> ApiResult<ScanSummary> {
    let state: &AppState = app;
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
    let save = !request.session_only;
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
            Arc::new(prepare_scan(ScanRequest { roots, options })?)
        }
    };
    if let Some(running) = running_scan_like(state, &prepared, save) {
        return Ok(summary_from_view(&running, false));
    }
    state.stop_all_live();
    let view = Arc::new(ScanView::active(Arc::clone(&prepared)));
    view.set_save(save);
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
                progress_app.emit(Event::ScanProgress {
                    scan_id: progress_view.id.clone(),
                    progress: progress.clone(),
                });
            };
            let outcome = if prepared.options.privileged {
                let report = |awaits| {
                    view_for_thread.set_awaits_permission(awaits);
                    app_handle.emit(Event::ScanUpdated {
                        scan_id: scan_id.clone(),
                    });
                };
                run_privileged_scan(&prepared, on_progress, |targets, allowed| {
                    report(true);
                    scan_elevated(&prepared, targets, || {
                        report(false);
                        allowed();
                    })
                    .inspect_err(|_| {
                        view_for_thread.set_missed_elevation();
                        report(false);
                    })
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
                    app_handle.emit(Event::ScanSaving {
                        scan_id: scan_id.clone(),
                        status: outcome.status,
                        progress: outcome.progress.clone(),
                    });
                    let saved = if save {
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
                        app_handle.stop_other_live_watchers(&scan_id);
                        let live_config = live::config_from_prepared(&prepared);
                        if let Err(err) = live::start(
                            app_handle.clone(),
                            Arc::clone(&view_for_thread),
                            store.clone(),
                            live_config,
                        ) {
                            tracing::warn!(?err, "could not start live monitoring");
                        }
                    }
                    let summary = summary_from_view(&view_for_thread, saved);
                    app_handle.emit(Event::ScanFinished {
                        scan_id: scan_id.clone(),
                        summary: Box::new(summary),
                    });
                }
                Err(err) => {
                    let (status, failure) = scan_error_outcome(&err);
                    view_for_thread.set_status(status);
                    if let Some((code, message)) = failure {
                        view_for_thread.set_failure(code, message);
                    }
                    view_for_thread.bump_revision();
                    let summary = summary_from_view(&view_for_thread, false);
                    app_handle.emit(Event::ScanFinished {
                        scan_id: scan_id.clone(),
                        summary: Box::new(summary),
                    });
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

pub fn search_scan(
    state: &AppState,
    scan_id: &str,
    query: &str,
    limit: usize,
) -> ApiResult<SearchResponse> {
    let view = state.get_or_load(scan_id)?;
    let generation = view.search_generation.fetch_add(1, Ordering::AcqRel) + 1;
    let tree = view
        .tree
        .read()
        .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
    search_tree_until(&tree, query, limit, view.is_remote(), &|| {
        view.search_generation.load(Ordering::Acquire) != generation
    })
    .ok_or_else(super::superseded)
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

pub fn scan_cancel(app: &Services, scan_id: &str) -> ApiResult<bool> {
    let state: &AppState = app;
    let Some(view) = state.get_loaded(scan_id) else {
        return Ok(false);
    };
    Ok(view.cancel())
}

/// Drop a completed session-only scan from memory. Saved records and running
/// scans are left alone.
pub fn scan_release(app: &Services, scan_id: &str) -> ApiResult<bool> {
    let state: &AppState = app;
    let Some(view) = state.get_loaded(scan_id) else {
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
    let removed = state.remove(scan_id).is_some();
    if removed {
        state.invalidate_duplicates(scan_id);
    }
    Ok(removed)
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

pub fn scan_set_live(app: &Services, scan_id: &str, enabled: bool) -> ApiResult<ScanSummary> {
    let state: &AppState = app;
    let view = state.get_or_load(scan_id)?;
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
                let config = live::config_from_prepared(&prepared);
                live::start(app.clone(), Arc::clone(&view), state.store.clone(), config)?;
            } else {
                live::start_loaded(app.clone(), Arc::clone(&view), state.store.clone())?;
            }
        }
        LiveToggle::Stop => view.stop_live(),
    }
    Ok(summary_from_view(&view, true))
}

pub fn scan_get(app: &Services, scan_id: &str) -> ApiResult<ScanSummary> {
    let state: &AppState = app;
    let view = state.get_or_load(scan_id)?;
    Ok(summary_from_view(&view, true))
}

/// The scans still walking their roots, so other pages can show them.
pub fn scans_running(app: &Services) -> ApiResult<Vec<ScanSummary>> {
    let state: &AppState = app;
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
}

pub fn scan_get_extensions(
    app: &Services,
    scan_id: &str,
    focus: Option<NodeId>,
    by_logical: bool,
    limit: usize,
) -> ApiResult<ExtensionBreakdown> {
    let state: &AppState = app;
    let view = state.get_or_load(scan_id)?;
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
}

#[allow(clippy::too_many_arguments)]
pub fn scan_get_extension_files(
    app: &Services,
    scan_id: &str,
    focus: Option<NodeId>,
    ext: String,
    sort: &str,
    by_logical: bool,
    offset: usize,
    limit: usize,
    filter: Option<String>,
) -> ApiResult<ExtensionFilesPage> {
    let state: &AppState = app;
    let view = state.get_or_load(scan_id)?;
    let posix = view.is_remote();
    let tree = view
        .tree
        .read()
        .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
    let focus = tree.fit_to_root(focus);
    let filter = filter
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    let ext_key = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    let matched = cached(
        &view.ext_files_cache,
        view.cache_revision(),
        (focus, ext_key, sort.to_owned(), by_logical, filter.clone()),
        16,
        || {
            Arc::new(extension_file_ids(
                &tree,
                focus,
                &ext,
                sort,
                by_logical,
                filter.as_deref(),
                posix,
            ))
        },
    );
    Ok(extension_files_page(
        &tree, focus, &matched, offset, limit, posix,
    ))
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
pub fn scan_children_filtered(
    app: &Services,
    scan_id: &str,
    node: NodeId,
    clauses: Vec<dustbunny_core::filter::FilterClause>,
    metric: dustbunny_core::filter::FilterMetric,
    sort: ChildSort,
    offset: usize,
    limit: usize,
) -> ApiResult<ChildrenPage> {
    let state: &AppState = app;
    let view = state.get_or_load(scan_id)?;
    let tree = view
        .tree
        .read()
        .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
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
}

#[allow(clippy::too_many_arguments)]
pub fn scan_layout(
    state: &AppState,
    scan_id: &str,
    focus: Option<NodeId>,
    depth: u32,
    max_children: u32,
    by_logical: bool,
    ext_filter: Option<&str>,
    by_extension: bool,
) -> ApiResult<LayoutResponse> {
    let view = state.get_or_load(scan_id)?;
    let tree = view
        .tree
        .read()
        .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
    let focus = tree.fit_to_root(focus);
    let posix = view.is_remote();
    let depth = depth.clamp(1, 7);
    let max_children = max_children.clamp(2, 60) as usize;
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
    let focus_node = if let Some(ext) = ext_filter {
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
    } else if by_extension {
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
    })
}

pub fn scan_children(
    state: &AppState,
    scan_id: &str,
    node: NodeId,
    sort: ChildSort,
    offset: usize,
    limit: usize,
    filter: Option<String>,
) -> ApiResult<ChildrenPage> {
    let view = state.get_or_load(scan_id)?;
    let tree = view
        .tree
        .read()
        .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
    let filter = filter
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    let first_page = offset == 0 && tree.child_count(node) <= limit.clamp(1, 500);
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
    offset: usize,
    limit: usize,
    filter: Option<&str>,
    ordered: Option<&[NodeId]>,
    posix: bool,
) -> ApiResult<ChildrenPage> {
    if node as usize >= tree.nodes.len() || tree.nodes[node as usize].dead {
        return Err(ApiError::from("node no longer exists".to_owned()));
    }
    let filter = filter.map(str::trim).filter(|value| !value.is_empty());
    let limit = limit.clamp(1, 500);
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
    offset: usize,
    limit: usize,
    clauses: &[dustbunny_core::filter::FilterClause],
    metric: dustbunny_core::filter::FilterMetric,
    now_secs: i64,
    posix: bool,
) -> ApiResult<ChildrenPage> {
    if node as usize >= tree.nodes.len() || tree.nodes[node as usize].dead {
        return Err(ApiError::from("node no longer exists".to_owned()));
    }
    let limit = limit.clamp(1, 500);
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

pub fn scan_get_node(app: &Services, scan_id: &str, node: NodeId) -> ApiResult<NodeSummary> {
    let state: &AppState = app;
    let view = state.get_or_load(scan_id)?;
    let tree = view
        .tree
        .read()
        .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
    if node as usize >= tree.nodes.len() || tree.nodes[node as usize].dead {
        return Err(ApiError::from("node no longer exists".to_owned()));
    }
    Ok(node_summary(&tree, node, view.is_remote()))
}

pub fn scan_filter(
    app: &Services,
    scan_id: &str,
    node: NodeId,
    clauses: Vec<dustbunny_core::filter::FilterClause>,
    metric: dustbunny_core::filter::FilterMetric,
    limit: usize,
) -> ApiResult<dustbunny_core::filter::FilterResponse> {
    let state: &AppState = app;
    let view = state.get_or_load(scan_id)?;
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
        limit.clamp(1, 5_000),
        view.is_remote(),
    ))
}

pub fn coverage_get(app: &Services, scan_id: &str) -> ApiResult<CoverageReport> {
    let state: &AppState = app;
    let view = state.get_or_load(scan_id)?;
    if let Some(coverage) = view.coverage.lock().ok().and_then(|slot| slot.clone()) {
        return Ok(coverage);
    }
    Err(ApiError::from("coverage is not available yet".to_owned()))
}

pub fn scan_export(
    app: &Services,
    scan_id: &str,
    dest_path: String,
    options: ExportOptions,
) -> ApiResult<ExportStats> {
    let state: &AppState = app;
    let view = state.get_or_load(scan_id)?;
    let meta = view.meta.lock().ok().and_then(|slot| slot.clone());
    let posix = view.is_remote();
    let export = {
        let tree = view
            .tree
            .read()
            .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
        collect_scan_export(&tree, posix, &options)
    };
    let file = std::fs::File::create(&dest_path).map_err(|err| ApiError::from(Error::Io(err)))?;
    write_scan_export(&export, meta.as_ref(), &options, file, &dest_path).map_err(ApiError::from)
}

/// A stop is not a failure: a scan canceled before it produced a result ends
/// as canceled with no error, everything else fails with its kind's code.
fn scan_error_outcome(err: &Error) -> (ScanStatus, Option<(&'static str, String)>) {
    match err.kind() {
        ErrorKind::Canceled => (ScanStatus::Canceled, None),
        kind => (ScanStatus::Failed, Some((kind.code(), err.to_string()))),
    }
}

pub(super) fn summary_from_view(view: &ScanView, saved: bool) -> ScanSummary {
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
        awaits_permission: view.awaits_permission(),
        missed_elevation: view.missed_elevation(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use dustbunny_core::tree::NewEntry;
    use std::path::Path;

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
            prepare_scan(ScanRequest {
                roots: vec![root.clone()],
                options,
            })
            .unwrap()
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
            0,
            5,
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
            18,
            5,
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
            0,
            200,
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
            99,
            5,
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
            18,
            5,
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
                0,
                200,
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
            0,
            5,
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
    fn a_live_toggle_waits_for_a_scan_that_is_still_running() {
        assert_eq!(live_toggle_action(true, true), LiveToggle::Pending);
        assert_eq!(live_toggle_action(false, true), LiveToggle::Start);
        assert_eq!(live_toggle_action(true, false), LiveToggle::Stop);
        assert_eq!(live_toggle_action(false, false), LiveToggle::Stop);
    }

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
