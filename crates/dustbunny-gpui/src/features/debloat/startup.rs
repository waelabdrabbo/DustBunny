//! What starts with the system: login items, background services, and the
//! extensions apps add.

use super::{DebloatPage, history_button};
use crate::components::{
    Button, ButtonVariant, CleanupSummary, DeleteReview, DialogFrame, EmptyState, Feedback,
    FeedbackTone, Hint, Hinted as _, IconButton, Illustration, LoadingShape, LoadingState, Message,
    Modal, Notice, NoticeTone, NoticeVariant, ReviewItem, SearchField, Segment, SegmentedControl,
    SelectionBar, Switch, TagTone, dialog_actions, dialog_body, dialog_content, form_error,
    hover_actions, open_modal, outcome_tone, reveal_label, review_icon, review_list,
    review_summary, row_feedback, selection_summary, spinner, tag, toolbar, toolbar_skeleton,
};
use crate::components::{ReviewSummary, mode_label};
use crate::features::apps::{AppIcon, AppIconSize};
use crate::features::cleanup::{failures, item_count, show_result};
use crate::features::parts::{
    card_feedback, list_card, query, refresh_button, review_ends, review_fails, review_runs,
};
use crate::format::{compact_path, count, ltr};
use crate::i18n::{t, t_count, t_with};
use crate::services::apps::{apps_extension_remove, apps_extension_toggle};
use crate::services::debloat::{startup_apply, startup_plan, startup_trash_orphans};
use crate::services::open::reveal_path;
use crate::store::{Loaded, call, failed, remove, settings, store};
use crate::theme::{FS_META, FS_MICRO, RADIUS_SM, tokens};
use dustbunny_core::apps::InstalledAppRecord;
use dustbunny_core::debloat::{HistoryRecord, ItemStatus};
use dustbunny_core::macos_extensions::{SystemExtensionItem, SystemExtensionKind};
use dustbunny_core::settings::DeleteMode;
use dustbunny_core::startup::{
    StartupChangeRequest, StartupItem, StartupKind, StartupPlan, StartupScope,
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FontWeight, IntoElement, ParentElement as _,
    Render, Role, SharedString, Subscription, WeakEntity, Window, div, prelude::*, px,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::WindowExt as _;
use gpui_component::input::{InputEvent, InputState};
use gpui_component::scroll::ScrollableElement as _;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;

const APPLY: &str = "debloat.startup.apply";
const PLAN: &str = "debloat.startup.plan";
const REFRESH: &str = "debloat.startup.refresh";
const LOGIN_ITEMS: &str = "debloat.startup.loginItems";
const MACOS: bool = cfg!(target_os = "macos");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Filter {
    All,
    Enabled,
    Extensions,
    Orphaned,
    Admin,
}

#[derive(Clone)]
enum Source {
    Startup(StartupItem),
    Extension(SystemExtensionItem),
}

/// One line of the merged list, with everything search and drawing need.
#[derive(Clone)]
struct Entry {
    id: SharedString,
    title: String,
    detail: String,
    text: String,
    owner: Option<SharedString>,
    source: Source,
}

fn enclosing_app(path: &str) -> Option<String> {
    let path = path.trim().to_lowercase();
    let path = path.strip_prefix("file://").unwrap_or(&path);
    let path = path.replace("%20", " ");
    let end = path
        .match_indices(".app")
        .map(|(at, found)| at + found.len())
        .find(|end| path[*end..].is_empty() || path[*end..].starts_with('/'))?;
    Some(path[..end].to_owned())
}

/// The installed app something belongs to: the bundle it runs from, then its
/// identifier or the longest one it extends, then its name.
fn owner<'a>(
    paths: &[Option<&str>],
    bundle: Option<&str>,
    name: Option<&str>,
    apps: &'a [InstalledAppRecord],
) -> Option<&'a str> {
    let by_path = paths
        .iter()
        .flatten()
        .filter_map(|path| enclosing_app(path))
        .find_map(|path| {
            apps.iter()
                .find(|app| app.install_path.trim_end_matches('/').to_lowercase() == path)
        });
    let bundle = bundle.map(|it| it.trim().to_lowercase());
    let by_bundle = || {
        let bundle = bundle.as_deref()?;
        apps.iter()
            .filter(|app| {
                let rest = bundle.strip_prefix(app.id.to_lowercase().as_str());
                !app.id.is_empty() && rest.is_some_and(|it| it.is_empty() || it.starts_with('.'))
            })
            .max_by_key(|app| app.id.len())
    };
    let by_name = || {
        let name = name?.trim().to_lowercase();
        apps.iter()
            .find(|app| app.name.trim().to_lowercase() == name)
    };
    by_path
        .or_else(by_bundle)
        .or_else(by_name)
        .map(|app| app.id.as_str())
}

impl Entry {
    fn startup(item: &StartupItem, apps: &[InstalledAppRecord]) -> Self {
        let program = item.executable_path.as_deref();
        let own_name = item.app_name.as_deref().filter(|name| !name.is_empty());
        let label = own_name
            .filter(|name| *name != item.label)
            .map(|_| item.label.clone());
        let detail = label
            .into_iter()
            .chain(program.map(|it| compact_path(it, 72)));
        Self {
            id: item.id.clone().into(),
            title: own_name.unwrap_or(&item.label).to_owned(),
            detail: detail.collect::<Vec<_>>().join(" · "),
            text: [
                own_name.unwrap_or_default(),
                &item.label,
                &item.definition_path,
                program.unwrap_or_default(),
            ]
            .join("\n")
            .to_lowercase(),
            owner: owner(
                &[program, Some(&item.definition_path)],
                Some(&item.label),
                own_name,
                apps,
            )
            .map(|id| id.to_owned().into()),
            source: Source::Startup(item.clone()),
        }
    }

