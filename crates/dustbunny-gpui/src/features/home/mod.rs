//! The start page: mounted disks, places to scan and what was scanned last.

pub mod health;
mod volumes;

use crate::charts::lenses::type_color;
use crate::components::{
    Button, ButtonVariant, EmptyState, Feedback, Hint, IconButton, Illustration, JustifyDir as _,
    ListNav, SectionHeading, TagTone, TextButton, card_grid, context_menu, control, dir_icon,
    form_error, hinted_text, icon, retry_action, row_feedback, size_figure, spinner, sr_status,
    tag,
};
use crate::features::access::AccessNotice;
use crate::features::history::location::{
    Live, entry_name, is_remote, location_menu, open_entry, open_label,
};
use crate::format::{ago_of, bytes, count, date_of, ltr};
use crate::i18n::{t, t_count, t_with};
use crate::menus::OpenRemoteScan;
use crate::page::{Page, content_width};
use crate::services::history::HistoryEntry;
use crate::services::scan::{ScanSummary, StartScanRequest};
use crate::store::{Go, Loaded, Shared, by_location, entry_roots, go, path_key, store};
use crate::theme::{
    FS_BODY, FS_CARD, FS_META, FS_MICRO, FS_READ, FS_SECTION, PAGE_PAD, RADIUS_MD, RADIUS_SM,
    is_light, tokens,
};
use dustbunny_core::disk_health::DiskHealth;
use dustbunny_core::forecast::{ForecastConfidence, ForecastTrend, SpaceForecast};
use dustbunny_core::scan::has_file_table;
use dustbunny_core::source::RootSource;
use dustbunny_core::volumes::VolumeInfo;
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FontWeight, IntoElement, ParentElement as _,
    Render, Role, ScrollHandle, SharedString, Styled as _, Subscription, Window, div, prelude::*,
    px, relative,
};
use gpui_base::{LogicalStyledExt as _, ScrollBounce};
use gpui_component::scroll::ScrollableElement as _;
use std::collections::HashMap;
use volumes::{DiskGroup, Level, Usage, group, type_shares};

/// The newest scanned folders shown. Whole-volume runs show on their disk.
const RECENT: usize = 3;

pub struct HomePage {
    scroll: ScrollHandle,
    rows: Entity<Feedback>,
    access: Entity<AccessNotice>,
    nav: ListNav,
    _store: Subscription,
}

fn list<T>(loaded: &Loaded<Vec<T>>) -> &[T] {
    loaded.data.as_ref().map_or(&[], |list| list.as_slice())
}

type Runs = HashMap<String, Vec<HistoryEntry>>;

/// Everything a disk card reads besides its own volumes.
struct Disks<'a> {
    store: &'a Shared,
    runs: &'a Runs,
    primary: Option<&'a str>,
    several: bool,
}

fn scan_path(path: &str, cx: &mut App) {
    let roots = vec![path.to_owned()];
    store(cx).update(cx, |store, cx| store.scan(roots, cx));
}

fn scan_as_administrator(path: &str, cx: &mut App) {
    let request = StartScanRequest {
        roots: vec![path.to_owned()],
        privileged: Some(true),
        ..StartScanRequest::default()
    };
    store(cx).update(cx, |store, cx| store.start(request, cx));
}

fn scanned_when(run: &HistoryEntry, cx: &App) -> SharedString {
    let when = ago_of(&run.meta.created_at, cx);
    t_with(cx, "home.scannedWhen", &[("when", &when)])
}

