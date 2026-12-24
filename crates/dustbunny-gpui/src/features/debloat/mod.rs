//! System Optimization: reversible changes to the system, and what starts
//! with it.

mod history;
mod logic;
mod rail;
mod review;
mod row;
mod startup;

use crate::components::{
    Button, ButtonVariant, CleanupFailure, CleanupSummary, Collapse, ConfirmRequest,
    DisclosureChevron, EmptyState, Feedback, FeedbackTone, IconButton, Illustration, LoadingShape,
    LoadingState, Message, Notice, NoticeTone, NoticeVariant, ResultTone, SearchField, Segment,
    SegmentedControl, SelectionBar, TagTone, confirm, control, icon, progress_bar, skeleton,
    spinner, tag, toolbar,
};
use crate::features::cleanup::show_result;
use crate::features::parts::{card_feedback, list_card, query, refresh_button};
use crate::format::{count, epoch};
use crate::i18n::{t, t_count, t_or, t_with};
use crate::page::Page;
use crate::services::debloat::{
    PlanRequest, RestoreAllRequest, RestoreRequest, debloat_export_profile, debloat_import_profile,
    debloat_overview, debloat_plan, debloat_relaunch_shell, debloat_restore, debloat_restore_all,
};
use crate::services::{ApiError, ApiResult, Event, Services};
use crate::store::{call, failed, pick, pick_new, remove, store};
use crate::theme::{FS_CARD, FS_META, FS_MICRO, FS_SECTION, RADIUS_MD, RADIUS_SM, tokens};
use dustbunny_core::debloat::{
    DebloatOverview, HistoryKind, HistoryRecord, ItemStatus, OsInfo, ProgressUpdate, RecordStatus,
    Restart, TargetPlatform, TweakView,
};
use dustbunny_core::settings::DeleteMode;
use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Context, Div, Entity, FontWeight,
    IntoElement, ParentElement as _, Render, Role, ScrollHandle, SharedString, Subscription, Task,
    WeakEntity, Window, div, prelude::*, px, relative,
};
use gpui_base::{LogicalStyledExt as _, ScrollBounce};
use gpui_component::WindowExt as _;
use gpui_component::input::{InputEvent, InputState};
use gpui_component::scroll::ScrollableElement as _;
use history::HistoryDialog;
use logic::{Choice, Status, Undo};
use review::ReviewDialog;
use startup::StartupView;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, Instant};

const EXPORT: &str = "debloat.export";
const IMPORT: &str = "debloat.import";
const RESTORE: &str = "debloat.restore";
const REFRESH: &str = "debloat.refresh";
const PLAN: &str = "debloat.plan";
/// An overview younger than this is shown without reading the system again.
const FRESH: i64 = 5 * 60;
/// Leaving a preset for the one under it keeps the preview up.
const HOVER_HOLD: Duration = Duration::from_millis(120);
const RAIL_WIDTH: f32 = 264.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Tweaks,
    Startup,
}

/// A run in progress. Once its progress has shown, it stays up long enough to
/// be read before the result replaces it.
struct Run {
    started: Instant,
    latest: Option<ProgressUpdate>,
}

impl Run {
    fn start() -> Self {
        Self {
            started: Instant::now(),
            latest: None,
        }
    }

    /// Fills the bar, and says how long to keep it.
    fn settle(&mut self) -> Duration {
        let Some(latest) = &mut self.latest else {
            return Duration::ZERO;
        };
        if latest.status != "authorizing" {
            latest.index = latest.total.saturating_sub(1);
        }
        Duration::from_millis(1400)
            .saturating_sub(self.started.elapsed())
            .max(Duration::from_millis(450))
    }

    fn draw(&self, short: bool, cx: &App) -> Option<AnyElement> {
        let update = self.latest.as_ref()?;
        let colors = tokens(cx);
        let kind = if update.kind == HistoryKind::Apply {
            "debloat.applying"
        } else {
            "debloat.restoring"
        };
        let line = div()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(8.))
            .min_w_0()
            .text_size(FS_META)
            .text_color(colors.muted);
        let name = |text: SharedString| {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(colors.text)
                .child(text)
        };
        let frame = div()
            .id("run-progress")
            .role(Role::Status)
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(4.));
        if update.status == "authorizing" {
            let text = if short {
                "debloat.awaitingApprovalShort"
            } else {
                "debloat.awaitingApproval"
            };
            return Some(
                frame
                    .child(
                        line.child(spinner(px(13.), colors.muted))
                            .child(name(t(cx, text))),
                    )
                    .into_any_element(),
            );
        }
        let done = (update.index + 1).min(update.total);
        let step = t_with(
            cx,
            "debloat.progressCount",
            &[
                ("done", &count(done as u64)),
                ("total", &count(update.total as u64)),
            ],
        );
        let shown = if short {
            t(cx, kind)
        } else {
            update.name.clone().into()
        };
        Some(
            frame
                .child(line.child(name(shown)).child(div().flex_none().child(step)))
                .child(progress_bar(
                    "run-bar",
                    done as f32 / update.total.max(1) as f32,
                    t(cx, kind),
                    cx,
                ))
                .into_any_element(),
        )
    }
}