    fn extension(item: &SystemExtensionItem, apps: &[InstalledAppRecord]) -> Self {
        let (path, detail) = (item.path.as_deref(), item.detail.as_deref());
        let bundle = item.bundle_id.as_deref();
        Self {
            id: format!("ext:{}", item.id).into(),
            title: item.name.clone(),
            detail: detail.map(|it| compact_path(it, 76)).unwrap_or_default(),
            text: [
                item.name.as_str(),
                detail.unwrap_or_default(),
                path.unwrap_or_default(),
                bundle.unwrap_or_default(),
            ]
            .join("\n")
            .to_lowercase(),
            owner: owner(&[path, detail], bundle, Some(&item.name), apps)
                .map(|id| id.to_owned().into()),
            source: Source::Extension(item.clone()),
        }
    }

    fn passes(&self, filter: Filter) -> bool {
        match (filter, &self.source) {
            (Filter::All, _) => true,
            (Filter::Enabled, Source::Startup(item)) => item.enabled,
            (Filter::Enabled, Source::Extension(item)) => item.enabled,
            (Filter::Extensions, Source::Extension(item)) => is_plugin(item),
            (Filter::Orphaned, Source::Startup(item)) => item.orphaned,
            (Filter::Admin, Source::Startup(item)) => item.requires_admin,
            (Filter::Admin, Source::Extension(item)) => item.scope == "system",
            (Filter::Extensions, _) | (Filter::Orphaned, _) => false,
        }
    }
}

fn is_plugin(item: &SystemExtensionItem) -> bool {
    item.kind != SystemExtensionKind::LoginItem
}

/// The startup list already covers launch agents and daemons.
fn is_listed(item: &SystemExtensionItem) -> bool {
    !matches!(
        item.kind,
        SystemExtensionKind::LaunchAgent | SystemExtensionKind::LaunchDaemon
    )
}

fn merged(
    startup: &[StartupItem],
    extensions: &[&SystemExtensionItem],
    apps: &[InstalledAppRecord],
) -> Vec<Entry> {
    let mut entries: Vec<_> = startup
        .iter()
        .map(|item| Entry::startup(item, apps))
        .chain(
            extensions
                .iter()
                .filter(|item| is_listed(item))
                .map(|item| Entry::extension(item, apps)),
        )
        .collect();
    entries.sort_by_cached_key(|entry| entry.title.to_lowercase());
    entries
}

fn startup_kind(kind: StartupKind) -> &'static str {
    match kind {
        StartupKind::MacLaunchAgent => "debloat.startup.kind.mac_launch_agent",
        StartupKind::MacLaunchDaemon => "debloat.startup.kind.mac_launch_daemon",
        StartupKind::MacLoginItem => "debloat.startup.kind.mac_login_item",
        StartupKind::WindowsRunKey => "debloat.startup.kind.windows_run_key",
        StartupKind::WindowsStartupFolder => "debloat.startup.kind.windows_startup_folder",
        StartupKind::WindowsScheduledTask => "debloat.startup.kind.windows_scheduled_task",
        StartupKind::WindowsPackagedApp => "debloat.startup.kind.windows_packaged_app",
        StartupKind::LinuxAutostart => "debloat.startup.kind.linux_autostart",
        StartupKind::LinuxUserSystemd => "debloat.startup.kind.linux_user_systemd",
    }
}

fn extension_kind(kind: SystemExtensionKind) -> &'static str {
    match kind {
        SystemExtensionKind::LoginItem => "apps.extensionKindLoginItem",
        SystemExtensionKind::LaunchAgent => "apps.extensionKindLaunchAgent",
        SystemExtensionKind::LaunchDaemon => "apps.extensionKindLaunchDaemon",
        SystemExtensionKind::SafariExtension => "apps.extensionKindSafari",
        SystemExtensionKind::QuickLookExtension => "apps.extensionKindQuickLook",
        SystemExtensionKind::FinderExtension => "apps.extensionKindFinder",
        SystemExtensionKind::SpotlightExtension => "apps.extensionKindSpotlight",
        SystemExtensionKind::AudioPlugin => "apps.extensionKindAudio",
        SystemExtensionKind::PreferencePane => "apps.extensionKindPrefPane",
        SystemExtensionKind::AppExtension => "apps.extensionKindApp",
    }
}

pub struct StartupView {
    page: WeakEntity<DebloatPage>,
    search: Entity<InputState>,
    filter: Filter,
    entries: Rc<Vec<Entry>>,
    pending: BTreeMap<String, bool>,
    planning: bool,
    /// The extension being switched.
    toggling: Option<SharedString>,
    refreshing: bool,
    asking_login: bool,
    review: WeakEntity<DeleteReview>,
    removing: bool,
    feedback: Entity<Feedback>,
    _subscriptions: [Subscription; 3],
}

