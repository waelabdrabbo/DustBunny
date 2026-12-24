use super::tools::SpaceTools;
use super::{AppIcon, AppIconSize};
use crate::components::{
    Button, ButtonVariant, Callout, Checkbox, CleanupSummary, Collapse, ConfirmRequest,
    DeleteReview, DisclosureChevron, EmptyState, Feedback, FeedbackTone, Hint, Hinted as _,
    IconButton, Illustration, LoadingShape, LoadingState, Message, Notice, NoticeTone,
    NoticeVariant, OtherAction, ReviewGroup, ReviewItem, ReviewSummary, SearchField, Segment,
    SegmentedControl, Select, SelectOption, SelectionBar, TagTone, bouncing_list, confirm, control,
    icon, mode_label, open_modal, retry_action, reveal_label, review_summary, row_feedback,
    selection_summary, spinner, tag, toolbar, toolbar_skeleton,
};
use crate::features::cleanup::{failures, safety_name};
use crate::features::parts::{
    card_feedback, list_card, mark_stack, measuring, path_text, query, refresh_button, review_ends,
    review_fails, review_runs,
};
use crate::features::scan::preview_paths;
use crate::format::{ago, bytes, compact_path, count, ltr, parent_path, short_name};
use crate::i18n::{t, t_count, t_with};
use crate::services::apps::{
    apps_execute, apps_execute_batch, apps_list, apps_plan, apps_quit, apps_uninstall_cask,
};
use crate::services::open::reveal_path;
use crate::services::{ApiError, ApiResult};
use crate::store::{call, failed, remove, settings, store};
use crate::theme::{FS_BODY, FS_META, FS_MICRO, RADIUS_SM, tokens};
use dustbunny_core::apps::{
    AppActionMode, AppActionPlan, AppArtifact, AppArtifactKind, InstalledAppRecord,
};
use dustbunny_core::cleanup::{CleanupResult, SafetyLevel};
use dustbunny_core::settings::DeleteMode;
use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Context, Div, Entity, FontWeight,
    IntoElement, ListAlignment, ListState, ParentElement as _, Render, Role, SharedString,
    Subscription, WeakEntity, Window, div, list, prelude::*, px,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::input::{InputEvent, InputState};
use gpui_component::scroll::ScrollableElement as _;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

const REFRESH: &str = "apps.refresh";
const LARGE_APP: u64 = 500 * 1024 * 1024;
const UNUSED_SECONDS: i64 = 90 * 24 * 60 * 60;
const STACKED: usize = 4;
const ROW_HEIGHT: f32 = 62.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sort {
    Total,
    Data,
    Recent,
    Name,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Filter {
    All,
    Large,
    Unused,
}

const KINDS: [(AppArtifactKind, &str); 10] = [
    (AppArtifactKind::Bundle, "apps.kindBundle"),
    (AppArtifactKind::Support, "apps.kindSupport"),
    (AppArtifactKind::Cache, "apps.kindCache"),
    (AppArtifactKind::Container, "apps.kindContainer"),
    (AppArtifactKind::Preferences, "apps.kindPreferences"),
    (AppArtifactKind::Logs, "apps.kindLogs"),
    (AppArtifactKind::SavedState, "apps.kindSavedState"),
    (AppArtifactKind::LaunchAgent, "apps.kindLaunchAgent"),
    (AppArtifactKind::UserData, "apps.kindUserData"),
    (AppArtifactKind::Other, "apps.kindOther"),
];

fn kind_key(kind: AppArtifactKind) -> &'static str {
    let found = KINDS.iter().find(|(known, _)| *known == kind);
    found.map_or("apps.kindOther", |(_, key)| key)
}

fn source_key(source: &str) -> &'static str {
    match source {
        "homebrew_cask" => "apps.sourceCask",
        "win_installer" => "apps.sourceWindows",
        "msix" => "apps.sourceMsix",
        "flatpak" => "apps.sourceFlatpak",
        "snap" => "apps.sourceSnap",
        "desktop" => "apps.sourceDesktop",
        _ => "apps.sourceOther",
    }
}

fn used(app: &InstalledAppRecord) -> Option<i64> {
    app.last_used.filter(|used| *used > 0)
}

/// The apps to show, as indexes into the inventory.
fn arrange(
    apps: &[InstalledAppRecord],
    query: &str,
    filter: Filter,
    sort: Sort,
    now: i64,
) -> Vec<usize> {
    let mut shown: Vec<usize> = (0..apps.len())
        .filter(|index| {
            let app = &apps[*index];
            let text = || {
                let publisher = app.publisher.as_deref().unwrap_or_default();
                format!("{} {publisher} {}", app.name, app.id).to_lowercase()
            };
            (query.is_empty() || text().contains(query))
                && match filter {
                    Filter::All => true,
                    Filter::Large => app.total_bytes > LARGE_APP,
                    Filter::Unused => used(app).is_some_and(|used| now - used > UNUSED_SECONDS),
                }
        })
        .collect();
    match sort {
        Sort::Total => shown.sort_by_key(|index| std::cmp::Reverse(apps[*index].total_bytes)),
        Sort::Data => shown.sort_by_key(|index| std::cmp::Reverse(apps[*index].data_bytes)),
        Sort::Recent => shown.sort_by_key(|index| used(&apps[*index]).unwrap_or(i64::MAX)),
        Sort::Name => shown.sort_by_cached_key(|index| apps[*index].name.to_lowercase()),
    }
    shown
}

/// The files an action takes. Uninstall always carries the bundle, so a row is
/// never removed without the app itself; Reset never does.
fn paths_for(
    app: &InstalledAppRecord,
    selection: Option<&HashSet<String>>,
    mode: AppActionMode,
) -> Vec<String> {
    let selection = selection.filter(|selection| !selection.is_empty());
    app.artifacts
        .iter()
        .filter(|artifact| {
            if artifact.kind == AppArtifactKind::Bundle {
                return mode == AppActionMode::Uninstall;
            }
            match selection {
                Some(selection) => selection.contains(&artifact.path_b64),
                None => artifact.default_selected,
            }
        })
        .map(|artifact| artifact.path_b64.clone())
        .collect()
}

fn blocked(app: &InstalledAppRecord) -> bool {
    app.running || app.protected
}

struct Entry {
    app: InstalledAppRecord,
    paths: Vec<String>,
    bundle: u64,
    data: u64,
}

impl Entry {
    fn new(app: &InstalledAppRecord, selection: Option<&HashSet<String>>) -> Self {
        let paths = paths_for(app, selection, AppActionMode::Uninstall);
        let mut entry = Self {
            app: app.clone(),
            paths,
            bundle: 0,
            data: 0,
        };
        if entry.paths.is_empty() {
            (entry.bundle, entry.data) = (app.bundle_bytes, app.data_bytes);
            return entry;
        }
        let taken = |artifact: &&AppArtifact| entry.paths.contains(&artifact.path_b64);
        for artifact in app.artifacts.iter().filter(taken) {
            if artifact.kind == AppArtifactKind::Bundle {
                entry.bundle += artifact.allocated;
            } else {
                entry.data += artifact.allocated;
            }
        }
        entry
    }

