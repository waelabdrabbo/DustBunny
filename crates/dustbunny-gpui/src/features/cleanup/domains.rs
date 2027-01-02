//! App & System Junk: browser, messaging, device-backup and system-wide
//! caches, grouped by what owns them.

use super::panel::item_count;
use super::removal::{failures, safety_name, show_result};
use crate::components::{
    Button, ButtonVariant, Callout, Checkbox, CleanupSummary, Collapse, DeleteReview,
    DisclosureChevron, EmptyState, Feedback, FeedbackPlace, FeedbackTone, Hint, Hinted as _,
    IconButton, Illustration, LoadingShape, LoadingState, Message, ReviewGroup, ReviewItem,
    Segment, SegmentedControl, SelectionBar, TagTone, control, hover_actions, icon,
    inline_feedback, open_modal, reveal_label, row_feedback, selection_mark, selection_summary,
    size_figure, spinner, tag, toolbar, toolbar_skeleton,
};
use crate::features::apps::{AppIcon, AppIconSize};
use crate::format::{bytes, count};
use crate::i18n::{t, t_count, t_with};
use crate::services::domains::{domain_cleaners_execute, domain_cleaners_scan};
use crate::services::open::reveal_path;
use crate::services::{ApiError, ApiResult, Event};
use crate::store::{Loaded, call, failed, load, remove, settings, store};
use crate::theme::{FS_BODY, FS_META, FS_MICRO, RADIUS_MD, RADIUS_SM, tokens};
use dustbunny_core::apps::{InstalledAppRecord, quit_app, refresh_app_status};
use dustbunny_core::cleanup::SafetyLevel;
use dustbunny_core::domain_cleaners::{
    DomainActionKind, DomainCleanResult, DomainCleanSelection, DomainCleanerItem,
    DomainCleanerScan, DomainKind,
};
use dustbunny_core::settings::DeleteMode;
use gpui::{
    AnyElement, App, AppContext as _, Context, Div, Entity, FontWeight, IntoElement,
    ParentElement as _, Render, Role, SharedString, Subscription, WeakEntity, Window, div,
    prelude::*, px,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::WindowExt as _;
use gpui_component::scroll::ScrollableElement as _;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

const SLOT: &str = "domain-cleaners";

fn kind_icon(kind: DomainKind) -> &'static str {
    match kind {
        DomainKind::Browser => "globe-bold",
        DomainKind::Messaging => "chat-circle-dots-bold",
        DomainKind::IosBackup => "device-mobile-bold",
        DomainKind::SystemWide => "shield-warning-bold",
    }
}

fn browser(item: &DomainCleanerItem) -> Option<&str> {
    if item.domain != DomainKind::Browser {
        return None;
    }
    item.metadata.as_ref()?.browser_name.as_deref()
}

fn plain(name: &str) -> String {
    let letters = name.chars().flat_map(char::to_lowercase);
    letters.filter(char::is_ascii_alphanumeric).collect()
}

/// The installed app behind a browser, matched by its shown name.
fn installed<'a>(apps: &'a [InstalledAppRecord], name: &str) -> Option<&'a InstalledAppRecord> {
    let wanted = plain(name);
    if wanted.is_empty() {
        return None;
    }
    let same = apps.iter().find(|app| plain(&app.name) == wanted);
    same.or_else(|| {
        apps.iter()
            .find(|app| plain(&app.name).starts_with(&wanted))
    })
}

/// Items by the app or place that owns them, in the order they came.
fn grouped<'a>(
    items: impl IntoIterator<Item = &'a DomainCleanerItem>,
) -> Vec<(&'a str, Vec<&'a DomainCleanerItem>)> {
    let mut groups: Vec<(&str, Vec<_>)> = Vec::new();
    for item in items {
        match groups.iter_mut().find(|(name, _)| *name == item.group) {
            Some((_, group)) => group.push(item),
            None => groups.push((&item.group, vec![item])),
        }
    }
    groups
}

fn is_free(item: &DomainCleanerItem) -> bool {
    item.blocked_by_running_app.is_none()
}