impl StartupView {
    pub fn new(page: WeakEntity<DebloatPage>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = t(cx, "debloat.startup.searchPlaceholder");
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let feedback = cx.new(|_| Feedback::default());
        let shared = store(cx);
        shared.update(cx, |store, cx| {
            store.load_startup(cx);
            if store.shared.apps.data.is_none() && !store.shared.apps.is_loading() {
                store.load_apps(cx);
            }
        });
        let mut this = Self {
            page,
            filter: Filter::All,
            entries: Rc::default(),
            pending: BTreeMap::new(),
            planning: false,
            toggling: None,
            refreshing: false,
            asking_login: false,
            review: WeakEntity::new_invalid(),
            removing: false,
            _subscriptions: [
                cx.observe(&shared, |this: &mut Self, _, cx| this.read_again(cx)),
                cx.observe(&feedback, |_, _, cx| cx.notify()),
                cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                }),
            ],
            search,
            feedback,
        };
        this.read_again(cx);
        this
    }

    fn read_again(&mut self, cx: &mut Context<Self>) {
        let shared = store(cx).read(cx).shared.clone();
        let list =
            |loaded: &Loaded<Vec<SystemExtensionItem>>| loaded.data.clone().unwrap_or_default();
        let (extensions, login) = (list(&shared.extensions), list(&shared.login_items));
        let extensions: Vec<_> = extensions.iter().chain(login.iter()).collect();
        let startup = shared.startup.data.clone().unwrap_or_default();
        let apps = shared.apps.data.clone().unwrap_or_default();
        self.entries = Rc::new(merged(&startup, &extensions, &apps));
        let loading = shared.startup.is_loading() || shared.extensions.is_loading();
        if self.refreshing && !loading {
            self.refreshing = false;
            if shared.startup.error.is_none() && shared.extensions.error.is_none() {
                let done = t(cx, "debloat.startupRefreshed");
                self.tell(REFRESH, Message::new(FeedbackTone::Success).text(done), cx);
            }
        }
        if self.asking_login && !shared.login_items.is_loading() {
            self.asking_login = false;
            if shared.login_items.error.is_some() {
                let message = failed(
                    t(cx, "debloat.startup.loginItemsErrorTitle"),
                    t(cx, "debloat.startup.loginItemsErrorBody"),
                );
                self.tell(LOGIN_ITEMS, message, cx);
            } else if login.is_empty() {
                let none = t(cx, "debloat.startup.loginItemsNone");
                self.tell(
                    LOGIN_ITEMS,
                    Message::new(FeedbackTone::Success).text(none),
                    cx,
                );
            }
        }
        cx.notify();
    }

    fn tell(&self, slot: impl Into<SharedString>, message: Message, cx: &mut Context<Self>) {
        let slot = Some(slot.into());
        self.feedback
            .update(cx, |feedback, cx| feedback.notify(slot, message, cx));
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.refreshing = true;
        store(cx).update(cx, |store, cx| {
            store.load_startup(cx);
            if store.shared.login_items.data.is_some() {
                store.load_login_items(cx);
            }
        });
        cx.notify();
    }

    fn show_login_items(&mut self, cx: &mut Context<Self>) {
        self.asking_login = true;
        self.feedback.update(cx, |feedback, cx| {
            feedback.dismiss(&Some(LOGIN_ITEMS.into()), cx);
        });
        store(cx).update(cx, |store, cx| store.load_login_items(cx));
        cx.notify();
    }

    fn orphans(&self) -> impl Iterator<Item = &StartupItem> {
        self.entries.iter().filter_map(|entry| match &entry.source {
            Source::Startup(item) if item.orphaned && item.scope == StartupScope::User => {
                Some(item)
            }
            _ => None,
        })
    }

    fn reveal(&mut self, row: SharedString, path: String, cx: &mut Context<Self>) {
        call(
            cx,
            move |_| reveal_path(&PathBuf::from(path)).map_err(|error| error.to_string()),
            move |this, result, cx| {
                if let Err(error) = result {
                    this.tell(row, failed(t(cx, "errors.pathMissing"), error), cx);
                }
            },
        );
    }

    fn switch_extension(&mut self, item: &SystemExtensionItem, cx: &mut Context<Self>) {
        if self.toggling.is_some() {
            return;
        }
        let row = SharedString::from(format!("ext:{}", item.id));
        self.toggling = Some(row.clone());
        cx.notify();
        let (id, enabled) = (item.id.clone(), !item.enabled);
        call(
            cx,
            move |_| apps_extension_toggle(id, enabled),
            move |this, result, cx| {
                this.toggling = None;
                match result {
                    Ok(()) => store(cx).update(cx, |store, cx| store.load_startup(cx)),
                    Err(error) => {
                        this.tell(row, failed(t(cx, "errors.generic"), error.message), cx);
                    }
                }
                cx.notify();
            },
        );
    }

    fn ask_remove(
        &mut self,
        item: &SystemExtensionItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = item.path.clone().filter(|_| !self.removing) else {
            return;
        };
        let title = t_with(cx, "apps.extensionRemove", &[("name", &item.name)]);
        let row = ReviewItem {
            key: item.id.clone().into(),
            path: path.clone(),
            display: Some(item.name.clone().into()),
            safety: Some("review".into()),
            tag: None,
            note: None,
            size: SharedString::default(),
        };
        let this = cx.weak_entity();
        let review = cx.new(|cx| {
            let mode = settings(cx).delete_mode;
            let mut review = DeleteReview::new(mode, move |mode, window, cx| {
                let path = path.clone();
                let _ = this.update(cx, |this, cx| this.remove(path, mode, window, cx));
            });
            review.title = Some(title);
            review.items = Rc::new([row]);
            review.execute_label = Some(Rc::new(|mode, _, cx| {
                t(
                    cx,
                    match mode {
                        DeleteMode::Permanent => "cleanup.deletePermanently",
                        DeleteMode::Trash => "cleanup.moveToTrash",
                    },
                )
            }));
            review
        });
        self.review = review.downgrade();
        open_modal(review, window, cx);
    }

    fn remove(&mut self, path: String, mode: DeleteMode, window: &Window, cx: &mut Context<Self>) {
        if self.removing {
            return;
        }
        self.removing = true;
        review_runs(&self.review, cx);
        let window = window.window_handle();
        // Held so the run is reported even when nothing else keeps it.
        let held = cx.entity();
        remove(
            cx,
            move |app| apps_extension_remove(app, path, mode, true),
            move |this, result, cx| {
                let _ = &held;
                this.removing = false;
                let result = match result {
                    Ok(result) => result,
                    Err(error) => return review_fails(&this.review, error.message, cx),
                };
                store(cx).update(cx, |store, cx| store.load_startup(cx));
                let mut summary = CleanupSummary::new(
                    mode,
                    result.removed as u64,
                    result.failed as u64,
                    result.bytes,
                );
                summary.hide_zero_bytes = true;
                summary.errors = failures(result.errors);
                review_ends(window, summary, cx);
            },
        );
    }

    fn open_review(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.pending.is_empty() || self.planning {
            return;
        }
        self.planning = true;
        cx.notify();
        let change = |(id, enabled): (&String, &bool)| StartupChangeRequest {
            id: id.clone(),
            enabled: *enabled,
        };
        let changes: Vec<_> = self.pending.iter().map(change).collect();
        let window = window.window_handle();
        call(
            cx,
            move |app| startup_plan(app, changes),
            move |this, result, cx| {
                this.planning = false;
                cx.notify();
                match result {
                    Ok(plan) if plan.items.is_empty() => this.pending.clear(),
                    Ok(plan) => {
                        let view = cx.weak_entity();
                        cx.defer(move |cx| {
                            let _ = window.update(cx, |_, window, cx| {
                                let dialog = cx.new(|_| StartupReview {
                                    plan,
                                    view,
                                    busy: false,
                                    error: None,
                                });
                                open_modal(dialog, window, cx);
                            });
                        });
                    }
                    Err(error) => {
                        let title = t(cx, "debloat.startup.planError");
                        this.tell(PLAN, failed(title, error.message), cx);
                    }
                }
            },
        );
    }

    fn applied(&mut self, record: &HistoryRecord, cx: &mut Context<Self>) {
        self.pending.clear();
        store(cx).update(cx, |store, cx| {
            store.load_startup(cx);
            store.load_debloat(cx);
        });
        let changed = super::counted(record, ItemStatus::Changed);
        let failures = super::counted(record, ItemStatus::Failed);
        let text = if failures > 0 {
            t_with(
                cx,
                "debloat.startup.appliedPartial",
                &[("changed", &count(changed)), ("failed", &count(failures))],
            )
        } else {
            t_count(
                cx,
                "debloat.startup.appliedCount",
                changed,
                &[("formatted", &count(changed))],
            )
        };
        let message = Message::new(outcome_tone(changed, failures))
            .title(t(cx, "debloat.startup.appliedTitle"))
            .text(text);
        self.tell(APPLY, message, cx);
        cx.notify();
    }

    fn ask_orphans(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = cx.new(|_| OrphanReview {
            items: self.orphans().cloned().collect(),
            busy: false,
            error: None,
        });
        open_modal(dialog, window, cx);
    }

    fn head(
        &self,
        has_plugins: bool,
        filter: Filter,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let shared = store(cx).read(cx).shared.clone();
        let this = cx.weak_entity();
        let mut filters = vec![
            Segment::new(Filter::All, t(cx, "debloat.filterAll")),
            Segment::new(Filter::Enabled, t(cx, "debloat.filterEnabled")),
        ];
        if has_plugins {
            let label = t(cx, "debloat.startup.filterExtensions");
            filters.push(Segment::new(Filter::Extensions, label));
        }
        filters.push(Segment::new(
            Filter::Orphaned,
            t(cx, "debloat.startup.filterOrphaned"),
        ));
        filters.push(Segment::new(
            Filter::Admin,
            t(cx, "debloat.startup.filterAdmin"),
        ));
        let orphans = self.orphans().count() as u64;
        let runs = shared
            .debloat
            .data
            .as_ref()
            .map_or(0, |it| it.history.len());
        toolbar(true, cx)
            .child(div().flex_1().min_w(px(180.)).child(SearchField::new(
                &self.search,
                t(cx, "debloat.startup.searchPlaceholder"),
            )))
            .child(
                SegmentedControl::new(
                    "startup-filter",
                    t(cx, "debloat.startup.filterLabel"),
                    filter,
                    filters,
                    move |filter, _, cx| {
                        let _ = this.update(cx, |this, cx| {
                            this.filter = filter;
                            cx.notify();
                        });
                    },
                )
                .in_toolbar(),
            )
            .child(
                div()
                    .flex_none()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(8.))
                    .ms(gpui::auto(), cx)
                    .when(MACOS && shared.login_items.data.is_none(), |this| {
                        this.child(
                            div()
                                .id("login-items-hint")
                                .child(
                                    Button::new(
                                        "show-login-items",
                                        t(cx, "debloat.startup.showLoginItems"),
                                    )
                                    .small()
                                    .loading(shared.login_items.is_loading())
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.show_login_items(cx)),
                                    ),
                                )
                                .hinted(
                                    Hint::sentence(t(cx, "debloat.startup.showLoginItemsHint")),
                                    None,
                                ),
                        )
                    })
                    .when(orphans > 0, |this| {
                        let label = t_count(
                            cx,
                            "debloat.startup.cleanOrphans",
                            orphans,
                            &[("formatted", &count(orphans))],
                        );
                        this.child(Button::new("clean-orphans", label).small().on_click(
                            cx.listener(|this, _, window, cx| {
                                this.ask_orphans(window, cx);
                            }),
                        ))
                    })
                    .child(
                        history_button(runs, cx).on_click(cx.listener(|this, _, window, cx| {
                            let _ = this
                                .page
                                .update(cx, |page, cx| page.open_history(window, cx));
                        })),
                    )
                    .child(refresh_button(
                        t(cx, "debloat.refresh"),
                        shared.startup.is_loading() || shared.extensions.is_loading(),
                        false,
                        cx,
                        cx.listener(|this, _, _, cx| this.refresh(cx)),
                    )),
            )
    }

    fn row(&self, entry: &Entry, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = tokens(cx).clone();
        let mut tags: Vec<AnyElement> = Vec::new();
        let mut plain = |label, tone| tags.push(tag(t(cx, label), tone, cx).into_any_element());
        let system = "debloat.startup.scopeSystem";
        let (path, removable) = match &entry.source {
            Source::Startup(item) => {
                if self.pending.contains_key(&item.id) {
                    plain("debloat.pending", TagTone::Neutral);
                }
                plain(startup_kind(item.kind), TagTone::Quiet);
                if item.keep_alive {
                    plain("debloat.startup.keepAlive", TagTone::Neutral);
                }
                let hinted = |id: &'static str, label, hint, tone| {
                    div()
                        .id(id)
                        .child(tag(t(cx, label), tone, cx))
                        .hinted(Hint::sentence(t(cx, hint)), None)
                        .into_any_element()
                };
                if item.requires_admin {
                    let hint = "debloat.startup.adminHint";
                    tags.push(hinted("admin", system, hint, TagTone::Neutral));
                }
                if item.orphaned {
                    let hint = "debloat.startup.orphanedHint";
                    let label = "debloat.startup.orphaned";
                    tags.push(hinted("orphaned", label, hint, TagTone::Warning));
                }
                (Some(item.definition_path.clone()), None)
            }
            Source::Extension(item) => {
                plain(extension_kind(item.kind), TagTone::Quiet);
                if item.toggleable {
                    plain("debloat.startup.appliesImmediately", TagTone::Quiet);
                }
                if item.scope == "system" {
                    plain(system, TagTone::Neutral);
                }
                let removable = item.removable && item.path.is_some();
                (item.path.clone(), removable.then(|| item.clone()))
            }
        };
        let row = entry.id.clone();
        let actions = hover_actions(
            SharedString::from(format!("{row}-actions")),
            "startup-row",
            false,
            window,
            cx,
        )
        .children(path.map(|path| {
            let row = row.clone();
            IconButton::new("reveal", "folder-open-bold", reveal_label(cx))
                .small()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.reveal(row.clone(), path.clone(), cx);
                }))
        }))
        .children(removable.map(|item| {
            let label = t_with(cx, "apps.extensionRemove", &[("name", &item.name)]);
            IconButton::new("remove", "trash-bold", label)
                .small()
                .danger()
                .disabled(self.removing)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.ask_remove(&item, window, cx);
                }))
        }));
        let this = cx.weak_entity();
        let selector = SharedString::from(format!("startup-{row}"));
        let named = [("name", entry.title.as_str())];
        let switch = match entry.source.clone() {
            Source::Startup(item) => {
                let on = self.pending.get(&item.id).copied().unwrap_or(item.enabled);
                let label = t_with(cx, "debloat.startup.toggleItem", &named);
                Switch::new(selector, label, on).on_change(move |on, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        if on == item.enabled {
                            this.pending.remove(&item.id);
                        } else {
                            this.pending.insert(item.id.clone(), on);
                        }
                        cx.notify();
                    });
                })
            }
            Source::Extension(item) => {
                let label = t_with(cx, "apps.extensionToggle", &named);
                Switch::new(selector, label, item.enabled)
                    .disabled(!item.toggleable || self.toggling.is_some())
                    .on_change(move |_, _, cx| {
                        let _ = this.update(cx, |this, cx| this.switch_extension(&item, cx));
                    })
            }
        };
        let owner = entry.owner.clone().unwrap_or_default();
        div()
            .id(row.clone())
            .role(Role::ListItem)
            .child(
                div()
                    .id("startup-row")
                    .group("startup-row")
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(12.))
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(RADIUS_SM)
                    .hover(|style| style.bg(colors.row_hover))
                    .child(AppIcon::new(owner, AppIconSize::Medium).fallback("puzzle-piece-bold"))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .flex_row_dir(cx)
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .text_size(FS_META)
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(entry.title.clone()),
                                    )
                                    .children(tags),
                            )
                            .when(!entry.detail.is_empty(), |this| {
                                this.child(
                                    div()
                                        .truncate()
                                        .text_size(FS_MICRO)
                                        .text_color(colors.muted)
                                        .child(ltr(&entry.detail)),
                                )
                            }),
                    )
                    .child(actions)
                    .when(self.toggling.as_ref() == Some(&row), |this| {
                        this.child(spinner(px(12.), colors.muted))
                    })
                    .child(switch),
            )
            .children(
                row_feedback(&self.feedback, row, cx).map(|note| div().px(px(12.)).child(note)),
            )
            .into_any_element()
    }

    fn footer(&self, ready: bool, cx: &mut Context<Self>) -> Option<SelectionBar> {
        if self.pending.is_empty() {
            let total = self.entries.len() as u64;
            return (ready && total > 0).then(|| SelectionBar::new().label(item_count(total, cx)));
        }
        let picked: Vec<_> = self
            .entries
            .iter()
            .filter(|entry| self.pending.contains_key(entry.id.as_ref()))
            .collect();
        let names: Vec<_> = picked.iter().map(|it| it.title.clone().into()).collect();
        let icons = picked.iter().map(|entry| {
            let owner = entry.owner.clone().unwrap_or_default();
            AppIcon::new(owner, AppIconSize::Tiny)
                .fallback("puzzle-piece-bold")
                .into_any_element()
        });
        let bar = SelectionBar::new();
        let bar = match selection_summary(&names, icons.collect(), cx) {
            Some(summary) => bar.hint(summary),
            None => bar,
        };
        Some(
            bar.child(
                Button::new("clear-startup", t(cx, "common.clear"))
                    .small()
                    .variant(ButtonVariant::Ghost)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.pending.clear();
                        cx.notify();
                    })),
            )
            .child(
                Button::new("review-startup", t(cx, "debloat.review"))
                    .small()
                    .variant(ButtonVariant::Primary)
                    .loading(self.planning)
                    .on_click(cx.listener(|this, _, window, cx| this.open_review(window, cx))),
            ),
        )
    }
}