    fn artifacts(&self) -> impl Iterator<Item = &AppArtifact> {
        let artifacts = self.app.artifacts.iter();
        artifacts.filter(|artifact| self.paths.contains(&artifact.path_b64))
    }

    fn total(&self) -> u64 {
        if self.paths.is_empty() {
            self.app.total_bytes
        } else {
            self.bundle + self.data
        }
    }
}

fn kind_note(kind: AppArtifactKind, members: usize, cx: &App) -> SharedString {
    let kind = t(cx, kind_key(kind));
    if members == 0 {
        return kind;
    }
    let files = t_count(cx, "apps.groupCount", members as u64, &[]);
    format!("{kind} · {files}").into()
}

fn size_text(size: u64, unmeasured: bool, cx: &App) -> SharedString {
    if unmeasured {
        t(cx, "apps.notMeasured")
    } else {
        bytes(size).into()
    }
}

/// What the open review is about.
struct Run {
    app: InstalledAppRecord,
    mode: AppActionMode,
    paths: Vec<String>,
    token: Option<String>,
}

pub struct AppsList {
    search: Entity<InputState>,
    sort: Sort,
    filter: Filter,
    visible: Vec<usize>,
    rows: ListState,
    expanded: Option<String>,
    selected: HashMap<String, HashSet<String>>,
    batch: HashSet<String>,
    refreshing: bool,
    quitting: Option<String>,
    review: WeakEntity<DeleteReview>,
    run: Option<Run>,
    executing: bool,
    feedback: Entity<Feedback>,
    _subscriptions: [Subscription; 3],
}

