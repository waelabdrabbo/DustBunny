//! The Cleanup page: a sweep of the home folder or one other, then what it
//! found, beside app junk and automation.

use super::automation::AutomationView;
use super::domains::DomainsView;
use super::panel::{CleanupPanel, ScanContext, stage};
use crate::components::{
    Button, ButtonVariant, EmptyState, Feedback, Hint, Hinted as _, Illustration, Segment,
    SegmentedControl, TextButton, chip, illustration,
};
use crate::features::access::AccessNotice;
use crate::features::scan::{is_read_only, scan_share};
use crate::format::{bytes, compact_path, count, duration, ltr, percent};
use crate::i18n::{t, t_count, t_with};
use crate::page::Page;
use crate::services::Event;
use crate::services::scan::{
    ScanSummary, StartScanRequest, scan_cancel, scan_get, scan_release, scan_start,
};
use crate::store::{Loaded, call, failed, load_then, pick, store};
use crate::theme::{FONT_MONO, FS_META, FS_READ, FS_TITLE, MOTION_BASE, tokens};
use dustbunny_core::scan::{ScanProgress, ScanStatus};
use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, Div, Entity, FontWeight, Global, Hsla,
    IntoElement, ParentElement as _, PathBuilder, Pixels, Point, Render, Role, ScrollHandle,
    SharedString, Subscription, Window, canvas, div, fill, linear_color_stop, linear_gradient,
    point, prelude::*, px, relative, size,
};
use gpui_base::LogicalStyledExt as _;
use std::f32::consts::TAU;
use std::rc::Rc;
use std::time::Instant;

const HALO: f32 = 268.;
const RADIUS: f32 = 122.;
/// The part of the ring that turns while there is nothing to measure.
const TURNING: f32 = 0.28;
const TURN: f32 = 1.4;
const PULSE: f32 = 1.8;

/// The page's scan outlives the page, so coming back finds its results.
#[derive(Default)]
struct Swept(Option<String>);

impl Global for Swept {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Smart,
    Domains,
    Automation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    Scanning,
    Failed,
    Canceled,
    Missing,
    ReadOnly,
    Analyzing,
    Error,
    Results,
}

impl Phase {
    fn of(
        started: bool,
        summary: &Loaded<ScanSummary>,
        suggestions: Option<&Loaded<dustbunny_core::cleanup::CleanupScan>>,
    ) -> Self {
        if !started {
            return Self::Idle;
        }
        if summary.error.is_some() {
            return Self::Missing;
        }
        let Some(summary) = &summary.data else {
            return Self::Scanning;
        };
        match summary.status {
            ScanStatus::Scanning => Self::Scanning,
            ScanStatus::Failed => Self::Failed,
            ScanStatus::Canceled => Self::Canceled,
            ScanStatus::Complete if is_read_only(summary) => Self::ReadOnly,
            ScanStatus::Complete => match suggestions {
                Some(found) if found.data.is_some() => Self::Results,
                Some(found) if found.error.is_some() => Self::Error,
                _ => Self::Analyzing,
            },
        }
    }
}

pub struct CleanupPage {
    id: Option<String>,
    tab: Tab,
    summary: Loaded<ScanSummary>,
    progress: Option<ScanProgress>,
    share: f64,
    drawn: f64,
    frame: Option<Instant>,
    /// When the ring appeared, for its fade and its turns.
    ringed: Option<Instant>,
    busy: bool,
    stopping: bool,
    panel: Option<Entity<CleanupPanel>>,
    domains: Entity<DomainsView>,
    automation: Entity<AutomationView>,
    access: Entity<AccessNotice>,
    feedback: Entity<Feedback>,
    scroll: ScrollHandle,
    _panel: Option<Subscription>,
    _subscriptions: [Subscription; 3],
}