impl Render for StartupView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shared = store(cx).read(cx).shared.clone();
        let waiting = shared.startup.is_waiting() && (!MACOS || shared.extensions.is_waiting());
        let entries = self.entries.clone();
        let has_plugins = entries
            .iter()
            .any(|it| matches!(&it.source, Source::Extension(item) if is_plugin(item)));
        let filter = if self.filter == Filter::Extensions && !has_plugins {
            Filter::All
        } else {
            self.filter
        };
        let query = query(&self.search, cx);
        let error = shared
            .startup
            .error
            .clone()
            .filter(|_| shared.startup.data.is_none());
        let ready = !waiting && error.is_none();
        let body = if let Some(error) = error {
            EmptyState::new(t(cx, "debloat.startup.errorTitle"))
                .illustration(Illustration::Error)
                .body(error.message)
                .action(
                    Button::new("retry", t(cx, "common.retry"))
                        .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                )
                .into_any_element()
        } else if waiting {
            LoadingState::new(t(cx, "apps.measuring"), LoadingShape::TallRows, 6).into_any_element()
        } else {
            let mut shown = Vec::new();
            for entry in entries.iter() {
                if entry.passes(filter) && (query.is_empty() || entry.text.contains(&query)) {
                    shown.push(self.row(entry, window, cx));
                }
            }
            if shown.is_empty() {
                EmptyState::new(t(cx, "debloat.startup.emptyTitle"))
                    .illustration(Illustration::SearchEmpty)
                    .body(t(cx, "debloat.startup.emptyBody"))
                    .large()
                    .into_any_element()
            } else {
                div()
                    .id("startup-list")
                    .role(Role::List)
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .px(px(4.))
                    .pb(px(8.))
                    .children(shown)
                    .into_any_element()
            }
        };
        let head = if waiting {
            toolbar_skeleton(&[220., 28., 28.], cx).into_any_element()
        } else {
            self.head(has_plugins, filter, cx).into_any_element()
        };
        let notes = [APPLY, PLAN, REFRESH, LOGIN_ITEMS];
        let notes = notes.map(|slot| card_feedback(&self.feedback, slot, cx));
        list_card("startup-panel", t(cx, "debloat.startup.tabStartup"), cx)
            .child(head)
            .children(notes.into_iter().flatten())
            .child(
                div()
                    .id("startup-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(body),
            )
            .children(self.footer(ready, cx))
    }
}