impl AppsList {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = t(cx, "apps.searchPlaceholder");
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let feedback = cx.new(|_| Feedback::default());
        let mut this = Self {
            sort: Sort::Total,
            filter: Filter::All,
            visible: Vec::new(),
            rows: ListState::new(0, ListAlignment::Top, px(300.)),
            expanded: None,
            selected: HashMap::new(),
            batch: HashSet::new(),
            refreshing: false,
            quitting: None,
            review: WeakEntity::new_invalid(),
            run: None,
            executing: false,
            _subscriptions: [
                cx.subscribe(&search, |this: &mut Self, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.arrange(true, cx);
                    }
                }),
                cx.observe(&feedback, |_, _, cx| cx.notify()),
                cx.observe(&store(cx), |this, _, cx| this.arrange(false, cx)),
            ],
            feedback,
            search,
        };
        this.arrange(true, cx);
        this
    }

    fn apps(&self, cx: &App) -> Rc<Vec<InstalledAppRecord>> {
        let apps = &store(cx).read(cx).shared.apps;
        apps.data.clone().unwrap_or_default()
    }

    /// Works out the rows again; `from_top` when the list is a different one.
    fn arrange(&mut self, from_top: bool, cx: &mut Context<Self>) {
        let apps = self.apps(cx);
        let now = chrono::Utc::now().timestamp();
        self.visible = arrange(&apps, &query(&self.search, cx), self.filter, self.sort, now);
        if let Some(open) = &self.expanded
            && !self.visible.iter().any(|index| apps[*index].id == *open)
        {
            self.expanded = None;
        }
        if from_top || self.rows.item_count() != self.visible.len() {
            self.rows.reset(self.visible.len());
        }
        cx.notify();
    }

    fn tell(&self, slot: impl Into<SharedString>, message: Message, cx: &mut App) {
        self.feedback.update(cx, |feedback, cx| {
            feedback.notify(Some(slot.into()), message, cx);
        });
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.refreshing = true;
        cx.notify();
        call(
            cx,
            |app| apps_list(app, Some(true)),
            |this, result, cx| {
                this.refreshing = false;
                let message = match result {
                    Ok(apps) => {
                        store(cx).update(cx, |store, cx| store.set_apps(apps, cx));
                        Message::new(FeedbackTone::Success).text(t(cx, "apps.refreshed"))
                    }
                    Err(error) => failed(t(cx, "errors.generic"), error.message),
                };
                this.tell(REFRESH, message, cx);
                cx.notify();
            },
        );
    }

    fn quit(&mut self, id: String, name: String, cx: &mut Context<Self>) {
        self.quitting = Some(id.clone());
        cx.notify();
        call(
            cx,
            move |app| apps_quit(app, id),
            move |this, result, cx| {
                this.quitting = None;
                let trouble = match result {
                    Ok(updated) => {
                        let still = updated.running;
                        store(cx).update(cx, |store, cx| {
                            let mut apps = store.shared.apps.data.clone().unwrap_or_default();
                            let list = Rc::make_mut(&mut apps);
                            if let Some(app) = list.iter_mut().find(|app| app.id == updated.id) {
                                *app = updated;
                            }
                            store.shared.apps.data = Some(apps);
                            cx.notify();
                        });
                        still.then(|| {
                            let still = t_with(cx, "apps.quitStillRunning", &[("name", &name)]);
                            failed(t(cx, "apps.quit"), still)
                        })
                    }
                    Err(error) => Some(failed(t(cx, "errors.generic"), error.message)),
                };
                if let Some(trouble) = trouble {
                    Callout::show(trouble, cx);
                }
                cx.notify();
            },
        );
    }

    fn toggle_open(&mut self, id: &str, cx: &mut Context<Self>) {
        self.expanded = (self.expanded.as_deref() != Some(id)).then(|| id.to_owned());
        cx.notify();
    }

    fn toggle_file(&mut self, app: &str, path: &str, cx: &mut Context<Self>) {
        let selection = self.selected.entry(app.to_owned()).or_default();
        if !selection.remove(path) {
            selection.insert(path.to_owned());
        }
        cx.notify();
    }

    fn toggle_batch(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.batch.remove(id) {
            self.selected.remove(id);
        } else if let Some(app) = self.apps(cx).iter().find(|app| app.id == id) {
            self.batch.insert(id.to_owned());
            let paths = paths_for(app, None, AppActionMode::Uninstall);
            self.selected
                .insert(id.to_owned(), paths.into_iter().collect());
        }
        cx.notify();
    }

    fn on_file(
        &mut self,
        path: String,
        slot: String,
        show: fn(PathBuf) -> Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        call(
            cx,
            move |_| show(PathBuf::from(path)),
            move |this, result, cx| {
                if let Err(error) = result {
                    this.tell(slot, failed(t(cx, "errors.generic"), error), cx);
                }
            },
        );
    }

    fn entries(&self, cx: &App) -> Vec<Entry> {
        let apps = self.apps(cx);
        let picked = apps
            .iter()
            .filter(|app| self.batch.contains(&app.id) && !blocked(app));
        picked
            .map(|app| Entry::new(app, self.selected.get(&app.id)))
            .collect()
    }

    /// Asks before one app is uninstalled or reset.
    fn open_review(
        &mut self,
        app: &InstalledAppRecord,
        mode: AppActionMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if blocked(app) || self.executing {
            return;
        }
        let uninstall = mode == AppActionMode::Uninstall;
        let (execute, retry, cask) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
        let (title, about) = if uninstall {
            ("apps.uninstallTitle", "apps.uninstallExplanation")
        } else {
            ("apps.resetTitle", "apps.resetExplanation")
        };
        let shown = app.clone();
        let review = cx.new(|cx| {
            let mut review =
                DeleteReview::new(settings(cx).delete_mode, move |mode, window, cx| {
                    let _ = execute.update(cx, |this, cx| this.execute(mode, window, cx));
                });
            review.title = Some(t_with(cx, title, &[("name", &app.name)]));
            review.description = Some(t(cx, about));
            review.height = px(600.);
            review.failure = Some(t(cx, "apps.planFailed"));
            review.header = Some(Rc::new(move |cx| app_band(&shown, cx)));
            review.on_retry = Some(Rc::new(move |_, cx| {
                let _ = retry.update(cx, |this, cx| this.plan(cx));
            }));
            if uninstall && app.source == "homebrew_cask" && app.cask_name.is_some() {
                review.other = Some(OtherAction {
                    label: t(cx, "apps.uninstallCask"),
                    loading: false,
                    run: Rc::new(move |window, cx| {
                        let _ = cask.update(cx, |this, cx| this.uninstall_cask(window, cx));
                    }),
                });
            }
            review
        });
        self.review = review.downgrade();
        self.run = Some(Run {
            app: app.clone(),
            mode,
            paths: paths_for(app, self.selected.get(&app.id), mode),
            token: None,
        });
        self.plan(cx);
        open_modal(review, window, cx);
    }

    fn plan(&mut self, cx: &mut Context<Self>) {
        let Some(run) = &mut self.run else {
            return;
        };
        run.token = None;
        let (id, mode, paths) = (run.app.id.clone(), run.mode, run.paths.clone());
        let name = if mode == AppActionMode::Reset {
            "apps.reset"
        } else {
            "apps.uninstall"
        };
        let review = self.review.clone();
        cx.defer(move |cx| {
            let _ = review.update(cx, |review, cx| {
                review.loading = Some(t(cx, "apps.planProgress"));
                review.error = None;
                review.execute_label = Some(Rc::new(move |_, _, cx| t(cx, name)));
                cx.notify();
            });
        });
        let review = self.review.clone();
        call(
            cx,
            move |app| apps_plan(app, id, mode, paths),
            move |this, result, cx| {
                // A review opened since then asks for a plan of its own.
                if this.review != review {
                    return;
                }
                let shown = result.as_ref().map(|plan| plan_items(plan, cx));
                let _ = review.update(cx, |review, cx| {
                    review.loading = None;
                    match (&result, shown) {
                        (Ok(plan), Ok(items)) => {
                            review.items = items;
                            review.total_bytes = plan.total_allocated;
                            let warnings = plan.warnings.iter().cloned();
                            review.warnings = warnings.map(Into::into).collect();
                            review.on_retry = None;
                            review.execute_label = Some(Rc::new(move |delete, size, cx| {
                                let key = match (mode, delete) {
                                    (AppActionMode::Reset, DeleteMode::Permanent) => {
                                        "apps.executeResetPermanent"
                                    }
                                    (AppActionMode::Reset, DeleteMode::Trash) => {
                                        "apps.executeReset"
                                    }
                                    (_, DeleteMode::Permanent) => "apps.executeUninstallPermanent",
                                    (_, DeleteMode::Trash) => "apps.executeUninstall",
                                };
                                t_with(cx, key, &[("size", size)])
                            }));
                        }
                        (Err(error), _) => review.error = Some(error.message.clone().into()),
                        _ => {}
                    }
                    cx.notify();
                });
                if let (Ok(plan), Some(run)) = (result, &mut this.run) {
                    run.token = Some(plan.token);
                }
            },
        );
    }

    fn execute(&mut self, mode: DeleteMode, window: &Window, cx: &mut Context<Self>) {
        let Some(run) = &self.run else {
            return;
        };
        let Some(token) = run.token.clone().filter(|_| !self.executing) else {
            return;
        };
        let (id, name, action) = (run.app.id.clone(), run.app.name.clone(), run.mode);
        self.executing = true;
        review_runs(&self.review, cx);
        let before = self.total(cx);
        let window = window.window_handle();
        // Held so the run is reported even when nothing else keeps it.
        let held = cx.entity();
        remove(
            cx,
            move |app| apps_execute(app, token, mode, true),
            move |this, result, cx| {
                let _ = &held;
                let title = if action == AppActionMode::Reset {
                    "apps.resetDone"
                } else {
                    "apps.uninstalled"
                };
                let title = t_with(cx, title, &[("name", &name)]);
                this.finished(&[id], title, mode, before, result, window, cx);
            },
        );
    }

    /// Lets Homebrew remove what it installed.
    fn uninstall_cask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(app) = self.run.as_ref().map(|run| run.app.clone()) else {
            return;
        };
        let Some(cask) = app.cask_name.clone().filter(|_| !self.executing) else {
            return;
        };
        let request = ConfirmRequest {
            title: t(cx, "apps.confirmCaskTitle"),
            message: t_with(
                cx,
                "apps.confirmCaskBody",
                &[("name", &app.name), ("cask", &cask)],
            ),
            ok_label: t(cx, "apps.uninstallCask"),
            danger: true,
        };
        let answer = confirm(request, window, cx);
        let window = window.window_handle();
        cx.spawn(async move |this, cx| {
            if answer.await {
                let _ = this.update(cx, |this, cx| this.run_cask(app, cask, window, cx));
            }
        })
        .detach();
    }

    fn run_cask(
        &mut self,
        app: InstalledAppRecord,
        cask: String,
        window: AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        if self.executing {
            return;
        }
        self.executing = true;
        self.cask_loading(true, cx);
        let before = self.total(cx);
        let asked = app.id.clone();
        let held = cx.entity();
        remove(
            cx,
            move |services| apps_uninstall_cask(services, asked),
            move |this, result, cx| {
                let _ = &held;
                this.executing = false;
                this.cask_loading(false, cx);
                if let Err(error) = result {
                    review_fails(&this.review, error.message, cx);
                    return;
                }
                this.forget(&[app.id], cx);
                let mut summary = CleanupSummary::new(DeleteMode::Permanent, 1, 0, app.total_bytes);
                summary.title = Some(t_with(cx, "apps.uninstalled", &[("name", &app.name)]));
                summary.description = Some(format!("brew uninstall --cask {cask}").into());
                summary.before_bytes = before;
                summary.show_trash = Some(false);
                review_ends(window, summary, cx);
            },
        );
    }

    fn cask_loading(&self, loading: bool, cx: &mut App) {
        let _ = self.review.update(cx, |review, cx| {
            review.executing = loading;
            review.error = None;
            if let Some(other) = &mut review.other {
                other.loading = loading;
            }
            cx.notify();
        });
    }

    fn open_batch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let entries = self.entries(cx);
        if entries.is_empty() || self.executing {
            return;
        }
        if let [only] = entries.as_slice() {
            let app = only.app.clone();
            self.open_review(&app, AppActionMode::Uninstall, window, cx);
            return;
        }
        let execute = cx.weak_entity();
        let review = cx.new(|cx| {
            let mut review =
                DeleteReview::new(settings(cx).delete_mode, move |mode, window, cx| {
                    let _ = execute.update(cx, |this, cx| this.execute_batch(mode, window, cx));
                });
            describe_batch(&mut review, entries, cx);
            review
        });
        self.review = review.downgrade();
        self.run = None;
        open_modal(review, window, cx);
    }

    fn execute_batch(&mut self, mode: DeleteMode, window: &Window, cx: &mut Context<Self>) {
        let entries = self.entries(cx);
        if self.executing || entries.is_empty() {
            return;
        }
        let targets: Vec<_> = entries
            .into_iter()
            .map(|entry| (entry.app.id, entry.paths))
            .collect();
        let ids: Vec<_> = targets.iter().map(|(id, _)| id.clone()).collect();
        self.executing = true;
        review_runs(&self.review, cx);
        let before = self.total(cx);
        let window = window.window_handle();
        let held = cx.entity();
        remove(
            cx,
            move |app| {
                let tokens = targets
                    .into_iter()
                    .map(|(id, paths)| {
                        Ok(apps_plan(app, id, AppActionMode::Uninstall, paths)?.token)
                    })
                    .collect::<Result<Vec<_>, ApiError>>()?;
                apps_execute_batch(app, tokens, mode, true)
            },
            move |this, result, cx| {
                let _ = &held;
                let total = ids.len() as u64;
                let title = t_count(
                    cx,
                    "apps.batchDoneTitle",
                    total,
                    &[("formatted", &count(total))],
                );
                this.finished(&ids, title, mode, before, result, window, cx);
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn finished(
        &mut self,
        ids: &[String],
        title: SharedString,
        mode: DeleteMode,
        before: u64,
        result: ApiResult<CleanupResult>,
        window: AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        self.executing = false;
        cx.notify();
        let result = match result {
            Ok(result) => result,
            Err(error) => return review_fails(&self.review, error.message, cx),
        };
        self.forget(ids, cx);
        let mut summary = CleanupSummary::new(
            mode,
            result.removed as u64,
            result.failed as u64,
            result.bytes,
        );
        summary.title = Some(title);
        summary.before_bytes = before;
        summary.errors = failures(result.errors);
        review_ends(window, summary, cx);
    }

    /// Drops what was selected of apps that were just acted on.
    fn forget(&mut self, ids: &[String], cx: &mut Context<Self>) {
        self.selected.retain(|id, _| !ids.contains(id));
        self.batch.retain(|id| !ids.contains(id));
        if self.expanded.as_ref().is_some_and(|id| ids.contains(id)) {
            self.expanded = None;
        }
        store(cx).update(cx, |store, cx| store.load_apps(cx));
        cx.notify();
    }

    fn total(&self, cx: &App) -> u64 {
        self.apps(cx).iter().map(|app| app.total_bytes).sum()
    }

    fn head(&self, cx: &mut Context<Self>) -> Div {
        let (filter, sort) = (cx.weak_entity(), cx.weak_entity());
        let filters = [
            (Filter::All, "apps.filterAll"),
            (Filter::Large, "apps.filterLarge"),
            (Filter::Unused, "apps.filterUnused"),
        ];
        let sorts = [
            (Sort::Total, "apps.sortTotal"),
            (Sort::Data, "apps.sortData"),
            (Sort::Recent, "apps.sortRecent"),
            (Sort::Name, "apps.sortName"),
        ];
        toolbar(true, cx)
            .child(
                div()
                    .flex_1()
                    .min_w(px(180.))
                    .child(SearchField::new(&self.search, t(cx, "apps.searchLabel"))),
            )
            .child(
                SegmentedControl::new(
                    "apps-filter",
                    t(cx, "apps.filterLabel"),
                    self.filter,
                    filters.map(|(value, key)| Segment::new(value, t(cx, key))),
                    move |value, _, cx| {
                        let _ = filter.update(cx, |this, cx| {
                            this.filter = value;
                            this.arrange(true, cx);
                        });
                    },
                )
                .in_toolbar(),
            )
            .child(
                Select::new(
                    "apps-sort",
                    t(cx, "apps.sortLabel"),
                    self.sort,
                    sorts.map(|(value, key)| SelectOption::new(value, t(cx, key))),
                    move |value, _, cx| {
                        let _ = sort.update(cx, |this, cx| {
                            this.sort = value;
                            this.arrange(true, cx);
                        });
                    },
                )
                .icon("sort-ascending-bold")
                .compact(),
            )
            .child(refresh_button(
                t(cx, "apps.refresh"),
                self.refreshing,
                false,
                cx,
                cx.listener(|this, _, _, cx| this.refresh(cx)),
            ))
    }

    fn row(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let apps = self.apps(cx);
        let Some(app) = self.visible.get(index).and_then(|index| apps.get(*index)) else {
            return div().into_any_element();
        };
        let colors = tokens(cx).clone();
        let open = self.expanded.as_ref() == Some(&app.id);
        let selection = self.selected.get(&app.id).filter(|it| !it.is_empty());
        let batched = self.batch.contains(&app.id);
        let id = Rc::<str>::from(app.id.as_str());
        let (check, picked) = (cx.weak_entity(), id.clone());
        let mut reasons = Vec::new();
        if app.running {
            reasons.push(t_with(cx, "apps.runningBlocked", &[("name", &app.name)]));
        }
        if app.protected {
            reasons.push(t(cx, "apps.protectedBlocked"));
        }
        let state = |id: &'static str, key: &str, tone, hint: SharedString| {
            div()
                .id(id)
                .child(tag(t(cx, key), tone, cx))
                .hinted(Hint::sentence(hint), None)
        };
        let small = |text: SharedString| {
            div()
                .flex_none()
                .text_size(FS_MICRO)
                .text_color(colors.muted)
                .child(text)
        };
        let title = div()
            .flex_row_dir(cx)
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(FS_BODY)
                    .font_weight(FontWeight::MEDIUM)
                    .child(app.name.clone()),
            )
            .children(app.version.clone().map(|version| small(version.into())))
            .children(
                (app.source != "app_bundle")
                    .then(|| tag(t(cx, source_key(&app.source)), TagTone::Quiet, cx)),
            )
            .when(app.running, |this| {
                this.child(state(
                    "running",
                    "apps.running",
                    TagTone::Warning,
                    reasons[0].clone(),
                ))
            })
            .when(app.protected, |this| {
                this.child(state(
                    "protected",
                    "apps.protected",
                    TagTone::Danger,
                    t(cx, "apps.protectedBlocked"),
                ))
            });
        let last = match used(app) {
            Some(used) => t_with(cx, "apps.lastUsed", &[("when", &ago(used, cx))]),
            None => t(cx, "apps.neverUsed"),
        };
        let meta = div()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(8.))
            .text_size(FS_MICRO)
            .text_color(colors.muted)
            .children(
                app.publisher
                    .clone()
                    .map(|publisher| div().max_w(px(160.)).truncate().child(publisher)),
            )
            .child(div().max_w(px(190.)).truncate().child(ltr(&app.id)))
            .child(div().flex_none().child(last));
        let label = t_with(
            cx,
            if open {
                "apps.collapseRow"
            } else {
                "apps.expandRow"
            },
            &[("name", &app.name)],
        );
        let (toggled, on_row) = (id.clone(), id.clone());
        let main = control("open", None, cx)
            .accessibility_label(if reasons.is_empty() {
                label
            } else {
                format!("{label}. {}", reasons.join(" ")).into()
            })
            .aria_expanded(open)
            .flex_1()
            .min_w_0()
            .min_h(px(ROW_HEIGHT))
            .py(px(10.))
            .flex_row_dir(cx)
            .items_center()
            .gap(px(12.))
            .rounded(RADIUS_SM)
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_open(&toggled, cx)))
            .child(AppIcon::new(app.id.clone(), AppIconSize::Medium))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(title)
                    .child(meta),
            );
        let pending = app.sizes_pending && app.total_bytes == 0;
        let split = if pending {
            t(cx, "apps.measuring")
        } else {
            t_with(
                cx,
                if app.review_bytes > 0 {
                    "apps.footprintSplitReview"
                } else {
                    "apps.footprintSplit"
                },
                &[
                    ("app", &bytes(app.bundle_bytes)),
                    ("data", &bytes(app.data_bytes)),
                    ("review", &bytes(app.review_bytes)),
                ],
            )
        };
        let actions = self.row_actions(app, window, cx);
        let footprint = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .h(px(20.))
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(12.))
                    .ms(gpui::auto(), cx)
                    .child(actions)
                    .child(
                        div()
                            .text_size(FS_META)
                            .font_weight(FontWeight::MEDIUM)
                            .child(if pending {
                                "—".to_owned()
                            } else {
                                bytes(app.total_bytes)
                            }),
                    ),
            )
            .child(small(split).ms(gpui::auto(), cx));
        let head = div()
            .id("head")
            .group("app-row")
            .flex_row_dir(cx)
            .items_center()
            .gap(px(12.))
            .px(px(12.))
            .rounded(RADIUS_SM)
            .hover(|style| style.bg(colors.row_hover))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_open(&on_row, cx)))
            .child(
                Checkbox::new(
                    "check",
                    t_with(cx, "apps.selectForBatch", &[("name", &app.name)]),
                    batched,
                )
                .indeterminate(!batched && selection.is_some())
                .disabled(blocked(app))
                .on_change(move |_, _, cx| {
                    let _ = check.update(cx, |this, cx| this.toggle_batch(&picked, cx));
                }),
            )
            .child(main)
            .child(footprint)
            .child(DisclosureChevron::new(open));
        let drawer = open.then(|| self.drawer(app, window, cx));
        div()
            .w_full()
            .pb(px(2.))
            .child(
                div()
                    .id(SharedString::from(format!("app-{}", app.id)))
                    .debug_selector(|| format!("app-{}", app.id))
                    .role(Role::ListItem)
                    .mx(px(4.))
                    .rounded(RADIUS_SM)
                    .when(open, |this| this.bg(colors.row_expanded))
                    .child(head)
                    .children(row_feedback(&self.feedback, app.id.clone().into(), cx))
                    .child(Collapse::new("files", open, div().children(drawer))),
            )
            .into_any_element()
    }

    fn review_click(
        app: &InstalledAppRecord,
        mode: AppActionMode,
        cx: &mut Context<Self>,
    ) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + use<> {
        let (this, app) = (cx.weak_entity(), app.clone());
        move |_, window, cx| {
            let _ = this.update(cx, |this, cx| this.open_review(&app, mode, window, cx));
        }
    }

    fn row_actions(
        &self,
        app: &InstalledAppRecord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let quitting = self.quitting.as_ref() == Some(&app.id);
        let quit = app.running.then(|| {
            let (id, name) = (app.id.clone(), app.name.clone());
            if quitting {
                return div()
                    .size(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(spinner(px(12.), tokens(cx).muted))
                    .into_any_element();
            }
            IconButton::new("quit", "power-bold", t(cx, "apps.quit"))
                .small()
                .disabled(self.quitting.is_some())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.quit(id.clone(), name.clone(), cx);
                }))
                .into_any_element()
        });
        let act = |mode, cx: &mut Context<Self>| Self::review_click(app, mode, cx);
        crate::components::hover_actions("actions", "app-row", quitting, window, cx)
            .children(quit)
            .child(
                IconButton::new("reset", "arrow-counter-clockwise-bold", t(cx, "apps.reset"))
                    .small()
                    .disabled(blocked(app))
                    .on_click(act(AppActionMode::Reset, cx)),
            )
            .child(
                IconButton::new("uninstall", "trash-bold", t(cx, "apps.uninstall"))
                    .small()
                    .danger()
                    .disabled(blocked(app))
                    .on_click(act(AppActionMode::Uninstall, cx)),
            )
    }

    fn drawer(&self, app: &InstalledAppRecord, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let muted = tokens(cx).muted;
        let note = |text: SharedString| {
            div()
                .px(px(12.))
                .text_size(FS_MICRO)
                .text_color(muted)
                .child(text)
        };
        let mut drawer = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .px(px(38.))
            .pt(px(12.))
            .pb(px(16.));
        if app.artifacts.is_empty() {
            drawer = drawer.child(note(t(cx, "apps.noArtifacts")));
        }
        for (kind, key) in KINDS {
            let artifacts: Vec<_> = app.artifacts.iter().filter(|it| it.kind == kind).collect();
            if artifacts.is_empty() {
                continue;
            }
            let size = artifacts.iter().map(|artifact| artifact.allocated).sum();
            let rows: Vec<_> = artifacts
                .into_iter()
                .map(|artifact| self.artifact(app, artifact, window, cx))
                .collect();
            drawer = drawer.child(
                div()
                    .id(key)
                    .role(Role::Region)
                    .aria_label(t(cx, key))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex_row_dir(cx)
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .px(px(12.))
                            .pb(px(4.))
                            .text_color(muted)
                            .child(div().text_size(FS_META).child(t(cx, key)))
                            .child(div().text_size(FS_MICRO).child(bytes(size))),
                    )
                    .children(rows),
            );
        }
        let has_bundle = app
            .artifacts
            .iter()
            .any(|artifact| artifact.kind == AppArtifactKind::Bundle);
        let target = app.clone();
        drawer.when(has_bundle, |this| {
            this.child(
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .pe(px(12.), cx)
                    .child(
                        note(t(cx, "apps.bundleLocked"))
                            .flex_row_dir(cx)
                            .flex_row_reverse()
                            .items_center()
                            .gap(px(6.))
                            .child(icon("info-bold", px(12.), muted)),
                    )
                    .when(cfg!(target_os = "macos") && !blocked(app), |this| {
                        this.child(
                            Button::new("space-tools", t(cx, "apps.spaceTools"))
                                .variant(ButtonVariant::Ghost)
                                .small()
                                .on_click(move |_, window, cx| {
                                    SpaceTools::open(target.clone(), window, cx);
                                }),
                        )
                    }),
            )
        })
    }

    fn artifact(
        &self,
        app: &InstalledAppRecord,
        artifact: &AppArtifact,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = tokens(cx).clone();
        let locked = artifact.kind == AppArtifactKind::Bundle;
        let risky = artifact.safety == SafetyLevel::Risky;
        let grouped = !artifact.members.is_empty();
        let name = short_name(&artifact.path).to_owned();
        let selection = self.selected.get(&app.id);
        let checked = selection.is_some_and(|it| it.contains(&artifact.path_b64));
        let ids = Rc::new((app.id.clone(), artifact.path_b64.clone()));
        let (check, picked) = (cx.weak_entity(), ids.clone());
        let wash = |alpha| colors.negative.opacity(alpha);
        let (path, slot) = (artifact.path.clone(), artifact.path_b64.clone());
        let place = if grouped {
            parent_path(&path).to_owned()
        } else {
            path.clone()
        };
        let revealed = slot.clone();
        let peek = (cfg!(target_os = "macos") && !grouped).then(|| {
            let label = format!("{} — {name}", t(cx, "common.quickLook"));
            IconButton::new("peek", "eye-bold", label)
                .small()
                .on_click(cx.listener(move |this, _, _, cx| {
                    let show = |path| preview_paths(vec![path], 0);
                    this.on_file(path.clone(), slot.clone(), show, cx);
                }))
        });
        let actions =
            crate::components::hover_actions("file-actions", "app-file", false, window, cx)
                .child(
                    IconButton::new(
                        "reveal",
                        "folder-open-bold",
                        format!("{} — {name}", reveal_label(cx)),
                    )
                    .small()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let show =
                            |path: PathBuf| reveal_path(&path).map_err(|error| error.to_string());
                        this.on_file(place.clone(), revealed.clone(), show, cx);
                    })),
                )
                .children(peek);
        let mark = if risky {
            Some(tag(t(cx, "apps.safetyRisky"), TagTone::Danger, cx))
        } else if !artifact.default_selected && artifact.shared_with.is_empty() {
            Some(tag(t(cx, "apps.possibleMatch"), TagTone::Quiet, cx))
        } else {
            None
        };
        let row = div()
            .id("file")
            .group("app-file")
            .flex_row_dir(cx)
            .items_center()
            .gap(px(8.))
            .min_h(px(30.))
            .px(px(12.))
            .py(px(2.))
            .rounded(RADIUS_SM)
            .when(risky, |this| this.bg(wash(0.05)))
            .when(!locked, |this| {
                let hover = if risky { wash(0.09) } else { colors.row_hover };
                this.hover(move |style| style.bg(hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_file(&ids.0, &ids.1, cx);
                    }))
            })
            .child(
                Checkbox::new(
                    "check",
                    t_with(cx, "apps.selectArtifact", &[("name", &name)]),
                    checked,
                )
                .disabled(locked)
                .on_change(move |_, _, cx| {
                    let _ = check.update(cx, |this, cx| {
                        this.toggle_file(&picked.0, &picked.1, cx);
                    });
                }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(6.))
                    .text_size(FS_META)
                    .child(path_text(&artifact.path, 64))
                    .children(mark)
                    .when(!artifact.shared_with.is_empty(), |this| {
                        let names = artifact.shared_with.join(" · ");
                        this.child(
                            tag(
                                t_with(cx, "apps.sharedWith", &[("names", &names)]),
                                TagTone::Warning,
                                cx,
                            )
                            .max_w(px(240.))
                            .truncate(),
                        )
                    })
                    .when(grouped, |this| {
                        let files = artifact.members.len() as u64;
                        this.child(tag(
                            t_count(cx, "apps.groupCount", files, &[]),
                            TagTone::Quiet,
                            cx,
                        ))
                    }),
            )
            .child(actions)
            .child(
                div()
                    .flex_none()
                    .text_size(FS_MICRO)
                    .text_color(colors.muted)
                    .child(size_text(artifact.allocated, artifact.unmeasured, cx)),
            );
        div()
            .id(SharedString::from(artifact.path_b64.clone()))
            .child(row)
            .children(row_feedback(
                &self.feedback,
                artifact.path_b64.clone().into(),
                cx,
            ))
            .into_any_element()
    }

    fn footer(&self, cx: &mut Context<Self>) -> SelectionBar {
        let apps = self.apps(cx);
        let entries = self.entries(cx);
        if !entries.is_empty() {
            let shown: Vec<_> = entries.iter().map(|entry| &entry.app).collect();
            return SelectionBar::new()
                .value(bytes(entries.iter().map(Entry::total).sum()))
                .hint(summary_of(&shown, cx))
                .child(
                    Button::new("clear", t(cx, "common.clear"))
                        .variant(ButtonVariant::Ghost)
                        .small()
                        .disabled(self.executing)
                        .on_click(cx.listener(|this, _, _, cx| {
                            for id in std::mem::take(&mut this.batch) {
                                this.selected.remove(&id);
                            }
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("uninstall-selected", t(cx, "apps.batchUninstall"))
                        .variant(ButtonVariant::Primary)
                        .small()
                        .loading(self.executing)
                        .on_click(cx.listener(|this, _, window, cx| this.open_batch(window, cx))),
                );
        }
        let open = self.expanded.as_ref();
        let open = open.and_then(|id| apps.iter().find(|app| app.id == *id));
        let files: Vec<_> = open
            .into_iter()
            .flat_map(|app| {
                let selection = self.selected.get(&app.id);
                app.artifacts.iter().filter(move |artifact| {
                    selection.is_some_and(|it| it.contains(&artifact.path_b64))
                })
            })
            .collect();
        if let Some(app) = open.filter(|_| !files.is_empty()) {
            let id = app.id.clone();
            let act = |mode, cx: &mut Context<Self>| Self::review_click(app, mode, cx);
            let resettable = files.iter().any(|it| it.kind != AppArtifactKind::Bundle);
            return SelectionBar::new()
                .value(bytes(files.iter().map(|artifact| artifact.allocated).sum()))
                .hint(summary_of(&[app], cx))
                .child(
                    Button::new("clear", t(cx, "common.clear"))
                        .variant(ButtonVariant::Ghost)
                        .small()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selected.remove(&id);
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("reset-selected", t(cx, "apps.reset"))
                        .variant(ButtonVariant::Ghost)
                        .small()
                        .disabled(blocked(app) || !resettable)
                        .on_click(act(AppActionMode::Reset, cx)),
                )
                .child(
                    Button::new("uninstall-selected", t(cx, "apps.uninstall"))
                        .variant(ButtonVariant::Primary)
                        .small()
                        .disabled(blocked(app))
                        .on_click(act(AppActionMode::Uninstall, cx)),
                );
        }
        let total = apps.len() as u64;
        let hint = if open.is_some() {
            t(cx, "apps.footerHint").into_any_element()
        } else if apps.iter().any(|app| app.sizes_pending) {
            measuring(t(cx, "apps.measuring"), cx).into_any_element()
        } else {
            t(cx, "apps.footerIdle").into_any_element()
        };
        SelectionBar::new()
            .label(t_count(
                cx,
                "apps.appCount",
                total,
                &[("formatted", &count(total))],
            ))
            .value(bytes(self.total(cx)))
            .hint(hint)
    }

    fn nothing_matches(&self, cx: &mut Context<Self>) -> EmptyState {
        let dated = self.apps(cx).iter().any(|app| used(app).is_some());
        let plain = query(&self.search, cx).is_empty();
        let title = if self.filter == Filter::Unused && !dated && plain {
            "apps.unusedUnavailable"
        } else {
            "apps.noMatches"
        };
        EmptyState::new(t(cx, title))
            .illustration(Illustration::SearchEmpty)
            .action(
                Button::new("clear-filters", t(cx, "apps.clearFilters")).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.filter = Filter::All;
                        this.search
                            .update(cx, |search, cx| search.set_value("", window, cx));
                        this.arrange(true, cx);
                    },
                )),
            )
    }
}