impl HomePage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        store(cx).update(cx, |store, cx| store.refresh_home(cx));
        Self {
            scroll: ScrollHandle::new(),
            rows: cx.new(|_| Feedback::default()),
            access: cx.new(|cx| AccessNotice::new(true, cx)),
            nav: ListNav::default(),
            _store: cx.observe(&store(cx), |_, _, cx| cx.notify()),
        }
    }

    fn disks(
        &self,
        store: &Shared,
        runs: &Runs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let mounted = list(&store.volumes);
        let total = Usage::sum(mounted);
        let home = mounted.iter().find(|volume| volume.is_home);
        let groups = group(mounted);
        let disks = Disks {
            store,
            runs,
            primary: home.or(mounted.first()).map(|volume| volume.id.as_str()),
            several: groups.len() > 1,
        };
        let cards: Vec<_> = groups
            .iter()
            .map(|group| disk_card(group, &disks, window, cx))
            .collect();
        div()
            .flex_none()
            .flex()
            .flex_col()
            .child(SectionHeading::new(t(cx, "home.disks")).compact().children(
                (mounted.len() > 1 && total.total > 0).then(|| {
                    div()
                        .text_size(FS_META)
                        .text_color(tokens(cx).muted)
                        .child(total_used(total, cx))
                }),
            ))
            .when(mounted.is_empty(), |this| {
                this.child(
                    EmptyState::new(t(cx, "home.noDisks"))
                        .illustration(Illustration::Error)
                        .body(t(cx, "home.noDisksBody"))
                        .action(
                            Button::new("refresh-disks", t(cx, "home.refreshDisks")).on_click(
                                |_, _, cx| {
                                    crate::store::store(cx)
                                        .update(cx, |store, cx| store.load_volumes(cx));
                                },
                            ),
                        ),
                )
            })
            .child(div().flex().flex_col().gap(px(10.)).children(cards))
    }

    fn start_cards(&self, store: &Shared, runs: &Runs, cx: &mut Context<Self>) -> AnyElement {
        let choosing = store.choosing;
        let place = |key: &'static str, glyph, title, meta, path: &str, cx: &App| {
            let last = runs.get(&path_key(path)).and_then(|runs| runs.first());
            let size = last.map(|run| bytes(run.meta.totals.allocated));
            let meta = last.map_or_else(|| t(cx, meta), |run| scanned_when(run, cx));
            let path = path.to_owned();
            start_card(key, glyph, t(cx, title), meta, size, choosing, cx)
                .on_click(move |_, _, cx| scan_path(&path, cx))
                .into_any_element()
        };
        let mut cards = Vec::new();
        if let Some(home) = &store.home_dir {
            cards.push(place(
                "start-home",
                "house-duotone",
                "home.startHome",
                "home.startHomeMeta",
                home,
                cx,
            ));
        }
        for dir in &store.common_dirs {
            let (key, glyph, title, meta) = match dir.kind.as_str() {
                "downloads" => (
                    "start-downloads",
                    "download-simple-duotone",
                    "home.startDownloads",
                    "home.startDownloadsMeta",
                ),
                "desktop" => (
                    "start-desktop",
                    "desktop-duotone",
                    "home.startDesktop",
                    "home.startDesktopMeta",
                ),
                _ => continue,
            };
            cards.push(place(key, glyph, title, meta, &dir.path, cx));
        }
        cards.push(
            start_card(
                "start-remote",
                "globe-simple-duotone",
                t(cx, "home.startRemote"),
                t(cx, "home.startRemoteMeta"),
                None,
                choosing,
                cx,
            )
            .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenRemoteScan), cx))
            .into_any_element(),
        );
        let width = content_width(cx);
        let columns = if width >= px(860.) {
            4
        } else if width >= px(440.) {
            2
        } else {
            1
        };
        div()
            .flex_none()
            .flex()
            .flex_col()
            .child(SectionHeading::new(t(cx, "home.startTitle")).compact())
            .child(card_grid(columns, px(12.), cards, false, cx))
            .into_any_element()
    }

    fn recent(&mut self, store: &Shared, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = tokens(cx).clone();
        let mounted = list(&store.volumes);
        let entries = list(&store.history);
        let volumes: Vec<_> = mounted
            .iter()
            .map(|volume| path_key(&volume.mount))
            .collect();
        let recent: Vec<Vec<HistoryEntry>> = by_location(entries)
            .into_iter()
            .filter(|(key, _)| !volumes.contains(key))
            .take(RECENT)
            .map(|(_, runs)| runs.into_iter().cloned().collect())
            .collect();
        let note = |text| {
            div()
                .px(px(12.))
                .py(px(16.))
                .text_size(FS_META)
                .text_color(colors.muted)
                .child(text)
        };
        let card = div()
            .p(px(8.))
            .rounded(RADIUS_MD)
            .bg(colors.surface)
            .shadow(colors.shadow_card.clone());
        let card = if let (None, Some(error)) = (&store.history.data, &store.history.error) {
            card.child(
                div()
                    .px(px(12.))
                    .py(px(16.))
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(8.))
                    .child(form_error(error.message.clone(), cx))
                    .child(
                        retry_action("retry-history", false, cx).on_click(|_, _, cx| {
                            crate::store::store(cx).update(cx, |store, cx| store.load_history(cx));
                        }),
                    ),
            )
        } else if recent.is_empty() {
            card.child(note(t(
                cx,
                if entries.is_empty() {
                    "home.noScansBody"
                } else {
                    "home.volumeRunsAbove"
                },
            )))
        } else {
            let names: Vec<String> = recent
                .iter()
                .map(|runs| entry_name(&runs[0], mounted).0.to_string())
                .collect();
            let rows: Vec<_> = recent
                .into_iter()
                .enumerate()
                .map(|(index, runs)| self.recent_row(index, runs, mounted, &names, cx))
                .collect();
            card.child(div().flex().flex_col().gap(px(2.)).children(rows))
        };
        div()
            .flex_none()
            .flex()
            .flex_col()
            .child(
                SectionHeading::new(t(cx, "home.recent")).compact().child(
                    TextButton::new("open-history", t(cx, "nav.history")).on_click(
                        |_, window, cx| crate::features::history::dialog::open(window, cx),
                    ),
                ),
            )
            .child(card)
    }

    fn recent_row(
        &mut self,
        index: usize,
        runs: Vec<HistoryEntry>,
        mounted: &[VolumeInfo],
        names: &[String],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = tokens(cx).clone();
        let entry = runs[0].clone();
        let id = SharedString::from(entry.meta.id.clone());
        let (name, folder) = entry_name(&entry, mounted);
        let remote = is_remote(&entry);
        let action = t(cx, open_label(&entry));
        let live = Live::of(&entry.meta.live, entry.available).badge(cx);
        let kind = match entry.meta.roots.first().map(|root| root.source) {
            Some(RootSource::Ssh) => "SSH",
            Some(RootSource::Cloud) => "Cloud",
            _ => "Local",
        };
        let spoken = entry_roots(&entry).collect::<Vec<_>>().join(", ");
        let focus = self.nav.row(index, cx);
        let (opened, names) = (entry.clone(), names.to_vec());
        let row = control(id.clone(), Some(&focus), cx)
            .accessibility_label(format!("{spoken} {action}"))
            .group("recent-row")
            .w_full()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(18.))
            .px(px(14.))
            .py(px(10.))
            .rounded(RADIUS_SM)
            .hover(|style| style.bg(colors.surface_hover))
            .on_key_down(
                cx.listener(move |this, event: &gpui::KeyDownEvent, window, cx| {
                    let name = |index: usize| names[index].clone();
                    let next = this.nav.target(&event.keystroke, index, names.len(), name);
                    if let Some(next) = next {
                        this.nav.focus(next, window, cx);
                        cx.stop_propagation();
                        cx.notify();
                    }
                }),
            )
            .on_click(move |_, window, cx| open_entry(&opened, window, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_start_dir(cx)
                    .gap(px(4.))
                    .child(
                        div()
                            .max_w_full()
                            .truncate()
                            .text_size(FS_BODY)
                            .font_weight(FontWeight::MEDIUM)
                            .child(name),
                    )
                    .child(
                        div()
                            .flex_row_dir(cx)
                            .items_center()
                            .gap(px(10.))
                            .text_size(FS_META)
                            .text_color(colors.muted)
                            .children(
                                folder
                                    .map(|path| div().max_w(px(340.)).truncate().child(ltr(path))),
                            )
                            .child(date_of(&entry.meta.created_at, cx))
                            .children(remote.then(|| tag(kind, TagTone::Quiet, cx)))
                            .children(live),
                    ),
            )
            .child(size_figure(
                bytes(entry.meta.totals.allocated),
                None,
                true,
                cx,
            ))
            .child(
                div()
                    .flex_none()
                    .text_size(FS_META)
                    .text_color(colors.muted)
                    .group_hover("recent-row", |style| style.text_color(colors.text))
                    .child(action),
            );
        let feedback = self.rows.clone();
        div()
            .id(("recent", index))
            .child(context_menu(
                div().id(("recent-menu", index)).child(row),
                move |cx| location_menu(&runs, &feedback, false, cx),
            ))
            .children(row_feedback(&self.rows, id, cx))
            .into_any_element()
    }
}

