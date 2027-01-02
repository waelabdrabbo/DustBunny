//! The status cards: one reading each, with its figures on hover.

use super::widgets::{Tone, core_bars, fan_bars, fan_share, parts_bar, pillars, wave};
use super::{History, Peaks, ready};
use crate::components::{Button, PILL, card_grid, icon, skeleton};
use crate::features::home::health;
use crate::format::{bytes, celsius, count, ltr, memory, percent, rate, uptime};
use crate::i18n::{line, t, t_count, t_with};
use crate::menus::Navigate;
use crate::page::content_width;
use crate::router::Route;
use crate::theme::{
    FS_BODY, FS_HEADING, FS_META, FS_MICRO, FS_READ, FS_TITLE, RADIUS_MD, RADIUS_SM, tokens,
    ui_font,
};
use dustbunny_core::disk_health::{DiskHealth, HealthStatus};
use dustbunny_core::system_status::{
    BatteryState, BatteryStatus, ConnectionKind, DiskSpace, FanSpeed, LiveStatus, MemoryPressure,
    MemoryUse, Problem, ProcessorUse, Reading,
};
use gpui::{
    Anchor, AnyElement, App, Div, ElementId, FontWeight, InteractiveElement, Interactivity,
    IntoElement, ParentElement as _, Pixels, Role, SharedString, StyleRefinement, Styled, Window,
    div, prelude::*, px, relative,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::{Selectable, popover::Popover};

const STRIP: Pixels = px(36.);
const COMPACT_STRIP: Pixels = px(22.);
const PANEL_GAP: Pixels = px(6.);
/// Keeps the few bytes an idle disk writes from filling the wave.
const QUIET_DISK: f32 = 1_000_000.;

type Rows = Vec<(SharedString, SharedString)>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Ready,
    Measuring,
    Unavailable,
}

impl<T> From<&Reading<T>> for State {
    fn from(reading: &Reading<T>) -> Self {
        match reading {
            Reading::Ready { .. } => Self::Ready,
            Reading::Measuring => Self::Measuring,
            Reading::Unavailable => Self::Unavailable,
        }
    }
}

struct Card {
    id: &'static str,
    icon: &'static str,
    title: SharedString,
    state: State,
    badge: Option<SharedString>,
    details: Rows,
    figure: SharedString,
    figure_note: Option<SharedString>,
    aside: Option<AnyElement>,
    caption: Option<SharedString>,
    /// Stands at the far end of the caption's line.
    caption_end: Option<SharedString>,
    drawing: Option<AnyElement>,
}

#[derive(IntoElement)]
struct BadgeTrigger(gpui_base::Button);

impl BadgeTrigger {
    fn new(id: impl Into<ElementId>, cx: &App) -> Self {
        let ring = tokens(cx).focus_ring();
        Self(
            gpui_base::Button::new(id)
                .flex_none()
                .focus_visible(|style| style.shadow(ring)),
        )
    }
}

impl Styled for BadgeTrigger {
    fn style(&mut self) -> &mut StyleRefinement {
        self.0.style()
    }
}

impl InteractiveElement for BadgeTrigger {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.0.interactivity()
    }
}

impl Selectable for BadgeTrigger {
    fn selected(self, selected: bool) -> Self {
        Self(self.0.selected(selected).aria_expanded(selected))
    }

    fn is_selected(&self) -> bool {
        self.0.is_selected()
    }
}

impl RenderOnce for BadgeTrigger {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.0
    }
}

impl Card {
    fn new(id: &'static str, icon: &'static str, title: SharedString, state: State) -> Self {
        Self {
            id,
            icon,
            title,
            state,
            badge: None,
            details: Vec::new(),
            figure: SharedString::default(),
            figure_note: None,
            aside: None,
            caption: None,
            caption_end: None,
            drawing: None,
        }
    }

