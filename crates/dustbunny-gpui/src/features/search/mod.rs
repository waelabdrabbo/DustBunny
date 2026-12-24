//! Search over the app, and in the floating panel: names in the open scan or
//! everything the Dust Index holds, and the commands a person can type.

mod handoff;
pub mod panel;

use crate::components::{
    Button, ButtonVariant, DIALOG_MD, DialogFrame, EmptyState, Feedback, FeedbackPlace, Hint,
    Hinted as _, IconButton, Illustration, InlineLoading, LiveState, MenuItem, Modal, Notice,
    NoticeTone, NoticeVariant, RowMarkSize, SearchField, Segment, SegmentedControl, TagTone,
    TextButton, chip_button, context_menu, control, ease, form_error, icon, inline_feedback, kbd,
    live_mark, open_overlay, progress_bar, retry_action, reveal_label, row_feedback, row_mark,
    size_figure, spinner, tag,
};
use crate::features::scan::scan_share;
use crate::features::settings::{Section, index_is_stale, index_stamp};
use crate::format::{ago_of, bytes, count, ltr, short_name};
use crate::i18n::{t, t_with};
use crate::services::index::{IndexStatus, index_build, index_search};
use crate::services::open::{open_path, reveal_path};
use crate::services::scan::search_scan;
use crate::services::{ApiResult, Services};
use crate::state::{RecentSearch, SearchSource, UiState};
use crate::store::{Loaded, call, copy_paths, failed, load_then, store};
use crate::theme::{FS_BODY, FS_CARD, FS_META, FS_MICRO, MOTION_BASE, RADIUS_MD, tokens};
use dustbunny_core::search::{SearchHit, SearchResponse};
use gpui::{
    AnyElement, App, AppContext as _, Context, Div, Entity, Focusable as _, FontWeight,
    IntoElement, KeystrokeEvent, Pixels, Render, Role, ScrollHandle, SharedString, Stateful,
    Subscription, Task, Window, div, prelude::*, px,
};
use gpui_base::{ElementExt as _, LogicalStyledExt as _, ScrollBounce};
use gpui_component::WindowExt as _;
use gpui_component::input::{InputEvent, InputState};
use gpui_component::scroll::ScrollableElement as _;
use handoff::{COMMANDS, Command, Handoff};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

const EXAMPLES: [&str; 3] = ["report ext:pdf", "type:image size:>5mb", "mtime:<7d log"];
const SETTLE: Duration = Duration::from_millis(180);
const LIMIT: usize = 80;
const PAGE: usize = 5;
const EDGE: Pixels = px(18.);

/// What search opens on.
pub enum Start {
    Fresh,
    Query(String),
    /// The Dust Index, whatever is open.
    Index,
    /// One folder of the open scan.
    Folder(String),
    /// The floating panel, and the tallest it may grow.
    Panel(Pixels),
}

pub fn open(start: Start, window: &mut Window, cx: &mut App) {
    let search = cx.new(|cx| SearchView::new(start, window, cx));
    open_overlay(search.clone(), window, cx);
    window.defer(cx, move |window, cx| {
        search.update(cx, |search, cx| search.focus(window, cx));
    });
}

pub fn open_in(folder: String, window: &mut Window, cx: &mut App) {
    open(Start::Folder(folder), window, cx);
}

pub fn open_index(window: &mut Window, cx: &mut App) {
    open(Start::Index, window, cx);
}

/// The `in:` filter that keeps a search inside one folder.
fn folder_filter(path: &str) -> String {
    format!("in:\"{}\"", path.replace('\\', "\\\\").replace('"', "\\\""))
}

pub struct SearchView {
    /// Runs in the floating panel, on the Dust Index alone.
    panel: Option<Pixels>,
    query: Entity<InputState>,
    /// The typed text once typing paused.
    asked: String,
    settling: Option<Task<()>>,
    source: SearchSource,
    /// The source is the person's choice, so the default leaves it be.
    picked: bool,
    scope: Option<String>,
    results: Loaded<SearchResponse>,
    /// Which scan or index the results came from.
    results_of: Option<String>,
    /// The index build the results came from.
    index_built: Option<String>,
    index_share: f64,
    building: bool,
    active: usize,
    feedback: Entity<Feedback>,
    scroll: ScrollHandle,
    height: Option<Pixels>,
    _subscriptions: [Subscription; 3],
}