/// What a group's checkbox takes: the safe items, else all but the risky,
/// else everything. An item a running app holds is never taken.
fn group_targets<'a>(items: &[&'a DomainCleanerItem]) -> Vec<&'a DomainCleanerItem> {
    let free = || items.iter().copied().filter(|item| is_free(item));
    let safe: Vec<_> = free()
        .filter(|item| item.safety == SafetyLevel::Safe)
        .collect();
    if !safe.is_empty() {
        return safe;
    }
    let calm: Vec<_> = free()
        .filter(|item| item.safety != SafetyLevel::Risky)
        .collect();
    if calm.is_empty() {
        free().collect()
    } else {
        calm
    }
}

fn total(items: &[&DomainCleanerItem]) -> u64 {
    items.iter().map(|item| item.bytes).sum()
}

fn action_tag(item: &DomainCleanerItem, cx: &App) -> Option<(SharedString, TagTone)> {
    if item.action == DomainActionKind::SqliteVacuum {
        Some(("SQLite VACUUM".into(), TagTone::Quiet))
    } else if item.requires_elevation {
        Some((t(cx, "cleanup.adminRequired"), TagTone::Warning))
    } else {
        None
    }
}

pub struct DomainsView {
    filter: Option<DomainKind>,
    system_wide: bool,
    /// One list without the system-wide caches and one with them.
    scans: [Loaded<DomainCleanerScan>; 2],
    refreshing: bool,
    selected: HashSet<String>,
    expanded: HashSet<String>,
    quitting: Option<String>,
    review: WeakEntity<DeleteReview>,
    executing: bool,
    feedback: Entity<Feedback>,
    _subscriptions: [Subscription; 3],
}