    fn draw(self, compact: bool, cx: &App) -> AnyElement {
        let colors = tokens(cx).clone();
        let measuring = self.state == State::Measuring;
        let ready = self.state == State::Ready;
        let (badge_height, badge_pad, badge_text) = if compact {
            (px(18.), px(5.), FS_MICRO)
        } else {
            (px(22.), px(8.), FS_META)
        };
        let caption: Vec<_> = [self.caption, self.caption_end]
            .into_iter()
            .flatten()
            .filter(|_| ready)
            .collect();
        // Beside a drawing the panel leaves the caption to the badge's details.
        let (beside, below) = if compact {
            let beside = if self.drawing.is_none() {
                caption
            } else {
                Vec::new()
            };
            (beside, Vec::new())
        } else {
            (Vec::new(), caption)
        };
        let badge = self.badge.filter(|_| ready).map(|text| {
            let pill = |this: Div| {
                this.flex()
                    .flex_none()
                    .items_center()
                    .h(badge_height)
                    .px(badge_pad)
                    .rounded(PILL)
                    .bg(colors.control_bg)
                    .text_size(badge_text)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.text_soft)
            };
            if self.details.is_empty() {
                return pill(div()).child(text).into_any_element();
            }
            let details = self.details;
            let trigger = BadgeTrigger(
                BadgeTrigger::new((self.id, 1usize), cx)
                    .0
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(badge_height)
                    .px(badge_pad)
                    .rounded(PILL)
                    .bg(colors.control_bg)
                    .text_size(badge_text)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.text_soft)
                    .cursor_pointer()
                    .hover(|style| style.bg(colors.control_bg_hover).text_color(colors.text))
                    .child(text),
            );
            Popover::new((self.id, 0usize))
                .anchor(Anchor::TopRight)
                .appearance(false)
                .trigger(trigger)
                .content(move |_, _, cx| {
                    let colors = tokens(cx);
                    div()
                        .font(ui_font(cx))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .max_w(px(420.))
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(RADIUS_SM)
                        .bg(colors.surface_raised)
                        .shadow(colors.shadow_dialog.clone())
                        .line_height(relative(1.45))
                        .text_color(colors.text)
                        .children(details.iter().cloned().map(|(name, reading)| {
                            div()
                                .flex_row_dir(cx)
                                .items_baseline()
                                .justify_between()
                                .gap(px(16.))
                                .min_w(px(220.))
                                .py(px(2.))
                                .text_size(FS_META)
                                .child(div().flex_none().text_color(colors.muted).child(name))
                                .child(div().font_weight(FontWeight::MEDIUM).child(reading))
                        }))
                })
                .into_any_element()
        });
        let figure = div()
            .flex_row_dir(cx)
            .flex_wrap()
            .items_baseline()
            .gap_x(px(8.))
            .gap_y(px(4.))
            .line_height(relative(1.2))
            .map(|this| match self.state {
                State::Ready => this
                    .text_size(if compact { FS_HEADING } else { FS_TITLE })
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.figure)
                    .children(self.figure_note.map(|note| {
                        div()
                            .text_size(if compact { FS_META } else { FS_BODY })
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.muted)
                            .relative()
                            .top(px(if compact { -1. } else { -2.6 }))
                            .child(note)
                    })),
                State::Measuring => this.child(skeleton(
                    px(96.).into(),
                    if compact { 18. } else { 24. },
                    cx,
                )),
                State::Unavailable => this
                    .text_size(if compact { FS_META } else { FS_READ })
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.muted)
                    .child(t(cx, "status.unavailable")),
            });
        frame(compact, cx)
            .id(self.id)
            .role(Role::Region)
            .aria_label(self.title.clone())
            .child(
                div()
                    .flex_row_dir(cx)
                    .when(!compact, |this| this.flex_wrap())
                    .items_center()
                    .justify_between()
                    .gap_x(px(if compact { 4. } else { 8. }))
                    .gap_y(px(6.))
                    .min_w_0()
                    .child(
                        div()
                            .flex_row_dir(cx)
                            .items_center()
                            .gap(px(if compact { 4. } else { 8. }))
                            .min_w_0()
                            .text_size(if compact { FS_MICRO } else { FS_BODY })
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.text_soft)
                            .child(icon(
                                self.icon,
                                px(if compact { 14. } else { 16. }),
                                colors.text_soft,
                            ))
                            .child(div().min_w_0().truncate().child(self.title)),
                    )
                    .children(badge)
                    .when(measuring, |this| {
                        this.child(skeleton(px(56.).into(), badge_height.into(), cx))
                    }),
            )
            .child(
                div()
                    .flex_row_dir(cx)
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_x(px(4.))
                    .gap_y(px(6.))
                    .min_h(px(if compact { 22. } else { 30. }))
                    .child(figure)
                    .children(beside.into_iter().map(|text| {
                        div()
                            .min_w_0()
                            .text_size(FS_MICRO)
                            .text_color(colors.muted)
                            .child(text)
                    }))
                    .children(self.aside.filter(|_| ready)),
            )
            .children(self.drawing.filter(|_| ready).map(|drawing| {
                div()
                    .w_full()
                    .h(if compact { COMPACT_STRIP } else { STRIP })
                    .child(drawing)
            }))
            .when(!below.is_empty(), |this| {
                this.child(
                    div()
                        .mt_auto()
                        .flex_row_dir(cx)
                        .flex_wrap()
                        .justify_between()
                        .gap_x(px(8.))
                        .min_w_0()
                        .text_size(FS_META)
                        .text_color(colors.muted)
                        .children(below.into_iter().map(|text| div().min_w_0().child(text))),
                )
            })
            .when(measuring, |this| {
                this.child(waiting_strip(compact, cx))
                    .when(!compact, |this| {
                        this.child(
                            skeleton(relative(0.68).into(), 10., cx)
                                .mt_auto()
                                .mb(px(4.)),
                        )
                    })
            })
            .into_any_element()
    }
}

fn frame(compact: bool, cx: &App) -> Div {
    let colors = tokens(cx);
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .map(|this| {
            if compact {
                this.gap(px(4.)).p(px(8.))
            } else {
                this.min_h(px(168.)).gap(px(10.)).p(px(16.))
            }
        })
        .rounded(RADIUS_MD)
        .bg(colors.surface)
        .shadow(colors.shadow_card.clone())
}

fn waiting_strip(compact: bool, cx: &App) -> Div {
    div()
        .flex()
        .items_center()
        .h(if compact { COMPACT_STRIP } else { STRIP })
        .child(skeleton(relative(1.).into(), 10., cx))
}

fn grid(cards: Vec<AnyElement>, cx: &App) -> Div {
    let width = content_width(cx);
    let columns = if width > px(820.) {
        4
    } else if width > px(460.) {
        2
    } else {
        1
    };
    card_grid(columns, px(16.), cards, true, cx).flex_none()
}

/// The health card over pairs of the others; an odd one takes a whole row.
fn stack(cards: Vec<Card>, cx: &App) -> Div {
    let mut cards = cards.into_iter();
    let mut rows: Vec<Vec<Card>> = cards.next().map(|first| vec![first]).into_iter().collect();
    while let Some(first) = cards.next() {
        rows.push([Some(first), cards.next()].into_iter().flatten().collect());
    }
    div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(PANEL_GAP)
        .children(rows.into_iter().map(|mut row| {
            if let [alone] = row.as_mut_slice() {
                alone.drawing = None;
            }
            div().flex_row_dir(cx).gap(PANEL_GAP).children(
                row.into_iter()
                    .map(|card| div().flex_1().min_w_0().flex().child(card.draw(true, cx))),
            )
        }))
}