/// Runs a change, then reads again only the tweaks it touched.
fn refreshed(app: &Services, record: &HistoryRecord) -> Option<DebloatOverview> {
    let ids = record.items.iter().map(|it| it.tweak_id.clone()).collect();
    debloat_overview(app, Some(ids))
        .or_else(|_| debloat_overview(app, None))
        .ok()
}

fn keep_overview(overview: Option<DebloatOverview>, cx: &mut App) {
    store(cx).update(cx, |store, cx| {
        match overview {
            Some(overview) => store.shared.debloat.put(overview),
            None => store.load_debloat(cx),
        }
        cx.notify();
    });
}

fn state_name(label: &str, cx: &App) -> SharedString {
    let key = match label {
        "Enabled" => "enabled",
        "Disabled" => "disabled",
        "Applied" => "applied",
        "Not installed" => "notInstalled",
        "Indexing on" => "indexingOn",
        "Indexing off" => "indexingOff",
        "Default" => "default",
        "Off" => "off",
        "On" => "on",
        "Installed" => "installed",
        "Removed" => "removed",
        "Automatic" => "automatic",
        "Manual" => "manual",
        "Not present" => "notPresent",
        "Starts with Windows" => "startsAtLogin",
        "Partially applied" => "partial",
        "Unverified" => "unverified",
        "Capped" => "capped",
        "Custom" => "custom",
        "Cleaned" => "cleaned",
        other => return other.to_owned().into(),
    };
    t(cx, &format!("debloat.state.{key}"))
}

fn restart_name(restart: Restart, cx: &App) -> SharedString {
    t(
        cx,
        match restart {
            Restart::None => "debloat.restart.none",
            Restart::Explorer => "debloat.restart.explorer",
            Restart::LogOut => "debloat.restart.logOut",
            Restart::Restart => "debloat.restart.restart",
        },
    )
}

fn category_name(id: &str, cx: &App) -> SharedString {
    t(cx, &format!("debloat.categories.{id}"))
}

fn preset_name(id: &str, cx: &App) -> SharedString {
    let mut letters = id.chars();
    let first = letters.next().map(|it| it.to_ascii_uppercase());
    let name: String = first.into_iter().chain(letters).collect();
    t(cx, &format!("debloat.preset{name}"))
}

/// A tweak's text in the reader's language, or as the catalog words it.
fn tweak_text(id: &str, field: &str, fallback: &str, cx: &App) -> SharedString {
    t_or(cx, &format!("debloat.catalog.{id}.{field}"), fallback)
}

/// The state a change leaves, and the one it brings.
fn shift(before: &str, after: &str, cx: &App) -> Div {
    let arrow = if gpui_base::LayoutDirection::global(cx).is_rtl() {
        "←"
    } else {
        "→"
    };
    div()
        .flex_none()
        .flex_row_dir(cx)
        .items_center()
        .gap(px(6.))
        .text_size(FS_MICRO)
        .child(state_name(before, cx))
        .child(arrow)
        .child(state_name(after, cx))
}

fn platform_icon(platform: &str) -> &'static str {
    match platform {
        "macos" => "platform-macos",
        "windows" => "platform-windows",
        "linux" => "linux-logo-bold",
        _ => "monitor-bold",
    }
}

fn known(value: &str) -> &str {
    if value.is_empty() { "—" } else { value }
}

fn os_line(os: &OsInfo, cx: &App) -> SharedString {
    t_with(
        cx,
        "debloat.osMeta",
        &[
            ("version", known(&os.version)),
            ("build", known(&os.build)),
            ("arch", known(&os.arch)),
        ],
    )
}

fn relaunches(record: &HistoryRecord) -> bool {
    record.requires_restart != Restart::None
        && matches!(
            record.platform,
            TargetPlatform::Windows | TargetPlatform::MacOs
        )
}

fn relaunch_label(platform: TargetPlatform, cx: &App) -> SharedString {
    t(
        cx,
        if platform == TargetPlatform::Windows {
            "debloat.relaunchExplorer"
        } else {
            "debloat.relaunchFinderDock"
        },
    )
}

/// Restarts the shell; a failure is told in `slot`.
fn relaunch_shell(feedback: &Entity<Feedback>, slot: Option<SharedString>, cx: &mut App) {
    feedback.update(cx, |_, cx| {
        call(
            cx,
            |_| debloat_relaunch_shell(),
            move |feedback, result, cx| {
                if let Err(error) = result {
                    let message = failed(t(cx, "errors.generic"), error.message);
                    feedback.notify(slot, message, cx);
                }
            },
        );
    });
}

fn counted(record: &HistoryRecord, status: ItemStatus) -> u64 {
    record.items.iter().filter(|it| it.status == status).count() as u64
}

