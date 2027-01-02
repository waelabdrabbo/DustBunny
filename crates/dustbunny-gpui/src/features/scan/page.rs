//! One scan: its header, and the tabs that show what it holds.

use super::coverage::{CoverageChanged, CoveragePanel, RescanAsAdministrator};
use super::explorer::{Explorer, ExplorerEvent, View, is_read_only, is_remote, kept};
use super::progress::{COMPLETING, HeadProgress};
use crate::components::{
    Button, ButtonVariant, EmptyState, ExportTarget, Feedback, Hint, Hinted as _, IconButton,
    Illustration, InlineLoading, MenuEntry, MenuItem, Message, Switch, TabItem, Tabs, TagTone,
    TextButton, error_state, hinted_text, icon, row_menu, spinner, sr_status, tag,
};
use crate::features::cleanup::panel::CleanupPanel;
use crate::features::connections::open_origin;
use crate::features::history::location::Live;
use crate::features::history::panel::HistoryPanel;
use crate::format::{ago_of, bytes, count};
use crate::i18n::{t, t_count, t_with};
use crate::menus::{
    CopyPath, MoveToTrash, QuickLook, Reveal, ScanMenu, ShowSunburst, ShowTreemap, ToggleLive,
};
use crate::page::Page;
use crate::services::Event;
use crate::services::cleanup::cleanup_scan;
use crate::services::open::reveal_path;
use crate::services::scan::{
    ScanSummary, StartScanRequest, coverage_get, scan_cancel, scan_export, scan_get, scan_set_live,
};
use crate::state::UiState;
use crate::store::{Go, Loaded, call, failed, go, load_then, root_label, store};
use crate::theme::{FS_META, tokens};
use dustbunny_core::cleanup::CleanupScan;
use dustbunny_core::coverage::CoverageReport;
use dustbunny_core::export::ExportOptions;
use dustbunny_core::scan::ScanStatus;
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, IntoElement, KeystrokeEvent,
    ParentElement as _, Render, ScrollHandle, SharedString, Subscription, Task, Window, div,
    prelude::*, px,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::WindowExt as _;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

const SCANNING_POLL: Duration = Duration::from_secs(5);
const PENDING_POLL: Duration = Duration::from_millis(1500);
/// How often a growing scan is read again: its chart, and what costs a walk.
const REFRESH: Duration = Duration::from_millis(500);
const COSTLY_REFRESH: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Results,
    Coverage,
    History,
    Cleanup,
}

