//! The Results tab: one scan as a chart with a list beside it, or as a table
//! or columns. This file holds its state and works out what each view shows.

use super::carry::Carry;
use super::filter::{SETTLE, filter_tree, parse};
use super::groups::{
    FILTER_MORE, Folded, Frame, HIDDEN, extension_nodes, filtered_rows, group_node, hidden_node,
    node_row, page_limit, row_node,
};
use super::selection::Selection;
use crate::charts::lenses::{Lens, LensIndex};
use crate::charts::{Chart, ChartEvent, ChartInput, Kind, Metric, SYNTHETIC, colors};
use crate::components::{Feedback, ListNav};
use crate::format::count;
use crate::i18n::{t, t_with};
use crate::services::scan::{
    ChildrenPage, LayoutNode, LayoutResponse, NodeRow, ScanSummary, scan_children,
    scan_children_filtered, scan_filter, scan_get_extension_files, scan_get_extensions,
    scan_layout,
};
use crate::services::{ApiResult, Services};
use crate::state::{Sort, SortField, UiState};
use crate::store::{Loaded, load_then, settings};
use crate::theme::is_light;
use dustbunny_core::coverage::CoverageReport;
use dustbunny_core::filetypes::{ExtensionBreakdown, ExtensionStat};
use dustbunny_core::filter::{FilterClause, FilterMetric, FilterResponse};
use dustbunny_core::scan::ScanStatus;
pub use dustbunny_core::settings::ChartKind as View;
use dustbunny_core::settings::ChartMetric;
use dustbunny_core::tree::{ChildSort, NodeId};
use gpui::{
    App, AppContext as _, Bounds, Context, Entity, EventEmitter, Global, Hsla, Pixels,
    ScrollHandle, SharedString, Subscription, Task, UniformListScrollHandle, Window,
};
use gpui_component::input::{InputEvent, InputState};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

/// The rows one read may return.
const PAGE: usize = 500;
const FILTER_HITS: usize = 1000;
const EXTENSIONS: usize = 500;
const FILES_STEP: usize = 100;
const ROWS_FIRST: usize = 120;
const ROWS_STEP: usize = 200;
/// Where the services number the extension groups of a layout.
const EXTENSION: NodeId = 0x7000_0000;

pub fn is_list(view: View) -> bool {
    matches!(view, View::Table | View::Columns)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Items,
    Types,
}

/// How charts are drawn while the app runs; the settings hold the defaults.
#[derive(Clone, Copy)]
pub struct ChartPrefs {
    pub view: View,
    pub depth: u32,
    pub max_children: u32,
    pub metric: Metric,
}

impl Global for ChartPrefs {}

impl ChartPrefs {
    /// Draws every scan in this view from now on.
    pub fn show(view: View, cx: &mut App) {
        let prefs = Self {
            view,
            ..Self::read(cx)
        };
        cx.set_global(prefs);
    }

    /// Has every open chart draw itself again.
    pub fn redraw(cx: &mut App) {
        let prefs = Self::read(cx);
        cx.set_global(prefs);
    }

    pub fn read(cx: &mut App) -> Self {
        if let Some(prefs) = cx.try_global::<Self>() {
            return *prefs;
        }
        let saved = settings(cx);
        let prefs = Self {
            view: saved.chart,
            depth: saved.chart_depth,
            max_children: saved.chart_max_children,
            metric: match saved.chart_metric {
                ChartMetric::Allocated => Metric::Allocated,
                ChartMetric::Logical => Metric::Logical,
            },
        };
        cx.set_global(prefs);
        prefs
    }
}

/// What stays with a scan while other pages are open.
#[derive(Clone, Default)]
pub struct Kept {
    pub focus: Option<NodeId>,
    pub cleanup_tab: bool,
    pub queue: Vec<Arc<NodeRow>>,
}

#[derive(Default)]
struct KeptScans(HashMap<String, Kept>);

impl Global for KeptScans {}

pub fn kept<R>(scan: &str, cx: &mut App, change: impl FnOnce(&mut Kept) -> R) -> R {
    let scans = &mut cx.default_global::<KeptScans>().0;
    change(scans.entry(scan.to_owned()).or_default())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Entry,
    Extension,
    Hidden,
    /// The entries folded away below the last row.
    More,
}

pub fn line_kind(id: NodeId) -> LineKind {
    match id {
        _ if id == HIDDEN => LineKind::Hidden,
        SYNTHETIC.. => LineKind::More,
        EXTENSION.. => LineKind::Extension,
        _ => LineKind::Entry,
    }
}

/// What a click deep in the chart wants once the folder it is in has loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Awaited {
    Select(NodeId),
    Group { folder: NodeId, frame: Frame },
}

/// The entries a folder's chart folds into its last shape.
fn remainder(folder: &LayoutNode) -> Option<Frame> {
    let more = folder.children.iter().find(|child| child.is_other)?;
    let real = folder
        .children
        .iter()
        .filter(|child| !child.is_other && line_kind(child.id) != LineKind::Hidden);
    Some(Frame {
        offset: real.count(),
        count: more.other_count,
        allocated: more.allocated,
        size: more.size,
    })
}

fn find_node(node: &LayoutNode, id: NodeId) -> Option<&LayoutNode> {
    if node.id == id {
        return Some(node);
    }
    node.children.iter().find_map(|child| find_node(child, id))
}

/// One row of whichever list is showing.
#[derive(Clone)]
pub struct Line {
    pub row: Arc<NodeRow>,
    pub depth: usize,
    /// What the row's share is of.
    pub total: u64,
    pub expandable: bool,
}

/// One folder or extension in the columns view.
#[derive(Clone)]
pub struct Column {
    pub title: SharedString,
    pub lines: Rc<Vec<Line>>,
}

/// A layout with its first level as rows, which carry paths.
pub struct Laid {
    pub layout: LayoutResponse,
    rows: Vec<Arc<NodeRow>>,
}

type LayoutKey = (Option<NodeId>, u32, u32, Metric, Option<String>, bool, u64);
type PageKey = (NodeId, usize, usize, SortField, String, Metric, u64);
type FilesKey = (NodeId, String, usize, SortField, String, Metric, u64);
type Listing = (u64, Rc<Vec<Arc<NodeRow>>>);

pub struct FilesPage {
    pub allocated: u64,
    pub logical: u64,
    pub has_more: bool,
    rows: Vec<Arc<NodeRow>>,
}