impl CleanupPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let id = cx.default_global::<Swept>().0.clone();
        let mut this = Self {
            tab: Tab::Smart,
            summary: Loaded::default(),
            progress: None,
            share: 0.,
            drawn: 0.,
            frame: None,
            ringed: None,
            busy: false,
            stopping: false,
            panel: None,
            // Built now, so its list is ready when its tab is opened.
            domains: cx.new(DomainsView::new),
            automation: cx.new(|cx| AutomationView::new(window, cx)),
            access: cx.new(|cx| AccessNotice::new(false, cx)),
            feedback: cx.new(|_| Feedback::default()),
            scroll: ScrollHandle::new(),
            _panel: None,
            _subscriptions: [
                cx.subscribe_in(&store(cx), window, |this, _, event: &Event, window, cx| {
                    this.heard(event, window, cx);
                }),
                cx.observe(&store(cx), |_, _, cx| cx.notify()),
                cx.observe_keystrokes(|this: &mut Self, event, window, cx| {
                    if this.tab == Tab::Smart
                        && let Some(panel) = this.panel.clone()
                    {
                        panel.update(cx, |panel, cx| panel.typed(event, window, cx));
                    }
                }),
            ],
            id,
        };
        this.load(window, cx);
        this
    }

    fn heard(&mut self, event: &Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::ScanProgress { scan_id, progress } if Some(scan_id) == self.id.as_ref() => {
                self.show(progress.clone(), cx);
            }
            Event::ScanFinished { scan_id, .. } if Some(scan_id) == self.id.as_ref() => {
                self.load(window, cx);
            }
            _ => {}
        }
    }

    fn show(&mut self, progress: ScanProgress, cx: &mut Context<Self>) {
        self.share = scan_share(&progress, None).unwrap_or(0.).max(self.share);
        self.progress = Some(progress);
        cx.notify();
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id.clone() else {
            return;
        };
        let window = window.window_handle();
        load_then(
            self,
            |this| &mut this.summary,
            cx,
            move |app| scan_get(app, &id),
            move |_, cx| {
                let this = cx.weak_entity();
                cx.defer(move |cx| {
                    let _ = window.update(cx, |_, window, cx| {
                        let _ = this.update(cx, |this, cx| this.summarized(window, cx));
                    });
                });
            },
        );
    }

    fn summarized(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(summary), Some(id)) = (self.summary.data.clone(), self.id.clone()) else {
            return;
        };
        if summary.status == ScanStatus::Scanning {
            if let Some(progress) = summary.progress.clone() {
                self.show(progress, cx);
            }
            return;
        }
        self.stopping = false;
        if summary.status != ScanStatus::Complete || is_read_only(&summary) {
            return;
        }
        if self.panel.is_none() {
            let roots = self.custom_root(cx).into_iter().collect();
            let context = Some(self.context(&summary, cx));
            let panel = cx.new(|cx| CleanupPanel::new(id, roots, context, window, cx));
            self._panel = Some(cx.observe(&panel, |_, _, cx| cx.notify()));
            self.panel = Some(panel);
        }
        cx.notify();
    }

    fn roots(&self) -> Vec<String> {
        let summary = self.summary.data.iter();
        summary
            .flat_map(|summary| &summary.roots)
            .map(|root| root.display_path.clone())
            .filter(|root| !root.is_empty())
            .collect()
    }

    fn home(cx: &App) -> Option<String> {
        store(cx).read(cx).shared.home_dir.clone()
    }

    /// The scanned folder when it is one other than home.
    fn custom_root(&self, cx: &App) -> Option<String> {
        let roots = self.roots();
        let [only] = roots.as_slice() else {
            return None;
        };
        (Some(only) != Self::home(cx).as_ref()).then(|| only.clone())
    }

    fn scope(&self, cx: &App) -> SharedString {
        let roots = self.roots().len();
        if roots > 1 {
            return t_with(cx, "cleanup.scopeCount", &[("count", &count(roots as u64))]);
        }
        match self.custom_root(cx) {
            Some(root) => compact_path(&root, 48).into(),
            None => t(cx, "cleanup.homeFolder"),
        }
    }

    fn context(&self, summary: &ScanSummary, cx: &Context<Self>) -> ScanContext {
        let (again, choose) = (cx.weak_entity(), cx.weak_entity());
        ScanContext {
            scope: self.scope(cx),
            root_path: self.roots().join(", "),
            custom_root: self.custom_root(cx).is_some(),
            scanned_at: summary.created_at.clone().unwrap_or_default(),
            total_files: summary.totals.files.into(),
            busy: self.busy,
            on_rescan: Rc::new(move |cx| {
                let _ = again.update(cx, |this, cx| this.rescan(cx));
            }),
            on_choose: Rc::new(move |cx| {
                let _ = choose.update(cx, |this, cx| this.choose(cx));
            }),
        }
    }

    fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        self.busy = busy;
        if let (Some(panel), Some(summary)) = (&self.panel, &self.summary.data) {
            let context = self.context(summary, cx);
            panel.update(cx, |panel, cx| panel.set_context(context, cx));
        }
        cx.notify();
    }

    fn tell(&self, title: &str, text: String, cx: &mut Context<Self>) {
        let message = failed(t(cx, title), text);
        self.feedback
            .update(cx, |feedback, cx| feedback.notify(None, message, cx));
    }

    fn start(&mut self, roots: Vec<String>, cx: &mut Context<Self>) {
        self.set_busy(true, cx);
        let request = StartScanRequest {
            roots,
            include_hidden: Some(true),
            live_updates: Some(false),
            session_only: true,
            ..StartScanRequest::default()
        };
        // The scan is remembered even when the page closes before it answers.
        let page = cx.entity();
        call(
            cx,
            move |app| scan_start(app, request),
            move |this, result, cx| {
                let _ = &page;
                match result {
                    Ok(summary) => this.started(summary, cx),
                    Err(error) => this.tell("errors.scanStart", error.message, cx),
                }
                this.set_busy(false, cx);
            },
        );
    }

    fn started(&mut self, summary: ScanSummary, cx: &mut Context<Self>) {
        let id = summary.id.clone();
        cx.set_global(Swept(Some(id.clone())));
        let previous = self.id.replace(id.clone());
        self.panel = None;
        self._panel = None;
        self.summary.reset();
        self.progress = summary.progress.clone();
        (self.share, self.drawn) = (0., 0.);
        self.stopping = false;
        self.summary.data = Some(Rc::new(summary));
        // It can have ended before its id was known here.
        call(
            cx,
            move |app| {
                if let Some(previous) = previous.filter(|previous| *previous != id) {
                    let _ = scan_release(app, &previous);
                }
                scan_get(app, &id).is_ok_and(|summary| summary.status != ScanStatus::Scanning)
            },
            |this, ended, cx| {
                if ended {
                    this.reload(cx);
                }
            },
        );
    }

    /// `load` from where there is no window at hand.
    fn reload(&mut self, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            let Some(window) = cx.windows().first().copied() else {
                return;
            };
            let _ = window.update(cx, |_, window, cx| {
                let _ = this.update(cx, |this, cx| this.load(window, cx));
            });
        });
    }

    fn start_home(&mut self, cx: &mut Context<Self>) {
        match Self::home(cx) {
            Some(home) if !self.busy => self.start(vec![home], cx),
            Some(_) => {}
            None => self.choose(cx),
        }
    }

    fn rescan(&mut self, cx: &mut Context<Self>) {
        let roots = self.roots();
        if roots.is_empty() {
            self.start_home(cx);
        } else if !self.busy {
            self.start(roots, cx);
        }
    }

    fn choose(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.set_busy(true, cx);
        let picked = pick(t(cx, "cleanup.chooseFolderTitle"), true, cx);
        cx.spawn(async move |this, cx| {
            let picked = picked.await;
            let _ = this.update(cx, |this, cx| {
                this.set_busy(false, cx);
                match picked {
                    Ok(Some(folder)) => this.start(vec![folder.display().to_string()], cx),
                    Ok(None) => {}
                    Err(error) => this.tell("errors.generic", error, cx),
                }
            });
        })
        .detach();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.id.clone() else {
            return;
        };
        self.stopping = true;
        cx.notify();
        call(
            cx,
            move |app| scan_cancel(app, &id),
            |this, result, cx| match result {
                Ok(_) => this.reload(cx),
                Err(error) => {
                    this.stopping = false;
                    this.tell("errors.generic", error.message, cx);
                    cx.notify();
                }
            },
        );
    }

    /// Moves the drawn share towards the real one, a frame at a time.
    fn ease(&mut self, window: &Window, cx: &App) {
        let now = Instant::now();
        let step = self
            .frame
            .replace(now)
            .map_or(0., |last| now.duration_since(last).as_secs_f64().min(0.05));
        self.drawn += (self.share - self.drawn) * (1. - (-5.5 * step).exp());
        if cx.reduce_motion() || (self.share - self.drawn).abs() < 0.0005 {
            self.drawn = self.share;
        }
        if !cx.reduce_motion() {
            window.request_animation_frame();
        }
    }

    fn halo(&mut self, phase: Phase, cx: &App) -> AnyElement {
        let sweep = illustration(Illustration::Sweep, cx);
        let frame = div()
            .id("cleanup-halo")
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(HALO));
        if phase == Phase::Idle {
            self.ringed = None;
            return frame.child(sweep).into_any_element();
        }
        let running = self.ringed.get_or_insert_with(Instant::now).elapsed();
        let running = running.as_secs_f32();
        let still = cx.reduce_motion();
        let opacity = if still {
            1.
        } else {
            (running / MOTION_BASE).min(1.)
        };
        let ring = Ring {
            from: match phase {
                Phase::Analyzing if !still => running / TURN % 1.,
                _ => 0.,
            },
            share: if phase == Phase::Analyzing {
                TURNING
            } else {
                self.drawn.clamp(0., 1.) as f32
            },
            tip: phase == Phase::Scanning && self.drawn > 0.01 && self.drawn < 0.995,
            glow: if still {
                0.22
            } else {
                0.25 - 0.09 * (running / PULSE * TAU).cos()
            },
            track: tokens(cx).track,
            accent: tokens(cx).accent,
            opacity,
        };
        let label = if phase == Phase::Analyzing {
            "cleanup.analyzingTitle"
        } else {
            "scan.progress"
        };
        frame
            .role(Role::ProgressIndicator)
            .aria_label(t(cx, label))
            .when(phase == Phase::Scanning, |this| {
                this.aria_value(percent(self.drawn, 0))
            })
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| ring.paint(bounds, window),
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
            .child(sweep)
            .into_any_element()
    }

    fn idle(&self, cx: &mut Context<Self>) -> Div {
        let colors = tokens(cx).clone();
        let home = Self::home(cx);
        let label = match &home {
            _ if self.busy => "cleanup.starting",
            Some(_) => "cleanup.startScan",
            None => "common.chooseFolder",
        };
        body()
            .child(title(t(cx, "cleanup.startTitle")))
            .child(lede(t(cx, "cleanup.startBody"), cx))
            .children(home.as_ref().map(|home| {
                chip(cx)
                    .max_w_full()
                    .child(
                        div()
                            .text_color(colors.muted)
                            .child(t(cx, "cleanup.scopeLabel")),
                    )
                    .child(
                        div()
                            .id("scope-path")
                            .min_w_0()
                            .truncate()
                            .font_family(FONT_MONO)
                            .text_color(colors.text_soft)
                            .child(ltr(compact_path(home, 48)))
                            .hinted(Hint::value(ltr(home)), None),
                    )
            }))
            .child(
                div()
                    .mt(px(4.))
                    .flex_row_dir(cx)
                    .flex_wrap()
                    .items_center()
                    .justify_center()
                    .gap_x(px(16.))
                    .gap_y(px(8.))
                    .child(
                        Button::new("start-scan", t(cx, label))
                            .variant(ButtonVariant::Primary)
                            .loading(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.start_home(cx))),
                    )
                    .when(home.is_some(), |this| this.child(self.choose_button(cx))),
            )
    }

    fn choose_button(&self, cx: &mut Context<Self>) -> TextButton {
        TextButton::new("choose-folder", t(cx, "common.chooseFolder"))
            .disabled(self.busy)
            .on_click(cx.listener(|this, _, _, cx| this.choose(cx)))
    }

    fn scanning(&self, cx: &mut Context<Self>) -> Div {
        let colors = tokens(cx).clone();
        let stat = |text: SharedString| chip(cx).text_color(colors.text_soft).child(text);
        let progress = self.progress.as_ref();
        let path = progress.map(|progress| progress.current_path.clone());
        let path = match path.filter(|path| !path.is_empty()) {
            Some(path) => ltr(&path).into(),
            None => t(cx, "cleanup.preparing"),
        };
        body()
            .child(
                div()
                    .flex_row_dir(cx)
                    .items_baseline()
                    .justify_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .text_size(FS_TITLE)
                            .line_height(relative(1.1))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(percent(self.drawn, 0)),
                    )
                    .children(progress.map(|progress| {
                        div()
                            .text_size(FS_READ)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.muted)
                            .child(bytes(progress.allocated))
                    })),
            )
            .child(
                div()
                    .max_w(px(440.))
                    .truncate()
                    .text_size(FS_META)
                    .text_color(colors.muted)
                    .font_family(FONT_MONO)
                    .child(path),
            )
            .children(progress.map(|progress| {
                let formatted =
                    |key, total: u64| t_count(cx, key, total, &[("formatted", &count(total))]);
                let speed = count(progress.files_per_sec.max(0.).round() as u64);
                let pace = format!("{} · {speed}/s", duration(progress.elapsed_ms));
                div()
                    .flex_row_dir(cx)
                    .flex_wrap()
                    .justify_center()
                    .gap(px(6.))
                    .child(stat(formatted(
                        "scan.filesScanned",
                        progress.total_files.into(),
                    )))
                    .child(stat(formatted("scan.dirsScanned", progress.dirs_visited)))
                    .child(stat(pace.into()))
                    .when(progress.errors > 0, |this| {
                        let errors = t_count(cx, "scan.errors", progress.errors, &[]);
                        this.child(stat(errors).text_color(colors.warning))
                    })
            }))
            .child(
                div().mt(px(8.)).child(
                    Button::new("stop-scan", t(cx, "scan.stop"))
                        .variant(ButtonVariant::DangerGhost)
                        .loading(self.stopping)
                        .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                ),
            )
    }

    /// The ring with what it is doing below.
    fn sweep(&mut self, phase: Phase, window: &Window, cx: &mut Context<Self>) -> Div {
        if phase == Phase::Idle {
            self.frame = None;
        } else {
            self.ease(window, cx);
        }
        let content = match phase {
            Phase::Idle => self.idle(cx),
            Phase::Scanning => self.scanning(cx),
            _ => body()
                .child(title(t(cx, "cleanup.analyzingTitle")))
                .child(lede(t(cx, "cleanup.analyzingBody"), cx)),
        };
        let named = (phase == Phase::Scanning)
            .then(|| t_with(cx, "cleanup.scanningTitle", &[("scope", &self.scope(cx))]));
        stage(
            div()
                .id("cleanup-sweep")
                .role(Role::Status)
                .when_some(named, |this, name| this.aria_label(name))
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(10.))
                .px(px(24.))
                .py(px(32.))
                .text_center()
                .child(div().mb(px(4.)).child(self.halo(phase, cx)))
                .child(content),
            cx,
        )
    }

    fn setback(&self, phase: Phase, cx: &mut Context<Self>) -> Div {
        let summary = self.summary.data.as_ref();
        let (title, body, detail) = match phase {
            Phase::Failed => (
                "scan.failed",
                "cleanup.failedBody",
                summary.and_then(|summary| summary.error.clone()),
            ),
            Phase::Canceled => ("scan.canceled", "cleanup.canceledBody", None),
            Phase::Missing => ("cleanup.missingTitle", "cleanup.missingBody", None),
            Phase::ReadOnly => ("cleanup.readOnlyTitle", "cleanup.readOnlyBody", None),
            _ => {
                let error = self
                    .panel
                    .as_ref()
                    .and_then(|panel| panel.read(cx).scan.error.as_ref())
                    .map(|error| error.message.clone());
                ("cleanup.errorTitle", "cleanup.errorBody", error)
            }
        };
        let again = |label| {
            Button::new("again", t(cx, label))
                .variant(ButtonVariant::Primary)
                .disabled(self.busy)
        };
        let mut state = EmptyState::new(t(cx, title))
            .illustration(Illustration::Error)
            .body(t(cx, body))
            .large();
        if let Some(detail) = detail {
            state = state.detail(detail);
        }
        let state = match phase {
            Phase::ReadOnly => state.action(
                again("common.chooseFolder")
                    .on_click(cx.listener(|this, _, _, cx| this.choose(cx))),
            ),
            Phase::Error => {
                let loading = self
                    .panel
                    .as_ref()
                    .is_some_and(|panel| panel.read(cx).scan.is_loading());
                state
                    .action(again("common.retry").loading(loading).on_click(cx.listener(
                        |this, _, _, cx| {
                            if let Some(panel) = this.panel.clone() {
                                panel.update(cx, |panel, cx| panel.reload(cx));
                            }
                        },
                    )))
                    .secondary(
                        TextButton::new("start-again", t(cx, "cleanup.startAgain"))
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.rescan(cx))),
                    )
            }
            _ => {
                let label = if phase == Phase::Failed {
                    "common.retry"
                } else {
                    "cleanup.startAgain"
                };
                state
                    .action(again(label).on_click(cx.listener(|this, _, _, cx| this.rescan(cx))))
                    .secondary(self.choose_button(cx))
            }
        };
        stage(state, cx)
    }

    fn smart(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let suggestions = self.panel.as_ref().map(|panel| &panel.read(cx).scan);
        let phase = Phase::of(self.id.is_some(), &self.summary, suggestions);
        match (phase, &self.panel) {
            (Phase::Results, Some(panel)) => panel.clone().into_any_element(),
            (Phase::Idle | Phase::Scanning | Phase::Analyzing, _) => {
                self.sweep(phase, window, cx).into_any_element()
            }
            _ => self.setback(phase, cx).into_any_element(),
        }
    }
}