fn start_card(
    key: &'static str,
    glyph: &'static str,
    title: SharedString,
    meta: SharedString,
    size: Option<String>,
    disabled: bool,
    cx: &App,
) -> gpui_base::Button {
    let colors = tokens(cx).clone();
    let spoken = [title.as_ref(), size.as_deref().unwrap_or_default(), &meta].join(" ");
    let trailing = match size {
        Some(size) => div()
            .flex_none()
            .text_size(FS_META)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(colors.text_soft)
            .child(size)
            .into_any_element(),
        None => dir_icon("arrow-up-right-bold", px(14.), colors.muted, cx)
            .group_hover("start-card", |style| style.text_color(colors.text))
            .into_any_element(),
    };
    control(key, None, cx)
        .debug_selector(move || key.into())
        .accessibility_label(spoken)
        .group("start-card")
        .flex_1()
        .min_w_0()
        .min_h(px(72.))
        .flex()
        .flex_col()
        .items_stretch()
        .justify_center()
        .gap(px(6.))
        .px(px(16.))
        .py(px(14.))
        .rounded(RADIUS_MD)
        .bg(colors.surface)
        .shadow(colors.shadow_card.clone())
        .hover(|style| {
            style
                .bg(colors.surface_hover)
                .shadow(colors.shadow_raised.clone())
        })
        .active(|style| style.bg(colors.active))
        .styles(|styles| styles.disabled(|style| style.opacity(0.6)))
        .disabled(disabled)
        .child(
            div()
                .flex_row_dir(cx)
                .items_center()
                .gap(px(8.))
                .child(
                    icon(glyph, px(16.), colors.muted)
                        .group_hover("start-card", |style| style.text_color(colors.text)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(FS_READ)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(trailing),
        )
        .child(
            div()
                .truncate()
                .text_size(FS_META)
                .text_color(colors.muted)
                .child(meta),
        )
}

fn total_used(usage: Usage, cx: &App) -> SharedString {
    t_with(
        cx,
        "home.totalUsed",
        &[("used", &bytes(usage.used)), ("total", &bytes(usage.total))],
    )
}

fn disk_card(
    group: &DiskGroup,
    disks: &Disks,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let colors = tokens(cx).clone();
    let health = list(&disks.store.health).iter().find(|health| {
        let mut volumes = group.volumes.iter();
        volumes.any(|volume| !volume.disk_id.is_empty() && volume.disk_id == health.disk_id)
    });
    let grouped = group.volumes.len() > 1;
    let label: SharedString = match group.index {
        _ if !group.name.is_empty() => group.name.clone().into(),
        Some(index) => t_with(cx, "home.diskNumber", &[("number", &index.to_string())]),
        None if group.network => t(cx, "home.network"),
        None => t(cx, "home.disk"),
    };
    let rows: Vec<_> = group
        .volumes
        .iter()
        .map(|volume| {
            let own = (!grouped).then_some((group.name.as_str(), health));
            volume_row(volume, own, disks, window, cx)
        })
        .collect();
    div()
        .rounded(RADIUS_MD)
        .bg(colors.surface)
        .shadow(colors.shadow_card.clone())
        .when(grouped, |this| {
            this.child(
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(8.))
                    .px(px(16.))
                    .pt(px(14.))
                    .text_size(FS_META)
                    .text_color(colors.muted)
                    .child(icon("hard-drive-bold", px(15.), colors.muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.text_soft)
                            .child(label.clone()),
                    )
                    .child(t_count(cx, "home.volume", group.volumes.len() as u64, &[]))
                    .children(health.and_then(|health| health::chip(health, &label, false, cx))),
            )
        })
        .children(rows)
}

/// What a volume's one button does.
enum Action {
    Running(String),
    Open(Box<HistoryEntry>),
    Rescan,
    Scan,
}

impl Action {
    fn run(&self, mount: &str, window: &mut Window, cx: &mut App) {
        match self {
            Self::Running(id) => go(
                Go::Scan {
                    id: id.clone(),
                    tab: None,
                },
                cx,
            ),
            Self::Open(entry) => open_entry(entry, window, cx),
            Self::Rescan | Self::Scan => scan_path(mount, cx),
        }
    }
}

/// A volume in its disk's card. `own` carries the disk's name and health when
/// the volume has the card to itself.
fn volume_row(
    volume: &VolumeInfo,
    own: Option<(&str, Option<&DiskHealth>)>,
    disks: &Disks,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let colors = tokens(cx).clone();
    let primary = disks.primary == Some(volume.id.as_str());
    let usage = Usage::of(volume);
    let key = path_key(&volume.mount);
    let run = disks.runs.get(&key).and_then(|runs| runs.first());
    let mut running = list(&disks.store.running).iter();
    let scanning = running.find(
        |scan| matches!(scan.roots.as_slice(), [root] if path_key(&root.display_path) == key),
    );
    let name = if volume.name.is_empty() {
        volume.mount.clone()
    } else {
        volume.name.clone()
    };
    let (disk_name, health) = own.unwrap_or_default();
    let action = match (scanning, run) {
        (Some(scan), _) => Action::Running(scan.id.clone()),
        (_, Some(run)) if run.available => Action::Open(Box::new(run.clone())),
        (_, Some(_)) => Action::Rescan,
        _ => Action::Scan,
    };
    let (words, spoken, glyph) = match action {
        Action::Running(_) => (
            "common.open",
            "home.openScanningName",
            "arrow-up-right-bold",
        ),
        Action::Open(_) => ("common.open", "home.openVolumeName", "arrow-up-right-bold"),
        Action::Rescan => (
            "scan.rescan",
            "home.rescanVolumeName",
            "arrows-clockwise-bold",
        ),
        Action::Scan => ("home.scan", "home.scanVolumeName", "scan-bold"),
    };
    let spoken = t_with(cx, spoken, &[("name", &name)]);
    let mount = volume.mount.clone();
    let on_click = move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
        action.run(&mount, window, cx);
    };

    let elevated = (scanning.is_none() && has_file_table(volume)).then(|| {
        let mount = volume.mount.clone();
        IconButton::new(
            SharedString::from(format!("scan-admin-{}", volume.id)),
            "shield-bold",
            t_with(cx, "home.scanVolumeAdmin", &[("name", &name)]),
        )
        .small()
        .on_click(move |_, _, cx| scan_as_administrator(&mount, cx))
    });

    let mut details = vec![bytes(usage.total), volume.file_system.clone()];
    if primary && !disk_name.is_empty() && disk_name != name {
        details.push(disk_name.to_owned());
    }
    if volume.is_home && disks.several {
        details.push(t(cx, "home.startupDisk").to_string());
    }
    details.retain(|detail| !detail.is_empty());
    let glyph_ink = if volume.network {
        colors.info
    } else if volume.removable {
        colors.warning
    } else if volume.is_home {
        colors.text_soft
    } else {
        colors.muted
    };
    let health_name = if disk_name.is_empty() {
        &name
    } else {
        disk_name
    };
    let mut forecasts = list(&disks.store.forecasts).iter();
    let forecast = forecasts
        .find(|forecast| forecast.volume_id == volume.id)
        .and_then(|forecast| forecast_note(forecast, window, cx));
    let (side_forecast, meta_forecast) = if primary {
        (forecast, None)
    } else {
        (None, forecast)
    };

    let head = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .items_start_dir(cx)
        .gap(px(4.))
        .child(
            div()
                .w_full()
                .flex_row_dir(cx)
                .items_baseline()
                .gap(px(10.))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(if primary { FS_SECTION } else { FS_CARD })
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(SharedString::from(name.clone())),
                )
                .children(run_note(scanning, run, cx)),
        )
        .child(
            div()
                .flex_row_dir(cx)
                .flex_wrap()
                .items_center()
                .gap_x(px(6.))
                .gap_y(px(4.))
                .text_size(FS_META)
                .text_color(colors.muted)
                .child(crate::i18n::joined(&details))
                .when(name != volume.mount, |this| {
                    this.child("·").child(
                        div()
                            .max_w(px(230.))
                            .truncate()
                            .text_size(FS_MICRO)
                            .child(ltr(&volume.mount)),
                    )
                })
                .when(volume.removable, |this| {
                    this.child(tag(t(cx, "home.removable"), TagTone::Neutral, cx))
                })
                .when(volume.network, |this| {
                    this.child(tag(t(cx, "home.networkVolume"), TagTone::Neutral, cx))
                })
                .children(health.and_then(|health| {
                    health::chip(health, &health_name.to_owned().into(), primary, cx)
                }))
                .children(meta_forecast),
        );

    let free = free_figure(volume, usage, primary, window, cx);
    let types = run
        .and_then(|run| run.meta.catalog.as_ref())
        .map(|catalog| type_shares(&catalog.types, usage))
        .unwrap_or_default();
    let key: Vec<_> = types
        .iter()
        .map(|part| {
            (
                type_color(part.file_type, is_light(cx)),
                t(cx, &format!("types.{}", part.file_type.as_str())),
                SharedString::from(bytes(part.bytes)),
            )
        })
        .collect();
    let track = div()
        .flex_row_dir(cx)
        .w_full()
        .h(px(if primary { 12. } else { 8. }))
        .rounded_full()
        .overflow_hidden()
        .bg(colors.surface_sunken);
    let track = if types.is_empty() {
        track.child(
            div()
                .h_full()
                .w(relative(usage.fraction() as f32))
                .min_w(px(2.))
                .rounded_full()
                .bg(match usage.level() {
                    Level::Ok => colors.accent,
                    Level::Low => colors.warning_mark,
                    Level::Critical => colors.negative,
                }),
        )
    } else {
        let last = types.len() - 1;
        track
            .gap(px(1.5))
            .children(
                types
                    .iter()
                    .zip(&key)
                    .enumerate()
                    .map(|(index, (part, (color, ..)))| {
                        div()
                            .flex_none()
                            .h_full()
                            .w(relative(part.share as f32))
                            .min_w(px(3.))
                            .bg(*color)
                            .when(index == 0, |this| this.rounded_s(px(6.), cx))
                            .when(index == last, |this| this.rounded_e(px(6.), cx))
                    }),
            )
    };

    if !primary {
        let track = if key.is_empty() {
            track.into_any_element()
        } else {
            let hint = Hint {
                key,
                ..Hint::default()
            };
            hinted_text(
                SharedString::from(format!("types-{}", volume.id)),
                track,
                hint,
                window,
                cx,
            )
            .rounded_full()
            .into_any_element()
        };
        return div()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(16.))
            .px(px(16.))
            .py(px(14.))
            .child(icon("hard-drive-bold", px(18.), glyph_ink))
            .child(head.min_w(px(180.)))
            .child(
                div()
                    .flex_basis(px(0.))
                    .flex_grow(1.4)
                    .min_w(px(200.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(track)
                    .child(
                        div()
                            .flex_row_dir(cx)
                            .items_baseline()
                            .justify_between()
                            .text_size(FS_MICRO)
                            .text_color(colors.muted)
                            .child(t_with(cx, "home.used", &[("size", &bytes(usage.used))]))
                            .child(free),
                    ),
            )
            .children(elevated)
            .child(
                IconButton::new(
                    SharedString::from(format!("scan-{}", volume.id)),
                    glyph,
                    spoken,
                )
                .small()
                .on_click(on_click),
            )
            .into_any_element();
    }

    let purgeable = volume.purgeable_bytes.filter(|bytes| *bytes > 0);
    let mut used = t_with(cx, "home.used", &[("size", &bytes(usage.used))]).to_string();
    if let Some(purgeable) = purgeable {
        used.push_str(" · ");
        used.push_str(&t_with(
            cx,
            "home.purgeableShort",
            &[("size", &bytes(purgeable))],
        ));
    }
    let narrow = content_width(cx) < px(680.);
    let side = div()
        .flex_none()
        .flex_row_dir(cx)
        .items_center()
        .gap(px(16.))
        .when(narrow, |this| this.w_full().justify_between())
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .map(|this| {
                    if narrow {
                        this.items_start_dir(cx)
                    } else {
                        this.items_end_dir(cx)
                    }
                })
                .child(free)
                .child(
                    div()
                        .text_size(FS_META)
                        .text_color(colors.muted)
                        .child(used),
                )
                .children(side_forecast),
        )
        .children(elevated)
        .child(
            Button::new("scan-primary", t(cx, words))
                .name(spoken)
                .variant(ButtonVariant::Primary)
                .on_click(on_click),
        );
    let legend = if key.is_empty() {
        div()
            .flex_row_dir(cx)
            .justify_between()
            .gap(px(8.))
            .text_size(FS_MICRO)
            .text_color(colors.muted)
            .child(t(cx, "home.scanForBreakdown"))
            .child(total_used(usage, cx))
            .into_any_element()
    } else {
        div()
            .flex_row_dir(cx)
            .flex_wrap()
            .gap_x(px(16.))
            .gap_y(px(6.))
            .text_size(FS_META)
            .text_color(colors.text_soft)
            .id("type-breakdown")
            .role(Role::List)
            .aria_label(t(cx, "home.typeBreakdown"))
            .children(key.into_iter().map(|(color, name, size)| {
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(6.))
                    .child(div().flex_none().size(px(8.)).rounded_full().bg(color))
                    .child(name)
                    .child(div().text_color(colors.muted).child(size))
            }))
            .into_any_element()
    };
    div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .p(px(20.))
        .child(
            div()
                .flex_row_dir(cx)
                .items_center()
                .gap(px(14.))
                .when(narrow, |this| this.flex_wrap())
                .child(icon("hard-drive-duotone", px(20.), glyph_ink))
                .child(head)
                .child(side),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(track)
                .child(legend),
        )
        .into_any_element()
}