impl Tab {
    const ALL: [(Self, &'static str); 4] = [
        (Self::Results, "results"),
        (Self::Coverage, "coverage"),
        (Self::History, "history"),
        (Self::Cleanup, "cleanup"),
    ];

    fn named(name: &str) -> Option<Self> {
        let found = Self::ALL.iter().find(|(_, own)| *own == name);
        found.map(|(tab, _)| *tab)
    }
}

pub struct ScanPage {
    id: String,
    tab: Tab,
    summary: Loaded<ScanSummary>,
    cleanup: Loaded<CleanupScan>,
    coverage: Loaded<CoverageReport>,
    explorer: Option<Entity<Explorer>>,
    coverage_panel: Option<Entity<CoveragePanel>>,
    history: Option<Entity<HistoryPanel>>,
    cleanup_panel: Option<Entity<CleanupPanel>>,
    progress: Entity<HeadProgress>,
    was_scanning: bool,
    /// The bar is sweeping to its end, so the header still reads as scanning.
    completing: Option<Task<()>>,
    stopping: bool,
    switching_live: bool,
    polling: Option<Task<()>>,
    refreshing: Option<Task<()>>,
    feedback: Entity<Feedback>,
    scroll: ScrollHandle,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl ScanPage {
    pub fn new(id: String, tab: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let kept_cleanup = kept(&id, cx, |kept| kept.cleanup_tab);
        let tab = tab.and_then(Tab::named).unwrap_or(if kept_cleanup {
            Tab::Cleanup
        } else {
            Tab::Results
        });
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut this = Self {
            tab,
            summary: Loaded::default(),
            cleanup: Loaded::default(),
            coverage: Loaded::default(),
            explorer: None,
            coverage_panel: None,
            history: None,
            cleanup_panel: None,
            progress: cx.new(|_| HeadProgress::default()),
            was_scanning: false,
            completing: None,
            stopping: false,
            switching_live: false,
            polling: None,
            refreshing: None,
            feedback: cx.new(|_| Feedback::default()),
            scroll: ScrollHandle::new(),
            _subscriptions: vec![
                cx.subscribe(&store(cx), |this: &mut Self, _, event: &Event, cx| {
                    this.heard(event, cx);
                }),
                cx.observe(&store(cx), |_, _, cx| cx.notify()),
                cx.observe_keystrokes(Self::typed),
                // The focused row can leave with its list; the menu bar's
                // commands still have to find this page.
                cx.on_focus_lost(window, |this: &mut Self, window, cx| {
                    window.focus(&this.focus, cx);
                }),
            ],
            focus,
            id,
        };
        this.load_summary(cx);
        this
    }

    fn load_summary(&mut self, cx: &mut Context<Self>) {
        let id = self.id.clone();
        load_then(
            self,
            |this| &mut this.summary,
            cx,
            move |app| scan_get(app, &id),
            Self::summarized,
        );
    }

    fn load_cleanup(&mut self, cx: &mut Context<Self>) {
        if self.status() == Some(ScanStatus::Complete) && !self.is_locked() {
            let id = self.id.clone();
            load_then(
                self,
                |this| &mut this.cleanup,
                cx,
                move |app| cleanup_scan(app, id),
                |this, cx| {
                    let ids =
                        this.cleanup.data.as_ref().map(|scan| {
                            Rc::new(scan.items.iter().map(|item| item.node_id).collect())
                        });
                    if let (Some(explorer), Some(ids)) = (&this.explorer, ids) {
                        explorer.update(cx, |explorer, cx| explorer.set_reclaimable(ids, cx));
                    }
                },
            );
        }
    }

    fn load_coverage(&mut self, cx: &mut Context<Self>) {
        if self.status().is_some() && !self.is_scanning() {
            let id = self.id.clone();
            load_then(
                self,
                |this| &mut this.coverage,
                cx,
                move |app| coverage_get(app, &id),
                |this, cx| {
                    let report = this.coverage.data.clone();
                    if let Some(explorer) = &this.explorer {
                        explorer.update(cx, |explorer, cx| {
                            explorer.set_coverage(report.clone(), cx);
                        });
                    }
                    if let (Some(panel), Some(report)) = (&this.coverage_panel, report) {
                        panel.update(cx, |panel, cx| panel.set_report(report, cx));
                    }
                },
            );
        }
    }

    fn status(&self) -> Option<ScanStatus> {
        Some(self.summary.data.as_ref()?.status)
    }

    fn is_scanning(&self) -> bool {
        self.status() == Some(ScanStatus::Scanning)
    }

    fn is_locked(&self) -> bool {
        let summary = self.summary.data.as_ref();
        summary.is_some_and(|summary| is_remote(summary) || is_read_only(summary))
    }

    fn roots(&self) -> Vec<String> {
        let roots = self.summary.data.iter().flat_map(|summary| &summary.roots);
        roots.map(|root| root.display_path.clone()).collect()
    }

    fn label(&self, cx: &App) -> SharedString {
        let volumes = store(cx).read(cx).shared.volumes.data.clone();
        match self.roots().as_slice() {
            [only] => root_label(only, volumes.as_deref().map(Vec::as_slice)),
            roots => t_count(cx, "scan.locations", roots.len() as u64, &[]),
        }
    }

    /// Catches up with a summary that was just read.
    fn summarized(&mut self, cx: &mut Context<Self>) {
        self.follow_menu(cx);
        let Some(summary) = self.summary.data.clone() else {
            return;
        };
        let scanning = summary.status == ScanStatus::Scanning;
        let ended = self.was_scanning && !scanning;
        let first = self.explorer.is_none() && self.coverage.is_waiting();
        self.was_scanning = scanning;
        if scanning {
            if let Some(progress) = summary.progress.clone() {
                self.show_progress(progress, cx);
            }
            self.tab = Tab::Results;
        } else if self.is_locked() && self.tab == Tab::Cleanup {
            self.tab = Tab::Results;
        }
        if ended {
            self.stopping = false;
            let completed = summary.status == ScanStatus::Complete;
            self.progress
                .update(cx, |progress, cx| progress.end(completed, cx));
            if completed && !cx.reduce_motion() {
                self.completing = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(COMPLETING).await;
                    let _ = this.update(cx, |this, cx| {
                        this.completing = None;
                        cx.notify();
                    });
                }));
            }
        }
        let label = self.label(cx);
        if let Some(explorer) = &self.explorer {
            explorer.update(cx, |explorer, cx| {
                explorer.set_summary(summary.clone(), label, cx);
                if ended {
                    explorer.refresh(cx);
                }
            });
        }
        if ended || (first && !scanning) {
            self.load_cleanup(cx);
            self.load_coverage(cx);
        }
        let wait = if scanning {
            Some(SCANNING_POLL)
        } else {
            (summary.live.enabled && summary.live.state == "pending").then_some(PENDING_POLL)
        };
        self.polling = wait.map(|wait| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |this, cx| this.load_summary(cx));
            })
        });
    }

    fn show_progress(
        &mut self,
        progress: dustbunny_core::scan::ScanProgress,
        cx: &mut Context<Self>,
    ) {
        let used = self.summary.data.as_ref().and_then(|summary| {
            let [root] = summary.roots.as_slice() else {
                return None;
            };
            let volumes = store(cx).read(cx).shared.volumes.data.clone()?;
            let volume = volumes.iter().find(|volume| {
                root.volume_id.as_deref() == Some(volume.id.as_str())
                    || volume.mount == root.display_path
            });
            root.is_volume_root
                .then(|| volume.map(|it| it.used_bytes))?
        });
        self.progress
            .update(cx, |head, cx| head.update(progress, used, cx));
    }

    fn heard(&mut self, event: &Event, cx: &mut Context<Self>) {
        match event {
            Event::ScanProgress { scan_id, progress } if *scan_id == self.id => {
                if self.is_scanning() {
                    self.show_progress(progress.clone(), cx);
                    self.refresh_soon(false, cx);
                }
            }
            Event::ScanSaving { scan_id, .. } | Event::ScanFinished { scan_id, .. }
                if *scan_id == self.id =>
            {
                self.load_summary(cx);
            }
            Event::ScanLive { scan_id, .. } if *scan_id == self.id => {
                self.load_summary(cx);
                self.refresh_soon(true, cx);
            }
            Event::ScanUpdated { scan_id } if *scan_id == self.id => {
                self.load_summary(cx);
                self.refresh_soon(true, cx);
            }
            _ => {}
        }
    }

    /// Reads the explorer again after a pause, so a busy scan is not read for
    /// every change it reports.
    fn refresh_soon(&mut self, everything: bool, cx: &mut Context<Self>) {
        if self.refreshing.is_some() {
            return;
        }
        let costly = self
            .explorer
            .as_ref()
            .is_some_and(|explorer| explorer.read(cx).is_costly());
        let wait = if costly { COSTLY_REFRESH } else { REFRESH };
        self.refreshing = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                this.refreshing = None;
                if let Some(explorer) = &this.explorer {
                    explorer.update(cx, |explorer, cx| {
                        if !explorer.is_busy() {
                            explorer.refresh(cx);
                        }
                    });
                }
                if everything && !this.is_scanning() {
                    this.load_cleanup(cx);
                    this.load_coverage(cx);
                }
            });
        }));
    }

    fn set_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        kept(&self.id, cx, |kept| kept.cleanup_tab = tab == Tab::Cleanup);
        cx.notify();
    }

    fn live(&self) -> Option<Live> {
        let summary = self.summary.data.as_ref()?;
        let can = summary.status == ScanStatus::Complete && !self.is_locked();
        can.then(|| Live::of(&summary.live, true))
    }

    fn set_live(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.switching_live || self.live().is_none() {
            return;
        }
        self.switching_live = true;
        cx.notify();
        let id = self.id.clone();
        call(
            cx,
            move |app| scan_set_live(app, &id, on),
            |this, result, cx| {
                this.switching_live = false;
                match result {
                    Ok(_) => this.load_summary(cx),
                    Err(error) => {
                        this.tell(failed(t(cx, "errors.generic"), error.message), cx);
                    }
                }
                cx.notify();
            },
        );
    }

    fn tell(&self, message: Message, cx: &mut App) {
        self.feedback
            .update(cx, |feedback, cx| feedback.notify(None, message, cx));
    }

    /// The keys of this page, wherever the focus is, but never while typing.
    fn typed(&mut self, event: &KeystrokeEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab == Tab::Cleanup
            && let Some(panel) = self.cleanup_panel.clone()
        {
            panel.update(cx, |panel, cx| panel.typed(event, window, cx));
        }
        let typing = event
            .context_stack
            .iter()
            .any(|context| context.contains("Input"));
        if typing || event.action.is_some() || window.has_active_dialog(cx) {
            return;
        }
        let Some(explorer) = self.explorer.clone() else {
            return;
        };
        let modifiers = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        if modifiers.secondary(cx) && modifiers.shift && key == "c" {
            explorer.update(cx, |explorer, cx| explorer.copy_scope(cx));
            return;
        }
        if modifiers.modified() {
            return;
        }
        match key {
            "s" | "t" => {
                let view = if key == "s" {
                    View::Sunburst
                } else {
                    View::Treemap
                };
                self.show_chart(view, window, cx);
            }
            "l" => {
                self.toggle_live(cx);
            }
            "backspace" => explorer.update(cx, |explorer, cx| {
                if explorer.can_step_up() {
                    explorer.step_up(window, cx);
                }
            }),
            _ => {}
        }
    }

    fn show_chart(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(explorer) = &self.explorer {
            explorer.update(cx, |explorer, cx| explorer.set_view(view, window, cx));
            self.set_tab(Tab::Results, cx);
        }
    }

    fn toggle_live(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live() {
            self.set_live(!is_on(live), cx);
        }
    }

    /// Offers this scan's own commands in the menu bar.
    fn follow_menu(&self, cx: &mut Context<Self>) {
        let menu = ScanMenu {
            chart: self.summary.data.is_some(),
            live: self.live().is_some(),
        };
        store(cx).update(cx, |store, cx| {
            if store.shared.scan_menu != menu {
                store.shared.scan_menu = menu;
                cx.notify();
            }
        });
    }

    fn command(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        run: impl FnOnce(&mut Explorer, &mut Window, &mut Context<Explorer>),
    ) {
        if self.tab == Tab::Results
            && let Some(explorer) = &self.explorer
        {
            explorer.update(cx, |explorer, cx| run(explorer, window, cx));
        }
    }

    fn rescan(&mut self, privileged: bool, window: &mut Window, cx: &mut Context<Self>) {
        let summary = self.summary.data.as_ref();
        if let Some(origin) = summary
            .filter(|it| is_remote(it))
            .map(|it| it.origin.clone())
        {
            return open_origin(&origin, window, cx);
        }
        let request = StartScanRequest {
            roots: self.roots(),
            privileged: privileged.then_some(true),
            ..StartScanRequest::default()
        };
        store(cx).update(cx, |store, cx| store.start(request, cx));
    }

    fn cleanup_failed(&self) -> bool {
        self.cleanup.error.is_some() && self.cleanup.data.is_none()
    }

    /// Only the record of the run is left, not its files.
    fn is_record(&self) -> bool {
        !self.is_locked() && self.status() == Some(ScanStatus::Complete) && self.cleanup_failed()
    }

    fn reclaimable(&self) -> Option<u64> {
        let scan = self.cleanup.data.as_ref()?;
        Some(scan.categories.iter().map(|category| category.bytes).sum())
    }

    fn status_line(
        &self,
        summary: &ScanSummary,
        busy: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = tokens(cx).clone();
        let record = self.is_record();
        let (word, ink) = if busy {
            let key = if summary.awaits_permission {
                "scan.awaitingPermission"
            } else {
                "scan.scanning"
            };
            (t(cx, key), colors.text)
        } else if record {
            (t(cx, "history.recordOnly"), colors.muted)
        } else {
            let failed = summary.status == ScanStatus::Failed;
            let key = match summary.status {
                ScanStatus::Scanning => "scan.scanning",
                ScanStatus::Complete => "scan.complete",
                ScanStatus::Canceled => "scan.canceled",
                ScanStatus::Failed => "scan.failed",
            };
            (
                t(cx, key),
                if failed {
                    colors.negative
                } else {
                    colors.muted
                },
            )
        };
        let word = div()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(6.))
            .text_color(ink)
            .when(busy && summary.awaits_permission, |this| {
                this.debug_selector(|| "scan-awaits".into())
            })
            .when(busy, |this| {
                this.child(div().size(px(6.)).rounded_full().bg(colors.accent))
            })
            .child(word);
        let word = if record {
            let hint = Hint::sentence(t(cx, "history.recordOnlyHint"));
            hinted_text("record-only", word, hint, window, cx).into_any_element()
        } else {
            word.into_any_element()
        };
        let mut parts = vec![word];
        if !busy {
            let unsaved =
                summary.status == ScanStatus::Complete && !summary.saved && summary.error.is_none();
            if unsaved {
                parts.push(
                    div()
                        .flex_row_dir(cx)
                        .items_center()
                        .gap(px(6.))
                        .child(spinner(px(12.), colors.muted))
                        .child(t(cx, "scan.saving"))
                        .into_any_element(),
                );
            }
            let live = match self.live() {
                Some(Live::Degraded) if !record => Some("scan.liveDegraded"),
                Some(Live::Paused) if !record => Some("scan.livePausedStatus"),
                Some(Live::OutOfSync) if !record => Some("scan.outOfSync"),
                _ => None,
            };
            parts.extend(live.map(|key| div().child(t(cx, key)).into_any_element()));
            if let Some(updated) = &summary.live.updated_at {
                let time = ago_of(updated, cx);
                let text = t_with(cx, "scan.lastUpdated", &[("time", &time)]);
                parts.push(div().child(text).into_any_element());
            }
        }
        let tags = [
            (is_remote(summary), "connections.remoteBadge"),
            (is_read_only(summary), "scan.readOnlyVolume"),
        ];
        let tags = tags.into_iter().filter(|(shown, _)| *shown);
        let mut tags = Some(tags.map(|(_, key)| tag(t(cx, key), TagTone::Quiet, cx)));
        let line = div()
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(6.))
            .text_size(FS_META)
            .text_color(colors.muted)
            .whitespace_nowrap();
        parts
            .into_iter()
            .enumerate()
            .fold(line, |line, (index, part)| {
                line.when(index > 0, |line| {
                    line.child(div().text_color(colors.border_strong).child("·"))
                })
                .child(part)
                .children(tags.take().into_iter().flatten())
            })
    }

    fn actions(
        &mut self,
        summary: &Rc<ScanSummary>,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let remote = is_remote(summary);
        let record = self.is_record();
        let mut actions = Vec::new();
        if let Some(live) = self.live().filter(|_| !record && !busy) {
            let this = cx.entity();
            let toggle = Switch::new("live-updates", t(cx, "scan.liveUpdates"), is_on(live))
                .disabled(self.switching_live)
                .on_change(move |on, _, cx| {
                    this.update(cx, |this, cx| this.set_live(on, cx));
                });
            actions.push(
                div()
                    .id("live-switch")
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(8.))
                    .me(px(8.), cx)
                    .text_size(FS_META)
                    .text_color(tokens(cx).muted)
                    .child(t(cx, "scan.liveUpdates"))
                    .child(toggle)
                    .hinted(Hint::sentence(t(cx, "scan.liveUpdatesHint")), None)
                    .into_any_element(),
            );
        }
        let complete = summary.status == ScanStatus::Complete;
        let again = t(
            cx,
            if remote {
                "connections.reconnectTitle"
            } else {
                "scan.rescan"
            },
        );
        let reclaimable = self.reclaimable();
        if busy {
            actions.push(
                Button::new("scan-stop", t(cx, "scan.stop"))
                    .variant(ButtonVariant::DangerGhost)
                    .disabled(self.stopping || !self.is_scanning())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.stopping = true;
                        let id = this.id.clone();
                        call(
                            cx,
                            move |app| scan_cancel(app, &id),
                            |this, _, cx| {
                                this.stopping = false;
                                this.load_summary(cx);
                            },
                        );
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        } else if complete && !self.is_locked() && reclaimable == Some(0) {
            actions.push(
                div()
                    .text_size(FS_META)
                    .text_color(tokens(cx).muted)
                    .child(t(cx, "scan.nothingToClean"))
                    .into_any_element(),
            );
        } else if self.is_locked() || record || !complete {
            actions.push(
                Button::new("scan-again", again.clone())
                    .variant(ButtonVariant::Primary)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.rescan(false, window, cx);
                    }))
                    .into_any_element(),
            );
        } else if self.tab != Tab::Cleanup {
            let label = match reclaimable {
                Some(size) => t_with(cx, "scan.reviewSize", &[("size", &bytes(size))]),
                None => t(cx, "cleanup.review"),
            };
            actions.push(
                Button::new("scan-review", label)
                    .variant(ButtonVariant::Primary)
                    .on_click(cx.listener(|this, _, _, cx| this.set_tab(Tab::Cleanup, cx)))
                    .into_any_element(),
            );
        }
        let this = cx.weak_entity();
        let scanning = self.is_scanning();
        let roots = self.roots();
        actions.push(
            row_menu(
                "scan-more",
                t(cx, "scan.moreActions"),
                false,
                move |cx| menu(&this, &roots, remote, scanning, complete, &again, cx),
                cx,
            )
            .into_any_element(),
        );
        actions
    }

    fn open_root(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        call(
            cx,
            move |_| reveal_path(&path),
            |this, result, cx| {
                if let Err(error) = result {
                    let message = failed(t(cx, "errors.pathMissing"), error.to_string());
                    this.tell(message, cx);
                }
            },
        );
    }

    fn export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.id.clone();
        let focus = self
            .explorer
            .as_ref()
            .and_then(|explorer| explorer.read(cx).scope());
        let write = move |app: &crate::services::Services,
                          choice: crate::components::ExportChoice,
                          path: String| {
            scan_export(
                app,
                &id,
                path,
                ExportOptions {
                    format: choice.format,
                    focus_id: focus.filter(|_| choice.focus_only),
                    max_depth: Some(choice.max_depth),
                    max_rows: None,
                },
            )
        };
        let target = ExportTarget::Scan(focus.is_some());
        crate::features::export::open(target, "dustbunny-scan", write, window, cx);
    }

    fn explorer(
        &mut self,
        summary: &Rc<ScanSummary>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Explorer> {
        if let Some(explorer) = &self.explorer {
            return explorer.clone();
        }
        let (label, feedback) = (self.label(cx), self.feedback.clone());
        let explorer = cx.new(|cx| Explorer::new(summary.clone(), label, feedback, window, cx));
        let subscription =
            cx.subscribe_in(
                &explorer,
                window,
                |this, _, event, window, cx| match event {
                    ExplorerEvent::Removed => {
                        this.load_summary(cx);
                        this.load_cleanup(cx);
                        this.load_coverage(cx);
                    }
                    ExplorerEvent::Focus => cx.notify(),
                    ExplorerEvent::Rescan => this.rescan(false, window, cx),
                },
            );
        self._subscriptions.push(subscription);
        if let Some(report) = self.coverage.data.clone() {
            explorer.update(cx, |explorer, cx| explorer.set_coverage(Some(report), cx));
        }
        if let Some(scan) = &self.cleanup.data {
            let ids = Rc::new(scan.items.iter().map(|item| item.node_id).collect());
            explorer.update(cx, |explorer, cx| explorer.set_reclaimable(ids, cx));
        }
        self.explorer = Some(explorer.clone());
        explorer
    }

    /// Folders this scan was refused that administrator rights may open.
    fn refused_folders(&self) -> u64 {
        let plain = self.summary.data.as_ref().is_some_and(|summary| {
            let meta = summary.meta.as_ref();
            summary.status == ScanStatus::Complete
                && (summary.missed_elevation || meta.is_some_and(|meta| !meta.options.privileged))
        });
        let coverage = self.coverage.data.as_ref();
        coverage
            .filter(|_| plain && !self.is_locked() && !cfg!(target_os = "macos"))
            .map_or(0, |report| report.counts.dirs_denied)
    }

    fn elevation_offer(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let refused = self.refused_folders();
        let hidden = UiState::read(cx).admin_offer_hidden;
        (refused > 0 && !hidden && self.tab == Tab::Results).then(|| {
            let colors = tokens(cx);
            let text = t_count(
                cx,
                "scan.refused",
                refused,
                &[("formatted", &count(refused))],
            );
            div()
                .debug_selector(|| "admin-offer".into())
                .min_w_0()
                .h(px(35.))
                .flex_row_dir(cx)
                .items_center()
                .gap(px(8.))
                .text_size(FS_META)
                .text_color(colors.muted)
                .child(icon("lock-bold", px(14.), colors.muted))
                .child(div().min_w_0().truncate().child(text))
                .child(
                    TextButton::new("admin-rescan", t(cx, "scan.rescanPrivileged"))
                        .on_click(cx.listener(|this, _, window, cx| this.rescan(true, window, cx))),
                )
                .child(
                    div()
                        .debug_selector(|| "admin-offer-close".into())
                        .flex_none()
                        .child(
                            IconButton::new("admin-dismiss", "x-bold", t(cx, "common.dismiss"))
                                .small()
                                .on_click(cx.listener(|_, _, _, cx| {
                                    UiState::change(cx, |state| state.admin_offer_hidden = true);
                                    cx.notify();
                                })),
                        ),
                )
        })
    }

    fn coverage_tab(
        &mut self,
        remote: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(report) = self.coverage.data.clone() {
            let panel = match &self.coverage_panel {
                Some(panel) => panel.clone(),
                None => {
                    let elevates = self.refused_folders() > 0;
                    let panel = cx.new(|cx| CoveragePanel::new(report, remote, elevates, cx));
                    let elevate = cx.subscribe_in(
                        &panel,
                        window,
                        |this, _, _: &RescanAsAdministrator, window, cx| {
                            this.rescan(true, window, cx);
                        },
                    );
                    self._subscriptions.push(elevate);
                    let changed = cx.subscribe(&panel, |this, _, _: &CoverageChanged, cx| {
                        this.load_coverage(cx);
                        store(cx).update(cx, |store, cx| store.load_volumes(cx));
                    });
                    self._subscriptions.push(changed);
                    self.coverage_panel = Some(panel.clone());
                    panel
                }
            };
            return panel.into_any_element();
        }
        if let Some(error) = &self.coverage.error {
            let this = cx.weak_entity();
            return error_state(
                t(cx, "errors.coverage"),
                error.message.clone(),
                cx,
                move |_, cx| {
                    let _ = this.update(cx, |this, cx| this.load_coverage(cx));
                },
            )
            .into_any_element();
        }
        InlineLoading::new(t(cx, "coverage.unavailable")).into_any_element()
    }

    fn body(
        &mut self,
        summary: &Rc<ScanSummary>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match self.tab {
            Tab::Results => self.explorer(summary, window, cx).into_any_element(),
            Tab::Coverage => self.coverage_tab(is_remote(summary), window, cx),
            Tab::History => {
                let (id, roots) = (self.id.clone(), self.roots());
                let panel = self
                    .history
                    .get_or_insert_with(|| cx.new(|cx| HistoryPanel::new(id, roots, cx)));
                panel.clone().into_any_element()
            }
            Tab::Cleanup => {
                let (id, roots) = (self.id.clone(), self.roots());
                if self.cleanup_panel.is_none() {
                    let panel = cx.new(|cx| CleanupPanel::new(id, roots, None, window, cx));
                    let changed = cx.subscribe(
                        &panel,
                        |this, _, _: &crate::features::cleanup::panel::Cleaned, cx| {
                            this.load_summary(cx);
                            this.load_cleanup(cx);
                            this.load_coverage(cx);
                            if let Some(explorer) = &this.explorer {
                                explorer.update(cx, |explorer, cx| explorer.refresh(cx));
                            }
                        },
                    );
                    self._subscriptions.push(changed);
                    self.cleanup_panel = Some(panel);
                }
                let panel = self.cleanup_panel.iter().cloned();
                div().size_full().children(panel).into_any_element()
            }
        }
    }

    fn missing(&self, cx: &mut Context<Self>) -> AnyElement {
        let error = self.summary.error.as_ref();
        let error = error.map_or(String::new(), |error| error.message.clone());
        Page::new(t(cx, "nav.scan"), &self.scroll)
            .child(
                EmptyState::new(t(cx, "scan.notFound"))
                    .illustration(Illustration::Error)
                    .body(error)
                    .large()
                    .action(
                        Button::new("back-home", t(cx, "scan.backHome"))
                            .variant(ButtonVariant::Primary)
                            .on_click(|_, _, cx| go(Go::Home, cx)),
                    )
                    .secondary(
                        TextButton::new("retry", t(cx, "common.retry"))
                            .on_click(cx.listener(|this, _, _, cx| this.load_summary(cx))),
                    ),
            )
            .into_any_element()
    }
}