fn cancel(busy: bool, cx: &App) -> Button {
    Button::new("cancel", t(cx, "common.cancel"))
        .variant(ButtonVariant::Ghost)
        .disabled(busy)
        .on_click(|_, window, cx| window.close_dialog(cx))
}

/// The startup entries about to be switched.
struct StartupReview {
    plan: StartupPlan,
    view: WeakEntity<StartupView>,
    busy: bool,
    error: Option<SharedString>,
}

impl StartupReview {
    fn apply(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();
        let (token, view) = (self.plan.token.clone(), self.view.clone());
        let window = window.window_handle();
        remove(
            cx,
            move |app| startup_apply(app, token),
            move |this, result, cx| {
                this.busy = false;
                cx.notify();
                match result {
                    Ok(record) => cx.defer(move |cx| {
                        let _ = window.update(cx, |_, window, cx| {
                            window.close_dialog(cx);
                            if !window.is_window_active() {
                                window.request_attention();
                            }
                        });
                        let _ = view.update(cx, |view, cx| view.applied(&record, cx));
                    }),
                    Err(error) => this.error = Some(error.message.into()),
                }
            },
        );
    }
}

impl Modal for StartupReview {
    fn frame(&self, _: &Window, cx: &App) -> DialogFrame {
        let mut frame = DialogFrame::new(t(cx, "debloat.startup.reviewTitle"));
        frame.description = Some(t(cx, "debloat.startup.reviewBody"));
        frame.busy = self.busy;
        frame
    }
}