fn plan_items(plan: &AppActionPlan, cx: &App) -> Rc<[ReviewItem]> {
    plan.items
        .iter()
        .map(|item| ReviewItem {
            key: item.path_b64.clone().into(),
            path: item.path.clone(),
            display: None,
            safety: Some(safety_name(item.safety).into()),
            tag: None,
            note: Some(kind_note(item.kind, item.members.len(), cx)),
            size: size_text(item.allocated, item.unmeasured, cx),
        })
        .collect()
}

fn app_band(app: &InstalledAppRecord, cx: &App) -> AnyElement {
    let version = match &app.version {
        Some(version) => t_with(cx, "apps.versionLabel", &[("version", version)]),
        None => t(cx, "apps.versionUnknown"),
    };
    let summary = ReviewSummary {
        label: Some(t(cx, "apps.installPathLabel")),
        visual: AppIcon::new(app.id.clone(), AppIconSize::Large).into_any_element(),
        title: app.name.clone().into(),
        subtitle: Some(version),
        value: None,
        meta: Some(ltr(compact_path(&app.install_path, 42)).into()),
    };
    review_summary(summary, cx).into_any_element()
}

fn describe_batch(review: &mut DeleteReview, entries: Vec<Entry>, cx: &App) {
    let apps = entries.len() as u64;
    let files: usize = entries.iter().map(|entry| entry.artifacts().count()).sum();
    let files = files as u64;
    let total: u64 = entries.iter().map(Entry::total).sum();
    let bundle: u64 = entries.iter().map(|entry| entry.bundle).sum();
    let data: u64 = entries.iter().map(|entry| entry.data).sum();
    let formatted = count(apps);
    review.title = Some(t_count(
        cx,
        "apps.batchConfirmTitle",
        apps,
        &[("formatted", &formatted)],
    ));
    review.description = Some(t(cx, "apps.batchExplanation"));
    review.height = px(600.);
    review.total_bytes = total;
    let risky = entries
        .iter()
        .flat_map(Entry::artifacts)
        .filter(|it| it.safety == SafetyLevel::Risky || !it.shared_with.is_empty())
        .count() as u64;
    if risky > 0 {
        review.warnings = vec![t_count(
            cx,
            "apps.batchRiskyWarning",
            risky,
            &[("formatted", &count(risky))],
        )];
    }
    let ids: Vec<String> = entries.iter().map(|entry| entry.app.id.clone()).collect();
    review.header = Some(Rc::new(move |cx| {
        let marks = ids
            .iter()
            .take(STACKED)
            .map(|id| AppIcon::new(id.clone(), AppIconSize::Small).into_any_element());
        let summary = ReviewSummary {
            label: None,
            visual: mark_stack(marks.collect(), ids.len(), cx),
            title: t_count(cx, "apps.batchAppCount", apps, &[("formatted", &formatted)]),
            subtitle: (files > 0).then(|| t_count(cx, "apps.groupCount", files, &[])),
            value: Some(bytes(total).into()),
            meta: Some(t_with(
                cx,
                "apps.footprintSplit",
                &[("app", &bytes(bundle)), ("data", &bytes(data))],
            )),
        };
        review_summary(summary, cx).into_any_element()
    }));
    let counted = if files > 0 { files } else { apps };
    review.ledger = Some(Rc::new(move |mode, cx| {
        t_count(
            cx,
            "apps.batchLedger",
            counted,
            &[
                ("formatted", &count(counted)),
                ("size", &bytes(total)),
                ("mode", &mode_label(mode, cx)),
            ],
        )
    }));
    review.execute_label = Some(Rc::new(|mode, size, cx| {
        let key = match mode {
            DeleteMode::Permanent => "apps.executeUninstallPermanent",
            DeleteMode::Trash => "apps.executeUninstall",
        };
        t_with(cx, key, &[("size", size)])
    }));
    review.groups = entries
        .iter()
        .map(|entry| {
            let id = entry.app.id.clone();
            ReviewGroup {
                key: entry.app.id.clone().into(),
                title: entry.app.name.clone().into(),
                aside: entry.app.version.clone().map(Into::into),
                subtitle: Some(ltr(compact_path(&entry.app.install_path, 48)).into()),
                visual: Some(Rc::new(move |_| {
                    AppIcon::new(id.clone(), AppIconSize::Medium).into_any_element()
                })),
                size: bytes(entry.total()).into(),
                items: entry
                    .artifacts()
                    .map(|artifact| ReviewItem {
                        key: artifact.path_b64.clone().into(),
                        path: artifact.path.clone(),
                        display: None,
                        safety: Some(safety_name(artifact.safety).into()),
                        tag: None,
                        note: Some(kind_note(artifact.kind, artifact.members.len(), cx)),
                        size: size_text(artifact.allocated, artifact.unmeasured, cx),
                    })
                    .collect(),
            }
        })
        .collect();
}

