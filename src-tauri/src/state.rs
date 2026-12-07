use dustbunny_core::Error;
use dustbunny_core::apps::{AppActionPlan, AppSizeCache, InstalledAppRecord};
use dustbunny_core::cleanup::{CleanupPlan, CleanupScan};
use dustbunny_core::cleanup_env::CleanupEnvironment;
use dustbunny_core::coverage::{CoverageReport, RootCoverage};
use dustbunny_core::duplicates::DuplicateScanResult;
use dustbunny_core::filetypes::{
    ExtSubtreeTotals, ExtensionBreakdown, ExtensionFileIds, ExtensionGroupFiles,
};
use dustbunny_core::index::IndexStore;
use dustbunny_core::runtimes::{RuntimePlan, RuntimeProbe, SharedSizeCache, SizeCache};
use dustbunny_core::scan::{PreparedScan, ScanProgress, ScanStatus};
use dustbunny_core::settings::Settings;
use dustbunny_core::source::ScanOrigin;
use dustbunny_core::store::{
    LiveStateMeta, LoadedSnapshot, SnapshotMeta, SnapshotStore, SnapshotTotals,
};
use dustbunny_core::tree::{ChildSort, NodeId, Tree};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

pub type ExtSummaryCache = (u64, HashMap<(u32, bool, usize), ExtensionBreakdown>);
pub type ExtGroupsCache = (
    u64,
    HashMap<(u32, bool, usize), Arc<Vec<ExtensionGroupFiles>>>,
);
/// A folder's children in one order (and name filter), so a list that pages
/// through them slices instead of re-sorting the folder for every page.
pub type ChildrenCache = (
    u64,
    HashMap<(NodeId, ChildSort, Option<String>), Arc<Vec<NodeId>>>,
);
/// Key: focus, extension, sort, logical metric, path filter.
pub type ExtFilesCache = (
    u64,
    HashMap<(NodeId, String, String, bool, Option<String>), Arc<ExtensionFileIds>>,
);
pub type ExtTotalsCache = (
    u64,
    HashMap<(u32, String), Arc<HashMap<u32, ExtSubtreeTotals>>>,
);

pub struct ScanView {
    pub id: String,
    pub tree: Arc<RwLock<Tree>>,
    pub status: Mutex<ScanStatus>,
    pub progress: Mutex<Option<ScanProgress>>,
    pub meta: Mutex<Option<SnapshotMeta>>,
    pub coverage: Mutex<Option<CoverageReport>>,
    pub error: Mutex<Option<String>>,
    pub error_code: Mutex<Option<String>>,
    pub prepared: Mutex<Option<Arc<PreparedScan>>>,
    pub live: Mutex<LiveStateMeta>,
    pub live_stop: Mutex<Option<Arc<AtomicBool>>>,
    pub revision: AtomicU64,
    pub ext_summary_cache: Mutex<ExtSummaryCache>,
    pub ext_totals_cache: Mutex<ExtTotalsCache>,
    pub ext_groups_cache: Mutex<ExtGroupsCache>,
    pub children_cache: Mutex<ChildrenCache>,
    pub ext_files_cache: Mutex<ExtFilesCache>,
    /// Bumped by every search of this scan; a walk that sees it move stops.
    pub search_generation: AtomicU64,
    /// Logical, allocated, files, dirs as last read from the tree.
    pub known_totals: Mutex<Option<(u64, u64, u32, u32)>>,
    last_used: AtomicU64,
}

impl ScanView {
    pub fn active(prepared: Arc<PreparedScan>) -> Self {
        let progress = prepared.progress_snapshot();
        let live = LiveStateMeta {
            enabled: prepared.options.live_updates,
            state: if prepared.options.live_updates {
                "pending".to_owned()
            } else {
                "off".to_owned()
            },
            ..LiveStateMeta::default()
        };
        Self {
            id: prepared.id.to_string(),
            tree: Arc::clone(&prepared.tree),
            status: Mutex::new(ScanStatus::Scanning),
            progress: Mutex::new(Some(progress)),
            meta: Mutex::new(None),
            coverage: Mutex::new(None),
            error: Mutex::new(None),
            error_code: Mutex::new(None),
            prepared: Mutex::new(Some(prepared)),
            live: Mutex::new(live),
            live_stop: Mutex::new(None),
            revision: AtomicU64::new(0),
            ext_summary_cache: Mutex::new((0, HashMap::new())),
            ext_totals_cache: Mutex::new((0, HashMap::new())),
            ext_groups_cache: Mutex::new((0, HashMap::new())),
            children_cache: Mutex::new((0, HashMap::new())),
            ext_files_cache: Mutex::new((0, HashMap::new())),
            search_generation: AtomicU64::new(0),
            known_totals: Mutex::new(None),
            last_used: AtomicU64::new(0),
        }
    }