pub enum ExplorerEvent {
    /// Entries left the disk, so everything measured about the scan is stale.
    Removed,
    /// The chosen folder changed, which decides what an export covers.
    Focus,
    Rescan,
}

impl EventEmitter<ExplorerEvent> for Explorer {}

pub struct Explorer {
    pub(super) scan: String,
    pub(super) summary: Rc<ScanSummary>,
    pub(super) label: SharedString,
    pub(super) remote: bool,
    pub(super) read_only: bool,

    pub(super) focus: Option<NodeId>,
    pub(super) hidden_open: bool,
    pub(super) ext: Option<String>,
    pub(super) groups: Vec<Frame>,
    pub(super) pane: Pane,
    pub(super) prefs: ChartPrefs,

    pub(super) layout: Loaded<Laid>,
    layout_key: Option<LayoutKey>,
    pub(super) page: Loaded<ChildrenPage>,
    page_key: Option<PageKey>,
    pub(super) entries: Loaded<ExtensionBreakdown>,
    entries_key: Option<(NodeId, Metric, u64)>,
    pub(super) files: Loaded<FilesPage>,
    files_key: Option<FilesKey>,
    pub(super) hits: Loaded<FilterResponse>,
    hits_key: Option<(NodeId, String, Metric, u64)>,
    listings: HashMap<NodeId, Listing>,
    /// The epoch each listing was last asked for.
    listing_asked: HashMap<NodeId, u64>,
    /// Bumped to read everything again.
    epoch: u64,

    pub(super) coverage: Option<Rc<CoverageReport>>,
    pub(super) hidden: Option<Rc<LayoutNode>>,
    pub(super) reclaimable: Rc<HashSet<NodeId>>,

    /// The filter of the list beside the chart, or of the list views.
    pub(super) filter: Entity<InputState>,
    pub(super) clauses: Vec<FilterClause>,
    pub(super) expression: String,
    settling: Option<Task<()>>,
    pub(super) limit: usize,
    pub(super) fit: Option<usize>,

    pub(super) chart: Entity<Chart>,
    pub(super) shown: Option<Rc<LayoutNode>>,
    pub(super) matched: Option<u64>,
    pub(super) lines: Rc<Vec<Line>>,
    swatches: Option<(bool, Lens, HashMap<NodeId, Hsla>)>,

    pub(super) expanded: HashSet<NodeId>,
    pub(super) trail: Vec<NodeId>,
    pub(super) columns: Vec<Column>,
    /// The column the selection belongs to.
    pub(super) column: usize,
    /// A column to focus once its rows arrive.
    pub(super) focus_column: Option<usize>,

    pub(super) selection: Selection,
    pub(super) awaited: Option<Awaited>,
    pub(super) hovered: Option<NodeId>,
    pub(super) nav: ListNav,
    pub(super) column_nav: Vec<ListNav>,
    pub(super) list_scroll: ScrollHandle,
    pub(super) table_scroll: UniformListScrollHandle,
    pub(super) columns_scroll: ScrollHandle,

    pub(super) carry: Option<Carry>,
    pub(super) tray: Bounds<Pixels>,
    pub(super) collector: super::carry::Collector,
    pub(super) width: f32,
    /// The room the trail has, for folding its middle.
    pub(super) trail_width: f32,

    /// Messages about one row, by its id.
    pub(super) rows: Entity<Feedback>,
    pub(super) feedback: Entity<Feedback>,
    _subscriptions: Vec<Subscription>,
}

fn child_sort(field: SortField, metric: Metric) -> ChildSort {
    match field {
        SortField::Name => ChildSort::NameAsc,
        SortField::Mtime => ChildSort::MtimeDesc,
        _ if metric.logical() => ChildSort::SizeDesc,
        _ => ChildSort::AllocatedDesc,
    }
}

fn file_sort(field: SortField) -> &'static str {
    match field {
        SortField::Name => "name",
        SortField::Mtime => "mtime",
        _ => "size",
    }
}

fn filter_metric(metric: Metric) -> FilterMetric {
    if metric.logical() {
        FilterMetric::Logical
    } else {
        FilterMetric::Allocated
    }
}

pub fn row_bytes(row: &NodeRow, metric: Metric) -> u64 {
    if metric.logical() {
        row.size
    } else {
        row.allocated
    }
}

fn real_children(node: &LayoutNode) -> usize {
    node.children.iter().filter(|child| !child.is_other).count()
}

fn file_row(file: dustbunny_core::filetypes::ExtensionFileRow) -> Arc<NodeRow> {
    Arc::new(NodeRow {
        id: file.id,
        name: file.name,
        path: file.path,
        kind: "file",
        size: file.size,
        allocated: file.allocated,
        mtime: file.mtime,
        file_count: 1,
        flags: 0,
        is_dir: false,
    })
}

fn all_children(app: &Services, scan: &str, node: NodeId) -> ApiResult<Vec<Arc<NodeRow>>> {
    let mut rows = Vec::new();
    loop {
        let sort = ChildSort::AllocatedDesc;
        let page = scan_children(app, scan, node, sort, rows.len(), PAGE, None)?;
        let more = page.has_more && !page.rows.is_empty();
        rows.extend(page.rows.into_iter().map(Arc::new));
        if !more {
            return Ok(rows);
        }
    }
}

fn all_files(app: &Services, scan: &str, node: NodeId, ext: &str) -> ApiResult<Vec<Arc<NodeRow>>> {
    let mut rows = Vec::new();
    loop {
        let (focus, ext) = (Some(node), ext.to_owned());
        let page =
            scan_get_extension_files(app, scan, focus, ext, "size", false, rows.len(), PAGE, None)?;
        let more = page.has_more && !page.rows.is_empty();
        rows.extend(page.rows.into_iter().map(file_row));
        if !more {
            return Ok(rows);
        }
    }
}

pub fn sort_rows(rows: &mut [Arc<NodeRow>], sort: Sort, metric: Metric) {
    rows.sort_by(|a, b| {
        let order = match sort.field {
            SortField::Size => row_bytes(a, metric).cmp(&row_bytes(b, metric)),
            SortField::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            SortField::Items => {
                let items = |row: &NodeRow| if row.is_dir { row.file_count } else { 0 };
                items(a).cmp(&items(b))
            }
            SortField::Mtime => a.mtime.cmp(&b.mtime),
        };
        if sort.desc { order.reverse() } else { order }
    });
}