impl Render for StartupReview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.plan.items.iter().map(|step| ReviewItem {
            key: step.id.clone().into(),
            path: step.definition_path.clone(),
            display: Some(step.app_name.clone().unwrap_or(step.label.clone()).into()),
            safety: Some(if step.requires_admin { "risky" } else { "safe" }.into()),
            tag: None,
            note: None,
            size: t(
                cx,
                if step.desired_enabled {
                    "debloat.state.enabled"
                } else {
                    "debloat.state.disabled"
                },
            ),
        });
        let rows: Rc<[_]> = rows.collect();
        let admin = self.plan.requires_admin.then(|| {
            Notice::new(NoticeVariant::Inline, NoticeTone::Warning)
                .icon("lock-key-bold")
                .body(Some(t(cx, "debloat.startup.adminPromptNotice")))
        });
        dialog_content()
            .child(
                dialog_body()
                    .gap(px(12.))
                    .children(admin)
                    .child(review_list(rows, None, false))
                    .children(self.error.clone().map(|error| form_error(error, cx))),
            )
            .child(
                dialog_actions(cx).child(cancel(self.busy, cx)).child(
                    Button::new("apply-startup", t(cx, "debloat.applyChanges"))
                        .variant(ButtonVariant::Primary)
                        .loading(self.busy)
                        .on_click(cx.listener(|this, _, window, cx| this.apply(window, cx))),
                ),
            )
    }
}