impl DomainsView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let feedback = cx.new(|_| Feedback::default());
        let mut this = Self {
            filter: None,
            system_wide: false,
            scans: Default::default(),
            refreshing: false,
            selected: HashSet::new(),
            expanded: HashSet::new(),
            quitting: None,
            review: WeakEntity::new_invalid(),
            executing: false,
            _subscriptions: [
                cx.observe(&feedback, |_, _, cx| cx.notify()),
                cx.observe(&store(cx), |_, _, cx| cx.notify()),
                cx.subscribe(&store(cx), |this: &mut Self, _, event: &Event, cx| {
                    if let Event::DomainCleaners {
                        include_system_wide,
                        scan,
                    } = event
                    {
                        let slot = &mut this.scans[usize::from(*include_system_wide)];
                        slot.data = Some(Rc::new(scan.clone()));
                        slot.error = None;
                        cx.notify();
                    }
                }),
            ],
            feedback,
        };
        this.load(cx);
        this
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let system_wide = self.system_wide;
        load(
            self,
            move |this| &mut this.scans[usize::from(system_wide)],
            cx,
            move |app| domain_cleaners_scan(app, system_wide, None),
        );
    }

    /// The apps are only needed once the list is looked at.
    pub fn open(&mut self, cx: &mut Context<Self>) {
        store(cx).update(cx, |store, cx| store.load_apps(cx));
    }

    fn scan(&self) -> &Loaded<DomainCleanerScan> {
        &self.scans[usize::from(self.system_wide)]
    }

    fn items(&self) -> impl Iterator<Item = &DomainCleanerItem> {
        self.scan().data.iter().flat_map(|scan| &scan.items)
    }

    fn visible(&self) -> impl Iterator<Item = &DomainCleanerItem> {
        self.items()
            .filter(|item| self.filter.is_none_or(|filter| item.domain == filter))
    }

    fn chosen(&self) -> Vec<&DomainCleanerItem> {
        self.items()
            .filter(|item| self.selected.contains(&item.id) && is_free(item))
            .collect()
    }

    fn is_measuring(&self) -> bool {
        let data = self.scan().data.as_ref();
        data.is_some_and(|scan| scan.sizes_pending)
    }

    fn include_system_wide(&mut self, on: bool, cx: &mut Context<Self>) {
        self.system_wide = on;
        if on && self.filter.is_some() {
            self.filter = Some(DomainKind::SystemWide);
        }
        self.load(cx);
        cx.notify();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.refreshing = true;
        cx.notify();
        let system_wide = self.system_wide;
        call(
            cx,
            move |app| domain_cleaners_scan(app, system_wide, Some(true)),
            move |this, result, cx| {
                this.refreshing = false;
                let message = match result {
                    Ok(scan) => {
                        this.scans[usize::from(system_wide)].data = Some(Rc::new(scan));
                        Message::new(FeedbackTone::Success).text(t(cx, "cleanup.domainRefreshed"))
                    }
                    Err(error) => failed(t(cx, "errors.generic"), error.message),
                };
                this.tell(SLOT, message, cx);
                cx.notify();
            },
        );
    }

    fn tell(&self, slot: impl Into<SharedString>, message: Message, cx: &mut Context<Self>) {
        self.feedback.update(cx, |feedback, cx| {
            feedback.notify(Some(slot.into()), message, cx);
        });
    }

    fn toggle(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.selected.remove(id) {
            self.selected.insert(id.to_owned());
        }
        cx.notify();
    }

    fn toggle_group(&mut self, name: &str, cx: &mut Context<Self>) {
        let items: Vec<_> = self.visible().filter(|item| item.group == name).collect();
        let ids = |items: Vec<&DomainCleanerItem>| -> Vec<String> {
            items.into_iter().map(|item| item.id.clone()).collect()
        };
        let targets = ids(group_targets(&items));
        let free = ids(items.into_iter().filter(|item| is_free(item)).collect());
        if free.iter().any(|id| self.selected.contains(id)) {
            self.selected.retain(|id| !free.contains(id));
        } else {
            self.selected.extend(targets);
        }
        cx.notify();
    }

    fn toggle_open(&mut self, name: &str, cx: &mut Context<Self>) {
        if !self.expanded.remove(name) {
            self.expanded.insert(name.to_owned());
        }
        cx.notify();
    }

    fn select_safe(&mut self, cx: &mut Context<Self>) {
        let safe: Vec<_> = self
            .visible()
            .filter(|item| item.safety == SafetyLevel::Safe && is_free(item))
            .map(|item| item.id.clone())
            .collect();
        self.selected.extend(safe);
        cx.notify();
    }

    fn quit(&mut self, app: InstalledAppRecord, cx: &mut Context<Self>) {
        self.quitting = Some(app.id.clone());
        cx.notify();
        let (id, name) = (app.id.clone(), app.name.clone());
        call(
            cx,
            move |_| {
                let mut app = app;
                refresh_app_status(&mut app);
                if app.running {
                    quit_app(&app)?;
                    refresh_app_status(&mut app);
                }
                Ok::<_, ApiError>(app)
            },
            move |this, result, cx| {
                this.quitting = None;
                let row = SharedString::from(id);
                match result {
                    Ok(updated) if updated.running => {
                        let still = t_with(cx, "apps.quitStillRunning", &[("name", &name)]);
                        Callout::show(failed(t(cx, "apps.quit"), still), cx);
                    }
                    Ok(_) => {
                        this.feedback.update(cx, |feedback, cx| {
                            feedback.dismiss(&Some(row), cx);
                        });
                        this.load(cx);
                    }
                    Err(error) => {
                        Callout::show(failed(t(cx, "errors.generic"), error.message), cx);
                    }
                }
                cx.notify();
            },
        );
    }

    fn reveal(&mut self, path: String, cx: &mut Context<Self>) {
        call(
            cx,
            move |_| reveal_path(&PathBuf::from(path)).map_err(|error| error.to_string()),
            |this, result, cx| {
                if let Err(error) = result {
                    this.tell(SLOT, failed(t(cx, "errors.generic"), error), cx);
                }
            },
        );
    }

    fn open_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.executing || self.chosen().is_empty() {
            return;
        }
        let (execute, removed) = (cx.weak_entity(), cx.weak_entity());
        let review = cx.new(|cx| {
            let mut review =
                DeleteReview::new(settings(cx).delete_mode, move |mode, window, cx| {
                    let _ = execute.update(cx, |this, cx| this.execute(mode, window, cx));
                });
            review.on_remove = Some(Rc::new(move |id, window, cx| {
                let _ = removed.update(cx, |this, cx| {
                    this.selected.remove(id.as_ref());
                    this.show_review(cx);
                    if this.chosen().is_empty() {
                        window.close_dialog(cx);
                    }
                    cx.notify();
                });
            }));
            review
        });
        self.review = review.downgrade();
        self.show_review(cx);
        open_modal(review, window, cx);
    }

    fn show_review(&self, cx: &mut Context<Self>) {
        let chosen = self.chosen();
        let size = total(&chosen);
        let mut warnings = Vec::new();
        if chosen.iter().any(|item| item.requires_elevation) {
            warnings.push(t_with(
                cx,
                "cleanup.domainConfirmElevatedBody",
                &[
                    ("count", &count(chosen.len() as u64)),
                    ("size", &bytes(size)),
                ],
            ));
        }
        let groups = grouped(chosen)
            .into_iter()
            .map(|(name, items)| ReviewGroup {
                aside: None,
                key: name.to_owned().into(),
                title: name.to_owned().into(),
                subtitle: None,
                visual: None,
                size: bytes(total(&items)).into(),
                items: items
                    .into_iter()
                    .map(|item| ReviewItem {
                        key: item.id.clone().into(),
                        path: item.path.clone(),
                        display: Some(item.label.clone().into()),
                        safety: Some(safety_name(item.safety).into()),
                        tag: action_tag(item, cx).map(|(label, _)| label),
                        size: bytes(item.bytes).into(),
                        note: None,
                    })
                    .collect(),
            })
            .collect();
        let _ = self.review.update(cx, |review, cx| {
            review.groups = groups;
            review.total_bytes = size;
            review.warnings = warnings;
            cx.notify();
        });
    }

    fn execute(&mut self, mode: DeleteMode, window: &Window, cx: &mut Context<Self>) {
        let selections: Vec<_> = self
            .chosen()
            .into_iter()
            .map(|item| DomainCleanSelection {
                path_b64: item.path_b64.clone(),
                action: item.action,
                domain: item.domain,
                browser_name: item
                    .metadata
                    .as_ref()
                    .and_then(|it| it.browser_name.clone()),
            })
            .collect();
        if self.executing || selections.is_empty() {
            return;
        }
        self.executing = true;
        let review = self.review.clone();
        cx.defer(move |cx| {
            let _ = review.update(cx, |review, cx| {
                review.executing = true;
                review.error = None;
                cx.notify();
            });
        });
        let before = self.items().map(|item| item.bytes).sum();
        let window = window.window_handle();
        // Held so the run is reported even when nothing else keeps it.
        let held = cx.entity();
        remove(
            cx,
            move |app| {
                let permanent = mode == DeleteMode::Permanent;
                domain_cleaners_execute(app, selections, permanent, true)
            },
            move |this, result, cx| {
                let _ = &held;
                this.finished(mode, before, result, window, cx);
            },
        );
    }

    fn finished(
        &mut self,
        mode: DeleteMode,
        before: u64,
        result: ApiResult<DomainCleanResult>,
        window: gpui::AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        self.executing = false;
        cx.notify();
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                let _ = self.review.update(cx, |review, cx| {
                    review.executing = false;
                    review.error = Some(error.message.into());
                    cx.notify();
                });
                return;
            }
        };
        self.selected.clear();
        self.load(cx);
        let mut summary = CleanupSummary::new(
            mode,
            result.cleaned as u64,
            result.failed as u64,
            result.bytes_reclaimed,
        );
        summary.title = Some(t(cx, "cleanup.domainCleanDoneTitle"));
        summary.before_bytes = before;
        summary.errors = failures(result.errors);
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                window.close_dialog(cx);
                show_result(summary, None, window, cx);
            });
        });
    }

    fn head(&self, cx: &mut Context<Self>) -> Div {
        let muted = tokens(cx).muted;
        let (filter, include) = (cx.weak_entity(), cx.weak_entity());
        let kinds = [
            (None, "cleanup.filterAll"),
            (Some(DomainKind::Browser), "cleanup.domainBrowsers"),
            (Some(DomainKind::Messaging), "cleanup.domainMessaging"),
            (Some(DomainKind::IosBackup), "cleanup.domainIosBackups"),
            (Some(DomainKind::SystemWide), "cleanup.domainSystemWide"),
        ];
        let busy = self.scan().is_loading() || self.refreshing;
        let measuring = self.is_measuring();
        let label = t(cx, "cleanup.includeSystemWide");
        let refresh = if busy {
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(28.))
                .child(spinner(px(12.), muted))
                .into_any_element()
        } else {
            IconButton::new("refresh", "arrows-clockwise-bold", t(cx, "common.refresh"))
                .small()
                .disabled(measuring)
                .on_click(cx.listener(|this, _, _, cx| this.refresh(cx)))
                .into_any_element()
        };
        toolbar(true, cx)
            .justify_between()
            .child(
                SegmentedControl::new(
                    "domain-filter",
                    t(cx, "cleanup.domainFilterLabel"),
                    self.filter,
                    kinds.map(|(kind, key)| Segment::new(kind, t(cx, key))),
                    move |kind, _, cx| {
                        let _ = filter.update(cx, |this, cx| {
                            this.filter = kind;
                            cx.notify();
                        });
                    },
                )
                .in_toolbar(),
            )
            .child(
                div()
                    .flex_row_dir(cx)
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.))
                    .child(labelled_check(
                        "system-wide",
                        label,
                        self.system_wide,
                        move |on, cx| {
                            let _ = include.update(cx, |this, cx| this.include_system_wide(on, cx));
                        },
                        cx,
                    ))
                    .child(
                        Button::new("select-safe", t(cx, "cleanup.selectSafe"))
                            .variant(ButtonVariant::Ghost)
                            .small()
                            .disabled(self.visible().next().is_none())
                            .on_click(cx.listener(|this, _, _, cx| this.select_safe(cx))),
                    )
                    .when(measuring, |this| {
                        this.child(
                            div()
                                .id("measuring")
                                .role(Role::Status)
                                .flex_row_dir(cx)
                                .items_center()
                                .gap(px(6.))
                                .text_size(FS_META)
                                .text_color(muted)
                                .child(spinner(px(12.), muted))
                                .child(t(cx, "cleanup.domainMeasuring")),
                        )
                    })
                    .child(refresh),
            )
    }

    fn nothing(&self, cx: &mut Context<Self>) -> EmptyState {
        if self.filter == Some(DomainKind::SystemWide) && !self.system_wide {
            return EmptyState::new(t(cx, "cleanup.domainSystemWideDisabledTitle"))
                .illustration(Illustration::Rules)
                .body(t(cx, "cleanup.domainSystemWideDisabledBody"))
                .action(
                    Button::new("include", t(cx, "cleanup.includeSystemWide"))
                        .variant(ButtonVariant::Primary)
                        .on_click(cx.listener(|this, _, _, cx| this.include_system_wide(true, cx))),
                );
        }
        if self.filter.is_some() && self.items().next().is_some() {
            return EmptyState::new(t(cx, "cleanup.domainFilterEmptyTitle"))
                .illustration(Illustration::SearchEmpty)
                .action(
                    Button::new("show-all", t(cx, "cleanup.domainFilterShowAll")).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.filter = None;
                            cx.notify();
                        }),
                    ),
                );
        }
        EmptyState::new(t(cx, "cleanup.domainEmptyTitle"))
            .illustration(Illustration::Clean)
            .body(t(cx, "cleanup.domainEmptyBody"))
    }

    fn group(
        &self,
        name: &str,
        items: &[&DomainCleanerItem],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = tokens(cx).clone();
        let Some(first) = items.first() else {
            return div().into_any_element();
        };
        let size = total(items);
        let unknown = size == 0 && items.iter().any(|item| item.sizes_pending);
        let safe: u64 = items
            .iter()
            .filter(|item| item.safety == SafetyLevel::Safe)
            .map(|item| item.bytes)
            .sum();
        let picked = |item: &&DomainCleanerItem| self.selected.contains(&item.id);
        let free = items.iter().filter(|item| is_free(item)).count();
        let checked = items
            .iter()
            .filter(|item| is_free(item) && picked(item))
            .count();
        let full = group_targets(items).iter().all(picked);
        let open = self.expanded.contains(name);
        let browser = browser(first);
        let running = items.iter().any(|item| !is_free(item));
        let apps = store(cx).read(cx).shared.apps.data.clone();
        let apps = apps.as_ref().map_or(&[][..], |apps| apps);
        let app = browser.and_then(|name| installed(apps, name));
        let quitting = app.is_some_and(|app| self.quitting.as_ref() == Some(&app.id));
        let label = SharedString::from(name.to_owned());
        let owned = Rc::<str>::from(name);
        let (check, toggle) = (cx.weak_entity(), owned.clone());
        let formatted = |total: usize| count(total as u64);
        let copy = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex_row_dir(cx)
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .truncate()
                            .text_size(FS_BODY)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.text)
                            .child(label.clone()),
                    )
                    .children(browser.filter(|_| running).map(|name| {
                        let hint = t_with(cx, "cleanup.browserRunningHint", &[("app", name)]);
                        div()
                            .id("running")
                            .child(tag(t(cx, "cleanup.browserRunning"), TagTone::Warning, cx))
                            .hinted(Hint::sentence(hint), None)
                    }))
                    .when(checked > 0, |this| {
                        this.child(
                            div()
                                .flex_none()
                                .text_size(FS_MICRO)
                                .font_weight(FontWeight::MEDIUM)
                                .child(t_count(
                                    cx,
                                    "runtimes.groupSelected",
                                    checked as u64,
                                    &[("formatted", &formatted(checked))],
                                )),
                        )
                    }),
            )
            .child({
                let listed = t_count(
                    cx,
                    "runtimes.groupItems",
                    items.len() as u64,
                    &[("formatted", &formatted(items.len()))],
                );
                let safe = (safe > 0)
                    .then(|| t_with(cx, "cleanup.domainGroupSafe", &[("size", &bytes(safe))]));
                let safe = safe.map_or(String::new(), |safe| format!(" · {safe}"));
                div()
                    .truncate()
                    .text_size(FS_MICRO)
                    .text_color(colors.muted)
                    .child(format!("{listed}{safe}"))
            });
        let quit = app.filter(|_| running).map(|app| {
            let label = t_with(
                cx,
                "cleanup.browserQuit",
                &[("app", browser.unwrap_or(name))],
            );
            let app = app.clone();
            let action = if quitting {
                spinner(px(12.), colors.muted)
            } else {
                IconButton::new("quit", "power-bold", label)
                    .small()
                    .disabled(self.quitting.is_some())
                    .on_click(cx.listener(move |this, _, _, cx| this.quit(app.clone(), cx)))
                    .into_any_element()
            };
            hover_actions("quit-slot", "domain-group", quitting, window, cx).child(action)
        });
        let error = app.and_then(|app| row_feedback(&self.feedback, app.id.clone().into(), cx));
        let head = div()
            .group("domain-group")
            .flex_row_dir(cx)
            .items_center()
            .min_h(px(62.))
            .gap(px(12.))
            .ps(px(12.), cx)
            .pe(px(12.), cx)
            .rounded(RADIUS_SM)
            .hover(|style| style.bg(colors.row_hover))
            .child(
                Checkbox::new("check", label.clone(), checked > 0 && full)
                    .indeterminate(checked > 0 && !full)
                    .disabled(free == 0)
                    .on_change(move |_, _, cx| {
                        let _ = check.update(cx, |this, cx| this.toggle_group(&toggle, cx));
                    }),
            )
            .child(
                control("open", None, cx)
                    .accessibility_label(label)
                    .aria_expanded(open)
                    .flex_1()
                    .min_w_0()
                    .min_h(px(62.))
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(12.))
                    .rounded(RADIUS_SM)
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_open(&owned, cx)))
                    .child(match app {
                        Some(app) => AppIcon::new(app.id.clone(), AppIconSize::Medium)
                            .fallback(kind_icon(first.domain))
                            .into_any_element(),
                        None => div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(px(30.))
                            .m(px(3.))
                            .rounded(RADIUS_SM)
                            .bg(colors.surface_sunken)
                            .shadow(colors.shadow_control.clone())
                            .child(icon(kind_icon(first.domain), px(16.), colors.muted))
                            .into_any_element(),
                    })
                    .child(copy),
            )
            .children(quit)
            .child(size_figure(
                if unknown {
                    "—".to_owned()
                } else {
                    bytes(size)
                },
                None,
                false,
                cx,
            ))
            .child(DisclosureChevron::new(open));
        let rows: Vec<_> = items
            .iter()
            .map(|item| self.row(item, window, cx))
            .collect();
        div()
            .id(SharedString::from(format!("domain-{name}")))
            .flex_none()
            .flex()
            .flex_col()
            .mx(px(4.))
            .rounded(RADIUS_SM)
            .when(open, |this| this.bg(colors.row_expanded))
            .child(head)
            .children(error)
            .child(Collapse::new(
                "items",
                open,
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .pt(px(4.))
                    .pb(px(12.))
                    .children(rows),
            ))
            .into_any_element()
    }

    fn row(
        &self,
        item: &DomainCleanerItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = tokens(cx).clone();
        let checked = self.selected.contains(&item.id);
        let blocked = !is_free(item);
        let id = Rc::<str>::from(item.id.as_str());
        let (check, picked) = (cx.weak_entity(), id.clone());
        let path = item.path.clone();
        let (safety, tone) = match item.safety {
            SafetyLevel::Safe => ("cleanup.safe", TagTone::Live),
            SafetyLevel::Risky => ("cleanup.risky", TagTone::Warning),
            SafetyLevel::Review => ("cleanup.reviewLabel", TagTone::Neutral),
        };
        let size = if item.sizes_pending && item.bytes == 0 {
            "—".to_owned()
        } else {
            bytes(item.bytes)
        };
        div()
            .id(SharedString::from(item.id.clone()))
            .role(Role::ListItem)
            .group("domain-row")
            .flex_row_dir(cx)
            .items_center()
            .gap(px(10.))
            .mx(px(38.))
            .px(px(12.))
            .py(px(8.))
            .rounded(RADIUS_SM)
            .map(|this| {
                if checked {
                    this.bg(colors.row_selected)
                } else {
                    this.hover(|style| style.bg(colors.row_hover))
                }
            })
            .when(blocked, |this| this.opacity(0.65))
            .when(!blocked, |this| {
                this.on_click(cx.listener(move |this, _, _, cx| this.toggle(&id, cx)))
            })
            .child(
                div().flex_none().me(px(6.), cx).child(
                    Checkbox::new("check", item.label.clone(), checked)
                        .disabled(blocked)
                        .on_change(move |_, _, cx| {
                            let _ = check.update(cx, |this, cx| this.toggle(&picked, cx));
                        }),
                ),
            )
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
                            .text_size(FS_BODY)
                            .child(item.label.clone())
                            .child(tag(t(cx, safety), tone, cx))
                            .children(
                                (item.action == DomainActionKind::SqliteVacuum)
                                    .then(|| tag("SQLite VACUUM", TagTone::Quiet, cx)),
                            )
                            .children(item.requires_elevation.then(|| {
                                tag(t(cx, "cleanup.adminRequired"), TagTone::Warning, cx)
                            })),
                    )
                    .child(
                        div()
                            .id("detail")
                            .text_size(FS_MICRO)
                            .text_color(colors.muted)
                            .child(item.detail.clone())
                            .when(item.detail != item.path, |this| {
                                this.hinted(Hint::value(item.path.clone()), None)
                            }),
                    ),
            )
            .child(
                hover_actions("reveal-slot", "domain-row", false, window, cx).child(
                    IconButton::new("reveal", "folder-open-bold", reveal_label(cx))
                        .small()
                        .on_click(cx.listener(move |this, _, _, cx| this.reveal(path.clone(), cx))),
                ),
            )
            .child(size_figure(size, None, false, cx))
            .into_any_element()
    }

    fn selection_bar(&self, cx: &mut Context<Self>) -> SelectionBar {
        let chosen = self.chosen();
        let all: Vec<_> = self.items().collect();
        if chosen.is_empty() {
            let size = total(&all);
            let mut bar = SelectionBar::new().hint(div().child(t(cx, "cleanup.selectHint")));
            if !all.is_empty() {
                bar = bar.label(item_count(all.len() as u64, cx));
                if size > 0 || !self.is_measuring() {
                    bar = bar.value(bytes(size));
                }
            }
            return bar;
        }
        let muted = tokens(cx).muted;
        let size = total(&chosen);
        let groups = grouped(chosen);
        let names: Vec<SharedString> = groups
            .iter()
            .map(|(name, _)| SharedString::from((*name).to_owned()))
            .collect();
        let icons = groups.iter().take(10).map(|(_, items)| {
            let glyph = icon(kind_icon(items[0].domain), px(12.), muted);
            selection_mark(glyph, cx).into_any_element()
        });
        SelectionBar::new()
            .value(bytes(size))
            .hint(div().children(selection_summary(&names, icons.collect(), cx)))
            .child(
                Button::new("clear", t(cx, "common.clear"))
                    .variant(ButtonVariant::Ghost)
                    .small()
                    .disabled(self.executing)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.selected.clear();
                        cx.notify();
                    })),
            )
            .child(
                Button::new("review", t(cx, "cleanup.review"))
                    .variant(ButtonVariant::Primary)
                    .small()
                    .loading(self.executing)
                    .on_click(cx.listener(|this, _, window, cx| this.open_review(window, cx))),
            )
    }
}