/// Beside a volume's name: the scan under way, or when it was last scanned.
fn run_note(
    scanning: Option<&ScanSummary>,
    run: Option<&HistoryEntry>,
    cx: &App,
) -> Option<impl IntoElement + use<>> {
    let muted = tokens(cx).muted;
    let note = div()
        .id("volume-run")
        .min_w_0()
        .flex_row_dir(cx)
        .items_center()
        .gap(px(6.))
        .text_size(FS_META)
        .text_color(muted);
    if let Some(scan) = scanning {
        let progress = scan.progress.as_ref();
        let size = progress.map_or(scan.totals.allocated, |progress| progress.allocated);
        let text = t_with(cx, "home.scanningNow", &[("size", &bytes(size))]);
        return Some(
            note.role(Role::Status)
                .aria_label(text.clone())
                .child(spinner(px(12.), muted))
                .child(div().min_w_0().truncate().child(text)),
        );
    }
    let run = run?;
    let live = Live::of(&run.meta.live, run.available);
    let shown = matches!(live, Live::Watching | Live::Paused | Live::OutOfSync);
    Some(
        note.child(div().min_w_0().truncate().child(scanned_when(run, cx)))
            .children(shown.then(|| live.badge(cx)).flatten()),
    )
}

fn free_figure(
    volume: &VolumeInfo,
    usage: Usage,
    primary: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let colors = tokens(cx).clone();
    let free = bytes(usage.free());
    let tight = usage.level() != Level::Ok;
    let text = if tight {
        t_with(cx, "home.diskPressure", &[("free", &free)])
    } else {
        t_with(cx, "home.free", &[("size", &free)])
    };
    let ink = match (tight, primary) {
        (true, _) => colors.warning,
        (_, true) => colors.text,
        _ => colors.text_soft,
    };
    let text = div()
        .text_size(if primary { FS_CARD } else { FS_META })
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(ink)
        .child(text);
    let Some(purgeable) = volume.purgeable_bytes.filter(|bytes| *bytes > 0) else {
        return text.into_any_element();
    };
    let hint = t_with(cx, "home.purgeableHint", &[("size", &bytes(purgeable))]);
    let id = SharedString::from(format!("free-{}", volume.id));
    hinted_text(id, text, Hint::sentence(hint), window, cx).into_any_element()
}