fn summary_of(apps: &[&InstalledAppRecord], cx: &App) -> Div {
    let names: Vec<SharedString> = apps.iter().map(|app| app.name.clone().into()).collect();
    let icons = apps
        .iter()
        .take(10)
        .map(|app| AppIcon::new(app.id.clone(), AppIconSize::Tiny).into_any_element());
    div().children(selection_summary(&names, icons.collect(), cx))
}

impl Render for AppsList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shared = store(cx).read(cx).shared.apps.clone();
        let card = list_card("apps-list", t(cx, "apps.title"), cx);
        if shared.is_waiting() {
            return card
                .child(toolbar_skeleton(&[248., 112., 28.], cx))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .child(LoadingState::new(
                            t(cx, "common.loading"),
                            LoadingShape::TallRows,
                            8,
                        )),
                )
                .child(SelectionBar::new().hint(t(cx, "apps.footerIdle")))
                .into_any_element();
        }
        let empty = shared.data.as_ref().is_none_or(|apps| apps.is_empty());
        if empty {
            let refresh = cx.listener(|this, _, _, cx| this.refresh(cx));
            let state = match (&shared.data, &shared.error) {
                (None, Some(error)) => EmptyState::new(t(cx, "apps.errorTitle"))
                    .illustration(Illustration::Error)
                    .body(t(cx, "apps.errorBody"))
                    .detail(error.message.clone())
                    .action(retry_action("retry", true, cx).on_click(refresh)),
                _ => EmptyState::new(t(cx, "apps.emptyTitle"))
                    .illustration(Illustration::DevRuntimes)
                    .body(t(cx, "apps.emptyBody"))
                    .action(
                        Button::new("refresh", t(cx, "apps.refresh"))
                            .variant(ButtonVariant::Primary)
                            .on_click(refresh),
                    ),
            };
            return div()
                .size_full()
                .children(card_feedback(&self.feedback, REFRESH, cx))
                .child(state.large())
                .into_any_element();
        }
        let stale = shared.error.is_some().then(|| {
            div().flex_none().px(px(16.)).py(px(8.)).child(
                Notice::new(NoticeVariant::Inline, NoticeTone::Warning)
                    .icon("warning-bold")
                    .title(Some(t(cx, "apps.staleTitle")))
                    .body(Some(t(cx, "apps.staleBody")))
                    .child(
                        retry_action("retry", false, cx)
                            .loading(self.refreshing)
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    ),
            )
        });
        let body = if self.visible.is_empty() {
            div()
                .flex_1()
                .min_h_0()
                .p(px(16.))
                .child(self.nothing_matches(cx))
        } else {
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(bouncing_list(
                    &self.rows,
                    px(ROW_HEIGHT),
                    list(
                        self.rows.clone(),
                        cx.processor(|this, index, window, cx| this.row(index, window, cx)),
                    )
                    .size_full(),
                ))
                .vertical_scrollbar(&self.rows)
        };
        card.child(self.head(cx))
            .children(card_feedback(&self.feedback, REFRESH, cx))
            .children(stale)
            .child(body)
            .child(self.footer(cx))
            .into_any_element()
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    fn artifact(path: &str, kind: AppArtifactKind, default: bool) -> AppArtifact {
        AppArtifact {
            path: path.into(),
            path_b64: path.into(),
            kind,
            allocated: 10,
            safety: SafetyLevel::Safe,
            default_selected: default,
            shared_with: Vec::new(),
            members: Vec::new(),
            unmeasured: false,
        }
    }

    pub fn app(id: &str, total: u64, last_used: Option<i64>) -> InstalledAppRecord {
        InstalledAppRecord {
            id: id.into(),
            name: id.to_uppercase(),
            version: None,
            publisher: None,
            install_path: format!("/Applications/{id}.app"),
            source: "app_bundle".into(),
            cask_name: None,
            uninstall_string: None,
            quiet_uninstall_string: None,
            registry_key: None,
            last_used,
            bundle_bytes: total,
            data_bytes: 0,
            review_bytes: 0,
            total_bytes: total,
            running: false,
            protected: false,
            sizes_pending: false,
            icon_hint: None,
            artifacts: vec![
                artifact("bundle", AppArtifactKind::Bundle, true),
                artifact("cache", AppArtifactKind::Cache, true),
                artifact("maybe", AppArtifactKind::Support, false),
            ],
        }
    }

    #[test]
    fn uninstall_always_takes_the_bundle_and_reset_never_does() {
        let app = app("a", 1, None);
        let only_maybe = HashSet::from(["maybe".to_owned()]);
        let with_bundle = HashSet::from(["bundle".to_owned()]);
        let uninstall = AppActionMode::Uninstall;
        assert_eq!(paths_for(&app, None, uninstall), ["bundle", "cache"]);
        assert_eq!(
            paths_for(&app, Some(&only_maybe), uninstall),
            ["bundle", "maybe"]
        );
        assert_eq!(paths_for(&app, None, AppActionMode::Reset), ["cache"]);
        assert!(paths_for(&app, Some(&with_bundle), AppActionMode::Reset).is_empty());
    }

    #[test]
    fn the_filters_and_orders_match_their_names() {
        let now = 1_000_000_000;
        let old = now - UNUSED_SECONDS - 1;
        let apps = [
            app("small", 1, Some(now)),
            app("big", LARGE_APP + 1, None),
            app("old", 5, Some(old)),
        ];
        let ids = |query, filter, sort| -> Vec<&str> {
            let shown = arrange(&apps, query, filter, sort, now);
            shown.iter().map(|index| apps[*index].id.as_str()).collect()
        };
        assert_eq!(ids("", Filter::All, Sort::Total), ["big", "old", "small"]);
        assert_eq!(ids("", Filter::All, Sort::Recent), ["old", "small", "big"]);
        assert_eq!(ids("", Filter::Large, Sort::Name), ["big"]);
        assert_eq!(ids("", Filter::Unused, Sort::Name), ["old"]);
        assert_eq!(ids("sma", Filter::All, Sort::Name), ["small"]);
    }
}
