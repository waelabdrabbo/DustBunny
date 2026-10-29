use dustbunny_core::Error;
use dustbunny_core::cleanup::CleanupPlan;
use dustbunny_core::coverage::{CoverageReport, RootCoverage};
use dustbunny_core::index::IndexStore;
use dustbunny_core::scan::{PreparedScan, ScanProgress, ScanStatus};
use dustbunny_core::settings::Settings;
use dustbunny_core::store::{
    LiveStateMeta, LoadedSnapshot, SnapshotMeta, SnapshotStore, SnapshotTotals,
};
use dustbunny_core::tree::Tree;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

pub struct ScanView {
    pub id: String,
    pub tree: Arc<RwLock<Tree>>,
    pub status: Mutex<ScanStatus>,
    pub progress: Mutex<Option<ScanProgress>>,
    pub meta: Mutex<Option<SnapshotMeta>>,
    pub coverage: Mutex<Option<CoverageReport>>,
    pub error: Mutex<Option<String>>,
    pub prepared: Mutex<Option<Arc<PreparedScan>>>,
    pub live: Mutex<LiveStateMeta>,
    pub live_stop: Mutex<Option<Arc<AtomicBool>>>,
    pub revision: AtomicU64,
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
            prepared: Mutex::new(Some(prepared)),
            live: Mutex::new(live),
            live_stop: Mutex::new(None),
            revision: AtomicU64::new(0),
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
            prepared: Mutex::new(None),
            live: Mutex::new(live),
            live_stop: Mutex::new(None),
            revision: AtomicU64::new(0),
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

    pub fn set_error(&self, error: String) {
        if let Ok(mut slot) = self.error.lock() {
            *slot = Some(error);
        }
    }

    pub fn error(&self) -> Option<String> {
        self.error.lock().ok().and_then(|slot| slot.clone())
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
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct IndexStatus {
    pub state: String,
    pub enabled: bool,
    pub built_at: Option<String>,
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

pub struct AppState {
    pub store: SnapshotStore,
    pub settings: RwLock<Settings>,
    pub scans: Mutex<HashMap<String, Arc<ScanView>>>,
    pub index: Mutex<Option<Arc<IndexData>>>,
    pub index_status: Mutex<IndexStatus>,
    pub index_cancel: Mutex<Option<Arc<std::sync::atomic::AtomicBool>>>,
    pub cleanup_plans: Mutex<HashMap<String, CleanupPlan>>,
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
        // The UI audit seeds full CLI snapshots for its scenarios; it sets this
        // so those trees survive the app's history-only migration.
        if std::env::var_os("DUSTBUNNY_KEEP_TREES").is_none() {
            match store.drop_saved_trees() {
                Ok((count, bytes)) if count > 0 => {
                    tracing::info!(count, bytes, "migrated scan snapshots to history records");
                }
                Ok(_) => {}
                Err(err) => tracing::warn!(?err, "could not drop persisted scan trees"),
            }
        }
        let settings = Settings::load_or_default(&store.paths.settings_file);
        settings.save(&store.paths.settings_file).ok();
        if let Err(err) = store.apply_retention(
            settings.max_snapshots as usize,
            settings.max_snapshot_age_days as u64,
        ) {
            tracing::warn!(?err, "could not apply snapshot retention");
        }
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
                IndexStatus {
                    state: "ready".to_owned(),
                    enabled,
                    built_at: Some(meta.built_at),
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
            cleanup_plans: Mutex::new(HashMap::new()),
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

    pub fn remember(&self, view: Arc<ScanView>) {
        if let Ok(mut scans) = self.scans.lock() {
            scans.insert(view.id.clone(), view);
        }
    }

    pub fn get_loaded(&self, id: &str) -> Option<Arc<ScanView>> {
        self.scans
            .lock()
            .ok()
            .and_then(|scans| scans.get(id).cloned())
    }

    pub fn get_or_load(&self, id: &str) -> Result<Arc<ScanView>, Error> {
        if let Some(view) = self.get_loaded(id) {
            return Ok(view);
        }
        let resolved = self.store.resolve_snapshot_id(id)?;
        if let Some(view) = self.get_loaded(&resolved) {
            return Ok(view);
        }
        let snapshot = self.store.load(&resolved)?;
        let view = Arc::new(ScanView::loaded(snapshot));
        self.remember(Arc::clone(&view));
        Ok(view)
    }

    pub fn remove(&self, id: &str) -> Option<Arc<ScanView>> {
        self.scans.lock().ok()?.remove(id)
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