/// The grid before the first reading, laid out as it will be.
pub fn waiting(cx: &App) -> Div {
    const WIDTHS: [(f32, f32); 8] = [
        (0.44, 0.72),
        (0.38, 0.64),
        (0.34, 0.76),
        (0.42, 0.68),
        (0.48, 0.58),
        (0.36, 0.7),
        (0.4, 0.62),
        (0.3, 0.54),
    ];
    let cards = WIDTHS.map(|(title, caption)| {
        frame(false, cx)
            .child(
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(skeleton(relative(title).into(), 12., cx))
                    .child(skeleton(px(56.).into(), 22., cx)),
            )
            .child(div().min_h(px(30.)).flex().items_center().child(skeleton(
                px(96.).into(),
                24.,
                cx,
            )))
            .child(waiting_strip(false, cx))
            .child(
                skeleton(relative(caption).into(), 10., cx)
                    .mt_auto()
                    .mb(px(4.)),
            )
            .into_any_element()
    });
    grid(cards.into(), cx)
}

fn has(problems: &[Problem], wanted: impl Fn(&Problem) -> bool) -> bool {
    problems.iter().any(wanted)
}

fn busy(problems: &[Problem]) -> bool {
    has(problems, |it| matches!(it, Problem::BusyProcessor { .. }))
}

fn short_of_memory(problems: &[Problem]) -> bool {
    has(problems, |it| matches!(it, Problem::LowMemory { .. }))
}

pub fn problem_text(problem: &Problem, spoken: bool, cx: &App) -> SharedString {
    match problem {
        Problem::LowDisk { name, .. } if spoken => {
            t_with(cx, "status.problemDiskSpoken", &[("name", name)])
        }
        Problem::LowDisk {
            name,
            available_bytes,
            ..
        } => t_with(
            cx,
            "status.problemDisk",
            &[("size", &bytes(*available_bytes)), ("name", name)],
        ),
        Problem::LowMemory { .. } => t(cx, "status.problemMemory"),
        Problem::BusyProcessor { .. } => t(cx, "status.problemProcessor"),
    }
}

fn cores(total: u64, cx: &App) -> SharedString {
    t_count(cx, "status.cores", total, &[("formatted", &count(total))])
}

fn cycles(total: u32, cx: &App) -> SharedString {
    let formatted = count(total.into());
    t_count(
        cx,
        "status.cycles",
        total.into(),
        &[("formatted", &formatted)],
    )
}

fn pressure(level: MemoryPressure, cx: &App) -> SharedString {
    t(
        cx,
        match level {
            MemoryPressure::Normal => "status.pressure.normal",
            MemoryPressure::Elevated => "status.pressure.elevated",
            MemoryPressure::High => "status.pressure.high",
        },
    )
}

fn joined(parts: impl IntoIterator<Item = Option<SharedString>>) -> Option<SharedString> {
    let parts: Vec<_> = parts
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .collect();
    (!parts.is_empty()).then(|| crate::i18n::joined(&parts))
}

fn whole(share: f32) -> String {
    percent(share.into(), 0)
}

fn used_share(disk: &DiskSpace) -> f32 {
    if disk.total_bytes == 0 {
        return 0.;
    }
    (1. - disk.available_bytes as f64 / disk.total_bytes as f64) as f32
}

/// A temperature beside the highest one seen since the page opened.
fn heat(degrees: f32, peak: Option<f32>, cx: &App) -> SharedString {
    let peak = peak.map(|peak| t_with(cx, "status.detailMax", &[("value", &celsius(peak))]));
    joined([Some(celsius(degrees).into()), peak]).unwrap_or_default()
}

/// Collects a hover card's lines, leaving out what this machine has not got.
struct Details<'a>(Rows, &'a App);

impl Details<'_> {
    fn add(&mut self, key: &str, value: impl Into<SharedString>) {
        self.0.push((t(self.1, key), value.into()));
    }

    fn maybe(&mut self, key: &str, value: Option<impl Into<SharedString>>) {
        if let Some(value) = value {
            self.add(key, value);
        }
    }
}

/// What the cards read from.
pub struct Readings<'a> {
    pub live: &'a LiveStatus,
    pub disk: &'a Reading<DiskSpace>,
    pub battery: Option<&'a Reading<BatteryStatus>>,
    /// The home drive, on a computer without a battery.
    pub drive: Option<Reading<DiskHealth>>,
    pub problems: &'a [Problem],
    pub peaks: Peaks,
    pub history: &'a History,
}

pub fn cards(from: &Readings, window: &mut Window, cx: &mut App) -> Div {
    let mut all = vec![
        health(from, cx),
        processor(from, window, cx),
        memory_card(from, window, cx),
        disk_card(disk_activity(from, cx), disk(from, window, cx)),
        network(from, cx),
    ];
    all.extend(from.battery.map(|reading| battery(reading, from, cx)));
    all.extend(
        from.live
            .graphics
            .as_ref()
            .map(|reading| graphics(reading, from, cx)),
    );
    all.extend(fans(from, window, cx));
    if let Some(drive) = &from.drive {
        all.push(drive_health(drive, window, cx));
    }
    let all = all.into_iter().map(|card| card.draw(false, cx)).collect();
    grid(all, cx)
}

/// Disk activity with the free space and details of the disk space card, which
/// stands in where the computer does not report activity.
fn disk_card(activity: Option<Card>, space: Card) -> Card {
    let Some(mut activity) = activity.filter(|card| card.state != State::Unavailable) else {
        return space;
    };
    if space.state == State::Ready {
        activity.badge = Some(space.figure);
        activity.details.extend(space.details);
        activity.aside = space.aside;
    }
    activity
}

/// The same cards for the tray's narrow panel.
pub fn panel_cards(from: &Readings, window: &mut Window, cx: &mut App) -> Div {
    let mut all = vec![health(from, cx), processor(from, window, cx)];
    all.extend(
        from.live
            .graphics
            .as_ref()
            .map(|reading| graphics(reading, from, cx)),
    );
    all.push(memory_card(from, window, cx));
    all.push(disk(from, window, cx));
    all.extend(disk_activity(from, cx));
    all.push(network(from, cx));
    all.extend(fans(from, window, cx));
    all.extend(from.battery.map(|reading| battery(reading, from, cx)));
    stack(all, cx)
}