/// Whether the switch reads as on. A watcher that fell behind is still on.
fn is_on(live: Live) -> bool {
    matches!(live, Live::Watching | Live::Degraded | Live::OutOfSync)
}

type Act = dyn Fn(&mut ScanPage, &mut Window, &mut Context<ScanPage>);

fn menu(
    this: &gpui::WeakEntity<ScanPage>,
    roots: &[String],
    remote: bool,
    scanning: bool,
    complete: bool,
    again: &SharedString,
    cx: &App,
) -> Vec<MenuEntry> {
    let act = |label: SharedString, run: Rc<Act>| {
        let this = this.clone();
        MenuItem::new(label, move |window, cx| {
            let _ = this.update(cx, |this, cx| run(this, window, cx));
        })
    };
    let first = roots.first().map(PathBuf::from).unwrap_or_default();
    let nowhere = roots.is_empty() || remote;
    let mut entries: Vec<MenuEntry> = vec![
        act(
            t(cx, "scan.openRoot"),
            Rc::new(move |this, _, cx| this.open_root(first.clone(), cx)),
        )
        .icon("folder-open-bold")
        .disabled(nowhere)
        .into(),
        act(
            again.clone(),
            Rc::new(|this, window, cx| this.rescan(false, window, cx)),
        )
        .icon("arrows-clockwise-bold")
        .disabled(scanning)
        .into(),
    ];
    if !remote {
        entries.push(
            act(
                t(cx, "scan.rescanPrivileged"),
                Rc::new(|this, window, cx| this.rescan(true, window, cx)),
            )
            .icon("shield-bold")
            .disabled(scanning || roots.is_empty())
            .into(),
        );
    }
    entries.push(
        act(
            t(cx, "export.menuAction"),
            Rc::new(|this, window, cx| this.export(window, cx)),
        )
        .icon("download-simple-bold")
        .disabled(!complete)
        .into(),
    );
    entries
}