    pub fn loaded(snapshot: LoadedSnapshot) -> Self {
        let mut live = snapshot.meta.live.clone();
        if live.enabled {
            live.state = "paused".to_owned();
        }
        Self {
            id: snapshot.meta.id.clone(),
            tree: Arc::new(RwLock::new(snapshot.tree)),
            status: Mutex::new(snapshot.meta.status),
            progress: Mutex::new(None),
            meta: Mutex::new(Some(snapshot.meta)),
            coverage: Mutex::new(Some(snapshot.coverage)),
            error: Mutex::new(None),
            error_code: Mutex::new(None),
            prepared: Mutex::new(None),
            live: Mutex::new(live),
            live_stop: Mutex::new(None),
            revision: AtomicU64::new(0),
            ext_summary_cache: Mutex::new((0, HashMap::new())),
            ext_totals_cache: Mutex::new((0, HashMap::new())),
            ext_groups_cache: Mutex::new((0, HashMap::new())),
            children_cache: Mutex::new((0, HashMap::new())),
            ext_files_cache: Mutex::new((0, HashMap::new())),
            search_generation: AtomicU64::new(0),
            known_totals: Mutex::new(None),
            last_used: AtomicU64::new(0),
        }
    }

    fn touch(&self, clock: u64) {
        self.last_used.store(clock, Ordering::Relaxed);
    }

    fn eviction_facts(&self) -> EvictionFacts {
        EvictionFacts {
            scanning: self.status() == ScanStatus::Scanning,
            watcher: self
                .live_stop
                .lock()
                .map(|slot| slot.is_some())
                .unwrap_or(true),
            saved: self.meta.lock().map(|slot| slot.is_some()).unwrap_or(false),
            last_used: self.last_used.load(Ordering::Relaxed),
        }
    }

    pub fn status(&self) -> ScanStatus {
        self.status
            .lock()
            .map(|status| *status)
            .unwrap_or(ScanStatus::Complete)
    }

    pub fn set_status(&self, status: ScanStatus) {
        if let Ok(mut slot) = self.status.lock() {
            *slot = status;
        }
    }

    pub fn set_progress(&self, progress: ScanProgress) {
        if let Ok(mut slot) = self.progress.lock() {
            *slot = Some(progress);
        }
    }

    pub fn set_meta(&self, meta: SnapshotMeta) {
        if let Ok(mut slot) = self.meta.lock() {
            *slot = Some(meta);
        }
    }