/// The panel before its first reading.
pub fn panel_waiting(cx: &App) -> Div {
    let card = |id, icon, key| Card::new(id, icon, t(cx, key), State::Measuring);
    stack(
        vec![
            card("status-health", "heartbeat-duotone", "status.health"),
            card("status-processor", "cpu-duotone", "status.processor"),
            card("status-memory", "memory-duotone", "status.memory"),
            card("status-disk", "hard-drive-duotone", "status.disk"),
            card("status-network", "wifi-high-duotone", "status.network"),
        ],
        cx,
    )
}

/// How well the machine is doing, from 100 down.
fn score(
    processor: Option<&ProcessorUse>,
    memory: Option<&MemoryUse>,
    disk: Option<&DiskSpace>,
    battery: Option<&BatteryStatus>,
    heat: Option<f32>,
    problems: &[Problem],
) -> u32 {
    let mut lost = 0;
    lost += if has(problems, |it| matches!(it, Problem::LowDisk { .. })) {
        20
    } else {
        match disk.map(used_share) {
            Some(used) if used > 0.9 => 10,
            Some(used) if used > 0.8 => 5,
            _ => 0,
        }
    };
    lost += if short_of_memory(problems) {
        20
    } else {
        match memory.map(|memory| memory.pressure) {
            Some(MemoryPressure::High) => 15,
            Some(MemoryPressure::Elevated) => 8,
            _ => 0,
        }
    };
    lost += if busy(problems) {
        15
    } else {
        match processor.map(|processor| processor.usage) {
            Some(usage) if usage > 0.85 => 10,
            Some(usage) if usage > 0.65 => 5,
            _ => 0,
        }
    };
    lost += match heat {
        Some(heat) if heat >= 90. => 10,
        Some(heat) if heat >= 80. => 5,
        _ => 0,
    };
    if battery
        .and_then(|battery| battery.health)
        .is_some_and(|health| health < 0.8)
    {
        lost += 5;
    }
    100 - lost
}