impl Render for ScanPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .id("scan-page")
            .size_full()
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ShowSunburst, window, cx| {
                this.show_chart(View::Sunburst, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowTreemap, window, cx| {
                this.show_chart(View::Treemap, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleLive, _, cx| this.toggle_live(cx)))
            .on_action(cx.listener(|this, _: &QuickLook, window, cx| {
                this.command(window, cx, |explorer, window, cx| {
                    let rows = explorer.acted(window);
                    explorer.preview(rows, cx);
                });
            }))
            .on_action(cx.listener(|this, _: &Reveal, window, cx| {
                this.command(window, cx, |explorer, window, cx| {
                    if let Some(row) = explorer.acted(window).into_iter().next() {
                        explorer.reveal(row, cx);
                    }
                });
            }))
            .on_action(cx.listener(|this, _: &CopyPath, window, cx| {
                this.command(window, cx, |explorer, window, cx| {
                    let rows = explorer.acted(window);
                    explorer.copy(rows, cx);
                });
            }))
            .on_action(cx.listener(|this, _: &MoveToTrash, window, cx| {
                this.command(window, cx, |explorer, window, cx| {
                    let rows = explorer.acted(window);
                    explorer.trash(rows, None, window, cx);
                });
            }));
        let Some(summary) = self.summary.data.clone() else {
            return root.child(if self.summary.error.is_some() {
                self.missing(cx)
            } else {
                Page::new(SharedString::default(), &self.scroll)
                    .fill()
                    .child(sr_status(t(cx, "common.loading")))
                    .into_any_element()
            });
        };
        let scanning = self.is_scanning();
        let busy = scanning || self.completing.is_some();
        let locked = self.is_locked();
        let items = Tab::ALL
            .into_iter()
            .filter(|(tab, _)| *tab != Tab::Cleanup || !locked)
            .map(|(tab, name)| {
                TabItem::new(tab, t(cx, &format!("scan.{name}")))
                    .disabled(scanning && tab != Tab::Results)
            });
        let items: Vec<_> = items.collect();
        let this = cx.entity();
        let tabs = Tabs::new(
            "scan-tabs",
            t(cx, "scan.results"),
            self.tab,
            items,
            move |tab, _, cx| this.update(cx, |this, cx| this.set_tab(tab, cx)),
        );
        let status = div()
            .flex_row_dir(cx)
            .items_center()
            .child(self.status_line(&summary, busy, window, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .ms(px(16.), cx)
                    .child(self.progress.clone()),
            );
        let actions = self.actions(&summary, busy, cx);
        let body = self.body(&summary, window, cx);
        let offer = self.elevation_offer(cx);
        let page = Page::new(self.label(cx), &self.scroll)
            .fill()
            .title_hint(self.roots().join(", "))
            .lead(
                IconButton::new("scan-back", "arrow-left-bold", t(cx, "scan.backHome"))
                    .small()
                    .on_click(|_, _, cx| go(Go::Home, cx)),
            )
            .status(status)
            .feedback(&self.feedback);
        let page = actions.into_iter().fold(page, Page::action);
        root.child(
            page.child(
                div()
                    .flex_none()
                    .flex_row_dir(cx)
                    .justify_between()
                    .gap(px(16.))
                    .child(div().flex_none().child(tabs))
                    .children(offer),
            )
            .child(
                div()
                    .id(SharedString::from(format!("scan-panel-{:?}", self.tab)))
                    .flex_1()
                    .min_h_0()
                    .child(body),
            ),
        )
    }
}