impl SearchView {
    pub fn new(start: Start, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (mut panel, mut scope, mut seed, mut hint) = (None, None, String::new(), None);
        match start {
            Start::Fresh => {}
            Start::Query(query) => seed = query,
            Start::Index => hint = Some(SearchSource::Index),
            Start::Folder(folder) => {
                scope = Some(folder);
                hint = Some(SearchSource::Scan);
            }
            Start::Panel(max) => {
                panel = Some(max);
                hint = Some(SearchSource::Index);
            }
        }
        let query = cx.new(|cx| InputState::new(window, cx).default_value(seed.clone()));
        let this = cx.weak_entity();
        let own = window.window_handle();
        let _subscriptions = [
            cx.subscribe(&query, |this: &mut Self, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.typed(cx);
                }
            }),
            cx.observe(&store(cx), |this: &mut Self, _, cx| {
                this.follow(cx);
                cx.notify();
            }),
            cx.intercept_keystrokes(move |event, window, cx| {
                if window.window_handle() == own {
                    let _ = this.update(cx, |this, cx| this.key(event, window, cx));
                }
            }),
        ];
        let mut this = Self {
            panel,
            query,
            asked: seed.trim().to_owned(),
            settling: None,
            source: hint.unwrap_or(SearchSource::Scan),
            picked: hint.is_some(),
            scope,
            results: Loaded::default(),
            results_of: None,
            index_built: None,
            index_share: 0.,
            building: false,
            active: 0,
            feedback: cx.new(|_| Feedback::default()),
            scroll: ScrollHandle::new(),
            height: None,
            _subscriptions,
        };
        this.follow(cx);
        this.fetch(cx);
        this
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.query.update(cx, |query, cx| query.focus(window, cx));
    }

    /// How tall the content is, once it has been drawn.
    pub fn height(&self) -> Option<Pixels> {
        self.height
    }

    fn typed(&mut self, cx: &mut Context<Self>) {
        self.active = 0;
        cx.notify();
        let typed = self.text(cx);
        if typed.is_empty() {
            self.settling = None;
            self.asked = typed;
            return;
        }
        self.settling = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            let _ = this.update(cx, |this, cx| {
                this.asked = this.text(cx);
                this.fetch(cx);
                cx.notify();
            });
        }));
    }

    fn text(&self, cx: &App) -> String {
        self.query.read(cx).value().trim().to_owned()
    }

    /// Catches up with the lists and the index the app shares.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let index = Self::index(cx);
        let ready = index.state == "ready";
        let history_known = store(cx).read(cx).shared.history.data.is_some();
        if !self.picked && self.scan(cx).is_none() && ready && history_known {
            self.set_source(SearchSource::Index, cx);
        }
        self.index_share = match &index.progress {
            Some(progress) if index.state == "building" => scan_share(progress, None)
                .unwrap_or(0.)
                .max(self.index_share),
            _ => 0.,
        };
        if index.built_at != self.index_built {
            self.index_built.clone_from(&index.built_at);
            if self.source == SearchSource::Index {
                self.fetch(cx);
            }
        }
    }

    fn index(cx: &App) -> Rc<IndexStatus> {
        let index = store(cx).read(cx).shared.index.clone();
        index.unwrap_or_else(|| Rc::new(IndexStatus::empty(false)))
    }

    /// The open scan, or the newest one still in memory.
    fn scan(&self, cx: &App) -> Option<String> {
        if self.panel.is_some() {
            return None;
        }
        let shared = &store(cx).read(cx).shared;
        shared.open_scan.clone().or_else(|| {
            let mut history = shared.history.data.iter().flat_map(|list| list.iter());
            let latest = history.find(|entry| entry.available)?;
            Some(latest.meta.id.clone())
        })
    }

    fn place(&self, cx: &App) -> Option<String> {
        match self.source {
            SearchSource::Scan => self.scan(cx),
            SearchSource::Index => (Self::index(cx).state == "ready").then(|| "index".to_owned()),
        }
    }

    fn set_source(&mut self, source: SearchSource, cx: &mut Context<Self>) {
        if self.source != source {
            self.source = source;
            self.active = 0;
            self.fetch(cx);
            cx.notify();
        }
    }

    fn pick_source(&mut self, source: SearchSource, window: &mut Window, cx: &mut Context<Self>) {
        self.picked = true;
        if source == SearchSource::Index {
            self.scope = None;
        }
        self.set_source(source, cx);
        self.focus(window, cx);
    }

    /// The words after `>`, when a command is being typed.
    fn command_text(&self, cx: &App) -> Option<String> {
        let text = self.text(cx);
        Some(text.strip_prefix('>')?.trim().to_lowercase())
    }

    fn commands(&self, cx: &App) -> Vec<&'static Command> {
        let typed = self.command_text(cx);
        let needle = match &typed {
            Some(needle) => needle.clone(),
            None => self.text(cx).to_lowercase(),
        };
        if typed.is_none() && (self.panel.is_some() || needle.chars().count() < 2) {
            return Vec::new();
        }
        let matches = COMMANDS.iter().filter(|command| {
            t(cx, command.key).to_lowercase().contains(&needle)
                || command.keywords.contains(&needle)
        });
        matches
            .take(if typed.is_some() { COMMANDS.len() } else { 3 })
            .collect()
    }

    /// Whether there is something to look for and somewhere to look.
    fn is_asking(&self, cx: &App) -> bool {
        self.command_text(cx).is_none()
            && self.asked.chars().count() >= 2
            && self.place(cx).is_some()
    }

    fn fetch(&mut self, cx: &mut Context<Self>) {
        let place = self.place(cx);
        if place != self.results_of {
            self.results.reset();
            self.results_of.clone_from(&place);
        }
        let Some(place) = place.filter(|_| self.is_asking(cx)) else {
            return;
        };
        let query = match &self.scope {
            Some(folder) if self.source == SearchSource::Scan => {
                format!("{} {}", folder_filter(folder), self.asked)
            }
            _ => self.asked.clone(),
        };
        let of_scan = self.source == SearchSource::Scan;
        let work = move |app: &Services| -> ApiResult<SearchResponse> {
            if of_scan {
                search_scan(app, &place, &query, LIMIT)
            } else {
                index_search(app, query, Some(LIMIT))
            }
        };
        load_then(
            self,
            |this| &mut this.results,
            cx,
            work,
            |this, cx| {
                // An older request that started late can push the newest aside.
                if this.is_superseded() && !this.results.is_loading() {
                    this.fetch(cx);
                }
            },
        );
    }

    fn is_superseded(&self) -> bool {
        let error = self.results.error.as_ref();
        error.is_some_and(|error| error.code == "superseded")
    }

    fn hits(&self, cx: &App) -> &[SearchHit] {
        match &self.results.data {
            Some(found) if self.is_asking(cx) => &found.hits,
            _ => &[],
        }
    }

    fn close(&self, window: &mut Window, cx: &mut App) {
        if self.panel.is_some() {
            panel::hide(cx);
        } else {
            window.close_dialog(cx);
        }
    }

    fn hand_off(&self, handoff: Handoff, window: &mut Window, cx: &mut App) {
        self.close(window, cx);
        if self.panel.is_some() {
            crate::app::show_main(cx);
        }
        crate::app::on_main(cx, move |window, cx| handoff.run(window, cx));
    }

    fn remember(&self, cx: &mut App) {
        let search = RecentSearch {
            query: self.asked.clone(),
            source: self.source,
        };
        UiState::change(cx, |state| state.remember_search(search));
    }

    fn act(&mut self, hit: &SearchHit, reveal: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.remember(cx);
        if !reveal
            && self.source == SearchSource::Scan
            && let Some(scan) = self.scan(cx)
        {
            let node = if hit.is_dir {
                hit.node_id
            } else {
                hit.parent_id
            };
            return self.hand_off(Handoff::Folder { scan, node }, window, cx);
        }
        let (path, slot) = (hit.path.clone(), hit.node_id.to_string());
        let panel = self.panel.is_some();
        call(
            cx,
            move |_| {
                let path = Path::new(&path);
                if reveal {
                    reveal_path(path)
                } else {
                    open_path(path)
                }
            },
            move |this, result, cx| match result {
                Ok(()) if panel => {
                    panel::hide(cx);
                }
                Ok(()) => {}
                Err(error) => {
                    let message = failed(t(cx, "errors.pathMissing"), error.to_string());
                    this.feedback.update(cx, |feedback, cx| {
                        feedback.notify(Some(slot.into()), message, cx);
                    });
                }
            },
        );
    }

    fn key(&mut self, event: &KeystrokeEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.query.focus_handle(cx).is_focused(window) {
            return;
        }
        let modifiers = event.keystroke.modifiers;
        let reveal = modifiers.secondary(cx);
        let key = event.keystroke.key.as_str();
        if modifiers.modified() && !(reveal && key == "enter") {
            return;
        }
        let commands = self.commands(cx);
        let typing_command = self.command_text(cx).is_some();
        let options = if typing_command {
            commands.len()
        } else {
            self.hits(cx).len()
        };
        let last = options.saturating_sub(1);
        self.active = match key {
            "down" => self.active + 1,
            "up" => self.active.saturating_sub(1),
            "home" => 0,
            "end" => last,
            "pagedown" => self.active + PAGE,
            "pageup" => self.active.saturating_sub(PAGE),
            "enter" if options > 0 => {
                let at = self.active.min(last);
                if typing_command {
                    self.hand_off(commands[at].handoff.clone(), window, cx);
                } else {
                    let hit = self.hits(cx)[at].clone();
                    self.act(&hit, reveal, window, cx);
                }
                return cx.stop_propagation();
            }
            "escape" => {
                self.close(window, cx);
                return cx.stop_propagation();
            }
            _ => return,
        }
        .min(last);
        // The first row's count line comes before it.
        self.scroll.scroll_to_item(self.active + 1);
        cx.stop_propagation();
        cx.notify();
    }

    fn build(&mut self, again: bool, cx: &mut Context<Self>) {
        self.building = true;
        cx.notify();
        let roots = again.then(|| {
            let index = Self::index(cx);
            let roots = index.roots.iter();
            roots.map(|root| root.display_path.clone()).collect()
        });
        call(
            cx,
            move |app| index_build(app, roots),
            |this, result, cx| {
                this.building = false;
                match result {
                    Ok(status) => {
                        store(cx).update(cx, |store, cx| store.set_index(status, cx));
                        this.picked = true;
                        this.set_source(SearchSource::Index, cx);
                    }
                    Err(error) => {
                        let message = failed(t(cx, "errors.generic"), error.message);
                        this.feedback
                            .update(cx, |feedback, cx| feedback.notify(None, message, cx));
                    }
                }
                cx.notify();
            },
        );
    }

    fn ask(&mut self, query: impl Into<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
        let query = query.into();
        self.asked = query.trim().to_owned();
        self.settling = None;
        self.active = 0;
        self.query
            .update(cx, |state, cx| state.set_value(query, window, cx));
        self.focus(window, cx);
        self.fetch(cx);
        cx.notify();
    }

    fn ask_again(&mut self, recent: &RecentSearch, window: &mut Window, cx: &mut Context<Self>) {
        let ready = Self::index(cx).state == "ready";
        let has_scan = self.scan(cx).is_some();
        self.source = match recent.source {
            SearchSource::Scan if self.panel.is_some() || (!has_scan && ready) => {
                SearchSource::Index
            }
            SearchSource::Index if self.panel.is_none() && !ready && has_scan => SearchSource::Scan,
            source => source,
        };
        self.picked = true;
        self.ask(recent.query.clone(), window, cx);
    }

    fn placeholder(&self, cx: &App) -> &'static str {
        match self.source {
            SearchSource::Scan
                if self.scan(cx).is_some() || store(cx).read(cx).shared.history.is_waiting() =>
            {
                "search.placeholderScan"
            }
            SearchSource::Scan => "search.placeholderNoScan",
            SearchSource::Index if Self::index(cx).state == "ready" => "search.placeholderIndex",
            SearchSource::Index => "search.placeholderNoIndex",
        }
    }

    /// What the index holds and how fresh it is; opens its settings.
    fn index_note(index: &IndexStatus, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = tokens(cx).clone();
        let files = index.totals.as_ref().map_or(0, |totals| totals.files);
        let held = t_with(
            cx,
            "search.indexedCount",
            &[("files", &count(files.into()))],
        );
        let now = chrono::Local::now().timestamp();
        let (state, ink) = match index.live_state.as_str() {
            "watching" => (Some(t(cx, "search.indexLive")), colors.positive),
            "syncing" => (Some(t(cx, "search.indexSyncing")), colors.accent_text),
            live => (
                index_stamp(index)
                    .filter(|_| live == "out_of_sync" || !index_is_stale(index, now))
                    .map(|stamp| t_with(cx, "search.builtAt", &[("when", &ago_of(stamp, cx))])),
                colors.muted,
            ),
        };
        let status = match &state {
            Some(state) => format!("{held} · {state}"),
            None => held.to_string(),
        };
        let watching = index.live_state == "watching";
        div()
            .id("index-note-hint")
            .flex_none()
            .hinted(Hint::sentence(t(cx, "search.manageIndex")), None)
            .child(
                control("index-note", None, cx)
                    .accessibility_label(t_with(
                        cx,
                        "search.manageIndexStatus",
                        &[("status", &status)],
                    ))
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(4.))
                    .whitespace_nowrap()
                    .text_size(FS_MICRO)
                    .text_color(colors.muted)
                    .hover(|style| style.text_color(colors.text))
                    .child(held)
                    .children(state.map(|state| {
                        div()
                            .flex_row_dir(cx)
                            .items_center()
                            .gap(px(4.))
                            .child("·")
                            .when(watching, |this| {
                                this.child(live_mark(LiveState::Watching, cx))
                            })
                            .child(div().text_color(ink).child(state))
                    }))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.hand_off(Handoff::Settings(Section::Index), window, cx);
                    })),
            )
    }

    fn bar(&self, index: &IndexStatus, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let empty = self.query.read(cx).value().is_empty();
        let trailing = if self.is_asking(cx) && self.results.is_loading() {
            Some(spinner(px(16.), tokens(cx).muted))
        } else if self.source == SearchSource::Index && index.state == "ready" && empty {
            Some(Self::index_note(index, cx).into_any_element())
        } else {
            None
        };
        div()
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .px(EDGE)
            .py(px(15.))
            .child(
                SearchField::new(&self.query, t(cx, "common.search"))
                    .bar()
                    .children(trailing),
            )
    }

    fn sources(&self, index: &IndexStatus, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let latest = store(cx).read(cx).shared.open_scan.is_none() && self.scan(cx).is_some();
        let scan = if latest {
            "search.latestScan"
        } else {
            "search.thisScan"
        };
        let this = cx.weak_entity();
        band(cx)
            .flex_row_dir(cx)
            .items_center()
            .child(SegmentedControl::new(
                "search-source",
                t(cx, "search.launcher"),
                self.source,
                [
                    Segment::new(SearchSource::Scan, t(cx, scan)).icon("scan-bold"),
                    Segment::new(SearchSource::Index, t(cx, "search.allIndexed"))
                        .icon("database-bold")
                        .ready(index.state == "ready"),
                ],
                move |source, window, cx| {
                    let _ = this.update(cx, |this, cx| this.pick_source(source, window, cx));
                },
            ))
    }

    fn scope_row(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let folder = self
            .scope
            .as_ref()
            .filter(|_| self.source == SearchSource::Scan)?;
        let colors = tokens(cx).clone();
        Some(
            div()
                .flex_none()
                .flex_row_dir(cx)
                .items_center()
                .gap(px(6.))
                .px(EDGE)
                .py(px(4.))
                .bg(colors.surface_sunken)
                .text_size(FS_MICRO)
                .text_color(colors.muted)
                .child(icon("folder-bold", px(13.), colors.muted))
                .child(t(cx, "search.scopeIn"))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.text)
                        .child(short_name(folder).to_string()),
                )
                .child(
                    IconButton::new("scope-clear", "x-bold", t(cx, "search.scopeClear"))
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.scope = None;
                            this.fetch(cx);
                            this.focus(window, cx);
                            cx.notify();
                        })),
                ),
        )
    }

    /// What the Dust Index is, while there is none to search.
    fn index_offer(&self, index: &IndexStatus, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = tokens(cx).clone();
        let building = index.state == "building";
        let busy = building || self.building;
        let title = t(
            cx,
            if building {
                "search.indexBuildingTitle"
            } else {
                "search.indexTitle"
            },
        );
        let progress = index
            .progress
            .as_ref()
            .filter(|_| building)
            .map(|progress| {
                let (files, size) = (
                    count(progress.total_files.into()),
                    bytes(progress.allocated),
                );
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .mt(px(10.))
                    .text_size(FS_MICRO)
                    .text_color(colors.muted)
                    .child(progress_bar(
                        "index-progress",
                        self.index_share as f32,
                        title.clone(),
                        cx,
                    ))
                    .child(t_with(
                        cx,
                        "search.indexProgress",
                        &[("files", &files), ("size", &size)],
                    ))
            });
        let error = index.error.as_ref().filter(|_| index.state == "error");
        div()
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(14.))
            .mx(EDGE)
            .my(px(12.))
            .p(px(16.))
            .rounded(RADIUS_MD)
            .bg(colors.surface_sunken)
            .child(icon("database-bold", px(21.), colors.muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(FS_CARD)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title.clone()),
                    )
                    .child(
                        div()
                            .mt(px(4.))
                            .text_size(FS_META)
                            .text_color(colors.muted)
                            .child(t(cx, "search.indexBody")),
                    )
                    .children(progress)
                    .children(error.map(|error| form_error(error.clone(), cx))),
            )
            .child(
                Button::new(
                    "build-index",
                    t(
                        cx,
                        if building {
                            "search.indexing"
                        } else {
                            "search.buildIndex"
                        },
                    ),
                )
                .variant(ButtonVariant::Primary)
                .small()
                .disabled(busy)
                .loading(busy)
                .on_click(cx.listener(|this, _, _, cx| this.build(false, cx))),
            )
    }

    fn stale(&self, index: &IndexStatus, cx: &mut Context<Self>) -> Option<Notice> {
        if !index_is_stale(index, chrono::Local::now().timestamp()) {
            return None;
        }
        let text = if index.live_state == "out_of_sync" {
            t(cx, "search.indexOutOfSync")
        } else {
            let age = ago_of(index_stamp(index).unwrap_or_default(), cx);
            t_with(cx, "search.indexStale", &[("age", &age)])
        };
        Some(
            Notice::new(NoticeVariant::Note, NoticeTone::Warning)
                .icon("warning-bold")
                .body(Some(text))
                .live(Role::Status)
                .child(
                    IconButton::new(
                        "refresh-index",
                        "arrows-clockwise-bold",
                        t(cx, "search.refreshIndex"),
                    )
                    .small()
                    .disabled(self.building || index.live_state == "syncing")
                    .on_click(cx.listener(|this, _, _, cx| this.build(true, cx))),
                ),
        )
    }

    fn command_rows(&self, cx: &mut Context<Self>) -> AnyElement {
        let commands = self.commands(cx);
        let active = self.active.min(commands.len().saturating_sub(1));
        let none = commands.is_empty();
        let ink = tokens(cx).muted;
        let rows: Vec<_> = commands
            .into_iter()
            .enumerate()
            .map(|(at, command)| {
                let label = t(cx, command.key);
                self.row(at, at == active, label.clone(), cx)
                    .text_size(FS_BODY)
                    .child(row_mark(
                        icon(command.icon, px(15.), ink),
                        RowMarkSize::LargeTile,
                        cx,
                    ))
                    .child(div().flex_1().min_w_0().child(label))
                    .child(tag(t(cx, "search.actionBadge"), TagTone::Neutral, cx))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.hand_off(command.handoff.clone(), window, cx);
                    }))
            })
            .collect();
        div()
            .relative()
            .flex_auto()
            .min_h_0()
            .max_h(px(320.))
            .child(ScrollBounce::new(
                "bounce",
                &self.scroll,
                self.list(t(cx, "search.quickActions"))
                    .size_full()
                    .pb(px(8.))
                    .child(meta(cx).child(t(cx, "search.quickActions")))
                    .children(rows)
                    .when(none, |this| {
                        this.child(
                            EmptyState::new(t(cx, "search.noResults"))
                                .illustration(Illustration::SearchEmpty),
                        )
                    }),
            ))
            .vertical_scrollbar(&self.scroll)
            .into_any_element()
    }

    fn list(&self, label: SharedString) -> Stateful<Div> {
        div()
            .id("search-results")
            .role(Role::ListBox)
            .aria_label(label)
            .flex()
            .flex_col()
            .flex_auto()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
    }

    fn row(
        &self,
        at: usize,
        active: bool,
        label: SharedString,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(at)
            .debug_selector(move || format!("search-row-{at}"))
            .role(Role::ListBoxOption)
            .aria_label(label)
            .aria_selected(active)
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(12.))
            .px(EDGE)
            .py(px(8.))
            .when(active, |this| this.bg(tokens(cx).row_hover))
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.active != at {
                    this.active = at;
                    cx.notify();
                }
            }))
    }

    fn hit_row(&self, at: usize, hit: &SearchHit, cx: &mut Context<Self>) -> AnyElement {
        let muted = tokens(cx).muted;
        let (mark, kind) = match hit.kind.as_str() {
            _ if hit.is_dir => ("folder-bold", "search.kindFolder"),
            "dir" => ("file-bold", "search.kindFolder"),
            "symlink" => ("link-bold", "search.kindSymlink"),
            "file" => ("file-bold", "search.kindFile"),
            _ => ("file-bold", "search.kindOther"),
        };
        let (shared, this) = (Rc::new(hit.clone()), cx.weak_entity());
        let clicked = shared.clone();
        let row = self
            .row(at, at == self.active, hit.name.clone().into(), cx)
            .child(row_mark(
                icon(mark, px(15.), muted),
                RowMarkSize::LargeTile,
                cx,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(div().truncate().text_size(FS_BODY).child(hit.name.clone()))
                    .child(
                        div()
                            .truncate()
                            .text_size(FS_MICRO)
                            .text_color(muted)
                            .child(ltr(&hit.path)),
                    ),
            )
            .child(size_figure(
                bytes(hit.allocated),
                Some(t(cx, kind)),
                false,
                cx,
            ))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.act(&clicked, false, window, cx);
            }));
        let menu = context_menu(row, move |cx| {
            let act = |label, reveal| {
                let (this, hit) = (this.clone(), shared.clone());
                MenuItem::new(label, move |window, cx| {
                    let _ = this.update(cx, |this, cx| this.act(&hit, reveal, window, cx));
                })
                .into()
            };
            let path = shared.path.clone();
            vec![
                act(t(cx, "common.open"), false),
                act(reveal_label(cx), true),
                MenuItem::new(t(cx, "shortcuts.copyPath"), move |_, cx| {
                    copy_paths(std::slice::from_ref(&path), cx);
                })
                .into(),
            ]
        });
        div()
            .flex_none()
            .child(menu)
            .children(
                row_feedback(&self.feedback, hit.node_id.to_string().into(), cx)
                    .map(|note| div().px(EDGE).child(note)),
            )
            .into_any_element()
    }

    fn results(&self, index: &IndexStatus, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(error) = &self.results.error
            && !self.is_superseded()
        {
            return Some(
                EmptyState::new(error.message.clone())
                    .illustration(Illustration::Error)
                    .alert()
                    .action(
                        retry_action("retry", false, cx)
                            .on_click(cx.listener(|this, _, _, cx| this.fetch(cx))),
                    )
                    .into_any_element(),
            );
        }
        let Some(found) = self.results.data.clone() else {
            return Some(
                InlineLoading::new(t(cx, "search.searching"))
                    .row()
                    .into_any_element(),
            );
        };
        let total = found.total_matched;
        let matched = if total == 1 {
            t(cx, "search.matchOne")
        } else {
            t_with(cx, "search.matches", &[("count", &count(total as u64))])
        };
        let shown = found.hits.len().to_string();
        let truncated = found
            .truncated
            .then(|| t_with(cx, "search.showingFirst", &[("shown", &shown)]));
        let rows: Vec<_> = found
            .hits
            .iter()
            .enumerate()
            .map(|(at, hit)| self.hit_row(at, hit, cx))
            .collect();
        let none = rows.is_empty() && !self.results.is_loading();
        let elsewhere = self.source == SearchSource::Scan && index.state == "ready";
        Some(
            div()
                .relative()
                .flex_auto()
                .min_h_0()
                .child(ScrollBounce::new(
                    "bounce",
                    &self.scroll,
                    self.list(t(cx, "common.search"))
                        .size_full()
                        .child(
                            meta(cx)
                                .child(format!("{matched} · {} ms", found.took_ms))
                                .children(truncated),
                        )
                        .children(rows)
                        .when(none, |this| {
                            let mut empty = EmptyState::new(t(cx, "search.noResults"))
                                .illustration(Illustration::SearchEmpty)
                                .body(t(cx, "search.noResultsBody"));
                            if elsewhere {
                                empty =
                                    empty.secondary(self.use_index("search.allIndexedInstead", cx));
                            }
                            this.child(empty)
                        }),
                ))
                .vertical_scrollbar(&self.scroll)
                .into_any_element(),
        )
    }

    fn use_index(&self, key: &'static str, cx: &mut Context<Self>) -> TextButton {
        TextButton::new("use-index", t(cx, key)).on_click(cx.listener(|this, _, window, cx| {
            this.pick_source(SearchSource::Index, window, cx);
        }))
    }

    /// What to try before anything is typed.
    fn ideas(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = tokens(cx).muted;
        let heading = |key, cx: &App| {
            div()
                .text_size(FS_META)
                .font_weight(FontWeight::MEDIUM)
                .text_color(muted)
                .child(t(cx, key))
        };
        let head = |cx: &App| {
            div()
                .flex_row_dir(cx)
                .items_center()
                .justify_between()
                .gap(px(12.))
                .mb(px(8.))
        };
        let quick = self.panel.is_none().then(|| {
            div()
                .px(EDGE)
                .py(px(10.))
                .child(
                    head(cx).child(heading("search.quickActions", cx)).child(
                        div()
                            .text_size(FS_MICRO)
                            .text_color(muted)
                            .child(t(cx, "search.commandTip")),
                    ),
                )
                .child(chips(cx).children(COMMANDS[..6].iter().map(|command| {
                    let run = cx.listener(|this, _, window, cx| {
                        this.hand_off(command.handoff.clone(), window, cx);
                    });
                    chip_button(command.key, t(cx, command.key), cx, run)
                })))
        });
        let searches = UiState::read(cx).recent_searches.clone();
        let recent = (!searches.is_empty()).then(|| {
            let clear = TextButton::new("clear-recent", t(cx, "common.clear")).on_click(
                cx.listener(|_, _, _, cx| {
                    UiState::change(cx, |state| state.recent_searches.clear());
                    cx.notify();
                }),
            );
            div()
                .px(EDGE)
                .pt(px(16.))
                .child(
                    head(cx)
                        .child(heading("search.recentTitle", cx))
                        .child(clear),
                )
                .child(chips(cx).children(searches.into_iter().map(|recent| {
                    let query = SharedString::from(recent.query.clone());
                    let ask = cx.listener(move |this, _, window, cx| {
                        this.ask_again(&recent, window, cx);
                    });
                    chip_button(query.clone(), query, cx, ask)
                })))
        });
        let examples = EXAMPLES.map(|example| {
            let ask = cx.listener(move |this, _, window, cx| this.ask(example, window, cx));
            chip_button(example, example, cx, ask)
        });
        div()
            .id("search-ideas")
            .flex()
            .flex_col()
            .flex_auto()
            .min_h_0()
            .overflow_y_scrollbar()
            .children(quick)
            .children(recent)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .p(EDGE)
                    .child(chips(cx).children(examples))
                    .child(
                        div()
                            .text_size(FS_META)
                            .text_color(muted)
                            .child(t(cx, "search.syntax")),
                    ),
            )
            .into_any_element()
    }

    /// The commands that match what is typed, above the files.
    fn command_strip(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let commands = self.commands(cx);
        (!commands.is_empty()).then(|| {
            let label = div()
                .text_size(FS_MICRO)
                .text_color(tokens(cx).muted)
                .child(t(cx, "search.quickActions"));
            band(cx)
                .flex_row_dir(cx)
                .flex_wrap()
                .items_center()
                .child(label)
                .children(commands.into_iter().map(|command| {
                    let run = cx.listener(|this, _, window, cx| {
                        this.hand_off(command.handoff.clone(), window, cx);
                    });
                    chip_button(command.key, t(cx, command.key), cx, run)
                }))
        })
    }

    fn footer(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = tokens(cx).clone();
        let hint = |keys: &[&'static str], label: SharedString| {
            div()
                .flex_row_dir(cx)
                .items_center()
                .gap(px(4.))
                .children(keys.iter().map(|key| kbd(*key, cx)))
                .child(label)
        };
        let secondary = if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl"
        };
        let hints = [
            hint(&["↑", "↓"], t(cx, "shortcuts.navigateResults")),
            hint(&["↵"], t(cx, "shortcuts.openResult")),
            hint(&[secondary, "↵"], reveal_label(cx)),
        ];
        let close = hint(&["esc"], t(cx, "common.close"));
        div()
            .flex_none()
            .flex_row_dir(cx)
            .flex_wrap()
            .gap_x(EDGE)
            .gap_y(px(6.))
            .px(EDGE)
            .py(px(8.))
            .text_size(FS_MICRO)
            .text_color(colors.muted)
            .children(hints)
            .child(
                control("search-close", None, cx)
                    .accessibility_label(t(cx, "common.close"))
                    .hover(|style| style.text_color(colors.text))
                    .child(close)
                    .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
            )
    }

    fn body(&self, index: &IndexStatus, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut body = Vec::new();
        let ready = index.state == "ready";
        let scanned = self.scan(cx).is_some();
        match self.source {
            SearchSource::Index if ready => {
                let stale = self.stale(index, cx);
                body.extend(stale.map(IntoElement::into_any_element));
            }
            SearchSource::Index => body.push(self.index_offer(index, cx).into_any_element()),
            SearchSource::Scan if !scanned && !store(cx).read(cx).shared.history.is_waiting() => {
                body.push(
                    EmptyState::new(t(cx, "search.noScanTitle"))
                        .illustration(Illustration::SearchEmpty)
                        .body(t(cx, "search.noScanBody"))
                        .large()
                        .action(
                            Button::new("search-index", t(cx, "search.searchIndexInstead"))
                                .variant(ButtonVariant::Primary)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.pick_source(SearchSource::Index, window, cx);
                                })),
                        )
                        .into_any_element(),
                );
            }
            SearchSource::Scan => {}
        }
        if self.command_text(cx).is_some() {
            body.push(self.command_rows(cx));
            return body;
        }
        match self.asked.chars().count() {
            0 if self.place(cx).is_some() => body.push(self.ideas(cx)),
            1 => body.push(
                div()
                    .flex_none()
                    .px(EDGE)
                    .py(px(12.))
                    .text_size(FS_MICRO)
                    .text_color(tokens(cx).muted)
                    .child(t(cx, "search.typeAtLeast"))
                    .into_any_element(),
            ),
            _ => {}
        }
        body.extend(self.command_strip(cx).map(IntoElement::into_any_element));
        if self.is_asking(cx) {
            body.extend(self.results(index, cx));
        }
        body
    }
}