    pub fn bump_revision(&self) -> u64 {
        self.revision.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Relaxed)
    }

    /// The revision a derived result may be cached under. A running scan grows
    /// the tree without bumping the revision, so nothing is cached until it ends.
    pub fn cache_revision(&self) -> Option<u64> {
        (self.status() != ScanStatus::Scanning).then(|| self.revision())
    }

    pub fn set_error(&self, error: String) {
        if let Ok(mut slot) = self.error.lock() {
            *slot = Some(error);
        }
    }

    pub fn error(&self) -> Option<String> {
        self.error.lock().ok().and_then(|slot| slot.clone())
    }

    /// Records a failure with the stable code the UI chooses its wording by.
    pub fn set_failure(&self, code: &str, message: String) {
        self.set_error(message);
        if let Ok(mut slot) = self.error_code.lock() {
            *slot = Some(code.to_owned());
        }
    }

    pub fn error_code(&self) -> Option<String> {
        self.error_code.lock().ok().and_then(|slot| slot.clone())
    }

    pub fn live(&self) -> LiveStateMeta {
        self.live
            .lock()
            .map(|live| live.clone())
            .unwrap_or_default()
    }

    pub fn set_live(&self, live: LiveStateMeta) {
        if let Ok(mut slot) = self.live.lock() {
            *slot = live;
        }
    }

    pub fn stop_live(&self) {
        if let Ok(mut slot) = self.live_stop.lock()
            && let Some(stop) = slot.take()
        {
            stop.store(true, Ordering::Relaxed);
        }
        let mut live = self.live();
        if live.enabled {
            live.state = "paused".to_owned();
            self.set_live(live);
        }
    }

    pub fn cancel(&self) -> bool {
        let prepared = self.prepared.lock().ok().and_then(|slot| slot.clone());
        if let Some(prepared) = prepared {
            prepared.cancel();
            true
        } else {
            false
        }
    }

    pub fn origin(&self) -> ScanOrigin {
        self.meta
            .lock()
            .ok()
            .and_then(|slot| slot.as_ref().map(|meta| meta.origin.clone()))
            .or_else(|| {
                self.prepared
                    .lock()
                    .ok()
                    .and_then(|slot| slot.as_ref().map(|prepared| prepared.origin.clone()))
            })
            .unwrap_or_default()
    }

    pub fn is_remote(&self) -> bool {
        self.origin().is_remote()
    }

    pub fn scope_roots(&self) -> Vec<RootCoverage> {
        self.meta
            .lock()
            .ok()
            .and_then(|slot| slot.as_ref().map(|meta| meta.scope.roots.clone()))
            .or_else(|| {
                self.prepared
                    .lock()
                    .ok()
                    .and_then(|slot| slot.as_ref().map(|prepared| prepared.scope.roots.clone()))
            })
            .unwrap_or_default()
    }

    /// Every root sits on a filesystem mounted read-only, so a cleanup has
    /// nothing it could remove.
    pub fn is_read_only_volume(&self) -> bool {
        let roots = self.scope_roots();
        !roots.is_empty() && roots.iter().all(|root| root.read_only_mount)
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct IndexStatus {
    pub state: String,
    pub enabled: bool,
    pub built_at: Option<String>,
    pub updated_at: Option<String>,
    pub live_state: String,
    pub roots: Vec<RootCoverage>,
    pub totals: Option<SnapshotTotals>,
    pub progress: Option<ScanProgress>,
    pub error: Option<String>,
}

impl IndexStatus {
    pub fn empty(enabled: bool) -> Self {
        Self {
            state: "empty".to_owned(),
            enabled,
            built_at: None,
            updated_at: None,
            live_state: "off".to_owned(),
            roots: Vec::new(),
            totals: None,
            progress: None,
            error: None,
        }
    }
}

pub struct IndexData {
    pub tree: Arc<RwLock<Tree>>,
}

/// Drop saved trees and apply retention off the launch path; both read every
/// record, which a long history makes slow.
fn spawn_housekeeping(store: SnapshotStore, max_scans: usize, max_age_days: u64) {
    // The UI audit seeds full CLI snapshots for its scenarios; it sets this
    // so those trees survive the app's history-only migration.
    let drop_trees = std::env::var_os("DUSTBUNNY_KEEP_TREES").is_none();
    let spawned = std::thread::Builder::new()
        .name("dustbunny-housekeeping".to_owned())
        .spawn(
            move || match store.startup_housekeeping(drop_trees, max_scans, max_age_days) {
                Ok(report) => {
                    if report.trees_dropped > 0 {
                        tracing::info!(
                            count = report.trees_dropped,
                            bytes = report.bytes_freed,
                            "migrated scan snapshots to history records"
                        );
                    }
                    if report.expired > 0 {
                        tracing::info!(count = report.expired, "applied snapshot retention");
                    }
                }
                Err(err) => tracing::warn!(?err, "could not tidy saved scans"),
            },
        );
    if let Err(err) = spawned {
        tracing::warn!(?err, "cannot start snapshot housekeeping");
    }
}

/// At most this many views keep a tree in memory; older saved ones reload
/// from the record when they are opened again.
const MAX_LOADED_VIEWS: usize = 2;

#[derive(Clone, Copy, Debug)]
struct EvictionFacts {
    scanning: bool,
    watcher: bool,
    saved: bool,
    last_used: u64,
}

fn pick_eviction(entries: impl Iterator<Item = (String, EvictionFacts)>) -> Option<String> {
    entries
        .filter(|(_, facts)| !facts.scanning && !facts.watcher && facts.saved)
        .min_by_key(|(_, facts)| facts.last_used)
        .map(|(id, _)| id)
}

/// The last cleanup scan, so revisiting the panel does not walk the tree and
/// read duplicate content again. Keyed by the tree state it was built from.
pub struct CleanupCache {
    pub scan_id: String,
    pub revision: u64,
    pub allocated: u64,
    pub files: u32,
    pub scan: CleanupScan,
}

/// The last application inventory, so reopening the Applications view within
/// a minute does not walk every bundle and companion directory again.
pub struct AppsCache {
    pub loaded_at: Instant,
    pub apps: Vec<InstalledAppRecord>,
}

const APPS_CACHE_TTL: Duration = Duration::from_secs(60);

/// Bounded memory for preview thumbnails: a scan of a large library asks for
/// the same pictures again whenever a group row scrolls back into view.
pub struct ThumbnailCache {
    entries: HashMap<String, String>,
    order: VecDeque<String>,
}

impl ThumbnailCache {
    const CAPACITY: usize = 64;

    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    pub fn get(&mut self, key: &str) -> Option<String> {
        let value = self.entries.get(key)?.clone();
        if let Some(position) = self.order.iter().position(|existing| existing == key)
            && let Some(key) = self.order.remove(position)
        {
            self.order.push_back(key);
        }
        Some(value)
    }

    pub fn insert(&mut self, key: String, value: String) {
        if self.entries.insert(key.clone(), value).is_none() {
            self.order.push_back(key);
        }
        while self.order.len() > Self::CAPACITY {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.entries.remove(&oldest);
        }
    }
}

impl Default for ThumbnailCache {
    fn default() -> Self {
        Self::new()
    }
}

pub struct SshChallenge {
    pub host: String,
    pub port: u16,
    pub public_key: String,
    pub created: Instant,
}

pub struct CloudConnectJob {
    pub cancel: Arc<AtomicBool>,
}

pub struct AppState {
    pub store: SnapshotStore,
    pub settings: RwLock<Settings>,
    pub scans: Mutex<HashMap<String, Arc<ScanView>>>,
    pub index: Mutex<Option<Arc<IndexData>>>,
    pub index_status: Mutex<IndexStatus>,
    pub index_cancel: Mutex<Option<Arc<std::sync::atomic::AtomicBool>>>,
    pub index_busy: AtomicBool,
    pub index_build_lock: Mutex<()>,
    pub index_load_lock: Mutex<()>,
    pub index_live_stop: Mutex<Option<Arc<AtomicBool>>>,
    pub index_live_thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    pub index_dirty: AtomicBool,
    pub cleanup_plans: Mutex<HashMap<String, Arc<CleanupPlan>>>,
    pub cleanup_cache: Mutex<Option<Arc<CleanupCache>>>,
    pub duplicates_scans: Mutex<HashMap<String, Arc<DuplicateScanResult>>>,
    pub duplicates_cancels: Mutex<HashMap<String, Arc<AtomicBool>>>,
    pub reclaim_cancels: Mutex<HashMap<String, Arc<AtomicBool>>>,
    pub duplicates_revisions: Mutex<HashMap<String, u64>>,
    pub duplicates_thumbnails: Mutex<ThumbnailCache>,
    pub app_plans: Mutex<HashMap<String, Arc<AppActionPlan>>>,
    pub runtime_probe: Mutex<Option<Arc<RuntimeProbe>>>,
    pub runtime_plans: Mutex<HashMap<String, Arc<RuntimePlan>>>,
    pub project_sweep_cancel: Mutex<Option<Arc<AtomicBool>>>,
    /// Store sizes measured by an earlier probe, shared with the background
    /// measuring pass.
    pub runtime_sizes: SharedSizeCache,
    /// Set while a measuring pass runs, so a probe never starts a second one.
    pub runtime_sizing: AtomicBool,
    /// Set when a forced refresh should replace every recorded size.
    pub runtime_refresh: AtomicBool,
    /// Serializes measuring passes and the plan that waits for one.
    pub runtime_probe_gate: Mutex<()>,
    /// Bumped after a cleanup so an in-flight pass cannot store stale groups.
    pub runtime_generation: AtomicU64,
    pub apps_cache: Mutex<Option<AppsCache>>,
    pub apps_size_cache: Mutex<Option<AppSizeCache>>,
    pub apps_generation: AtomicU64,
    /// Folder sizes behind App & System Junk, so the list opens without
    /// walking browser and chat caches first.
    pub domain_size_cache: Mutex<Option<AppSizeCache>>,
    /// Bumped per junk list built, indexed by `include_system_wide`, so a
    /// background size pass never replaces a newer list.
    pub domain_generation: [AtomicU64; 2],
    pub app_icons: Mutex<HashMap<String, Option<String>>>,
    pub ssh_challenges: Mutex<HashMap<String, SshChallenge>>,
    pub cloud_connect: Mutex<Option<Arc<CloudConnectJob>>>,
    /// Set while a scheduled scan runs, which registers no view.
    pub scheduled_scan_running: AtomicBool,
    /// Set while the hygiene rules run.
    pub hygiene_running: AtomicBool,
    /// Bumped by every Dust Index search; a walk that sees it move stops.
    pub index_search_generation: AtomicU64,
    cleanup_environment: Mutex<Option<Arc<CleanupEnvironment>>>,
    usage_clock: AtomicU64,
    pub startup_scan: Option<String>,
    pub startup_path: Option<String>,
    pub startup_tab: Option<String>,
    pub startup_search: bool,
    pub startup_search_query: Option<String>,
    pub startup_route: Option<String>,
}

impl AppState {
    pub fn new() -> Result<Self, Error> {
        let store = SnapshotStore::open(None)?;
        let settings_existed = store.paths.settings_file.exists();
        let settings = Settings::load_or_default(&store.paths.settings_file);
        let runtime_sizes = Arc::new(Mutex::new(SizeCache::load(&store.paths.root)));
        if !settings_existed && let Err(err) = settings.save(&store.paths.settings_file) {
            tracing::warn!(?err, "cannot persist settings on startup");
        }
        spawn_housekeeping(
            store.clone(),
            settings.max_snapshots as usize,
            settings.max_snapshot_age_days as u64,
        );
        let args = std::env::args_os().collect::<Vec<_>>();
        let startup_scan = args
            .windows(2)
            .find(|pair| pair[0] == "--scan")
            .map(|pair| pair[1].to_string_lossy().into_owned());
        let startup_path = args
            .windows(2)
            .find(|pair| pair[0] == "--path")
            .map(|pair| pair[1].to_string_lossy().into_owned());
        let startup_tab = args
            .windows(2)
            .find(|pair| pair[0] == "--tab")
            .map(|pair| pair[1].to_string_lossy().into_owned());
        let startup_search = args.iter().any(|arg| arg == "--search");
        let startup_search_query = args
            .windows(2)
            .find(|pair| pair[0] == "--search-query")
            .map(|pair| pair[1].to_string_lossy().into_owned());
        let startup_route = args
            .windows(2)
            .find(|pair| pair[0] == "--route")
            .map(|pair| pair[1].to_string_lossy().into_owned());
        let enabled = settings.index_enabled;
        let index_status = if let Ok(store_index) = IndexStore::open(&store.paths.root) {
            if let Ok(Some(meta)) = store_index.meta() {
                let updated_at = meta.updated_at.or_else(|| Some(meta.built_at.clone()));
                IndexStatus {
                    state: "ready".to_owned(),
                    enabled,
                    built_at: Some(meta.built_at),
                    updated_at,
                    live_state: "off".to_owned(),
                    roots: meta.roots,
                    totals: Some(meta.totals),
                    progress: None,
                    error: None,
                }
            } else {
                IndexStatus::empty(enabled)
            }
        } else {
            IndexStatus::empty(enabled)
        };
        Ok(Self {
            store,
            settings: RwLock::new(settings),
            scans: Mutex::new(HashMap::new()),
            index: Mutex::new(None),
            index_status: Mutex::new(index_status),
            index_cancel: Mutex::new(None),
            index_busy: AtomicBool::new(false),
            index_build_lock: Mutex::new(()),
            index_load_lock: Mutex::new(()),
            index_live_stop: Mutex::new(None),
            index_live_thread: Mutex::new(None),
            index_dirty: AtomicBool::new(false),
            cleanup_plans: Mutex::new(HashMap::new()),
            cleanup_cache: Mutex::new(None),
            duplicates_scans: Mutex::new(HashMap::new()),
            duplicates_cancels: Mutex::new(HashMap::new()),
            reclaim_cancels: Mutex::new(HashMap::new()),
            duplicates_revisions: Mutex::new(HashMap::new()),
            duplicates_thumbnails: Mutex::new(ThumbnailCache::new()),
            app_plans: Mutex::new(HashMap::new()),
            runtime_probe: Mutex::new(None),
            runtime_plans: Mutex::new(HashMap::new()),
            project_sweep_cancel: Mutex::new(None),
            apps_cache: Mutex::new(None),
            runtime_sizes,
            runtime_sizing: AtomicBool::new(false),
            runtime_refresh: AtomicBool::new(false),
            runtime_probe_gate: Mutex::new(()),
            runtime_generation: AtomicU64::new(0),
            apps_size_cache: Mutex::new(None),
            apps_generation: AtomicU64::new(0),
            domain_size_cache: Mutex::new(None),
            domain_generation: [AtomicU64::new(0), AtomicU64::new(0)],
            app_icons: Mutex::new(HashMap::new()),
            ssh_challenges: Mutex::new(HashMap::new()),
            cloud_connect: Mutex::new(None),
            scheduled_scan_running: AtomicBool::new(false),
            hygiene_running: AtomicBool::new(false),
            index_search_generation: AtomicU64::new(0),
            cleanup_environment: Mutex::new(None),
            usage_clock: AtomicU64::new(0),
            startup_scan,
            startup_path,
            startup_tab,
            startup_search: startup_search || startup_search_query.is_some(),
            startup_search_query,
            startup_route,
        })
    }

    pub fn settings(&self) -> Settings {
        self.settings
            .read()
            .map(|settings| settings.clone())
            .unwrap_or_default()
    }

    pub fn save_settings(&self, mut next: Settings) -> dustbunny_core::Result<Settings> {
        next.sanitize();
        next.save(&self.store.paths.settings_file)?;
        if let Ok(mut slot) = self.settings.write() {
            *slot = next.clone();
        }
        Ok(next)
    }

    /// Change the current settings in place and save them, so a background
    /// job that stamps one field never writes back a copy taken before the user
    /// changed another.
    pub fn update_settings(
        &self,
        change: impl FnOnce(&mut Settings),
    ) -> dustbunny_core::Result<Settings> {
        let mut slot = self
            .settings
            .write()
            .map_err(|_| Error::internal("settings lock poisoned"))?;
        let mut next = slot.clone();
        change(&mut next);
        next.sanitize();
        next.save(&self.store.paths.settings_file)?;
        *slot = next.clone();
        Ok(next)
    }

    /// The platform's cleanup profile and installed-app catalog. Walking
    /// `/Applications` and parsing a plist per bundle is worth keeping.
    pub fn cleanup_environment(&self) -> Arc<CleanupEnvironment> {
        if let Ok(mut slot) = self.cleanup_environment.lock() {
            if let Some(environment) = slot.as_ref() {
                return Arc::clone(environment);
            }
            let mut excluded = vec![self.store.paths.root.clone()];
            for path in self.settings().protect_user_paths {
                let trimmed = path.trim();
                if !trimmed.is_empty() {
                    excluded.push(std::path::PathBuf::from(trimmed));
                }
            }
            let environment = Arc::new(CleanupEnvironment::discover(excluded));
            *slot = Some(Arc::clone(&environment));
            return environment;
        }
        let mut excluded = vec![self.store.paths.root.clone()];
        for path in self.settings().protect_user_paths {
            let trimmed = path.trim();
            if !trimmed.is_empty() {
                excluded.push(std::path::PathBuf::from(trimmed));
            }
        }
        Arc::new(CleanupEnvironment::discover(excluded))
    }

    pub fn cached_apps(&self) -> Option<Vec<InstalledAppRecord>> {
        let cache = self.apps_cache.lock().ok()?;
        let cache = cache.as_ref()?;
        (cache.loaded_at.elapsed() < APPS_CACHE_TTL).then(|| cache.apps.clone())
    }

    pub fn find_cached_app(&self, app_id: &str) -> Option<InstalledAppRecord> {
        let cache = self.apps_cache.lock().ok()?;
        let cache = cache.as_ref()?;
        cache
            .apps
            .iter()
            .find(|record| record.id == app_id)
            .cloned()
    }

    pub fn update_cached_app(&self, updated: &InstalledAppRecord) {
        if let Ok(mut slot) = self.apps_cache.lock()
            && let Some(cache) = slot.as_mut()
            && let Some(existing) = cache.apps.iter_mut().find(|record| record.id == updated.id)
        {
            *existing = updated.clone();
        }
    }

    /// Drop one app from the inventory, with its icons, after it was removed.
    pub fn remove_cached_app(&self, app_id: &str) {
        if let Ok(mut slot) = self.apps_cache.lock()
            && let Some(cache) = slot.as_mut()
        {
            cache.apps.retain(|record| record.id != app_id);
        }
        if let Ok(mut icons) = self.app_icons.lock() {
            let prefix = format!("{app_id}:");
            icons.retain(|key, _| !key.starts_with(&prefix));
        }
    }

    /// Apply sizes a background pass measured to the inventory as it is now,
    /// returning the updated list, or `None` when there is no inventory.
    pub fn merge_app_sizes(
        &self,
        measured: &[InstalledAppRecord],
    ) -> Option<Vec<InstalledAppRecord>> {
        let mut slot = self.apps_cache.lock().ok()?;
        let cache = slot.as_mut()?;
        dustbunny_core::apps::merge_measured_sizes(&mut cache.apps, measured);
        Some(cache.apps.clone())
    }

    pub fn store_apps(&self, apps: Vec<InstalledAppRecord>) {
        if let Ok(mut slot) = self.apps_cache.lock() {
            *slot = Some(AppsCache {
                loaded_at: Instant::now(),
                apps,
            });
        }
    }

    pub fn next_apps_generation(&self) -> u64 {
        self.apps_generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn apps_generation(&self) -> u64 {
        self.apps_generation.load(Ordering::SeqCst)
    }

    pub fn load_apps_size_cache(&self) -> AppSizeCache {
        if let Ok(mut slot) = self.apps_size_cache.lock() {
            if let Some(cache) = slot.as_ref() {
                return cache.clone();
            }
            let loaded = AppSizeCache::load(&self.store.paths.root);
            *slot = Some(loaded.clone());
            return loaded;
        }
        AppSizeCache::load(&self.store.paths.root)
    }

    fn domain_size_cache_path(&self) -> std::path::PathBuf {
        self.store
            .paths
            .root
            .join("cleanup")
            .join("domain-size-cache.json")
    }

    pub fn load_domain_size_cache(&self) -> AppSizeCache {
        if let Ok(mut slot) = self.domain_size_cache.lock() {
            if let Some(cache) = slot.as_ref() {
                return cache.clone();
            }
            let loaded = AppSizeCache::load_file(&self.domain_size_cache_path());
            *slot = Some(loaded.clone());
            return loaded;
        }
        AppSizeCache::load_file(&self.domain_size_cache_path())
    }

    pub fn store_domain_size_cache(&self, cache: AppSizeCache) {
        let _ = cache.save_file(&self.domain_size_cache_path());
        if let Ok(mut slot) = self.domain_size_cache.lock() {
            *slot = Some(cache);
        }
    }

    pub fn store_apps_size_cache(&self, cache: AppSizeCache) {
        let _ = cache.save(&self.store.paths.root);
        if let Ok(mut slot) = self.apps_size_cache.lock() {
            *slot = Some(cache);
        }
    }

    /// Drop everything derived from files on disk: the cleanup profile, the
    /// cleanup scan and every duplicate search. For changes that may have
    /// removed or protected files a duplicate search still lists.
    pub fn invalidate_cleanup_caches(&self) {
        self.invalidate_cleanup_scan();
        if let Ok(mut slot) = self.duplicates_scans.lock() {
            slot.clear();
        }
        if let Ok(mut slot) = self.duplicates_revisions.lock() {
            slot.clear();
        }
    }

    /// Drop the cleanup profile and the cleanup scan built from it, keeping the
    /// duplicate searches: for changes that alter how items are classified,
    /// such as a mount or a threshold, but not which files exist.
    pub fn invalidate_cleanup_scan(&self) {
        if let Ok(mut slot) = self.cleanup_environment.lock() {
            *slot = None;
        }
        if let Ok(mut slot) = self.cleanup_cache.lock() {
            *slot = None;
        }
    }

    /// Drop the cached duplicate scan for one scan id: its tree changed, so the
    /// groups and byte totals no longer describe it.
    pub fn invalidate_duplicates(&self, scan_id: &str) {
        if let Ok(mut slot) = self.duplicates_scans.lock() {
            slot.remove(scan_id);
        }
        if let Ok(mut slot) = self.duplicates_revisions.lock() {
            slot.remove(scan_id);
        }
    }

    fn tick(&self) -> u64 {
        self.usage_clock.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn remember(&self, view: Arc<ScanView>) {
        let mut evicted: Vec<Arc<ScanView>> = Vec::new();
        {
            let Ok(mut scans) = self.scans.lock() else {
                return;
            };
            view.touch(self.tick());
            scans.insert(view.id.clone(), view);
            while scans.len() > MAX_LOADED_VIEWS {
                let target = pick_eviction(
                    scans
                        .values()
                        .map(|view| (view.id.clone(), view.eviction_facts())),
                );
                let Some(id) = target else {
                    break;
                };
                if let Some(removed) = scans.remove(&id) {
                    evicted.push(removed);
                }
                tracing::debug!(scan_id = %id, "evicted a loaded scan tree");
            }
        }
        drop(evicted);
    }

    pub fn loaded_live_states(&self) -> HashMap<String, LiveStateMeta> {
        let Ok(scans) = self.scans.lock() else {
            return HashMap::new();
        };
        scans
            .iter()
            .map(|(id, view)| (id.clone(), view.live()))
            .collect()
    }

    pub fn get_loaded(&self, id: &str) -> Option<Arc<ScanView>> {
        let scans = self.scans.lock().ok()?;
        let view = scans.get(id).cloned()?;
        view.touch(self.tick());
        Some(view)
    }

    pub fn get_or_load(&self, id: &str) -> Result<Arc<ScanView>, Error> {
        if let Some(view) = self.get_loaded(id) {
            return Ok(view);
        }
        let resolved = self.store.resolve_snapshot_id(id)?;
        if let Some(view) = self.get_loaded(&resolved) {
            return Ok(view);
        }
        let mut snapshot = self.store.load(&resolved)?;
        dustbunny_core::volumes::stamp_read_only_mounts(&mut snapshot.meta.roots);
        dustbunny_core::volumes::stamp_read_only_mounts(&mut snapshot.meta.scope.roots);
        let view = Arc::new(ScanView::loaded(snapshot));
        self.remember(Arc::clone(&view));
        Ok(view)
    }

    /// Forget a loaded view and stop its watcher, which would otherwise keep
    /// the tree alive for the rest of the session.
    pub fn remove(&self, id: &str) -> Option<Arc<ScanView>> {
        let view = self.scans.lock().ok()?.remove(id)?;
        view.stop_live();
        Some(view)
    }

    pub fn index_status(&self) -> IndexStatus {
        self.index_status
            .lock()
            .map(|status| status.clone())
            .unwrap_or_else(|_| IndexStatus::empty(false))
    }

    pub fn set_index_status(&self, status: IndexStatus) {
        if let Ok(mut slot) = self.index_status.lock() {
            *slot = status;
        }
    }

    pub fn stop_all_live(&self) {
        if let Ok(scans) = self.scans.lock() {
            for view in scans.values() {
                view.stop_live();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(saved: bool, last_used: u64) -> EvictionFacts {
        EvictionFacts {
            scanning: false,
            watcher: false,
            saved,
            last_used,
        }
    }

    fn entry(id: &str, facts: EvictionFacts) -> (String, EvictionFacts) {
        (id.to_owned(), facts)
    }

    #[test]
    fn evicts_the_least_recently_used_saved_view() {
        let target = pick_eviction(
            [
                entry("new", facts(true, 30)),
                entry("old", facts(true, 10)),
                entry("mid", facts(true, 20)),
            ]
            .into_iter(),
        );
        assert_eq!(target.as_deref(), Some("old"));
    }

    #[test]
    fn thumbnail_cache_keeps_the_most_recent_entries() {
        let mut cache = ThumbnailCache::new();
        for index in 0..ThumbnailCache::CAPACITY {
            cache.insert(format!("key-{index}"), format!("value-{index}"));
        }
        assert_eq!(cache.get("key-0").as_deref(), Some("value-0"));
        cache.insert("fresh".to_owned(), "value".to_owned());
        assert_eq!(cache.get("key-0").as_deref(), Some("value-0"));
        assert!(cache.get("key-1").is_none());
        assert_eq!(cache.get("fresh").as_deref(), Some("value"));
    }

    #[test]
    fn never_evicts_a_scanning_view() {
        let target = pick_eviction(
            [
                entry(
                    "scanning",
                    EvictionFacts {
                        scanning: true,
                        ..facts(true, 1)
                    },
                ),
                entry("saved", facts(true, 9)),
            ]
            .into_iter(),
        );
        assert_eq!(target.as_deref(), Some("saved"));
    }

    #[test]
    fn never_evicts_a_view_with_a_watcher() {
        let target = pick_eviction(
            [
                entry(
                    "watched",
                    EvictionFacts {
                        watcher: true,
                        ..facts(true, 1)
                    },
                ),
                entry("saved", facts(true, 9)),
            ]
            .into_iter(),
        );
        assert_eq!(target.as_deref(), Some("saved"));
    }

    #[test]
    fn never_evicts_a_session_only_view() {
        let target = pick_eviction(
            [
                entry("session", facts(false, 1)),
                entry("saved", facts(true, 9)),
            ]
            .into_iter(),
        );
        assert_eq!(target.as_deref(), Some("saved"));
    }

    #[test]
    fn keeps_everything_when_nothing_is_evictable() {
        let target = pick_eviction(
            [
                entry(
                    "watched",
                    EvictionFacts {
                        watcher: true,
                        ..facts(true, 1)
                    },
                ),
                entry("session", facts(false, 2)),
            ]
            .into_iter(),
        );
        assert_eq!(target, None);
    }
}