/// A checkbox with its words beside it; both take the click.
pub fn labelled_check(
    id: &'static str,
    label: SharedString,
    checked: bool,
    on_change: impl Fn(bool, &mut App) + 'static,
    cx: &App,
) -> gpui::Stateful<Div> {
    let on_change = Rc::new(on_change);
    let clicked = on_change.clone();
    div()
        .id(id)
        .flex_row_dir(cx)
        .items_center()
        .gap(px(6.))
        .text_size(FS_META)
        .text_color(tokens(cx).text_soft)
        .on_click(move |_, _, cx| clicked(!checked, cx))
        .child(
            Checkbox::new("check", label.clone(), checked)
                .on_change(move |on, _, cx| on_change(on, cx)),
        )
        .child(label)
}

impl Render for DomainsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = tokens(cx).clone();
        let scan = self.scan().clone();
        let waiting = scan.is_waiting();
        let content = if waiting {
            LoadingState::new(t(cx, "cleanup.domainScanning"), LoadingShape::TallRows, 6)
                .into_any_element()
        } else if scan.data.is_none() {
            let message = scan.error.map(|error| error.message).unwrap_or_default();
            EmptyState::new(t(cx, "errors.generic"))
                .illustration(Illustration::Error)
                .body(message)
                .large()
                .bare()
                .action(
                    Button::new("retry", t(cx, "common.retry"))
                        .variant(ButtonVariant::Primary)
                        .on_click(cx.listener(|this, _, _, cx| this.load(cx))),
                )
                .into_any_element()
        } else if self.visible().next().is_none() {
            self.nothing(cx).large().bare().into_any_element()
        } else {
            let groups: Vec<_> = grouped(self.visible())
                .into_iter()
                .map(|(name, items)| self.group(name, &items, window, cx))
                .collect();
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .pb(px(8.))
                .children(groups)
                .into_any_element()
        };
        let empty = !waiting && (scan.data.is_none() || self.visible().next().is_none());
        let head = if waiting {
            toolbar_skeleton(&[199., 121., 28.], cx)
        } else {
            self.head(cx)
        };
        let note = inline_feedback(
            &self.feedback,
            Some(SLOT.into()),
            FeedbackPlace::Section,
            cx,
        );
        div()
            .id("domain-cleaners")
            .role(Role::Region)
            .aria_label(t(cx, "cleanup.tabDomains"))
            .size_full()
            .flex()
            .flex_col()
            .rounded(RADIUS_MD)
            .bg(colors.surface)
            .shadow(colors.shadow_card.clone())
            .overflow_hidden()
            .child(head)
            .children(note.map(|note| div().flex_none().px(px(16.)).py(px(8.)).child(note)))
            .child(if empty {
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .child(content)
                    .into_any_element()
            } else {
                div()
                    .id("domain-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(content)
                    .into_any_element()
            })
            .when(!empty, |this| this.child(self.selection_bar(cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, group: &str, safety: SafetyLevel, blocked: bool) -> DomainCleanerItem {
        DomainCleanerItem {
            id: id.into(),
            domain: DomainKind::Browser,
            group: group.into(),
            label: String::new(),
            detail: String::new(),
            path: String::new(),
            path_b64: String::new(),
            bytes: 1,
            safety,
            action: DomainActionKind::DeletePath,
            requires_elevation: false,
            blocked_by_running_app: blocked.then(|| group.to_owned()),
            metadata: None,
            sizes_pending: false,
            min_bytes: 0,
        }
    }

    #[test]
    fn a_group_takes_its_calmest_free_items() {
        use SafetyLevel::{Review, Risky, Safe};
        let items = [
            item("safe", "a", Safe, false),
            item("held", "a", Safe, true),
            item("review", "a", Review, false),
            item("risky", "a", Risky, false),
        ];
        let taken = |indexes: &[usize]| -> Vec<&str> {
            let items: Vec<_> = indexes.iter().map(|index| &items[*index]).collect();
            group_targets(&items)
                .iter()
                .map(|item| item.id.as_str())
                .collect()
        };
        assert_eq!(taken(&[0, 1, 2, 3]), ["safe"]);
        assert_eq!(taken(&[1, 2, 3]), ["review"]);
        assert_eq!(taken(&[1, 3]), ["risky"]);
        assert!(taken(&[1]).is_empty());
    }

    #[test]
    fn groups_keep_the_order_they_came_in() {
        let safe = SafetyLevel::Safe;
        let items = [
            item("1", "b", safe, false),
            item("2", "a", safe, false),
            item("3", "b", safe, false),
        ];
        let groups = grouped(&items);
        let names: Vec<_> = groups
            .iter()
            .map(|(name, items)| (*name, items.len()))
            .collect();
        assert_eq!(names, [("b", 2), ("a", 1)]);
    }
}