/// What an apply or a restore did, over the page.
fn show_record(record: HistoryRecord, window: &mut Window, cx: &mut App) {
    let restored = record.kind != HistoryKind::Apply;
    let changed = counted(&record, ItemStatus::Changed);
    let failures = counted(&record, ItemStatus::Failed);
    let (group, what) = if restored {
        ("restore", "Restore")
    } else {
        ("apply", "Apply")
    };
    let (tone, title) = match record.status {
        RecordStatus::Failed => (ResultTone::Error, "Failed"),
        RecordStatus::Partial => (ResultTone::Warning, "Partial"),
        RecordStatus::Completed | RecordStatus::Preview => (ResultTone::Success, "Complete"),
    };
    let mut summary = CleanupSummary::new(DeleteMode::Permanent, changed, failures, 0);
    summary.title = Some(t(cx, &format!("debloat.{group}{title}")));
    summary.description = Some(t_with(
        cx,
        &format!("debloat.{group}Summary"),
        &[("changed", &count(changed)), ("failed", &count(failures))],
    ));
    summary.failed_label = Some(t_count(
        cx,
        &format!("debloat.result{what}Failed"),
        failures,
        &[],
    ));
    summary.tone = Some(tone);
    summary.hide_zero_bytes = true;
    summary.errors = record
        .items
        .iter()
        .filter(|item| item.status == ItemStatus::Failed)
        .map(|item| CleanupFailure {
            path: item.name.clone(),
            message: if item.message.is_empty() {
                t(cx, "debloat.itemStatus.failed")
            } else {
                item.message.clone().into()
            },
        })
        .collect();
    let result = show_result(summary, None, window, cx);
    let feedback = result.read(cx).feedback.clone();
    let record = Rc::new(record);
    result.update(cx, |result, cx| {
        result.width = crate::components::DIALOG_MD;
        if changed > 0 || failures == 0 {
            let record = record.clone();
            result.details = Some(Rc::new(move |cx| result_changes(&record, cx)));
        }
        if record.requires_restart != Restart::None {
            let restart = record.requires_restart;
            result.notice = Some(Rc::new(move |cx| {
                let warning = tokens(cx).warning;
                div()
                    .mt(px(12.))
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(8.))
                    .text_size(FS_META)
                    .text_color(warning)
                    .child(icon("arrows-clockwise-bold", px(13.), warning))
                    .child(t_with(
                        cx,
                        "debloat.resultRestartHint",
                        &[("action", &restart_name(restart, cx))],
                    ))
                    .into_any_element()
            }));
        }
        if changed > 0 && relaunches(&record) {
            let platform = record.platform;
            result.actions = Some(Rc::new(move |cx| {
                let feedback = feedback.clone();
                Button::new("relaunch-shell", relaunch_label(platform, cx))
                    .on_click(move |_, _, cx| relaunch_shell(&feedback, None, cx))
                    .into_any_element()
            }));
        }
        cx.notify();
    });
}