/// Days until a volume fills up, when the readings are good enough to say.
fn days_left(forecast: &SpaceForecast) -> Option<u32> {
    let confident = matches!(
        forecast.confidence,
        ForecastConfidence::Medium | ForecastConfidence::High
    );
    forecast
        .days_until_full
        .filter(|days| (1..=365).contains(days))
        .filter(|_| confident && forecast.trend == ForecastTrend::Filling)
}

fn forecast_note(
    forecast: &SpaceForecast,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let days = days_left(forecast)?;
    let colors = tokens(cx).clone();
    let span = ((f64::from(forecast.span_hours) / 24.).round() as u64).max(1);
    let hint = t_with(
        cx,
        if span == 1 {
            "home.forecastHintOne"
        } else {
            "home.forecastHint"
        },
        &[
            ("rate", &bytes(forecast.bytes_per_day.unsigned_abs())),
            ("days", &count(span)),
        ],
    );
    let text = t_with(
        cx,
        if days == 1 {
            "home.fillsInOne"
        } else {
            "home.fillsIn"
        },
        &[("days", &days.to_string())],
    );
    let id = SharedString::from(format!("forecast-{}", forecast.volume_id));
    Some(
        hinted_text(id, text, Hint::sentence(hint), window, cx)
            .text_size(FS_META)
            .text_color(colors.muted)
            .when(days <= 30, |this| {
                this.text_color(colors.warning)
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .into_any_element(),
    )
}

impl Render for HomePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = Page::new(t(cx, "nav.scan"), &self.scroll)
            .fill()
            .action(
                IconButton::new(
                    "scan-settings",
                    "sliders-horizontal-bold",
                    t(cx, "home.scanSettings"),
                )
                .on_click(|_, window, cx| crate::features::scan::settings::open(window, cx)),
            )
            .action(
                div().me(px(-8.), cx).child(
                    IconButton::new(
                        "choose-folder",
                        "folder-open-bold",
                        t(cx, "common.chooseFolder"),
                    )
                    .on_click(|_, _, cx| {
                        store(cx).update(cx, |store, cx| store.choose("common.chooseFolder", cx));
                    }),
                ),
            );
        let shared = store(cx).read(cx).shared.clone();
        if shared.volumes.is_waiting()
            || shared.history.is_waiting()
            || (cfg!(target_os = "macos") && shared.access.is_waiting())
        {
            return page.child(sr_status(t(cx, "common.loading")));
        }
        let runs: Runs = by_location(list(&shared.history))
            .into_iter()
            .map(|(key, runs)| (key, runs.into_iter().cloned().collect()))
            .collect();
        let disks = self.disks(&shared, &runs, window, cx);
        let start = self.start_cards(&shared, &runs, cx);
        let recent = self.recent(&shared, cx);
        let colors = tokens(cx).clone();
        page.child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .mx(-PAGE_PAD)
                .mb(-PAGE_PAD)
                .child(ScrollBounce::new(
                    "bounce",
                    &self.scroll,
                    div()
                        .id("home-content")
                        .debug_selector(|| "home-content".into())
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .px(PAGE_PAD)
                        .pt(px(2.))
                        .pb(PAGE_PAD)
                        .flex()
                        .flex_col()
                        .gap(px(24.))
                        .child(self.access.clone())
                        .child(disks)
                        .child(start)
                        .child(recent)
                        .child(
                            div()
                                .flex_none()
                                .mt_auto()
                                .pt(px(8.))
                                .flex()
                                .justify_center()
                                .child(
                                    div()
                                        .flex_row_dir(cx)
                                        .items_center()
                                        .gap(px(8.))
                                        .px(px(16.))
                                        .py(px(8.))
                                        .rounded(RADIUS_MD)
                                        .bg(colors.surface_sunken)
                                        .text_size(FS_META)
                                        .text_color(colors.muted)
                                        .child(icon("hand-grabbing-bold", px(15.), colors.muted))
                                        .child(t(cx, "home.dropHint")),
                                ),
                        ),
                ))
                .vertical_scrollbar(&self.scroll),
        )
    }
}