/// A row of controls under the search bar.
fn band(_: &App) -> Div {
    div().flex_none().gap(px(8.)).px(EDGE).py(px(8.))
}

fn chips(cx: &App) -> Div {
    div().flex_row_dir(cx).flex_wrap().gap(px(6.))
}

/// The quiet line of counts over a list.
fn meta(cx: &App) -> Div {
    div()
        .flex_none()
        .flex_row_dir(cx)
        .justify_between()
        .gap(px(12.))
        .px(EDGE)
        .py(px(8.))
        .text_size(FS_MICRO)
        .text_color(tokens(cx).muted)
}

fn overlay_max(window: &Window) -> Pixels {
    window.viewport_size().height * 0.74
}

impl Modal for SearchView {
    fn frame(&self, window: &Window, cx: &App) -> DialogFrame {
        DialogFrame {
            bare: true,
            flush: true,
            width: DIALOG_MD,
            top: Some(window.viewport_size().height * 0.11),
            ..DialogFrame::new(t(cx, "search.launcher"))
        }
    }
}

impl Render for SearchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let placeholder = t(cx, self.placeholder(cx));
        if *self.query.read(cx).presentation().placeholder() != placeholder {
            self.query.update(cx, |query, cx| {
                query.set_placeholder(placeholder, window, cx);
            });
        }
        let index = Self::index(cx);
        let this = cx.weak_entity();
        let body = self.body(&index, cx);
        let content = div()
            .flex_none()
            .w_full()
            .flex()
            .flex_col()
            .max_h(self.panel.unwrap_or_else(|| overlay_max(window)))
            .overflow_hidden()
            .on_prepaint(move |bounds, window, cx| {
                let height = Some(bounds.size.height);
                window.defer(cx, move |_, cx| {
                    let _ = this.update(cx, |this, cx| {
                        if this.height != height {
                            this.height = height;
                            cx.notify();
                        }
                    });
                });
            })
            .child(self.bar(&index, cx))
            .when(self.panel.is_none(), |this| {
                this.child(self.sources(&index, cx))
            })
            .children(
                inline_feedback(&self.feedback, None, FeedbackPlace::Section, cx)
                    .map(|note| div().flex_none().px(EDGE).child(note)),
            )
            .children(self.scope_row(cx))
            .children(body)
            .child(self.footer(cx));
        let grown = self.height.filter(|_| self.panel.is_none()).map(|height| {
            gpui_base::motion::transition(
                "search-height",
                f32::from(height),
                ease(MOTION_BASE),
                window,
                cx,
            )
        });
        div()
            .id("search")
            .role(Role::Search)
            .aria_description(t(cx, "search.description"))
            .w_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .when_some(grown, |this, height| this.h(px(height)))
            .child(content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_with_quotes_stays_one_filter() {
        assert_eq!(folder_filter(r#"C:\My "docs""#), r#"in:"C:\\My \"docs\"""#);
    }
}