impl Explorer {
    pub fn new(
        summary: Rc<ScanSummary>,
        label: SharedString,
        feedback: Entity<Feedback>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let scan = summary.id.clone();
        let filter = cx.new(|cx| InputState::new(window, cx));
        let chart = cx.new(Chart::new);
        let subscriptions = vec![
            cx.subscribe(&filter, |this: &mut Self, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.typed(cx);
                }
            }),
            cx.observe_global_in::<ChartPrefs>(window, |this, window, cx| {
                let view = ChartPrefs::read(cx).view;
                this.set_view(view, window, cx);
                this.rebuild(cx);
                cx.notify();
            }),
            cx.subscribe_in(&chart, window, |this, _, event: &ChartEvent, window, cx| {
                this.chart_event(event, window, cx);
            }),
        ];
        let mut this = Self {
            focus: kept(&scan, cx, |kept| kept.focus),
            remote: false,
            read_only: false,
            label,
            summary,
            hidden_open: false,
            ext: None,
            groups: Vec::new(),
            pane: Pane::Items,
            prefs: ChartPrefs::read(cx),
            layout: Loaded::default(),
            layout_key: None,
            page: Loaded::default(),
            page_key: None,
            entries: Loaded::default(),
            entries_key: None,
            files: Loaded::default(),
            files_key: None,
            hits: Loaded::default(),
            hits_key: None,
            listings: HashMap::new(),
            listing_asked: HashMap::new(),
            epoch: 0,
            coverage: None,
            hidden: None,
            reclaimable: Rc::default(),
            filter,
            clauses: Vec::new(),
            expression: String::new(),
            settling: None,
            limit: ROWS_FIRST,
            fit: None,
            chart,
            shown: None,
            matched: None,
            lines: Rc::default(),
            swatches: None,
            expanded: HashSet::new(),
            trail: Vec::new(),
            columns: Vec::new(),
            column: 0,
            focus_column: None,
            selection: Selection::default(),
            awaited: None,
            hovered: None,
            nav: ListNav::default(),
            column_nav: Vec::new(),
            list_scroll: ScrollHandle::new(),
            table_scroll: UniformListScrollHandle::new(),
            columns_scroll: ScrollHandle::new(),
            carry: None,
            tray: Bounds::default(),
            collector: super::carry::Collector::of(settings(cx).delete_mode),
            width: UiState::read(cx).inspector_width.unwrap_or(340.),
            trail_width: 0.,
            rows: cx.new(|_| Feedback::default()),
            feedback,
            _subscriptions: subscriptions,
            scan,
        };
        this.place();
        this.name_filter(window, cx);
        this.fetch(cx);
        this
    }

    fn place(&mut self) {
        self.remote = is_remote(&self.summary);
        self.read_only = is_read_only(&self.summary);
    }

    pub fn is_locked(&self) -> bool {
        self.remote || self.read_only
    }

    /// The scan has nothing to show so far, or its results are still on the way.
    pub(super) fn is_unfilled(&self) -> bool {
        self.expression.is_empty()
            && self.layout.error.is_none()
            && (self.is_scanning() || self.is_at_root() && self.summary.totals.files > 0)
    }

    pub fn is_scanning(&self) -> bool {
        self.summary.status == ScanStatus::Scanning
    }

    pub fn set_summary(
        &mut self,
        summary: Rc<ScanSummary>,
        label: SharedString,
        cx: &mut Context<Self>,
    ) {
        self.summary = summary;
        self.label = label;
        self.place();
        self.rebuild(cx);
        cx.notify();
    }

    pub fn set_coverage(&mut self, coverage: Option<Rc<CoverageReport>>, cx: &mut Context<Self>) {
        self.hidden = coverage
            .as_ref()
            .and_then(|report| hidden_node(&report.hidden, cx))
            .map(Rc::new);
        self.hidden_open &= self.hidden.is_some();
        self.coverage = coverage;
        self.rebuild(cx);
        cx.notify();
    }

    pub fn set_reclaimable(&mut self, ids: Rc<HashSet<NodeId>>, cx: &mut Context<Self>) {
        self.reclaimable = ids;
        self.rebuild(cx);
        cx.notify();
    }

    /// Reads the scan again, keeping what is on screen until the answers come.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.epoch += 1;
        self.fetch(cx);
    }

    pub(super) fn is_list(&self) -> bool {
        is_list(self.prefs.view)
    }

    pub fn is_busy(&self) -> bool {
        self.layout.is_loading() || self.page.is_loading() || self.entries.is_loading()
    }

    /// The grouped layout and full lists cost a walk of the whole folder.
    pub fn is_costly(&self) -> bool {
        self.is_list() || self.pane == Pane::Types
    }

    pub(super) fn lens(&self, cx: &App) -> Lens {
        match UiState::read(cx).lens {
            Lens::Reclaimable if self.is_locked() => Lens::Structure,
            lens => lens,
        }
    }

    pub(super) fn sort_field(&self, cx: &App) -> SortField {
        UiState::read(cx).child_sort
    }

    pub(super) fn focus_id(&self) -> Option<NodeId> {
        Some(self.layout.data.as_ref()?.layout.focus.id)
    }

    /// The id an export and a rescan scope to.
    pub fn scope(&self) -> Option<NodeId> {
        self.focus
    }

    pub(super) fn is_at_root(&self) -> bool {
        !self.hidden_open
            && self
                .layout
                .data
                .as_ref()
                .is_none_or(|laid| laid.layout.ancestors.is_empty() && self.focus.is_none())
    }

    fn slots(&self) -> usize {
        self.fit.unwrap_or(self.prefs.max_children as usize)
    }

    pub(super) fn entry(&self, id: NodeId) -> Option<&ExtensionStat> {
        let entries = &self.entries.data.as_ref()?.entries;
        entries.get(id.checked_sub(EXTENSION)? as usize)
    }

    pub(super) fn ext_label(ext: &str, cx: &App) -> SharedString {
        if ext.is_empty() {
            t(cx, "extensions.noExtension")
        } else {
            format!(".{ext}").into()
        }
    }

    /// Asks for whatever the state now needs and has not been asked for.
    pub(super) fn fetch(&mut self, cx: &mut Context<Self>) {
        let (scan, epoch) = (self.scan.clone(), self.epoch);
        let ChartPrefs {
            depth,
            max_children,
            metric,
            ..
        } = self.prefs;
        let is_list = self.is_list();
        let by_ext = self.pane == Pane::Types && self.ext.is_none() && !is_list;
        let ext = self.ext.clone().filter(|_| !is_list);
        let most = if is_list {
            max_children
        } else {
            self.fit.map_or(max_children, |fit| fit as u32)
        };
        let key = (self.focus, depth, most, metric, ext.clone(), by_ext, epoch);
        if self.layout_key.as_ref() != Some(&key) {
            self.layout_key = Some(key);
            let (scan, focus) = (scan.clone(), self.focus);
            load_then(
                self,
                |this| &mut this.layout,
                cx,
                move |app| {
                    let by_logical = metric.logical();
                    let ext = ext.as_deref();
                    let layout =
                        scan_layout(app, &scan, focus, depth, most, by_logical, ext, by_ext)?;
                    let shown = real_children(&layout.focus);
                    let rows = if ext.is_some() || by_ext || is_list || shown == 0 {
                        Vec::new()
                    } else {
                        let sort = child_sort(SortField::Size, metric);
                        scan_children(app, &scan, layout.focus.id, sort, 0, shown, None)?.rows
                    };
                    let rows = rows.into_iter().map(Arc::new).collect();
                    Ok(Laid { layout, rows })
                },
                Self::landed,
            );
        }
        let Some(node) = self.focus_id() else {
            return;
        };
        self.fetch_page(node, cx);
        if self.pane == Pane::Types {
            let key = (node, metric, epoch);
            if self.entries_key != Some(key) {
                self.entries_key = Some(key);
                let scan = scan.clone();
                load_then(
                    self,
                    |this| &mut this.entries,
                    cx,
                    move |app| {
                        scan_get_extensions(app, &scan, Some(node), metric.logical(), EXTENSIONS)
                    },
                    Self::answered,
                );
            }
        }
        if let (Some(ext), false) = (self.ext.clone(), is_list) {
            self.fetch_files(node, ext, cx);
        }
        if is_list {
            self.fetch_lists(node, cx);
        }
    }

    /// The rows the layout does not list: a remainder's page, another order,
    /// or what a filter matches.
    fn fetch_page(&mut self, node: NodeId, cx: &mut Context<Self>) {
        let metric = self.prefs.metric;
        let sort = self.sort_field(cx);
        let plain = self.expression.is_empty();
        let wanted = self.pane == Pane::Items && self.ext.is_none() && !self.is_list();
        let (offset, limit) = match self.groups.last() {
            Some(frame) => (frame.offset, page_limit(frame.count, self.slots())),
            None => (0, self.limit),
        };
        if !wanted || (plain && offset == 0 && sort == SortField::Size) {
            return;
        }
        let sort = if offset > 0 { SortField::Size } else { sort };
        let filter = self.expression.clone();
        let key = (node, offset, limit, sort, filter, metric, self.epoch);
        if self.page_key.as_ref() == Some(&key) {
            return;
        }
        self.page_key = Some(key);
        let (scan, clauses) = (self.scan.clone(), self.clauses.clone());
        let order = child_sort(sort, metric);
        load_then(
            self,
            |this| &mut this.page,
            cx,
            move |app| {
                // One read returns at most a page of rows.
                let mut page: Option<ChildrenPage> = None;
                loop {
                    let read = page.as_ref().map_or(0, |page| page.rows.len());
                    let (from, size) = (offset + read, (limit - read).min(PAGE));
                    let next = if clauses.is_empty() {
                        scan_children(app, &scan, node, order, from, size, None)?
                    } else {
                        let metric = filter_metric(metric);
                        let clauses = clauses.clone();
                        scan_children_filtered(
                            app, &scan, node, clauses, metric, order, from, size,
                        )?
                    };
                    let done = !next.has_more || next.rows.is_empty();
                    match &mut page {
                        Some(page) => {
                            page.has_more = next.has_more;
                            page.rows.extend(next.rows);
                        }
                        None => page = Some(next),
                    }
                    if let Some(page) = page.take_if(|page| done || page.rows.len() >= limit) {
                        return Ok(page);
                    }
                }
            },
            Self::answered,
        );
    }

    fn fetch_files(&mut self, node: NodeId, ext: String, cx: &mut Context<Self>) {
        let metric = self.prefs.metric;
        let (sort, limit) = (self.sort_field(cx), self.limit);
        let filter = self.expression.clone();
        let key = (
            node,
            ext.clone(),
            limit,
            sort,
            filter.clone(),
            metric,
            self.epoch,
        );
        if self.files_key.as_ref() == Some(&key) {
            return;
        }
        self.files_key = Some(key);
        let scan = self.scan.clone();
        load_then(
            self,
            |this| &mut this.files,
            cx,
            move |app| {
                let filter = (!filter.is_empty()).then_some(filter);
                let page = scan_get_extension_files(
                    app,
                    &scan,
                    Some(node),
                    ext,
                    file_sort(sort),
                    metric.logical(),
                    0,
                    limit,
                    filter,
                )?;
                Ok(FilesPage {
                    allocated: page.total_allocated,
                    logical: page.total_logical,
                    has_more: page.has_more,
                    rows: page.rows.into_iter().map(file_row).collect(),
                })
            },
            Self::answered,
        );
    }

    fn fetch_lists(&mut self, node: NodeId, cx: &mut Context<Self>) {
        let metric = self.prefs.metric;
        if self.pane == Pane::Items && !self.expression.is_empty() {
            let key = (node, self.expression.clone(), metric, self.epoch);
            if self.hits_key.as_ref() != Some(&key) {
                self.hits_key = Some(key);
                let (scan, clauses) = (self.scan.clone(), self.clauses.clone());
                load_then(
                    self,
                    |this| &mut this.hits,
                    cx,
                    move |app| {
                        let metric = filter_metric(metric);
                        scan_filter(app, &scan, node, clauses, metric, FILTER_HITS)
                    },
                    Self::answered,
                );
            }
        }
        let mut wanted: Vec<_> = match self.prefs.view {
            View::Table => self.expanded.iter().copied().collect(),
            _ => self.trail.clone(),
        };
        if self.pane == Pane::Items && self.expression.is_empty() {
            wanted.push(node);
        }
        for id in wanted {
            if self.listing_asked.get(&id) == Some(&self.epoch) {
                continue;
            }
            let ext = match line_kind(id) {
                LineKind::Extension => match self.entry(id) {
                    Some(entry) => Some(entry.ext.clone()),
                    None => continue,
                },
                LineKind::Entry => None,
                _ => continue,
            };
            self.listing_asked.insert(id, self.epoch);
            let (scan, epoch) = (self.scan.clone(), self.epoch);
            crate::store::call(
                cx,
                move |app| match ext {
                    Some(ext) => all_files(app, &scan, node, &ext),
                    None => all_children(app, &scan, id),
                },
                move |this: &mut Self, rows, cx| {
                    let newest = this.listings.get(&id).is_none_or(|(at, _)| *at <= epoch);
                    if let (Ok(rows), true) = (rows, newest) {
                        this.listings.insert(id, (epoch, Rc::new(rows)));
                        this.answered(cx);
                        cx.notify();
                    }
                },
            );
        }
    }

    fn landed(&mut self, cx: &mut Context<Self>) {
        if let Some(laid) = &self.layout.data
            && self.focus.is_some()
            && !self.layout.is_loading()
            && self.focus != Some(laid.layout.focus.id)
        {
            // The scan moved the focus, e.g. to its root when the folder went.
            self.focus = Some(laid.layout.focus.id);
            if let Some(key) = &mut self.layout_key {
                key.0 = self.focus;
            }
        }
        if let (Some(Awaited::Group { folder, frame }), Some(here)) =
            (self.awaited, self.focus_id())
            && !self.layout.is_loading()
        {
            self.awaited = None;
            if folder == here {
                self.page.data = None;
                self.groups.push(frame);
            }
        }
        self.answered(cx);
    }

    fn answered(&mut self, cx: &mut Context<Self>) {
        self.fetch(cx);
        self.rebuild(cx);
    }

    fn typed(&mut self, cx: &mut Context<Self>) {
        self.settling = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            let _ = this.update(cx, |this, cx| {
                let text = this.filter.read(cx).value().trim().to_owned();
                if text != this.expression {
                    this.clauses = parse(&text);
                    this.expression = text;
                    this.limit = this.first_limit();
                    this.groups.clear();
                    this.selection = Selection::default();
                    this.answered(cx);
                    cx.notify();
                }
            });
        }));
    }

    fn first_limit(&self) -> usize {
        if self.ext.is_some() {
            FILES_STEP
        } else {
            ROWS_FIRST
        }
    }

    pub(super) fn show_more(&mut self, cx: &mut Context<Self>) {
        self.limit += if self.ext.is_some() {
            FILES_STEP
        } else {
            ROWS_STEP
        };
        self.answered(cx);
        cx.notify();
    }

    /// Starts the list over for a new folder, type or group.
    /// Says what the filter takes where it is shown now.
    fn name_filter(&self, window: &mut Window, cx: &mut Context<Self>) {
        let key = match self.pane {
            _ if self.is_list() => "chart.filterPlaceholder",
            Pane::Types => "extensions.filterPlaceholder",
            Pane::Items => "inspector.filterPlaceholder",
        };
        let words = t(cx, key);
        self.filter.update(cx, |filter, cx| {
            filter.set_placeholder(words, window, cx);
        });
    }

    pub(super) fn moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.name_filter(window, cx);
        self.selection = Selection::default();
        self.awaited = None;
        self.hovered = None;
        self.expanded.clear();
        self.trail.clear();
        self.column = 0;
        self.nav = ListNav::default();
        self.column_nav.clear();
        self.settling = None;
        self.expression.clear();
        self.clauses.clear();
        if !self.filter.read(cx).value().is_empty() {
            self.filter
                .update(cx, |filter, cx| filter.set_value("", window, cx));
        }
        self.limit = self.first_limit();
        self.list_scroll.set_offset(Default::default());
        self.table_scroll
            .scroll_to_item(0, gpui::ScrollStrategy::Top);
        if let Some(laid) = &self.layout.data
            && self.summary.roots.len() == 1
            && laid.layout.ancestors.first().map(|root| root.id) == self.focus
        {
            // The only root is the whole scan, which no focus stands for.
            self.focus = None;
        }
        let focus = self.focus;
        kept(&self.scan, cx, |kept| kept.focus = focus);
        self.answered(cx);
        cx.emit(ExplorerEvent::Focus);
        cx.notify();
    }

    pub(super) fn go_to(
        &mut self,
        focus: Option<NodeId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.groups.clear();
        self.hidden_open = false;
        self.ext = None;
        self.focus = focus;
        self.moved(window, cx);
    }

    /// Opens whatever a chart slice or a row stands for.
    pub(super) fn open(&mut self, id: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        UiState::change(cx, |state| state.chart_hint_seen = true);
        match line_kind(id) {
            LineKind::Hidden => {
                self.groups.clear();
                self.hidden_open = true;
                self.moved(window, cx);
            }
            LineKind::Extension => {
                if let Some(ext) = self.entry(id).map(|entry| entry.ext.clone()) {
                    self.groups.clear();
                    self.ext = Some(ext);
                    self.moved(window, cx);
                }
            }
            LineKind::Entry => self.go_to(Some(id), window, cx),
            LineKind::More => self.open_more(window, cx),
        }
    }

    pub(super) fn open_more(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.expression.is_empty() {
            self.limit = PAGE.max(self.limit + ROWS_STEP);
            self.answered(cx);
            cx.notify();
            return;
        }
        let Some(mut frame) = self.shown.as_deref().and_then(remainder) else {
            return;
        };
        frame.offset += self.groups.last().map_or(0, |frame| frame.offset);
        self.groups.push(frame);
        self.moved(window, cx);
    }

    pub(super) fn can_step_up(&self) -> bool {
        self.hidden_open || !self.groups.is_empty() || self.ext.is_some() || !self.is_at_root()
    }

    pub fn step_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.hidden_open {
            self.hidden_open = false;
        } else if self.groups.pop().is_none()
            && self.ext.take().is_none()
            && let Some(laid) = &self.layout.data
            && self.focus.is_some()
        {
            self.focus = laid.layout.ancestors.last().map(|parent| parent.id);
        }
        self.moved(window, cx);
    }

    pub fn set_view(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        if self.prefs.view != view {
            let was_list = self.is_list();
            self.change_prefs(cx, |prefs| prefs.view = view);
            if was_list != is_list(view) {
                self.groups.clear();
                self.moved(window, cx);
            } else {
                self.selection = Selection::default();
                self.answered(cx);
                cx.notify();
            }
        }
    }

    pub(super) fn change_prefs(&mut self, cx: &mut App, change: impl FnOnce(&mut ChartPrefs)) {
        change(&mut self.prefs);
        cx.set_global(self.prefs);
    }

    pub(super) fn set_metric(
        &mut self,
        metric: Metric,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_prefs(cx, |prefs| prefs.metric = metric);
        self.groups.clear();
        self.moved(window, cx);
    }

    pub(super) fn set_pane(&mut self, pane: Pane, window: &mut Window, cx: &mut Context<Self>) {
        self.pane = pane;
        self.groups.clear();
        if pane == Pane::Items {
            self.ext = None;
        }
        self.moved(window, cx);
    }

    pub(super) fn set_sort(
        &mut self,
        field: SortField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        UiState::change(cx, |state| state.child_sort = field);
        if field != SortField::Size && !self.groups.is_empty() {
            self.groups.clear();
            self.moved(window, cx);
        } else {
            self.answered(cx);
            cx.notify();
        }
    }

    pub(super) fn set_list_sort(&mut self, sort: Sort, cx: &mut Context<Self>) {
        UiState::change(cx, |state| state.list_sort = sort);
        self.rebuild(cx);
        cx.notify();
    }

    pub(super) fn set_fit(&mut self, fit: Option<usize>, cx: &mut Context<Self>) {
        if self.fit != fit {
            self.fit = fit;
            self.answered(cx);
            cx.notify();
        }
    }

    /// Whether space outside the scanned files shows as a slice of its own.
    pub(super) fn folds_hidden(&self) -> bool {
        self.hidden.is_some()
            && self.is_at_root()
            && self.pane == Pane::Items
            && self.ext.is_none()
            && self.groups.is_empty()
            && !self.prefs.metric.logical()
    }

    fn base(&self, cx: &App) -> Option<LayoutNode> {
        let mut base = self.layout.data.as_ref()?.layout.focus.clone();
        if self.is_at_root() {
            base.name = self.label.to_string();
        }
        for child in &mut base.children {
            if let Some(ext) = &child.ext_group {
                child.name = Self::ext_label(ext, cx).to_string();
            }
        }
        if let Some(ext) = &self.ext {
            base.ext_group = None;
            base.name = Self::ext_label(ext, cx).to_string();
        }
        Some(base)
    }

    fn page_rows(&self) -> &[NodeRow] {
        self.page.data.as_ref().map_or(&[], |page| &page.rows)
    }

    /// The chart as it reads now, and how many entries its filter matched.
    fn chart_node(&self, cx: &App) -> Option<(LayoutNode, Option<u64>)> {
        let metric = self.prefs.metric;
        if self.hidden_open {
            return Some((self.hidden.as_deref()?.clone(), None));
        }
        let mut base = self.base(cx)?;
        if let Some(frame) = self.groups.last() {
            let label = count(u64::from(frame.count));
            let label = t_with(cx, "chart.otherShort", &[("count", &label)]).to_string();
            let limit = page_limit(frame.count, self.slots());
            let (rows, total) = if self.pane == Pane::Types {
                let entries = self.entries.data.as_ref()?;
                let from = frame.offset.min(entries.entries.len());
                let to = (from + limit).min(entries.entries.len());
                let unnamed = t(cx, "extensions.noExtension");
                let page = &entries.entries[from..to];
                (extension_nodes(page, from, &unnamed), 0)
            } else {
                let total = self.page.data.as_ref().map_or(0, |page| page.total);
                (self.page_rows().iter().map(row_node).collect(), total)
            };
            return Some((group_node(*frame, rows, total, label, metric), None));
        }
        if !self.expression.is_empty() && self.ext.is_none() {
            let now = crate::format::epoch(&dustbunny_core::now_rfc3339()).unwrap_or_default();
            let (chart, matched) = filter_tree(&base, &self.clauses, metric, now);
            if self.pane == Pane::Types || self.is_list() {
                return Some((chart, Some(matched)));
            }
            let rows = self.page_rows();
            let shown = self.filter_slots();
            let folded = self.page.data.as_ref().and_then(|page| {
                let listed = rows.iter().take(shown);
                let listed: u64 = listed.map(|row| row_bytes(row, metric)).sum();
                let total = page.total_bytes.unwrap_or(listed);
                (page.total > shown && rows.len() >= shown.min(page.total)).then(|| Folded {
                    count: (page.total - shown) as u32,
                    bytes: total.saturating_sub(listed),
                })
            });
            let chart = filtered_rows(&chart, rows, shown, folded).unwrap_or(chart);
            return Some((chart, Some(matched)));
        }
        if self.folds_hidden()
            && let Some(hidden) = &self.hidden
        {
            base.size += hidden.size;
            base.allocated += hidden.allocated;
            base.children.push(LayoutNode::clone(hidden));
        }
        Some((base, None))
    }

    /// The rows a filtered list keeps before it folds the rest.
    fn filter_slots(&self) -> usize {
        if self.limit > ROWS_FIRST {
            self.limit
        } else {
            page_limit(u32::MAX, self.slots())
        }
    }

    pub(super) fn rebuild(&mut self, cx: &mut App) {
        let (node, matched) = match self.chart_node(cx) {
            Some((node, matched)) => (Some(Rc::new(node)), matched),
            None => (None, None),
        };
        self.shown = node;
        self.matched = matched;
        self.swatches = None;
        self.columns.clear();
        self.lines = Rc::new(match self.prefs.view {
            _ if self.hidden_open => Vec::new(),
            View::Table => self.table_lines(cx),
            View::Columns => {
                self.columns = self.column_list(cx);
                self.column = self.column.min(self.columns.len().saturating_sub(1));
                let current = self.columns.get(self.column);
                current.map_or(Vec::new(), |column| column.lines.to_vec())
            }
            _ => self.side_lines(cx),
        });
        let order = self.order();
        if let Some(Awaited::Select(file)) = self.awaited
            && order.contains(&file)
        {
            self.select(Some(file));
        }
        self.selection.prune(&order);
        self.draw(cx);
    }

    /// Hands the chart what it shows.
    pub(super) fn draw(&mut self, cx: &mut App) {
        let (Some(focus), false) = (self.shown.clone(), self.is_list() && !self.hidden_open) else {
            return;
        };
        let locked = self.is_locked() || self.hidden_open;
        let input = ChartInput {
            kind: if self.prefs.view == View::Treemap {
                Kind::Treemap
            } else {
                Kind::Sunburst
            },
            metric: self.prefs.metric,
            lens: self.lens(cx),
            reclaimable: self.reclaimable.clone(),
            selected: Rc::new(self.selection.ids.iter().copied().collect()),
            hovered: self.hovered,
            caption: self.caption(&focus, cx),
            can_go_up: self.can_step_up(),
            can_group: self.ext.is_none()
                && (self.expression.is_empty() || self.pane == Pane::Items),
            can_carry: !locked,
            focus,
        };
        self.chart.update(cx, |chart, cx| chart.set(input, cx));
    }

    fn caption(&self, focus: &LayoutNode, cx: &App) -> Option<SharedString> {
        if let Some(ext) = &self.ext {
            Some(Self::ext_label(ext, cx))
        } else if self.pane == Pane::Types {
            Some(t(cx, "extensions.title"))
        } else {
            let folded = focus.children.iter().any(|child| child.id == HIDDEN);
            folded.then(|| t(cx, "chart.inUse"))
        }
    }

    pub(super) fn order(&self) -> Vec<NodeId> {
        let kinds = [LineKind::Entry, LineKind::Extension];
        self.lines
            .iter()
            .map(|line| line.row.id)
            .filter(|id| kinds.contains(&line_kind(*id)))
            .collect()
    }

    fn more_line(&self, node: &LayoutNode, total: u64, cx: &App) -> Line {
        let label = count(u64::from(node.other_count));
        Line {
            row: Arc::new(NodeRow {
                name: t_with(cx, "chart.otherShort", &[("count", &label)]).to_string(),
                ..node_row(node)
            }),
            depth: 0,
            total,
            expandable: false,
        }
    }

    /// The list beside the chart. In size order it lists the chart's own
    /// slices, so the two always agree.
    fn side_lines(&self, cx: &App) -> Vec<Line> {
        let metric = self.prefs.metric;
        let Some(shown) = &self.shown else {
            return Vec::new();
        };
        let total = metric.of(shown).max(1);
        let line = |row: Arc<NodeRow>| Line {
            row,
            depth: 0,
            total,
            expandable: false,
        };
        if self.ext.is_some() {
            let files = self.files.data.as_ref();
            return files.map_or(Vec::new(), |page| {
                let total = if metric.logical() {
                    page.logical
                } else {
                    page.allocated
                };
                let lines = page.rows.iter().cloned().map(|row| Line {
                    total: total.max(1),
                    ..line(row)
                });
                lines.collect()
            });
        }
        let sort = self.sort_field(cx);
        let sliced =
            self.expression.is_empty() && (!self.groups.is_empty() || sort == SortField::Size);
        if self.pane == Pane::Types {
            if !sliced {
                return self.extension_lines(sort, cx);
            }
            return shown
                .children
                .iter()
                .map(|child| {
                    if child.is_other {
                        self.more_line(child, total, cx)
                    } else {
                        line(Arc::new(node_row(child)))
                    }
                })
                .collect();
        }
        if !sliced {
            let page = self.page.data.as_ref();
            let filtered = !self.expression.is_empty();
            let shown_rows = if filtered {
                self.filter_slots()
            } else {
                usize::MAX
            };
            let mut lines: Vec<_> = self
                .page_rows()
                .iter()
                .take(shown_rows)
                .map(|row| line(Arc::new(row.clone())))
                .collect();
            if page.is_some_and(|page| filtered && page.total > shown_rows)
                && let Some(more) = shown.children.iter().find(|child| child.id == FILTER_MORE)
            {
                lines.push(self.more_line(more, total, cx));
            }
            return lines;
        }
        let known: HashMap<_, _> = match (&self.layout.data, self.groups.is_empty()) {
            (Some(laid), true) => laid.rows.iter().map(|row| (row.id, row.clone())).collect(),
            _ => self
                .page_rows()
                .iter()
                .map(|row| (row.id, Arc::new(row.clone())))
                .collect(),
        };
        shown
            .children
            .iter()
            .map(|child| match known.get(&child.id) {
                _ if child.is_other => self.more_line(child, total, cx),
                Some(row) => line(row.clone()),
                None => line(Arc::new(node_row(child))),
            })
            .collect()
    }

    /// Every extension under the focus, as rows.
    fn extension_lines(&self, field: SortField, cx: &App) -> Vec<Line> {
        let Some(entries) = &self.entries.data else {
            return Vec::new();
        };
        let needle = self.expression.trim_start_matches('.').to_lowercase();
        let unnamed = t(cx, "extensions.noExtension");
        let total = if self.prefs.metric.logical() {
            entries.total_logical
        } else {
            entries.total_allocated
        };
        let mut rows: Vec<_> = extension_nodes(&entries.entries, 0, &unnamed)
            .iter()
            .filter(|node| node.name.to_lowercase().contains(&needle))
            .map(|node| Arc::new(node_row(node)))
            .collect();
        let sort = match self.is_list() {
            true => UiState::read(cx).list_sort,
            false => Sort::by(field),
        };
        sort_rows(&mut rows, sort, self.prefs.metric);
        let lines = rows.into_iter().map(|row| Line {
            row,
            depth: 0,
            total: total.max(1),
            expandable: true,
        });
        lines.collect()
    }

    /// One level of a list view, sorted, or nothing while it is being read.
    fn level(&self, id: NodeId, depth: usize, total: u64, sort: Sort) -> Vec<Line> {
        let metric = self.prefs.metric;
        let mut rows = self
            .listings
            .get(&id)
            .map_or(Vec::new(), |(_, rows)| rows.to_vec());
        sort_rows(&mut rows, sort, metric);
        let lines = rows.into_iter().map(|row| Line {
            depth,
            total: total.max(1),
            expandable: row.is_dir && row.file_count > 0,
            row,
        });
        lines.collect()
    }

    fn top_level(&self, cx: &App) -> Vec<Line> {
        let metric = self.prefs.metric;
        let sort = UiState::read(cx).list_sort;
        if self.pane == Pane::Types {
            return self.extension_lines(sort.field, cx);
        }
        let Some(shown) = &self.shown else {
            return Vec::new();
        };
        let total = metric.of(shown);
        if self.expression.is_empty() {
            let mut lines = self.level(shown.id, 0, total, sort);
            if self.folds_hidden()
                && let Some(hidden) = &self.hidden
            {
                lines.push(Line {
                    row: Arc::new(node_row(hidden)),
                    depth: 0,
                    total: total.max(1),
                    expandable: false,
                });
            }
            return lines;
        }
        let base = self.layout.data.as_ref();
        let total = base.map_or(1, |laid| metric.of(&laid.layout.focus)).max(1);
        let hits = self.hits.data.as_ref();
        let mut rows: Vec<_> = hits
            .into_iter()
            .flat_map(|hits| &hits.hits)
            .map(|hit| {
                Arc::new(NodeRow {
                    id: hit.node_id,
                    name: hit.name.clone(),
                    path: hit.path.clone(),
                    kind: if hit.is_dir { "dir" } else { "file" },
                    size: hit.size,
                    allocated: hit.allocated,
                    mtime: hit.mtime,
                    file_count: 0,
                    flags: 0,
                    is_dir: hit.is_dir,
                })
            })
            .collect();
        sort_rows(&mut rows, sort, metric);
        let lines = rows.into_iter().map(|row| Line {
            row,
            depth: 0,
            total,
            expandable: false,
        });
        lines.collect()
    }

    fn table_lines(&self, cx: &App) -> Vec<Line> {
        fn below(this: &Explorer, lines: Vec<Line>, sort: Sort, out: &mut Vec<Line>) {
            for line in lines {
                let (id, depth, total) = (line.row.id, line.depth, line.total);
                let open = line.expandable && this.expanded.contains(&id);
                let extension = line_kind(id) == LineKind::Extension;
                let own = row_bytes(&line.row, this.prefs.metric);
                out.push(line);
                if open {
                    let total = if extension { own } else { total };
                    below(this, this.level(id, depth + 1, total, sort), sort, out);
                }
            }
        }
        let mut out = Vec::new();
        let sort = UiState::read(cx).list_sort;
        below(self, self.top_level(cx), sort, &mut out);
        out
    }

    fn column_list(&self, cx: &App) -> Vec<Column> {
        let metric = self.prefs.metric;
        let sort = UiState::read(cx).list_sort;
        let title = match (self.pane, &self.shown) {
            (Pane::Types, _) => t(cx, "extensions.title"),
            (_, Some(shown)) => crate::format::short_name(&shown.name).to_owned().into(),
            _ => SharedString::default(),
        };
        let mut columns = vec![Column {
            title,
            lines: Rc::new(self.top_level(cx)),
        }];
        for id in &self.trail {
            let parent = columns.last().and_then(|column| {
                let mut lines = column.lines.iter();
                lines.find(|line| line.row.id == *id).cloned()
            });
            let Some(parent) = parent else {
                break;
            };
            columns.push(Column {
                title: parent.row.name.clone().into(),
                lines: Rc::new(self.level(*id, 0, row_bytes(&parent.row, metric), sort)),
            });
        }
        columns
    }

    /// Whether the rows of a list view's level have been read.
    pub(super) fn is_listed(&self, id: NodeId) -> bool {
        self.listings.contains_key(&id)
    }

    /// The colour a row's slice has in the chart.
    pub(super) fn swatch(&mut self, id: NodeId, cx: &App) -> Hsla {
        let (light, lens) = (is_light(cx), self.lens(cx));
        let stale = self
            .swatches
            .as_ref()
            .is_none_or(|(at, of, _)| (*at, *of) != (light, lens));
        if stale && let Some(focus) = &self.shown {
            let now = crate::format::epoch(&dustbunny_core::now_rfc3339()).unwrap_or_default();
            let index = LensIndex::new(lens, focus, &self.reclaimable, light, now);
            let palette = colors::palette(light, real_children(focus));
            let mut branch = 0;
            let fills = focus.children.iter().map(|child| {
                let place = (!child.is_other).then(|| {
                    branch += 1;
                    branch - 1
                });
                (child.id, tint(index.fill(child, place, 1, &palette)))
            });
            self.swatches = Some((light, lens, fills.collect()));
        }
        let found = self
            .swatches
            .as_ref()
            .and_then(|(.., fills)| fills.get(&id).copied());
        found.unwrap_or_else(|| tint(colors::other_fill(light)))
    }

    pub(super) fn find(&self, id: NodeId) -> Option<Arc<NodeRow>> {
        self.lines
            .iter()
            .find(|line| line.row.id == id)
            .map(|line| line.row.clone())
    }

    fn select(&mut self, id: Option<NodeId>) {
        self.awaited = None;
        self.selection = id.map(Selection::one).unwrap_or_default();
        if let Some(index) = self.lines.iter().position(|line| Some(line.row.id) == id) {
            self.list_scroll.scroll_to_item(index);
        }
    }

    fn chart_event(&mut self, event: &ChartEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.clone() {
            ChartEvent::Hover(id) => {
                self.hovered = id;
                cx.notify();
            }
            ChartEvent::Select(id) => {
                self.select(id);
                self.draw(cx);
                cx.notify();
            }
            ChartEvent::SelectIn { folder, file } => {
                self.open(folder, window, cx);
                self.awaited = Some(Awaited::Select(file));
            }
            ChartEvent::GroupIn(folder) => {
                let plain =
                    self.pane == Pane::Items && self.ext.is_none() && self.expression.is_empty();
                let shown = self.shown.as_deref().filter(|_| plain);
                let frame = shown
                    .and_then(|shown| find_node(shown, folder))
                    .and_then(remainder)
                    .filter(|frame| frame.offset > 0);
                self.open(folder, window, cx);
                self.awaited = frame.map(|frame| Awaited::Group { folder, frame });
            }
            ChartEvent::Focus(id) => self.open(id, window, cx),
            ChartEvent::Reveal(id) => self.reveal_id(id, cx),
            ChartEvent::Group => self.open_more(window, cx),
            ChartEvent::Up => self.step_up(window, cx),
            ChartEvent::CarryStart(item, at) => self.carry_slice(item, at, cx),
            ChartEvent::CarryMove(at) => self.carry_to(at, cx),
            ChartEvent::CarryEnd(at) => self.drop_carry(at, cx),
        }
    }
}

pub(super) fn tint([r, g, b]: colors::Rgb) -> Hsla {
    gpui::rgb(u32::from_be_bytes([0, r, g, b])).into()
}

pub fn is_remote(summary: &ScanSummary) -> bool {
    summary.origin.is_remote()
        || summary
            .roots
            .iter()
            .any(|root| root.read_only || root.source != dustbunny_core::source::RootSource::Local)
}

/// Every scanned place is on a volume mounted read-only.
pub fn is_read_only(summary: &ScanSummary) -> bool {
    !summary.roots.is_empty() && summary.roots.iter().all(|root| root.read_only_mount)
}