/// A processor's name without trademarks, its core count, its clock speed or
/// its built-in graphics.
fn chip_name(name: &str) -> String {
    let mut plain = name.to_owned();
    for mark in ["(R)", "(r)", "(TM)", "(tm)"] {
        plain = plain.replace(mark, "");
    }
    plain
        .split_whitespace()
        .take_while(|word| !["@", "w/", "with"].contains(word))
        .filter(|word| {
            let word = word.to_ascii_lowercase();
            !["cpu", "processor"].contains(&word.as_str())
                && !word.ends_with("-core")
                && !word.ends_with("-cores")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn health(from: &Readings, cx: &App) -> Card {
    let live = from.live;
    let processor = ready(&live.processor);
    let memory_use = ready(&live.memory);
    let disk = ready(from.disk);
    let battery = from.battery.and_then(ready);
    let heat = processor_heat(live);
    let score = score(processor, memory_use, disk, battery, heat, from.problems);
    let rating = match score {
        90.. => "status.healthRating.excellent",
        75.. => "status.healthRating.good",
        50.. => "status.healthRating.fair",
        _ => "status.healthRating.attention",
    };

    let info = &live.system_info;
    let chip = processor
        .map(|processor| processor.name.clone())
        .filter(|name| !name.is_empty());
    let mut details = Details(Vec::new(), cx);
    details.maybe("status.detailChip", chip);
    details.maybe(
        "status.detailCpuCores",
        processor.map(|processor| count(processor.cores as u64)),
    );
    details.maybe(
        "status.detailGpuCores",
        info.gpu_cores.map(|cores| count(cores.into())),
    );
    details.maybe("status.memory", memory_use.map(|it| memory(it.total_bytes)));
    details.maybe("status.detailOs", info.os_version.as_ref().map(ltr));
    match &info.model_identifier {
        Some(model) => details.add("status.detailModelId", ltr(model)),
        None => details.maybe("status.detailHost", info.host_name.as_ref().map(ltr)),
    }
    let up = live.uptime_seconds.filter(|up| *up > 0);
    details.maybe("status.detailUptime", up.map(|up| uptime(up, cx)));

    let mut pillar = vec![
        (
            t(cx, "status.healthPillar.cpu"),
            processor.map(|it| busy(from.problems) || it.usage > 0.85),
        ),
        (
            t(cx, "status.healthPillar.memory"),
            memory_use
                .map(|it| short_of_memory(from.problems) || it.pressure != MemoryPressure::Normal),
        ),
        (
            t(cx, "status.healthPillar.disk"),
            disk.map(|disk| {
                has(from.problems, |it| matches!(it, Problem::LowDisk { .. }))
                    || used_share(disk) > 0.85
            }),
        ),
    ];
    if let Some(heat) = heat {
        pillar.push((t(cx, "status.healthPillar.temp"), Some(heat >= 80.)));
    } else if let Some(battery) = battery {
        let worn = battery.health.is_some_and(|health| health < 0.8);
        pillar.push((
            t(cx, "status.healthPillar.battery"),
            Some(worn || is_low(battery)),
        ));
    }

    let title = t(cx, "status.health");
    let mut card = Card::new(
        "status-health",
        "heartbeat-duotone",
        title.clone(),
        State::Ready,
    );
    card.badge = Some(t(cx, "status.details"));
    card.details = details.0;
    card.figure = count(score.into()).into();
    card.figure_note = Some(t(cx, rating));
    card.caption = Some(match (from.problems.first(), up) {
        (Some(problem), _) => problem_text(problem, false, cx),
        (None, Some(up)) => t_with(cx, "status.uptime", &[("duration", &uptime(up, cx))]),
        (None, None) => t(cx, "status.healthNormal"),
    });
    card.drawing = Some(pillars(score, title, pillar, cx).into_any_element());
    card
}

pub fn processor_heat(live: &LiveStatus) -> Option<f32> {
    let heat = live.temperature.as_ref()?.processor.as_ref()?;
    ready(heat).copied()
}

pub fn graphics_heat(live: &LiveStatus) -> Option<f32> {
    let heat = live.temperature.as_ref()?.graphics.as_ref()?;
    ready(heat).copied()
}

fn processor(from: &Readings, window: &mut Window, cx: &mut App) -> Card {
    let live = from.live;
    let title = t(cx, "status.processor");
    let mut card = Card::new(
        "status-processor",
        "cpu-duotone",
        title.clone(),
        (&live.processor).into(),
    );
    let Some(processor) = ready(&live.processor) else {
        return card;
    };
    let temperature = processor_heat(live);
    let logical = processor.cores as u64;
    let mut details = Details(Vec::new(), cx);
    details.maybe(
        "status.processorTemperature",
        temperature.map(|it| heat(it, from.peaks.processor, cx)),
    );
    details.maybe(
        "status.detailFrequency",
        processor
            .frequency_mhz
            .filter(|mhz| *mhz > 0)
            .map(|mhz| match mhz {
                1000.. => ltr(format_args!("{:.2} GHz", mhz as f64 / 1000.)),
                _ => ltr(format_args!("{mhz} MHz")),
            }),
    );
    details.maybe(
        "status.detailLoadAverage",
        processor
            .load_average
            .map(|[one, five, fifteen]| ltr(format_args!("{one:.2} · {five:.2} · {fifteen:.2}"))),
    );
    let physical = processor
        .physical_cores
        .filter(|physical| *physical > 0 && *physical != processor.cores);
    details.add(
        "status.detailCores",
        match physical {
            Some(physical) => t_with(
                cx,
                "status.detailCoreBreakdown",
                &[
                    ("physical", &count(physical as u64)),
                    ("logical", &count(logical)),
                ],
            ),
            None => cores(logical, cx),
        },
    );
    if !processor.name.is_empty() {
        details.add("status.detailModel", processor.name.clone());
    }
    card.details = details.0;
    card.badge = Some(temperature.map_or_else(|| cores(logical, cx), |it| celsius(it).into()));
    card.figure = whole(processor.usage).into();
    card.caption = joined([Some(chip_name(&processor.name).into())]);
    card.drawing = Some(
        core_bars(
            &processor.per_core,
            processor.usage,
            title,
            busy(from.problems),
            window,
            cx,
        )
        .into_any_element(),
    );
    card
}

fn memory_card(from: &Readings, window: &mut Window, cx: &mut App) -> Card {
    let title = t(cx, "status.memory");
    let mut card = Card::new(
        "status-memory",
        "memory-duotone",
        title.clone(),
        (&from.live.memory).into(),
    );
    let Some(it) = ready(&from.live.memory) else {
        return card;
    };
    let total = it.total_bytes.max(1) as f64;
    let used = ((it.used_bytes as f64 / total) as f32).min(1.);
    let swap = ((it.swap_used_bytes as f64 / total) as f32).min(1. - used);
    let mut details = Details(Vec::new(), cx);
    details.add("status.detailUsed", memory(it.used_bytes));
    details.add("status.detailAvailable", memory(it.available_bytes));
    details.add("status.detailTotal", memory(it.total_bytes));
    details.add("status.detailPressure", pressure(it.pressure, cx));
    if it.swap_total_bytes > 0 {
        let (used, total) = (memory(it.swap_used_bytes), memory(it.swap_total_bytes));
        details.add("status.detailSwap", format!("{used} / {total}"));
    } else if it.swap_used_bytes > 0 {
        details.add("status.detailSwap", memory(it.swap_used_bytes));
    }
    card.details = details.0;
    card.badge = Some(pressure(it.pressure, cx));
    card.figure = whole(used).into();
    card.caption = joined([
        Some(t_with(
            cx,
            "status.memoryUsed",
            &[
                ("used", &memory(it.used_bytes)),
                ("total", &memory(it.total_bytes)),
            ],
        )),
        (it.swap_used_bytes > 0).then(|| {
            let swap = memory(it.swap_used_bytes);
            t_with(cx, "status.memorySwap", &[("swap", &swap)])
        }),
    ]);
    let tone = Tone::warns(short_of_memory(from.problems));
    let parts = [(used, tone), (swap, Tone::Quiet)];
    card.drawing =
        Some(parts_bar("memory-bar", used, title, &parts, window, cx).into_any_element());
    card
}

fn disk(from: &Readings, window: &mut Window, cx: &mut App) -> Card {
    let title = t(cx, "status.disk");
    let mut card = Card::new(
        "status-disk",
        "hard-drive-duotone",
        title.clone(),
        from.disk.into(),
    );
    let Some(disk) = ready(from.disk) else {
        return card;
    };
    let low = has(
        from.problems,
        |it| matches!(it, Problem::LowDisk { volume_id, .. } if *volume_id == disk.volume_id),
    );
    let used_bytes = disk.total_bytes.saturating_sub(disk.available_bytes);
    let purgeable = disk.purgeable_bytes.unwrap_or_default().min(used_bytes);
    let share = used_share(disk);
    let mut details = Details(Vec::new(), cx);
    details.add("status.detailVolume", disk.name.clone());
    details.add("status.detailMount", ltr(&disk.mount));
    if !disk.file_system.is_empty() {
        let system = ltr(disk.file_system.to_uppercase());
        details.add("status.detailFileSystem", system);
    }
    details.add("status.detailUsed", bytes(used_bytes));
    details.add("status.detailAvailable", bytes(disk.available_bytes));
    details.add("status.detailTotal", bytes(disk.total_bytes));
    if let Some(purgeable) = disk.purgeable_bytes.filter(|bytes| *bytes > 0) {
        details.add("status.detailPurgeable", bytes(purgeable));
    }
    card.details = details.0;
    let percent = whole(share);
    card.badge = Some(t_with(
        cx,
        "status.diskPercentUsed",
        &[("percent", &percent)],
    ));
    card.figure = t_with(
        cx,
        "status.diskFree",
        &[("size", &bytes(disk.available_bytes))],
    );
    card.aside = low.then(|| {
        Button::new("open-cleanup", t(cx, "status.openCleanup"))
            .small()
            .on_click(|_, window, cx| {
                window.dispatch_action(Box::new(Navigate(Route::Cleanup)), cx);
            })
            .into_any_element()
    });
    card.caption = joined([
        Some(disk.name.clone().into()),
        Some(t_with(
            cx,
            "status.diskUsed",
            &[("percent", &percent), ("total", &bytes(disk.total_bytes))],
        )),
    ]);
    let total = disk.total_bytes.max(1) as f64;
    let part = |bytes: u64| (bytes as f64 / total) as f32;
    let parts = [
        (part(used_bytes - purgeable), Tone::warns(low)),
        (part(purgeable), Tone::Quiet),
    ];
    card.drawing = Some(parts_bar("disk-bar", share, title, &parts, window, cx).into_any_element());
    card
}

fn disk_activity(from: &Readings, cx: &App) -> Option<Card> {
    let reading = from.live.disk_activity.as_ref()?;
    let title = t(cx, "status.diskActivity");
    let mut card = Card::new(
        "status-disk-activity",
        "pulse-duotone",
        title.clone(),
        reading.into(),
    );
    let Some(activity) = ready(reading) else {
        return Some(card);
    };
    let read_rate = rate(activity.read_per_second);
    let written_rate = rate(activity.written_per_second);
    let mut details = Details(Vec::new(), cx);
    details.add("status.diskRead", read_rate.clone());
    details.add("status.diskWrite", written_rate.clone());
    details.add("status.detailTotalRead", bytes(activity.total_read_bytes));
    details.add(
        "status.detailTotalWritten",
        bytes(activity.total_written_bytes),
    );
    card.details = details.0;
    card.badge = Some(match activity.disk_index {
        Some(index) => t_with(cx, "home.diskNumber", &[("number", &index.to_string())]),
        None => t(cx, "status.details"),
    });
    card.caption = Some(t_with(
        cx,
        "status.diskActivityRead",
        &[("rate", &read_rate)],
    ));
    card.caption_end = Some(t_with(
        cx,
        "status.diskActivityWrite",
        &[("rate", &written_rate)],
    ));
    card.figure = read_rate.into();
    let history = from.history;
    let (read, written) = (history.disk_read.clone(), history.disk_written.clone());
    let max = read
        .iter()
        .chain(&written)
        .copied()
        .fold(QUIET_DISK, f32::max);
    card.drawing = Some(
        wave(
            "disk-activity-wave",
            title,
            None,
            [read, written],
            max,
            Tone::Accent,
            cx,
        )
        .into_any_element(),
    );
    Some(card)
}

fn drive_health(reading: &Reading<DiskHealth>, window: &mut Window, cx: &mut App) -> Card {
    let title = t(cx, "status.driveHealth");
    let mut card = Card::new(
        "status-drive-health",
        "hard-drive-duotone",
        title.clone(),
        reading.into(),
    );
    let Some(drive) = ready(reading) else {
        return card;
    };
    let sound = drive.status == HealthStatus::Verified;
    card.details = health::stats(drive, cx)
        .into_iter()
        .map(|stat| (stat.label, stat.value))
        .collect();
    card.badge = Some(drive.temperature_c.map_or_else(
        || t(cx, "status.details"),
        |degrees| celsius(degrees.into()).into(),
    ));
    let status = health::status_label(drive.status, cx);
    let left = drive.wear_used_pct.map(|wear| 100u8.saturating_sub(wear));
    let life = left.map(|left| {
        t_with(
            cx,
            "status.driveLifeLeft",
            &[("percent", &left.to_string())],
        )
    });
    let written = drive
        .data_written_bytes
        .filter(|written| *written > 0)
        .map(|written| t_with(cx, "status.driveWritten", &[("size", &bytes(written))]));
    (card.figure, card.caption) = match (sound, life) {
        (true, Some(life)) => (life, joined([Some(status), written])),
        (true, None) => (
            status,
            joined([Some(t(cx, "home.healthVerifiedHint")), written]),
        ),
        (false, life) => (status, joined([Some(t(cx, "home.healthBackupHint")), life])),
    };
    card.drawing = left.map(|left| {
        let left = f32::from(left) / 100.;
        let parts = [(left, Tone::warns(!sound))];
        parts_bar("drive-life", left, title, &parts, window, cx).into_any_element()
    });
    card
}

fn network(from: &Readings, cx: &App) -> Card {
    let title = t(cx, "status.network");
    let mut card = Card::new(
        "status-network",
        "wifi-high-duotone",
        title.clone(),
        (&from.live.network).into(),
    );
    let Some(network) = ready(&from.live.network) else {
        return card;
    };
    let mut details = Details(Vec::new(), cx);
    details.maybe("status.detailIpv4", network.ipv4.as_ref().map(ltr));
    details.maybe(
        "status.detailInterface",
        network.active_interface.as_ref().map(ltr),
    );
    details.add(
        "status.detailProxy",
        network
            .proxy
            .as_ref()
            .map_or_else(|| t(cx, "status.proxyDirect"), |proxy| ltr(proxy).into()),
    );
    details.add("status.detailDownload", rate(network.received_per_second));
    details.add("status.detailUpload", rate(network.sent_per_second));
    details.add(
        "status.detailTotalReceived",
        bytes(network.total_received_bytes),
    );
    details.add("status.detailTotalSent", bytes(network.total_sent_bytes));
    card.details = details.0;
    card.badge = Some(match network.connection_kind {
        ConnectionKind::Wifi => t(cx, "status.connectionWifi"),
        ConnectionKind::Ethernet => t(cx, "status.connectionEthernet"),
        ConnectionKind::Other => network
            .active_interface
            .clone()
            .map_or_else(|| t(cx, "status.details"), Into::into),
    });
    let received = rate(network.received_per_second);
    let sent = rate(network.sent_per_second);
    card.caption = Some(t_with(cx, "status.networkDownload", &[("rate", &received)]));
    card.caption_end = Some(t_with(cx, "status.networkUpload", &[("rate", &sent)]));
    card.figure = received.into();
    let (down, up) = (from.history.down.clone(), from.history.up.clone());
    let max = down.iter().chain(&up).copied().fold(10_000., f32::max);
    card.drawing = Some(
        wave(
            "network-wave",
            title,
            None,
            [down, up],
            max,
            Tone::Accent,
            cx,
        )
        .into_any_element(),
    );
    card
}

fn is_low(battery: &BatteryStatus) -> bool {
    battery.state == BatteryState::Discharging && battery.level <= 0.2
}

fn battery_icon(battery: Option<&BatteryStatus>) -> &'static str {
    match battery {
        Some(it) if it.state == BatteryState::Charging => "battery-charging-duotone",
        Some(it) if is_low(it) => "battery-warning-duotone",
        Some(it) if it.level <= 0.35 => "battery-low-duotone",
        Some(it) if it.level <= 0.7 => "battery-medium-duotone",
        _ => "battery-high-duotone",
    }
}

fn battery(reading: &Reading<BatteryStatus>, from: &Readings, cx: &App) -> Card {
    let title = t(cx, "status.battery");
    let mut card = Card::new(
        "status-battery",
        battery_icon(ready(reading)),
        title.clone(),
        reading.into(),
    );
    let Some(battery) = ready(reading) else {
        return card;
    };
    let charging = battery.state == BatteryState::Charging;
    let capacity = |mah: u32| ltr(format_args!("{} mAh", count(mah.into())));
    let mut details = Details(Vec::new(), cx);
    details.maybe("status.detailHealth", battery.health.map(whole));
    details.maybe(
        "status.detailCycleCount",
        battery.cycle_count.map(|total| count(total.into())),
    );
    details.maybe(
        "status.detailFullCharge",
        battery.full_charge_mah.map(capacity),
    );
    details.maybe(
        "status.detailDesignCapacity",
        battery.design_capacity_mah.map(capacity),
    );
    details.maybe(
        "status.detailBatteryTemp",
        battery.temperature_c.map(celsius),
    );
    details.maybe(
        "status.detailBatteryPower",
        battery
            .power_watts
            .map(|watts| ltr(format_args!("{watts:.2} W"))),
    );
    details.maybe(
        "status.detailVoltage",
        battery
            .voltage_v
            .map(|volts| ltr(format_args!("{volts:.2} V"))),
    );
    details.maybe(
        "status.detailCurrent",
        battery
            .amperage_a
            .map(|amps| ltr(format_args!("{:.2} A", amps.abs()))),
    );
    details.maybe(
        "status.detailAdapterPower",
        battery
            .adapter_watts
            .map(|watts| ltr(format_args!("{watts} W"))),
    );
    details.maybe(
        if charging {
            "status.detailTimeToFull"
        } else {
            "status.detailTimeRemaining"
        },
        battery
            .time_remaining_minutes
            .map(|minutes| uptime(u64::from(minutes) * 60, cx)),
    );
    card.details = details.0;
    card.badge = match (battery.health, battery.cycle_count) {
        (Some(health), _) => Some(t_with(
            cx,
            "status.batteryHealthBadge",
            &[("percent", &whole(health))],
        )),
        (None, Some(total)) => Some(cycles(total, cx)),
        (None, None) => None,
    };
    card.figure = whole(battery.level).into();
    card.figure_note = battery
        .adapter_watts
        .filter(|watts| *watts > 0 && battery.state != BatteryState::Discharging)
        .map(|watts| ltr(format_args!("{watts} W")).into());
    card.caption = joined([
        Some(t(
            cx,
            match battery.state {
                BatteryState::Charging => "status.batteryState.charging",
                BatteryState::Discharging => "status.batteryState.discharging",
                BatteryState::PluggedIn => "status.batteryState.plugged_in",
            },
        )),
        battery
            .power_watts
            .filter(|watts| *watts >= 0.5)
            .map(|watts| ltr(format_args!("{watts:.1} W")).into()),
        battery.cycle_count.map(|total| cycles(total, cx)),
    ]);
    let series = from.history.battery.clone();
    let max = if battery.power_watts.is_some() {
        let adapter = battery.adapter_watts.unwrap_or_default() as f32;
        series.iter().copied().fold(adapter.max(30.), f32::max)
    } else {
        100.
    };
    let tone = match battery.state {
        _ if is_low(battery) => Tone::Warning,
        BatteryState::Discharging => Tone::Accent,
        _ => Tone::Positive,
    };
    card.drawing = Some(
        wave(
            "battery-wave",
            title,
            Some(battery.level),
            [series, Vec::new()],
            max,
            tone,
            cx,
        )
        .into_any_element(),
    );
    card
}

fn graphics(reading: &Reading<f32>, from: &Readings, cx: &App) -> Card {
    let title = t(cx, "status.graphics");
    let mut card = Card::new(
        "status-graphics",
        "graphics-card-duotone",
        title.clone(),
        reading.into(),
    );
    let Some(usage) = ready(reading).copied() else {
        return card;
    };
    let info = &from.live.system_info;
    let core_count = info.gpu_cores.filter(|cores| *cores > 0).map(u64::from);
    let temperature = graphics_heat(from.live);
    let mut details = Details(Vec::new(), cx);
    details.maybe(
        "status.graphicsTemperature",
        temperature.map(|it| heat(it, from.peaks.graphics, cx)),
    );
    details.add("status.graphics", whole(usage));
    details.maybe("status.detailGpuCores", core_count.map(count));
    details.maybe("status.detailModel", info.gpu_name.clone());
    card.details = details.0;
    card.badge = Some(match (temperature, core_count) {
        (Some(it), _) => celsius(it).into(),
        (None, Some(total)) => cores(total, cx),
        (None, None) => t(cx, "status.details"),
    });
    card.figure = whole(usage).into();
    card.caption = joined([
        info.gpu_name.clone().map(Into::into),
        core_count.map(|total| cores(total, cx)),
    ]);
    let series = from.history.graphics.clone();
    card.drawing = Some(
        wave(
            "graphics-wave",
            title,
            Some(usage),
            [series, Vec::new()],
            1.,
            Tone::Accent,
            cx,
        )
        .into_any_element(),
    );
    card
}

/// A name for each fan, numbered apart from those of the graphics card where
/// its source gives none.
fn fan_names(fans: &[FanSpeed], cx: &App) -> Vec<SharedString> {
    let mut seen = [0u64; 2];
    fans.iter()
        .map(|fan| {
            let seen = &mut seen[usize::from(fan.on_graphics_card)];
            *seen += 1;
            let key = if fan.on_graphics_card {
                "status.detailGraphicsFanIndex"
            } else {
                "status.detailFanIndex"
            };
            fan.name.as_ref().map_or_else(
                || t_with(cx, key, &[("index", &count(*seen))]),
                |name| ltr(name).into(),
            )
        })
        .collect()
}

fn fans(from: &Readings, window: &mut Window, cx: &mut App) -> Option<Card> {
    let reading = from.live.fans.as_ref()?;
    let only_graphics = ready(reading)
        .is_some_and(|fans| !fans.is_empty() && fans.iter().all(|fan| fan.on_graphics_card));
    let title = t(
        cx,
        if only_graphics {
            "status.graphicsFans"
        } else {
            "status.fans"
        },
    );
    let mut card = Card::new("status-fans", "fan-duotone", title.clone(), reading.into());
    let Some(fans) = ready(reading) else {
        return Some(card);
    };
    let speed = |rpm: u32, cx: &App| {
        let speed = count(rpm.into());
        t_with(cx, "status.rpm", &[("speed", &speed)])
    };
    let names = fan_names(fans, cx);
    card.details = fans
        .iter()
        .zip(&names)
        .map(|(fan, name)| {
            let shown = speed(fan.rpm, cx);
            let shown = match fan.max_rpm.filter(|max| *max > 0) {
                Some(max) => line(format!("{shown} / {}", count(max.into()))).into(),
                None => shown,
            };
            (name.clone(), shown)
        })
        .collect();
    let total = fans.len() as u64;
    let formatted = count(total);
    let counted = |key: &str, cx: &App| t_count(cx, key, total, &[("formatted", &formatted)]);
    let fastest = fans.iter().zip(&names).max_by_key(|(fan, _)| fan.rpm);
    let top = fastest.map_or(0, |(fan, _)| fan.rpm);
    let heat = graphics_heat(from.live).filter(|_| only_graphics);
    card.badge = Some(counted("status.fanCountBadge", cx));
    card.figure = speed(top, cx);
    card.caption = Some(match (top, heat, fastest) {
        (0, Some(heat), _) => t_with(cx, "status.fansResting", &[("temperature", &celsius(heat))]),
        (0, None, _) => counted("status.fansStopped", cx),
        (_, _, Some((fan, name))) if fan.name.is_some() && total > 1 => {
            t_with(cx, "status.fansFastestNamed", &[("name", name)])
        }
        _ => counted("status.fansFastest", cx),
    });
    let level = fastest.and_then(|(fan, _)| fan_share(fan));
    card.drawing = Some(fan_bars(fans, level, title, window, cx).into_any_element());
    Some(card)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trouble_lowers_the_health_score_once_a_part() {
        assert_eq!(score(None, None, None, None, None, &[]), 100);
        let full = DiskSpace {
            volume_id: "a".into(),
            name: "Disk".into(),
            mount: "/".into(),
            file_system: "apfs".into(),
            kind: String::new(),
            available_bytes: 5,
            total_bytes: 100,
            purgeable_bytes: None,
        };
        assert_eq!(score(None, None, Some(&full), None, None, &[]), 90);
        let low = [Problem::LowDisk {
            volume_id: "a".into(),
            name: "Disk".into(),
            available_bytes: 5,
        }];
        assert_eq!(score(None, None, Some(&full), None, Some(95.), &low), 70);
    }

    #[test]
    fn disk_space_joins_disk_activity_or_stands_in_for_it() {
        let card = |id, state| Card::new(id, "", SharedString::default(), state);
        let shown = |activity: Option<State>| {
            let mut space = card("space", State::Ready);
            space.figure = "80 GB free".into();
            space.details = vec![("Volume".into(), "Disk".into())];
            disk_card(activity.map(|state| card("activity", state)), space)
        };

        let joined = shown(Some(State::Ready));
        assert_eq!(joined.id, "activity");
        assert_eq!(joined.badge, Some("80 GB free".into()));
        assert_eq!(joined.details.len(), 1);

        assert_eq!(shown(None).id, "space");
        assert_eq!(shown(Some(State::Unavailable)).id, "space");
    }

    #[test]
    fn a_chip_name_loses_its_filler() {
        for (name, plain) in [
            ("Apple M4 Pro", "Apple M4 Pro"),
            (
                "AMD Ryzen 7 9800X3D 8-Core Processor",
                "AMD Ryzen 7 9800X3D",
            ),
            (
                "AMD Ryzen 7 7840HS w/ Radeon 780M Graphics",
                "AMD Ryzen 7 7840HS",
            ),
            (
                "Intel(R) Xeon(R) CPU E5-2680 v4 @ 2.40GHz",
                "Intel Xeon E5-2680 v4",
            ),
            ("é", "é"),
        ] {
            assert_eq!(chip_name(name), plain);
        }
    }
}