fn body() -> Div {
    div()
        .w_full()
        .min_h(px(180.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(10.))
}

fn title(text: SharedString) -> impl IntoElement {
    div()
        .id("stage-title")
        .role(Role::Heading)
        .aria_level(2)
        .text_size(FS_TITLE)
        .line_height(relative(1.1))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

fn lede(text: SharedString, cx: &App) -> Div {
    div()
        .max_w(px(424.))
        .text_size(FS_READ)
        .line_height(relative(1.6))
        .text_color(tokens(cx).muted)
        .child(text)
}

#[derive(Clone, Copy)]
struct Ring {
    /// Where the arc starts, in turns clockwise from the top.
    from: f32,
    share: f32,
    tip: bool,
    glow: f32,
    track: Hsla,
    accent: Hsla,
    opacity: f32,
}

impl Ring {
    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let at = |turn: f32| -> Point<Pixels> {
            let angle = turn * TAU;
            bounds.center() + point(px(RADIUS * angle.sin()), px(-RADIUS * angle.cos()))
        };
        let mut arc = |from: f32, share: f32, width: f32, color: gpui::Background| {
            let steps = (share * 128.).ceil().max(1.) as usize;
            let mut path = PathBuilder::stroke(px(width));
            path.move_to(at(from));
            for step in 1..=steps {
                path.line_to(at(from + share * step as f32 / steps as f32));
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        };
        arc(0., 1., 3.5, self.track.opacity(self.opacity).into());
        let accent = self.accent.opacity(self.opacity);
        if self.share > 0. {
            let gradient = linear_gradient(
                135.,
                linear_color_stop(accent.opacity(0.45), 0.),
                linear_color_stop(accent, 1.),
            );
            arc(self.from, self.share, 4.5, gradient);
        }
        if self.tip {
            for (radius, color) in [(10., accent.opacity(self.glow)), (4.25, accent)] {
                let side = px(radius * 2.);
                let corner = at(self.share) - point(px(radius), px(radius));
                let dot = Bounds::new(corner, size(side, side));
                window.paint_quad(fill(dot, color).corner_radii(px(radius)));
            }
        }
    }
}

impl Render for CleanupPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.weak_entity();
        let tabs = [
            (Tab::Smart, "cleanup.tabSmart"),
            (Tab::Domains, "cleanup.tabDomains"),
            (Tab::Automation, "cleanup.tabAutomation"),
        ];
        let switcher = SegmentedControl::new(
            "cleanup-tabs",
            t(cx, "cleanup.viewSwitcherLabel"),
            self.tab,
            tabs.map(|(tab, key)| Segment::new(tab, t(cx, key))),
            move |tab, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.tab = tab;
                    this.scroll = ScrollHandle::new();
                    if tab == Tab::Domains {
                        this.domains.update(cx, |domains, cx| domains.open(cx));
                    }
                    cx.notify();
                });
            },
        );
        let page = Page::new(t(cx, "cleanup.title"), &self.scroll)
            .feedback(&self.feedback)
            .action(switcher);
        match self.tab {
            Tab::Automation => page.fill().child(self.automation.clone()),
            Tab::Domains => page.fill().child(self.domains.clone()),
            Tab::Smart => page
                .fill()
                .child(self.access.clone())
                .child(div().flex_1().min_h_0().child(self.smart(window, cx))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::scan::Totals;
    use dustbunny_core::cleanup::CleanupScan;

    #[test]
    fn a_phase_waits_for_the_scan_then_for_the_suggestions() {
        let mut summary = Loaded::<ScanSummary>::default();
        let mut found = Loaded::<CleanupScan>::default();
        assert_eq!(Phase::of(false, &summary, None), Phase::Idle);
        assert_eq!(Phase::of(true, &summary, None), Phase::Scanning);
        summary.error = Some("gone".to_owned().into());
        assert_eq!(Phase::of(true, &summary, None), Phase::Missing);
        summary.error = None;
        let mut scan = ScanSummary {
            id: String::new(),
            status: ScanStatus::Scanning,
            roots: Vec::new(),
            progress: None,
            totals: Totals {
                logical: 0,
                allocated: 0,
                files: 0,
                dirs: 0,
            },
            meta: None,
            coverage_summary: None,
            error: None,
            error_code: None,
            live: Default::default(),
            saved: false,
            created_at: None,
            origin: Default::default(),
            awaits_permission: false,
            missed_elevation: false,
        };
        for (status, phase) in [
            (ScanStatus::Scanning, Phase::Scanning),
            (ScanStatus::Failed, Phase::Failed),
            (ScanStatus::Canceled, Phase::Canceled),
            (ScanStatus::Complete, Phase::Analyzing),
        ] {
            scan.status = status;
            summary.data = Some(Rc::new(scan.clone()));
            assert_eq!(Phase::of(true, &summary, Some(&found)), phase);
        }
        found.error = Some("no".to_owned().into());
        assert_eq!(Phase::of(true, &summary, Some(&found)), Phase::Error);
    }
}