fn result_changes(record: &HistoryRecord, cx: &App) -> AnyElement {
    let colors = tokens(cx);
    let changed: Vec<_> = record
        .items
        .iter()
        .filter(|item| item.status == ItemStatus::Changed)
        .collect();
    let frame = div().w_full().map(|this| {
        if gpui_base::LayoutDirection::global(cx).is_rtl() {
            this.text_right()
        } else {
            this.text_left()
        }
    });
    if changed.is_empty() {
        return frame
            .mt(px(12.))
            .text_size(FS_META)
            .text_color(colors.muted)
            .child(t(cx, "debloat.resultNoChanges"))
            .into_any_element();
    }
    let heading = |text: SharedString| {
        div()
            .text_size(FS_MICRO)
            .font_weight(FontWeight::MEDIUM)
            .text_color(colors.muted)
            .child(text)
    };
    let groups = logic::by_category(changed, |item| item.category.clone());
    let groups = groups.into_iter().map(|(category, items)| {
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(heading(category_name(&category, cx)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .children(items.into_iter().map(|item| {
                        div()
                            .flex_row_dir(cx)
                            .items_center()
                            .gap(px(8.))
                            .px(px(10.))
                            .py(px(8.))
                            .rounded(RADIUS_SM)
                            .bg(colors.surface_sunken)
                            .text_size(FS_META)
                            .child(icon("check-bold", px(13.), colors.positive))
                            .child(div().flex_1().min_w_0().truncate().child(tweak_text(
                                &item.tweak_id,
                                "name",
                                &item.name,
                                cx,
                            )))
                            .child(
                                shift(&item.before_label, &item.after_label, cx)
                                    .text_color(colors.text_soft),
                            )
                    })),
            )
    });
    let title = if record.kind == HistoryKind::Apply {
        "debloat.resultChanges"
    } else {
        "debloat.resultRestored"
    };
    frame
        .mt(px(20.))
        .child(heading(t(cx, title)).mb(px(8.)))
        .child(
            div()
                .id("result-groups")
                .flex()
                .flex_col()
                .gap(px(12.))
                .max_h(px(224.))
                .overflow_y_scrollbar()
                .children(groups),
        )
        .into_any_element()
}

/// What a restore puts back.
#[derive(Clone)]
enum Restoring {
    All,
    Run { record: String, tweaks: Vec<String> },
    One { record: String, tweak: String },
}

impl Restoring {
    fn run(self, app: &Services) -> ApiResult<HistoryRecord> {
        let (history_id, tweak_ids) = match self {
            Self::All => {
                return debloat_restore_all(
                    app,
                    RestoreAllRequest {
                        consent: true,
                        dry_run: false,
                    },
                );
            }
            Self::Run { record, tweaks } => (record, tweaks),
            Self::One { record, tweak } => (record, vec![tweak]),
        };
        debloat_restore(
            app,
            RestoreRequest {
                history_id,
                tweak_ids,
                consent: true,
                dry_run: false,
            },
        )
    }

    /// The history row one item's restore reports in.
    fn row(&self) -> Option<SharedString> {
        match self {
            Self::One { record, tweak } => Some(format!("{record}:{tweak}").into()),
            _ => None,
        }
    }
}

pub struct DebloatPage {
    tab: Tab,
    /// `None` is every category.
    category: Option<Option<String>>,
    status: Status,
    search: Entity<InputState>,
    choice: Choice,
    hovered: Option<String>,
    unhover: Option<Task<()>>,
    show_unavailable: bool,
    expanded: HashSet<String>,
    planning: bool,
    /// The restore under way, and the history row it runs for.
    run: Option<(Run, Option<SharedString>)>,
    refreshing: bool,
    history: WeakEntity<HistoryDialog>,
    startup: Entity<StartupView>,
    feedback: Entity<Feedback>,
    scroll: ScrollHandle,
    list: ScrollHandle,
    _subscriptions: [Subscription; 4],
}

impl DebloatPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = t(cx, "debloat.searchPlaceholder");
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let feedback = cx.new(|_| Feedback::default());
        let shared = store(cx);
        shared.update(cx, |store, cx| {
            let stale = store.shared.debloat.data.as_ref().is_none_or(|data| {
                epoch(&data.generated_at)
                    .is_none_or(|at| chrono::Utc::now().timestamp() - at > FRESH)
            });
            if stale && !store.shared.debloat.is_loading() {
                store.load_debloat(cx);
            }
        });
        let page = cx.weak_entity();
        Self {
            tab: Tab::Tweaks,
            category: None,
            status: Status::All,
            choice: Choice::new(),
            hovered: None,
            unhover: None,
            show_unavailable: false,
            expanded: HashSet::new(),
            planning: false,
            run: None,
            refreshing: false,
            history: WeakEntity::new_invalid(),
            startup: cx.new(|cx| StartupView::new(page, window, cx)),
            scroll: ScrollHandle::new(),
            list: ScrollHandle::new(),
            _subscriptions: [
                cx.observe(&shared, |this: &mut Self, _, cx| this.read_again(cx)),
                cx.observe(&feedback, |_, _, cx| cx.notify()),
                cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                }),
                cx.subscribe(&shared, |this: &mut Self, _, event: &Event, cx| {
                    if let (Event::DebloatProgress(update), Some((run, _))) = (event, &mut this.run)
                    {
                        run.latest = Some(update.clone());
                        cx.notify();
                    }
                }),
            ],
            search,
            feedback,
        }
    }

    fn overview(cx: &App) -> Option<Rc<DebloatOverview>> {
        store(cx).read(cx).shared.debloat.data.clone()
    }

    /// Drops the choices the system no longer offers, and says a refresh the
    /// reader asked for is done.
    fn read_again(&mut self, cx: &mut Context<Self>) {
        let debloat = store(cx).read(cx).shared.debloat.clone();
        if let Some(data) = &debloat.data {
            let mut offered = data.tweaks.iter().filter(|it| logic::changeable(it));
            let offered: HashSet<_> = offered.by_ref().map(|it| it.id.as_str()).collect();
            self.choice.retain(|id, _| offered.contains(id.as_str()));
            let tweaks: HashSet<_> = data.tweaks.iter().map(|it| it.id.as_str()).collect();
            self.expanded.retain(|id| tweaks.contains(id.as_str()));
        }
        if self.refreshing && !debloat.is_loading() {
            self.refreshing = false;
            let message = match debloat.error {
                None => Message::new(FeedbackTone::Success).text(t(cx, "debloat.refreshed")),
                Some(error) => failed(t(cx, "debloat.errorTitle"), error.message),
            };
            self.tell(REFRESH, message, cx);
        }
        cx.notify();
    }

    fn tell(&self, slot: &'static str, message: Message, cx: &mut Context<Self>) {
        self.feedback.update(cx, |feedback, cx| {
            feedback.notify(Some(slot.into()), message, cx);
        });
    }

    fn set_choice(&mut self, choice: Choice, cx: &mut Context<Self>) {
        self.choice = choice;
        cx.notify();
    }

    fn show_category(&mut self, category: Option<String>, cx: &mut Context<Self>) {
        self.category = Some(category);
        if self.status == Status::Pending {
            self.status = Status::All;
        }
        self.show_unavailable = false;
        self.list.set_offset(gpui::Point::default());
        cx.notify();
    }

    fn hover_preset(&mut self, id: String, over: bool, cx: &mut Context<Self>) {
        self.unhover = None;
        if over {
            self.hovered = Some(id);
            return cx.notify();
        }
        self.unhover = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HOVER_HOLD).await;
            let _ = this.update(cx, |this, cx| {
                if this.hovered.as_ref() == Some(&id) {
                    this.hovered = None;
                    cx.notify();
                }
            });
        }));
    }

    fn is_busy(&self) -> bool {
        self.run.is_some()
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.refreshing = true;
        store(cx).update(cx, |store, cx| store.load_debloat(cx));
        cx.notify();
    }

    fn review(&mut self, choice: Choice, window: &Window, cx: &mut Context<Self>) {
        let selection = logic::requests(&choice);
        if selection.is_empty() || self.planning {
            return;
        }
        self.planning = true;
        cx.notify();
        let window = window.window_handle();
        call(
            cx,
            move |app| debloat_plan(app, PlanRequest { selection }),
            move |this, result, cx| {
                this.planning = false;
                cx.notify();
                match result {
                    Ok(plan) => {
                        let page = cx.weak_entity();
                        cx.defer(move |cx| {
                            let _ = window.update(cx, |_, window, cx| {
                                ReviewDialog::open(plan, page, window, cx);
                            });
                        });
                    }
                    Err(error) => {
                        this.tell(PLAN, failed(t(cx, "debloat.planFailed"), error.message), cx);
                    }
                }
            },
        );
    }

    fn reapply(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(data) = Self::overview(cx) else {
            return;
        };
        let wanted = drifted(&data).filter_map(|it| Some((it.id.clone(), it.desired_enabled?)));
        let choice: Choice = wanted.collect();
        self.choice = choice.clone();
        self.review(choice, window, cx);
    }

    fn export(&mut self, cx: &mut Context<Self>) {
        let Some(data) = Self::overview(cx) else {
            return;
        };
        let selection = if self.choice.is_empty() {
            let applied = data
                .tweaks
                .iter()
                .filter(|it| it.available && logic::applied(it))
                .map(|it| (it.id.clone(), it.apply_enables));
            logic::requests(&applied.collect())
        } else {
            logic::requests(&self.choice)
        };
        if selection.is_empty() {
            return;
        }
        let picked = pick_new("dustbunny-debloat-profile.json", cx);
        cx.spawn(async move |this, cx| {
            let path = match picked.await {
                Ok(Some(path)) => path,
                Ok(None) => return,
                Err(error) => {
                    let _ = this.update(cx, |this, cx| {
                        this.tell(EXPORT, failed(t(cx, "errors.generic"), error), cx);
                    });
                    return;
                }
            };
            let _ = this.update(cx, |_, cx| {
                call(
                    cx,
                    move |app| {
                        let path = path.to_string_lossy().into_owned();
                        debloat_export_profile(app, path, selection)
                    },
                    |this, result, cx| {
                        let done = "debloat.exportProfileDone";
                        this.profile_done(EXPORT, done, result, cx);
                    },
                );
            });
        })
        .detach();
    }

    fn profile_done(
        &self,
        slot: &'static str,
        done: &str,
        result: ApiResult<usize>,
        cx: &mut Context<Self>,
    ) {
        let message = match result {
            Ok(tweaks) => Message::new(FeedbackTone::Success)
                .title(t(cx, done))
                .text(t_with(
                    cx,
                    "debloat.profileCount",
                    &[("count", &count(tweaks as u64))],
                )),
            Err(error) => failed(t(cx, "errors.generic"), error.message),
        };
        self.tell(slot, message, cx);
    }

    fn import(&mut self, cx: &mut Context<Self>) {
        let picked = pick(t(cx, "debloat.importProfile"), false, cx);
        cx.spawn(async move |this, cx| {
            let path = match picked.await {
                Ok(Some(path)) => path,
                Ok(None) => return,
                Err(error) => {
                    let _ = this.update(cx, |this, cx| {
                        this.tell(IMPORT, failed(t(cx, "errors.generic"), error), cx);
                    });
                    return;
                }
            };
            let _ = this.update(cx, |_, cx| {
                call(
                    cx,
                    move |app| {
                        let text = std::fs::read_to_string(path).map_err(ApiError::from)?;
                        debloat_import_profile(app, text)
                    },
                    |this, result, cx| {
                        let result = result.map(|requests| {
                            let tweaks = Self::overview(cx).map(|data| data.tweaks.clone());
                            let wanted = requests.iter().map(|it| (it.id.as_str(), it.enabled));
                            this.choice = logic::effective(wanted, &tweaks.unwrap_or_default());
                            this.choice.len()
                        });
                        let done = "debloat.importProfileDone";
                        this.profile_done(IMPORT, done, result, cx);
                        cx.notify();
                    },
                );
            });
        })
        .detach();
    }

    fn open_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.history = HistoryDialog::open(cx.entity(), window, cx);
    }

    fn ask_restore(
        &mut self,
        what: Restoring,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_busy() {
            return;
        }
        let one = |cx: &App, stem: &str, changes: usize, ok: &str| ConfirmRequest {
            title: t(cx, &format!("debloat.{stem}ConfirmTitle")),
            message: t_count(
                cx,
                &format!("debloat.{stem}ConfirmBody"),
                changes as u64,
                &[("name", name)],
            ),
            ok_label: t(cx, ok),
            danger: false,
        };
        let request = match &what {
            Restoring::All => {
                let saved = Self::overview(cx).map_or(0, |data| data.baseline.len());
                if saved == 0 {
                    return;
                }
                one(cx, "restoreAll", saved, "debloat.restoreAll")
            }
            Restoring::Run { tweaks, .. } => {
                one(cx, "restore", tweaks.len(), "debloat.restoreThisRun")
            }
            Restoring::One { .. } => one(cx, "restoreItem", 1, "debloat.restore"),
        };
        if let (Some(row), Some(dialog)) = (what.row(), self.history.upgrade()) {
            dialog.update(cx, |dialog, cx| dialog.forget(row, cx));
        }
        let answer = confirm(request, window, cx);
        let window = window.window_handle();
        cx.spawn(async move |this, cx| {
            if answer.await {
                let _ = this.update(cx, |this, cx| this.restore(what, window, cx));
            }
        })
        .detach();
    }

    fn restore(&mut self, what: Restoring, window: AnyWindowHandle, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        let row = what.row();
        self.run = Some((Run::start(), row.clone()));
        cx.notify();
        // Held so the run is reported even when the page was left.
        let held = cx.entity();
        remove(
            cx,
            move |app| {
                let record = what.run(app)?;
                let overview = refreshed(app, &record);
                Ok((record, overview))
            },
            move |this, result, cx| {
                let _ = &held;
                this.restored(row, result, window, cx);
            },
        );
    }

    fn restored(
        &mut self,
        row: Option<SharedString>,
        result: ApiResult<(HistoryRecord, Option<DebloatOverview>)>,
        window: AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        let (record, overview) = match result {
            Ok(done) => done,
            Err(error) => {
                self.run = None;
                let message = failed(t(cx, "debloat.restoreFailed"), error.message);
                match self.history.upgrade() {
                    Some(dialog) => {
                        dialog.update(cx, |dialog, cx| dialog.tell(row, message, cx));
                    }
                    None => self.tell(RESTORE, message, cx),
                }
                return;
            }
        };
        cx.defer(move |cx| keep_overview(overview, cx));
        if let Some(row) = row {
            self.run = None;
            if let Some(dialog) = self.history.upgrade() {
                dialog.update(cx, |dialog, cx| dialog.item_restored(row, &record, cx));
            }
            return;
        }
        let wait = self
            .run
            .as_mut()
            .map_or(Duration::ZERO, |(run, _)| run.settle());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let open = this.update(cx, |this, cx| {
                this.run = None;
                cx.notify();
                this.history.upgrade().is_some()
            });
            let _ = window.update(cx, |_, window, cx| {
                if open.unwrap_or(false) {
                    window.close_dialog(cx);
                }
                show_record(record, window, cx);
            });
        })
        .detach();
    }

    /// The category in view; `None` when the list spans all of them.
    fn active_category(&self, data: &DebloatOverview) -> Option<String> {
        match &self.category {
            Some(None) => None,
            Some(Some(id)) if data.categories.iter().any(|it| it.id == *id) => Some(id.clone()),
            _ => data.categories.first().map(|it| it.id.clone()),
        }
    }

    fn effective_status(&self) -> Status {
        if self.status == Status::Pending && self.choice.is_empty() {
            Status::All
        } else {
            self.status
        }
    }

    fn panel_actions(&self, data: &DebloatOverview, cx: &mut Context<Self>) -> Div {
        let busy = self.is_busy();
        let saved = data.baseline.len() as u64;
        div()
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(4.))
            .ms(gpui::auto(), cx)
            .child(
                history_button(data.history.len(), cx)
                    .on_click(cx.listener(|this, _, window, cx| this.open_history(window, cx))),
            )
            .when(saved > 0, |this| {
                this.child(
                    IconButton::new(
                        "restore-all",
                        "arrow-counter-clockwise-bold",
                        t_with(cx, "debloat.restoreAllCount", &[("count", &count(saved))]),
                    )
                    .small()
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.ask_restore(Restoring::All, "", window, cx);
                    })),
                )
            })
            .child(
                IconButton::new(
                    "export-profile",
                    "download-simple-bold",
                    t(cx, "debloat.exportProfile"),
                )
                .small()
                .disabled(busy)
                .on_click(cx.listener(|this, _, _, cx| this.export(cx))),
            )
            .child(
                IconButton::new(
                    "import-profile",
                    "upload-simple-bold",
                    t(cx, "debloat.importProfile"),
                )
                .small()
                .disabled(busy)
                .on_click(cx.listener(|this, _, _, cx| this.import(cx))),
            )
            .child(refresh_button(
                t(cx, "debloat.refresh"),
                store(cx).read(cx).shared.debloat.is_loading(),
                busy,
                cx,
                cx.listener(|this, _, _, cx| this.refresh(cx)),
            ))
    }

    fn head(&self, data: &DebloatOverview, cx: &mut Context<Self>) -> Div {
        let this = cx.weak_entity();
        let mut statuses = vec![
            Segment::new(Status::All, t(cx, "debloat.filterAll")),
            Segment::new(Status::Enabled, t(cx, "debloat.filterEnabled")),
            Segment::new(Status::Optimized, t(cx, "debloat.filterOptimized")),
        ];
        if !self.choice.is_empty() {
            let pending = count(self.choice.len() as u64);
            statuses.push(Segment::new(
                Status::Pending,
                t_with(cx, "debloat.filterPendingCount", &[("count", &pending)]),
            ));
        }
        toolbar(true, cx)
            .child(div().flex_1().min_w(px(180.)).child(SearchField::new(
                &self.search,
                t(cx, "debloat.searchPlaceholder"),
            )))
            .child(
                SegmentedControl::new(
                    "debloat-status",
                    t(cx, "debloat.filterLabel"),
                    self.effective_status(),
                    statuses,
                    move |status, _, cx| {
                        let _ = this.update(cx, |this, cx| {
                            this.status = status;
                            cx.notify();
                        });
                    },
                )
                .in_toolbar(),
            )
            .child(self.panel_actions(data, cx))
    }

    fn ledger(&self, data: &Rc<DebloatOverview>, cx: &mut Context<Self>) -> AnyElement {
        let query = query(&self.search, cx);
        let status = self.effective_status();
        let category = if query.is_empty() && status != Status::Pending {
            self.active_category(data)
        } else {
            None
        };
        let (offered, unavailable): (Vec<_>, Vec<_>) = data
            .tweaks
            .iter()
            .filter(|it| {
                logic::matches(it, &query, category.as_deref())
                    && logic::has_status(it, status, &self.choice)
            })
            .partition(|it| logic::changeable(it));
        let crossing = category.is_none();
        let body = if offered.is_empty() && unavailable.is_empty() {
            let empty = EmptyState::new(t(cx, "debloat.noMatchesTitle"))
                .illustration(Illustration::SearchEmpty)
                .body(t(cx, "debloat.noMatchesBody"));
            if query.is_empty() && status == Status::All {
                empty.into_any_element()
            } else {
                empty
                    .action(
                        Button::new("reset-filters", t(cx, "debloat.resetFilters")).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.status = Status::All;
                                this.search
                                    .update(cx, |search, cx| search.set_value("", window, cx));
                                cx.notify();
                            }),
                        ),
                    )
                    .into_any_element()
            }
        } else {
            let open = self.show_unavailable || !query.is_empty() || offered.is_empty();
            let rows = |id: &'static str, tweaks: &[&TweakView], cx: &mut Context<Self>| {
                div()
                    .id(id)
                    .role(Role::List)
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .px(px(4.))
                    .pb(px(8.))
                    .children(tweaks.iter().map(|it| self.row(it, crossing, cx)))
            };
            let colors = tokens(cx).clone();
            div()
                .when(!offered.is_empty(), |this| {
                    this.child(rows("offered", &offered, cx))
                })
                .when(!unavailable.is_empty(), |this| {
                    let total = unavailable.len() as u64;
                    let label = t_count(cx, "debloat.unavailableGroup", total, &[]);
                    this.child(
                        control("unavailable", None, cx)
                            .accessibility_label(label.clone())
                            .aria_expanded(open)
                            .w_full()
                            .flex_row_dir(cx)
                            .items_center()
                            .justify_end()
                            .gap(px(6.))
                            .px(px(16.))
                            .py(px(10.))
                            .bg(colors.row_expanded)
                            .text_size(FS_MICRO)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.muted)
                            .hover(|style| style.bg(colors.row_hover).text_color(colors.text))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_unavailable = !this.show_unavailable;
                                cx.notify();
                            }))
                            .child(DisclosureChevron::new(open).leading().size(14.))
                            .child(label),
                    )
                    .child(Collapse::new(
                        "unavailable-rows",
                        open,
                        rows("unavailable-list", &unavailable, cx).pt(px(4.)),
                    ))
                })
                .into_any_element()
        };
        let lost = drifted(data).count() as u64;
        let drift = (lost > 0).then(|| {
            div().flex_none().px(px(16.)).pt(px(12.)).child(
                Notice::new(NoticeVariant::Inline, NoticeTone::Warning)
                    .icon("warning-bold")
                    .body(Some(t_count(
                        cx,
                        "debloat.driftNotice",
                        lost,
                        &[("formatted", &count(lost))],
                    )))
                    .child(
                        Button::new("reapply", t(cx, "debloat.reapplyDrifted"))
                            .small()
                            .loading(self.planning)
                            .on_click(cx.listener(|this, _, window, cx| this.reapply(window, cx))),
                    ),
            )
        });
        let notes = [EXPORT, IMPORT, RESTORE, REFRESH];
        let notes = notes.map(|slot| card_feedback(&self.feedback, slot, cx));
        list_card("debloat-ledger", t(cx, "debloat.title"), cx)
            .h_full()
            .min_w_0()
            .children(drift)
            .child(self.head(data, cx))
            .children(notes.into_iter().flatten())
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(ScrollBounce::new(
                        "bounce",
                        &self.list,
                        div()
                            .id("debloat-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.list)
                            .child(body),
                    ))
                    .vertical_scrollbar(&self.list),
            )
            .children(card_feedback(&self.feedback, PLAN, cx))
            .children(self.commit_bar(cx))
            .into_any_element()
    }

    fn commit_bar(&self, cx: &mut Context<Self>) -> Option<SelectionBar> {
        let status = self.run.as_ref().and_then(|(run, _)| run.draw(false, cx));
        let status = status.filter(|_| self.history.upgrade().is_none());
        let pending = self.choice.len() as u64;
        if pending == 0 && status.is_none() {
            return None;
        }
        let busy = self.is_busy();
        Some(
            SelectionBar::new()
                .label(t_count(cx, "debloat.pendingSummary", pending, &[]))
                .status(status)
                .child(
                    Button::new("clear-choice", t(cx, "common.clear"))
                        .small()
                        .variant(ButtonVariant::Ghost)
                        .disabled(busy || self.planning)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_choice(Choice::new(), cx);
                        })),
                )
                .when(self.effective_status() != Status::Pending, |this| {
                    this.child(
                        Button::new("view-pending", t(cx, "debloat.viewPending"))
                            .small()
                            .variant(ButtonVariant::Ghost)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.status = Status::Pending;
                                cx.notify();
                            })),
                    )
                })
                .child(
                    Button::new("review-changes", t(cx, "debloat.review"))
                        .small()
                        .variant(ButtonVariant::Primary)
                        .loading(self.planning)
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.review(this.choice.clone(), window, cx);
                        })),
                ),
        )
    }
}