/// The entries whose program is gone, before they are cleared.
struct OrphanReview {
    items: Vec<StartupItem>,
    busy: bool,
    error: Option<SharedString>,
}

impl OrphanReview {
    fn in_registry(&self) -> bool {
        self.items
            .iter()
            .any(|it| it.kind == StartupKind::WindowsRunKey)
    }

    fn clean(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();
        let ids = self.items.iter().map(|item| item.id.clone()).collect();
        let window = window.window_handle();
        remove(
            cx,
            move |app| startup_trash_orphans(app, ids),
            move |this, result, cx| {
                this.busy = false;
                cx.notify();
                let done = match result {
                    Ok(done) => done,
                    Err(error) => {
                        this.error = Some(error.message.into());
                        return;
                    }
                };
                store(cx).update(cx, |store, cx| store.load_startup(cx));
                let (removed, lost) = (done.result.removed, done.result.failed);
                let mut summary = CleanupSummary::new(
                    DeleteMode::Trash,
                    removed as u64,
                    lost as u64,
                    done.result.bytes,
                );
                summary.title = Some(t(
                    cx,
                    match (lost, removed) {
                        (0, _) => "debloat.startup.orphansCleanedTitle",
                        (_, 0) => "debloat.startup.orphansError",
                        _ => "debloat.startup.orphansPartialTitle",
                    },
                ));
                if done.trashed != removed || removed == 0 {
                    let removed = removed as u64;
                    summary.description = Some(t_count(
                        cx,
                        "debloat.startup.orphansRemoved",
                        removed,
                        &[("formatted", &count(removed))],
                    ));
                }
                summary.errors = failures(done.result.errors);
                summary.hide_zero_bytes = true;
                summary.show_trash = Some(done.trashed > 0);
                let backup = done.backup_path;
                cx.defer(move |cx| {
                    let _ = window.update(cx, |_, window, cx| {
                        window.close_dialog(cx);
                        let result = show_result(summary, None, window, cx);
                        let Some(backup) = backup else {
                            return;
                        };
                        result.update(cx, |result, cx| {
                            let feedback = result.feedback.clone();
                            result.details = Some(Rc::new(|cx| {
                                div()
                                    .mt(px(12.))
                                    .text_size(FS_META)
                                    .text_color(tokens(cx).muted)
                                    .child(t(cx, "debloat.startup.orphansBackupNote"))
                                    .into_any_element()
                            }));
                            result.actions = Some(Rc::new(move |cx| {
                                let (feedback, path) = (feedback.clone(), backup.clone());
                                let label = t(cx, "debloat.startup.orphansShowBackup");
                                Button::new("show-backup", label)
                                    .on_click(move |_, _, cx| show_backup(&feedback, &path, cx))
                                    .into_any_element()
                            }));
                            cx.notify();
                        });
                    });
                });
            },
        );
    }
}

