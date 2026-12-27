//! What the screens share: the services, the saved settings, the lists more
//! than one screen reads, and where the app is asked to go.

use crate::components::{FeedbackTone, Message};
use crate::format::{epoch, parent_path};
use crate::i18n::{t, t_with};
use crate::menus::ScanMenu;
use crate::services::access::AccessStatus;
use crate::services::apps::{apps_extensions_list, apps_list, apps_login_items_list};
use crate::services::debloat::{debloat_overview, startup_list};
use crate::services::history::{HistoryEntry, history_list};
use crate::services::index::{self, IndexStatus};
use crate::services::runtimes::runtimes_probe;
use crate::services::scan::{ScanSummary, StartScanRequest, scan_start, scans_running};
use crate::services::{ApiError, ApiResult, Event, Services, access, autostart, tray, volumes};
use crate::updates::Updates;
use dustbunny_core::apps::InstalledAppRecord;
use dustbunny_core::debloat::DebloatOverview;
use dustbunny_core::disk_health::DiskHealth;
use dustbunny_core::forecast::SpaceForecast;
use dustbunny_core::macos_extensions::SystemExtensionItem;
use dustbunny_core::runtimes::RuntimeGroup;
use dustbunny_core::scan::{ScanOptions, ScanStatus};
use dustbunny_core::settings::{DeleteMode, Settings};
use dustbunny_core::startup::StartupItem;
use dustbunny_core::tree::NodeId;
use dustbunny_core::volumes::{CommonDir, VolumeInfo};
use futures_channel::mpsc::UnboundedReceiver;
use gpui::{
    App, AppContext as _, ClipboardItem, Context, Entity, EventEmitter, Global, PathPromptOptions,
    SharedString, Task,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

/// How long the window waits before drawing another batch of job reports.
const BATCH: Duration = Duration::from_millis(33);

/// Data a view reads off the main thread. A reload keeps the last answer on
/// screen until the next one arrives.
pub struct Loaded<T> {
    pub data: Option<Rc<T>>,
    pub error: Option<ApiError>,
    asked: u64,
    answered: u64,
}

impl<T> Clone for Loaded<T> {
    fn clone(&self) -> Self {
        Self {
            data: self.data.clone(),
            error: self.error.clone(),
            ..*self
        }
    }
}

impl<T> Default for Loaded<T> {
    fn default() -> Self {
        Self {
            data: None,
            error: None,
            asked: 0,
            answered: 0,
        }
    }
}

impl<T> Loaded<T> {
    pub fn is_loading(&self) -> bool {
        self.asked != self.answered
    }

    /// Nothing has been answered yet, neither data nor an error.
    pub fn is_waiting(&self) -> bool {
        self.data.is_none() && self.error.is_none()
    }

    /// Forgets the answer and every read still running.
    pub fn reset(&mut self) {
        self.data = None;
        self.error = None;
        self.answered = self.asked;
    }

    /// Takes an answer that came with other work, over any read still running.
    pub fn put(&mut self, data: T) {
        self.asked += 1;
        self.answer(self.asked, Ok(data));
    }

    fn answer(&mut self, run: u64, result: ApiResult<T>) -> bool {
        if run <= self.answered {
            return false;
        }
        self.answered = run;
        match result {
            Ok(data) => {
                self.data = Some(Rc::new(data));
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
        true
    }
}

pub fn load<V: 'static, T: Send + 'static>(
    view: &mut V,
    slot: impl Fn(&mut V) -> &mut Loaded<T> + 'static,
    cx: &mut Context<V>,
    work: impl FnOnce(&Services) -> ApiResult<T> + Send + 'static,
) {
    load_then(view, slot, cx, work, |_, _| {});
}

/// `load` for a view that works more out of each answer.
pub fn load_then<V: 'static, T: Send + 'static>(
    view: &mut V,
    slot: impl Fn(&mut V) -> &mut Loaded<T> + 'static,
    cx: &mut Context<V>,
    work: impl FnOnce(&Services) -> ApiResult<T> + Send + 'static,
    then: impl FnOnce(&mut V, &mut Context<V>) + 'static,
) {
    let loaded = slot(view);
    loaded.asked += 1;
    let run = loaded.asked;
    call(cx, work, move |view, result, cx| {
        if slot(view).answer(run, result) {
            then(view, cx);
            cx.notify();
        }
    });
}

/// Runs a service call off the main thread, then hands its answer to the view.
pub fn call<V: 'static, R: Send + 'static>(
    cx: &mut Context<V>,
    work: impl FnOnce(&Services) -> R + Send + 'static,
    then: impl FnOnce(&mut V, R, &mut Context<V>) + 'static,
) {
    let services = services(cx);
    let task = cx.background_spawn(async move { work(&services) });
    cx.spawn(async move |view, cx| {
        let answer = task.await;
        let _ = view.update(cx, |view, cx| then(view, answer, cx));
    })
    .detach();
}

/// `call` for work that removes files: quitting asks first while it runs.
pub fn remove<V: 'static, R: Send + 'static>(
    cx: &mut Context<V>,
    work: impl FnOnce(&Services) -> R + Send + 'static,
    then: impl FnOnce(&mut V, R, &mut Context<V>) + 'static,
) {
    let (store, services) = (store(cx), services(cx));
    store.update(cx, |store, _| store.removing += 1);
    let task = cx.background_spawn(async move { work(&services) });
    cx.spawn(async move |view, cx| {
        let answer = task.await;
        store.update(cx, |store, _| store.removing -= 1);
        let _ = view.update(cx, |view, cx| then(view, answer, cx));
    })
    .detach();
}

/// Where a screen asks the window to go.
#[derive(Clone)]
pub enum Go {
    Home,
    Scan {
        id: String,
        tab: Option<SharedString>,
    },
    /// A folder of a loaded scan.
    Folder {
        id: String,
        node: NodeId,
    },
    /// Says something above whatever page is open.
    Tell(Message),
}

/// The lists the screens draw from; a clone shares them.
#[derive(Clone, Default)]
pub struct Shared {
    pub home_dir: Option<String>,
    pub common_dirs: Vec<CommonDir>,
    pub volumes: Loaded<Vec<VolumeInfo>>,
    pub health: Loaded<Vec<DiskHealth>>,
    pub history: Loaded<Vec<HistoryEntry>>,
    pub forecasts: Loaded<Vec<SpaceForecast>>,
    pub running: Loaded<Vec<ScanSummary>>,
    pub access: Loaded<AccessStatus>,
    pub apps: Loaded<Vec<InstalledAppRecord>>,
    pub runtimes: Loaded<Vec<RuntimeGroup>>,
    pub debloat: Loaded<DebloatOverview>,
    pub startup: Loaded<Vec<StartupItem>>,
    pub extensions: Loaded<Vec<SystemExtensionItem>>,
    /// macOS asks for a password to read these, so they load only on request.
    pub login_items: Loaded<Vec<SystemExtensionItem>>,
    /// The app last dragged to the Trash and how many files it left.
    pub smart_delete: Option<(String, usize)>,
    pub index: Option<Rc<IndexStatus>>,
    /// The scan whose page is open.
    pub open_scan: Option<String>,
    pub scan_menu: ScanMenu,
    /// The folder picker is open.
    pub choosing: bool,
}

pub struct Store {
    services: Services,
    pub settings: Settings,
    pub shared: Shared,
    pub updates: Updates,
    starting: bool,
    removing: u32,
    _events: Task<()>,
}

impl EventEmitter<Event> for Store {}
impl EventEmitter<Go> for Store {}

/// The services stand beside the store, so the store can start work while it
/// is being changed.
struct GlobalStore(Entity<Store>, Services);

impl Global for GlobalStore {}

pub fn store(cx: &App) -> Entity<Store> {
    cx.global::<GlobalStore>().0.clone()
}

pub fn services(cx: &App) -> Services {
    cx.global::<GlobalStore>().1.clone()
}

pub fn settings(cx: &App) -> &Settings {
    &cx.global::<GlobalStore>().0.read(cx).settings
}

pub fn go(to: Go, cx: &mut App) {
    store(cx).update(cx, |_, cx| cx.emit(to));
}

/// Keeps the newest report of each running scan, since only it is drawn.
fn coalesce(events: Vec<Event>) -> Vec<Event> {
    let mut newest = HashMap::new();
    for (index, event) in events.iter().enumerate() {
        if let Event::ScanProgress { scan_id, .. } = event {
            newest.insert(scan_id.clone(), index);
        }
    }
    events
        .into_iter()
        .enumerate()
        .filter(|(index, event)| match event {
            Event::ScanProgress { scan_id, .. } => newest[scan_id] == *index,
            _ => true,
        })
        .map(|(_, event)| event)
        .collect()
}

impl Store {
    pub fn install(
        services: Services,
        mut events: UnboundedReceiver<Event>,
        cx: &mut App,
    ) -> Entity<Self> {
        let shared = services.clone();
        let store = cx.new(|cx| {
            let pump = cx.spawn(async move |this, cx| {
                while let Ok(first) = events.recv().await {
                    let mut batch = vec![first];
                    while let Ok(event) = events.try_recv() {
                        batch.push(event);
                    }
                    let sent = this.update(cx, |this: &mut Self, cx| {
                        for event in coalesce(batch) {
                            this.heard(&event, cx);
                            cx.emit(event);
                        }
                    });
                    if sent.is_err() {
                        return;
                    }
                    cx.background_executor().timer(BATCH).await;
                }
            });
            Self {
                settings: services.settings(),
                shared: Shared {
                    home_dir: dustbunny_core::volumes::home_dir()
                        .map(|path| path.display().to_string()),
                    common_dirs: dustbunny_core::volumes::common_dirs(),
                    index: Some(Rc::new(services.index_status())),
                    ..Shared::default()
                },
                updates: Updates::restored(cx),
                services,
                starting: false,
                removing: 0,
                _events: pump,
            }
        });
        cx.set_global(GlobalStore(store.clone(), shared));
        store
    }

    pub fn services(&self) -> &Services {
        &self.services
    }

    /// Fills the lists before the first page asks for them.
    pub fn prefetch(&mut self, cx: &mut Context<Self>) {
        self.load_volumes(cx);
        self.load_history(cx);
        self.load_running(cx);
        self.load_access(cx);
        self.load_health(cx);
        self.load_debloat(cx);
        self.load_apps(cx);
        self.load_runtimes(cx);
    }

    /// Items are being removed, so quitting now would stop partway through.
    pub fn is_removing(&self) -> bool {
        self.removing > 0
    }

    /// Asks the drives again only once the last answer is five minutes old.
    pub fn load_health(&mut self, cx: &mut Context<Self>) {
        load(
            self,
            |store| &mut store.shared.health,
            cx,
            |app| volumes::disks_health(app),
        );
    }

    pub fn load_volumes(&mut self, cx: &mut Context<Self>) {
        load(
            self,
            |store| &mut store.shared.volumes,
            cx,
            |_| Ok(dustbunny_core::volumes::list_volumes_with_disks()),
        );
        load(
            self,
            |store| &mut store.shared.forecasts,
            cx,
            volumes::space_forecasts,
        );
    }

    pub fn load_history(&mut self, cx: &mut Context<Self>) {
        load(self, |store| &mut store.shared.history, cx, history_list);
    }

    /// Free space and recent runs move on while another page is open.
    pub fn refresh_home(&mut self, cx: &mut Context<Self>) {
        if self.shared.history.data.is_some() {
            self.load_history(cx);
        }
        if self.shared.volumes.data.is_some() {
            self.load_volumes(cx);
        }
    }

    pub fn load_running(&mut self, cx: &mut Context<Self>) {
        load(self, |store| &mut store.shared.running, cx, scans_running);
    }

    /// The installed apps, first from the last inventory; `Event::AppsUpdated`
    /// brings each one's sizes as they are measured.
    pub fn load_apps(&mut self, cx: &mut Context<Self>) {
        load(
            self,
            |store| &mut store.shared.apps,
            cx,
            |app| apps_list(app, Some(false)),
        );
    }

    pub fn set_apps(&mut self, apps: Vec<InstalledAppRecord>, cx: &mut Context<Self>) {
        self.shared.apps.data = Some(Rc::new(apps));
        self.shared.apps.error = None;
        cx.notify();
    }

    /// Local models, containers and caches, first from saved sizes;
    /// `Event::RuntimesUpdated` brings the ones still being measured.
    pub fn load_runtimes(&mut self, cx: &mut Context<Self>) {
        load(
            self,
            |store| &mut store.shared.runtimes,
            cx,
            |app| runtimes_probe(app, Some(false)),
        );
    }

    pub fn load_debloat(&mut self, cx: &mut Context<Self>) {
        load(
            self,
            |store| &mut store.shared.debloat,
            cx,
            |app| debloat_overview(app, None),
        );
    }

    pub fn load_startup(&mut self, cx: &mut Context<Self>) {
        load(
            self,
            |store| &mut store.shared.startup,
            cx,
            |_| startup_list(),
        );
        if cfg!(target_os = "macos") {
            load(
                self,
                |store| &mut store.shared.extensions,
                cx,
                |_| apps_extensions_list(),
            );
        }
    }

    pub fn load_login_items(&mut self, cx: &mut Context<Self>) {
        load(
            self,
            |store| &mut store.shared.login_items,
            cx,
            |_| apps_login_items_list(),
        );
    }

    pub fn set_runtimes(&mut self, groups: Vec<RuntimeGroup>, cx: &mut Context<Self>) {
        self.shared.runtimes.data = Some(Rc::new(groups));
        self.shared.runtimes.error = None;
        cx.notify();
    }

    /// Whether macOS lets the app read protected folders; asked again whenever
    /// the window is focused, since the answer changes in System Settings.
    pub fn load_access(&mut self, cx: &mut Context<Self>) {
        if cfg!(target_os = "macos") {
            load(
                self,
                |store| &mut store.shared.access,
                cx,
                |_| Ok(access::probe()),
            );
        }
    }

    pub fn full_disk_access(&self) -> Option<bool> {
        self.shared.access.data.as_ref()?.full_disk_access
    }

    fn heard(&mut self, event: &Event, cx: &mut Context<Self>) {
        match event {
            Event::ScanProgress { scan_id, progress } => {
                let loading = self.shared.running.is_loading();
                let running = self.shared.running.data.iter_mut();
                let mut running = running.flat_map(|list| Rc::make_mut(list).iter_mut());
                match running.find(|scan| scan.id == *scan_id) {
                    Some(scan) => scan.progress = Some(progress.clone()),
                    None if loading => {}
                    None => self.load_running(cx),
                }
                cx.notify();
            }
            Event::ScanSaving { scan_id, .. } => self.drop_running(scan_id, cx),
            Event::ScanFinished { scan_id, summary } => {
                self.drop_running(scan_id, cx);
                self.load_history(cx);
                if summary.status == ScanStatus::Complete {
                    self.load_volumes(cx);
                }
            }
            Event::SmartDelete(event) => {
                self.shared.smart_delete = Some((event.app_name.clone(), event.artifact_count));
                cx.notify();
            }
            Event::AppsUpdated(apps) => self.set_apps(apps.clone(), cx),
            Event::RuntimesUpdated(groups) => self.set_runtimes(groups.clone(), cx),
            Event::IndexStatus(status) => self.set_index(IndexStatus::clone(status), cx),
            Event::UpdateProgress(progress) => self.update_progress(progress, cx),
            Event::VolumesChanged => self.load_volumes(cx),
            Event::ScheduledScanFinished(_) | Event::AutomationRuleRan(_) => {
                self.refresh_settings(cx);
                self.load_history(cx);
            }
            _ => {}
        }
    }

    pub fn set_index(&mut self, status: IndexStatus, cx: &mut Context<Self>) {
        self.shared.index = Some(Rc::new(status));
        cx.notify();
    }

    /// Takes over a change a service made to the saved settings itself.
    pub fn refresh_settings(&mut self, cx: &mut Context<Self>) {
        self.settings = self.services.settings();
        cx.notify();
    }

    fn drop_running(&mut self, scan_id: &str, cx: &mut Context<Self>) {
        if let Some(running) = &mut self.shared.running.data {
            Rc::make_mut(running).retain(|scan| scan.id != scan_id);
            cx.notify();
        }
    }

    /// Starts a scan with the saved options and opens it.
    pub fn scan(&mut self, roots: Vec<String>, cx: &mut Context<Self>) {
        self.start(
            StartScanRequest {
                roots,
                ..StartScanRequest::default()
            },
            cx,
        );
    }

    /// Measures a recorded place again with the options it was measured with.
    pub fn rescan(&mut self, roots: Vec<String>, options: &ScanOptions, cx: &mut Context<Self>) {
        self.start(
            StartScanRequest {
                roots,
                include_hidden: Some(options.include_hidden),
                cross_filesystems: Some(options.cross_filesystems),
                exclude_patterns: Some(options.exclude_patterns.clone()),
                live_updates: Some(options.live_updates),
                ..StartScanRequest::default()
            },
            cx,
        );
    }

    pub fn start(&mut self, request: StartScanRequest, cx: &mut Context<Self>) {
        self.start_then(request, cx, |failure, cx| {
            if let Some(message) = failure {
                cx.emit(Go::Tell(message));
            }
        });
    }

    pub fn is_starting(&self) -> bool {
        self.starting
    }

    /// `start` for a surface that shows a failure itself.
    pub fn start_then(
        &mut self,
        mut request: StartScanRequest,
        cx: &mut Context<Self>,
        then: impl FnOnce(Option<Message>, &mut Context<Self>) + 'static,
    ) {
        if self.starting {
            return;
        }
        request.roots.retain(|root| !root.is_empty());
        if request.roots.is_empty() && request.source.is_none() {
            let message = failed(t(cx, "errors.scanStart"), t(cx, "history.noPath"));
            return then(Some(message), cx);
        }
        self.starting = true;
        cx.notify();
        call(
            cx,
            move |app| scan_start(app, request),
            |store, result, cx| {
                store.starting = false;
                cx.notify();
                store.load_running(cx);
                let failure = match result {
                    Ok(summary) => {
                        cx.emit(Go::Scan {
                            id: summary.id,
                            tab: None,
                        });
                        None
                    }
                    Err(error) => Some(failed(t(cx, "errors.scanStart"), error.message)),
                };
                then(failure, cx);
            },
        );
    }

    /// Asks for a folder, then scans it.
    pub fn choose(&mut self, title: &str, cx: &mut Context<Self>) {
        if self.starting || self.shared.choosing {
            return;
        }
        self.shared.choosing = true;
        cx.notify();
        let picked = pick(t(cx, title), true, cx);
        cx.spawn(async move |this, cx| {
            let picked = picked.await;
            let _ = this.update(cx, |this, cx| {
                this.shared.choosing = false;
                cx.notify();
                match picked {
                    Ok(Some(folder)) => this.scan(vec![folder.display().to_string()], cx),
                    Ok(None) => {}
                    Err(message) => cx.emit(Go::Tell(Message::failure(message, cx))),
                }
            });
        })
        .detach();
    }

    /// Saves a change to the settings. The change is applied to the settings as
    /// they are then, so two quick edits both survive.
    pub fn change_settings(
        &mut self,
        change: impl FnOnce(&mut Settings) + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<ApiResult<()>> {
        let services = self.services.clone();
        let saved = cx.background_spawn(async move {
            let before = services.settings();
            let after = services.update_settings(|current| {
                let stored = current.clone();
                change(current);
                current.keep_run_stamps_from(&stored);
            })?;
            if before.protect_user_paths != after.protect_user_paths {
                services.invalidate_cleanup_caches();
            } else if before.cleanup_large_file_mb != after.cleanup_large_file_mb
                || before.cleanup_old_file_days != after.cleanup_old_file_days
                || before.cleanup_old_download_days != after.cleanup_old_download_days
            {
                services.invalidate_cleanup_scan();
            }
            if before.index_auto_sync != after.index_auto_sync {
                if after.index_auto_sync {
                    index::start(services.clone());
                } else {
                    index::stop(&services, false);
                    let mut status = services.index_status();
                    if status.live_state != "off" {
                        status.live_state = "off".to_owned();
                        services.set_index_status(status.clone());
                        services.emit(Event::IndexStatus(Box::new(status)));
                    }
                }
            }
            tray::sync(&services);
            if before.launch_at_login != after.launch_at_login
                && let Err(err) = autostart::apply(after.launch_at_login)
            {
                tracing::warn!(?err, "cannot apply launch at login");
            }
            Ok::<_, ApiError>(())
        });
        cx.spawn(async move |this, cx| {
            saved.await?;
            let _ = this.update(cx, |this, cx| {
                this.refresh_settings(cx);
            });
            Ok(())
        })
    }

    pub fn delete_mode(&self) -> DeleteMode {
        self.settings.delete_mode
    }
}

pub fn failed(title: impl Into<SharedString>, text: impl Into<SharedString>) -> Message {
    Message::new(FeedbackTone::Error).title(title).text(text)
}

/// The system's folder or file picker.
pub fn pick(
    title: SharedString,
    folder: bool,
    cx: &App,
) -> impl Future<Output = Result<Option<PathBuf>, String>> + use<> {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: !folder,
        directories: folder,
        multiple: false,
        prompt: Some(title),
    });
    async move {
        match picked.await {
            Ok(Ok(paths)) => Ok(paths.and_then(|paths| paths.into_iter().next())),
            Ok(Err(error)) => Err(error.to_string()),
            Err(_) => Ok(None),
        }
    }
}

/// The system's save panel, opened in the home folder.
pub fn pick_new(
    name: &str,
    cx: &App,
) -> impl Future<Output = Result<Option<PathBuf>, String>> + use<> {
    let home = store(cx)
        .read(cx)
        .shared
        .home_dir
        .clone()
        .unwrap_or_default();
    let picked = cx.prompt_for_new_path(Path::new(&home), Some(name));
    async move {
        match picked.await {
            Ok(Ok(path)) => Ok(path),
            Ok(Err(error)) => Err(error.to_string()),
            Err(_) => Ok(None),
        }
    }
}

pub fn copy_paths(paths: &[String], cx: &App) {
    if !paths.is_empty() {
        cx.write_to_clipboard(ClipboardItem::new_string(paths.join(
            "
",
        )));
    }
}

/// A path as it reads in a location key, without a trailing separator.
pub fn path_key(path: &str) -> String {
    let path = dustbunny_core::paths::strip_verbatim(Path::new(path));
    let path = path.to_string_lossy();
    path.trim_end_matches(['/', '\\']).to_owned()
}

/// Where a run looked: its roots as a set, so their order never splits one
/// place into two. A run without roots stands on its own.
pub fn location_key<'a>(id: &str, roots: impl Iterator<Item = &'a str>) -> String {
    let mut roots: Vec<_> = roots.map(path_key).collect();
    if roots.is_empty() {
        return format!("scan:{id}");
    }
    roots.sort();
    roots.join("\n")
}

pub fn entry_roots(entry: &HistoryEntry) -> impl Iterator<Item = &str> {
    entry
        .meta
        .roots
        .iter()
        .map(|root| root.display_path.as_str())
}

/// Recorded runs by place, both newest first.
pub fn by_location(entries: &[HistoryEntry]) -> Vec<(String, Vec<&HistoryEntry>)> {
    let mut sorted: Vec<_> = entries.iter().collect();
    sorted.sort_by_key(|entry| std::cmp::Reverse(epoch(&entry.meta.created_at)));
    let mut groups: Vec<(String, Vec<&HistoryEntry>)> = Vec::new();
    let mut slots = HashMap::new();
    for entry in sorted {
        let key = location_key(&entry.meta.id, entry_roots(entry));
        let slot = *slots.entry(key.clone()).or_insert_with(|| {
            groups.push((key, Vec::new()));
            groups.len() - 1
        });
        groups[slot].1.push(entry);
    }
    groups
}

/// The name a scanned path goes by: its volume's, or its own.
pub fn root_label(path: &str, volumes: Option<&[VolumeInfo]>) -> SharedString {
    let volume = volumes
        .into_iter()
        .flatten()
        .find(|volume| volume.mount == path && !volume.name.is_empty());
    match volume {
        Some(volume) => volume.name.clone().into(),
        None if parent_path(path).is_empty() => path.to_owned().into(),
        None => crate::format::short_name(path).to_owned().into(),
    }
}

/// The sentence for a failed scan, chosen by its error code.
pub fn scan_failure_key(code: Option<&str>) -> String {
    const KNOWN: [&str; 9] = [
        "permission_denied",
        "not_found",
        "invalid_path",
        "io",
        "busy",
        "remote",
        "ssh",
        "data_corrupt",
        "unsupported_format",
    ];
    let code = code
        .filter(|code| KNOWN.contains(code))
        .unwrap_or("generic");
    format!("scan.failure.{code}")
}

pub fn named(key: &str, name: &str, cx: &App) -> SharedString {
    t_with(cx, key, &[("name", name)])
}