fn history_button(runs: usize, cx: &App) -> IconButton {
    let label = if runs > 0 {
        t_with(
            cx,
            "debloat.historyActionCount",
            &[("count", &count(runs as u64))],
        )
    } else {
        t(cx, "debloat.historyAction")
    };
    IconButton::new("debloat-history", "clock-counter-clockwise-bold", label).small()
}

/// Tweaks something outside the app put back.
fn drifted(data: &DebloatOverview) -> impl Iterator<Item = &TweakView> {
    data.tweaks
        .iter()
        .filter(|it| it.drifted && it.available && it.desired_enabled.is_some())
}

fn waiting(cx: &App) -> AnyElement {
    let rail = rail::waiting(cx);
    div()
        .size_full()
        .flex_row_dir(cx)
        .gap(px(16.))
        .child(rail)
        .child(
            list_card("debloat-waiting", t(cx, "debloat.title"), cx)
                .h_full()
                .child(
                    div()
                        .px(px(16.))
                        .py(px(10.))
                        .child(skeleton(relative(1.).into(), 32., cx)),
                )
                .child(LoadingState::new(
                    t(cx, "debloat.loading"),
                    LoadingShape::Rows,
                    7,
                )),
        )
        .into_any_element()
}

fn unsupported(os: &OsInfo, cx: &App) -> AnyElement {
    let colors = tokens(cx);
    let card = || {
        div()
            .rounded(RADIUS_MD)
            .bg(colors.surface)
            .shadow(colors.shadow_card.clone())
    };
    let note = os.note.clone().map(SharedString::from);
    div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(
            card()
                .flex_row_dir(cx)
                .items_center()
                .gap(px(14.))
                .p(px(16.))
                .child(icon(platform_icon(&os.platform), px(32.), colors.muted))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(FS_CARD)
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(os.name.clone()),
                        )
                        .child(
                            div()
                                .mt(px(4.))
                                .text_size(FS_META)
                                .text_color(colors.muted)
                                .child(os_line(os, cx)),
                        ),
                )
                .child(tag(t(cx, "debloat.unsupported"), TagTone::Danger, cx)),
        )
        .child(
            card()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .px(px(16.))
                .py(px(40.))
                .text_center()
                .child(icon("warning-bold", px(22.), colors.warning))
                .child(
                    div()
                        .text_size(FS_SECTION)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(t(cx, "debloat.unsupportedTitle")),
                )
                .child(
                    div()
                        .max_w(px(420.))
                        .text_size(FS_META)
                        .text_color(colors.muted)
                        .child(note.unwrap_or_else(|| t(cx, "debloat.unsupportedBody"))),
                ),
        )
        .into_any_element()
}