fn show_backup(feedback: &Entity<Feedback>, path: &str, cx: &mut App) {
    let path = PathBuf::from(path);
    feedback.update(cx, |_, cx| {
        call(
            cx,
            move |_| reveal_path(&path).map_err(|error| error.to_string()),
            |feedback, result, cx| {
                if let Err(error) = result {
                    let message = failed(t(cx, "errors.pathMissing"), error);
                    feedback.notify(None, message, cx);
                }
            },
        );
    });
}

impl Modal for OrphanReview {
    fn frame(&self, _: &Window, cx: &App) -> DialogFrame {
        let (title, body) = if self.in_registry() {
            (
                "debloat.startup.removeOrphansTitle",
                "debloat.startup.removeOrphansBody",
            )
        } else {
            (
                "debloat.startup.cleanOrphansTitle",
                "debloat.startup.cleanOrphansBody",
            )
        };
        let mut frame = DialogFrame::new(t(cx, title));
        frame.description = Some(t(cx, body));
        frame.busy = self.busy;
        frame
    }
}

impl Render for OrphanReview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let label = t(cx, "debloat.startup.orphaned");
        let rows = self.items.iter().map(|item| ReviewItem {
            key: item.id.clone().into(),
            path: item.definition_path.clone(),
            display: Some(item.app_name.clone().unwrap_or(item.label.clone()).into()),
            safety: Some("safe".into()),
            tag: None,
            note: None,
            size: label.clone(),
        });
        let rows: Rc<[_]> = rows.collect();
        let action = if self.in_registry() {
            "debloat.startup.removeOrphansAction"
        } else {
            "cleanup.moveToTrash"
        };
        let summary = ReviewSummary {
            label: None,
            visual: review_icon(DeleteMode::Trash, cx),
            title: item_count(self.items.len() as u64, cx),
            subtitle: None,
            value: None,
            meta: Some(if self.in_registry() {
                t(cx, action)
            } else {
                mode_label(DeleteMode::Trash, cx)
            }),
        };
        dialog_content()
            .child(
                dialog_body()
                    .gap(px(12.))
                    .child(review_summary(summary, cx))
                    .child(review_list(rows, None, false))
                    .children(self.error.clone().map(|error| form_error(error, cx))),
            )
            .child(
                dialog_actions(cx).child(cancel(self.busy, cx)).child(
                    Button::new("clean-orphans-now", t(cx, action))
                        .variant(ButtonVariant::Primary)
                        .loading(self.busy)
                        .on_click(cx.listener(|this, _, window, cx| this.clean(window, cx))),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, name: &str, path: &str) -> InstalledAppRecord {
        let mut app = crate::features::apps::sample_app(id, 0, None);
        app.name = name.into();
        app.install_path = path.into();
        app
    }

    #[test]
    fn an_entry_belongs_to_the_app_that_runs_it() {
        let apps = [
            app("com.acme", "Acme", "/Applications/Acme.app"),
            app("com.acme.sync", "Acme Sync", "/Applications/Acme Sync.app"),
            app("org.tool", "Tool", "/Applications/Tool.app/"),
        ];
        let by_path = |path| owner(&[None, Some(path)], None, None, &apps);
        assert_eq!(
            by_path("/Applications/Tool.app/Contents/MacOS/Tool"),
            Some("org.tool")
        );
        assert_eq!(
            by_path("file:///Applications/Acme%20Sync.app"),
            Some("com.acme.sync")
        );
        assert_eq!(by_path("/opt/apple.applet/run"), None);
        let by_bundle = |bundle| owner(&[], Some(bundle), None, &apps);
        assert_eq!(by_bundle("COM.ACME.sync.helper"), Some("com.acme.sync"));
        assert_eq!(by_bundle("com.acme.agent"), Some("com.acme"));
        assert_eq!(by_bundle("com.acmeother"), None);
        assert_eq!(owner(&[], None, Some(" tool "), &apps), Some("org.tool"));
    }

    #[test]
    fn lists_are_merged_filtered_and_sorted() {
        let startup = |label: &str, enabled, orphaned| StartupItem {
            id: label.into(),
            label: label.into(),
            app_name: None,
            kind: StartupKind::MacLaunchAgent,
            scope: StartupScope::User,
            enabled,
            orphaned,
            requires_admin: false,
            definition_path: format!("/x/{label}.plist"),
            executable_path: None,
            run_at_load: true,
            keep_alive: false,
        };
        let extension = |name: &str, kind| SystemExtensionItem {
            id: name.into(),
            name: name.into(),
            kind,
            scope: "system".into(),
            enabled: false,
            toggleable: true,
            removable: false,
            path: None,
            detail: None,
            bundle_id: None,
        };
        let startup = [startup("zeta", true, false), startup("Beta", false, true)];
        let plugin = extension("alpha", SystemExtensionKind::QuickLookExtension);
        let agent = extension("hidden", SystemExtensionKind::LaunchAgent);
        let entries = merged(&startup, &[&plugin, &agent], &[]);
        let names = |filter| {
            let shown = entries.iter().filter(|entry| entry.passes(filter));
            shown.map(|entry| entry.title.as_str()).collect::<Vec<_>>()
        };
        assert_eq!(names(Filter::All), ["alpha", "Beta", "zeta"]);
        assert_eq!(names(Filter::Enabled), ["zeta"]);
        assert_eq!(names(Filter::Orphaned), ["Beta"]);
        assert_eq!(names(Filter::Extensions), ["alpha"]);
        assert_eq!(names(Filter::Admin), ["alpha"]);
    }
}