impl Render for DebloatPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let debloat = store(cx).read(cx).shared.debloat.clone();
        let page = Page::new(t(cx, "debloat.title"), &self.scroll);
        let Some(data) = debloat.data else {
            let Some(error) = debloat.error.filter(|_| !self.refreshing) else {
                return page.fill().child(waiting(cx));
            };
            return page.child(
                EmptyState::new(t(cx, "debloat.errorTitle"))
                    .illustration(Illustration::Error)
                    .body(t(cx, "debloat.errorBody"))
                    .detail(error.message)
                    .large()
                    .action(
                        Button::new("retry", t(cx, "common.retry"))
                            .variant(ButtonVariant::Primary)
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    ),
            );
        };
        if !data.os.supported {
            return page.child(unsupported(&data.os, cx));
        }
        let this = cx.weak_entity();
        let tabs = SegmentedControl::new(
            "debloat-view",
            t(cx, "debloat.startup.tabsLabel"),
            self.tab,
            [
                Segment::new(Tab::Tweaks, t(cx, "debloat.startup.tabTweaks")),
                Segment::new(Tab::Startup, t(cx, "debloat.startup.tabStartup")),
            ],
            move |tab, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.tab = tab;
                    cx.notify();
                });
            },
        );
        let body = match self.tab {
            Tab::Startup => self.startup.clone().into_any_element(),
            Tab::Tweaks => div()
                .flex_1()
                .min_h_0()
                .flex_row_dir(cx)
                .gap(px(16.))
                .child(self.rail(&data, cx))
                .child(self.ledger(&data, cx))
                .into_any_element(),
        };
        let note = data.os.note.clone().map(|note| {
            Notice::new(NoticeVariant::Banner, NoticeTone::Neutral)
                .icon("warning-bold")
                .body(Some(note.into()))
        });
        page.fill().action(tabs).child(
            div()
                .size_full()
                .flex()
                .flex_col()
                .gap(px(12.))
                .children(note)
                .child(body),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shown_progress_is_held_and_filled() {
        let mut run = Run::start();
        assert_eq!(run.settle(), Duration::ZERO);
        let update = |status: &str| ProgressUpdate {
            run_id: String::new(),
            kind: HistoryKind::Apply,
            index: 0,
            total: 4,
            tweak_id: String::new(),
            name: String::new(),
            status: status.into(),
            message: String::new(),
        };
        run.latest = Some(update("running"));
        let wait = run.settle();
        assert!(wait > Duration::from_millis(450) && wait <= Duration::from_millis(1400));
        assert_eq!(run.latest.as_ref().map(|it| it.index), Some(3));
        run.latest = Some(update("authorizing"));
        run.settle();
        assert_eq!(run.latest.as_ref().map(|it| it.index), Some(0));
    }
}
