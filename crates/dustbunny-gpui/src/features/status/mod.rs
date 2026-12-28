//! The System status page. It samples only while it is open, running and on
//! screen; nothing measures in the background.

mod cards;
pub mod panel;
mod process;
mod processes;
pub mod recent;
mod widgets;

use crate::components::{
    Feedback, Hint, Hinted as _, LiveState, PILL, control, live_mark, sr_status,
};
use crate::format::uptime;
use crate::i18n::{t, t_count, t_with};
use crate::page::Page;
use crate::services::system_status::{self, Viewer};
use crate::store::{Loaded, services, store};
use crate::theme::{FS_MICRO, tokens};
use cards::{Readings, cards, graphics_heat, problem_text, processor_heat, waiting};
use dustbunny_core::disk_health::{DiskHealth, HealthStatus};
use dustbunny_core::system_status::{
    LiveStatus, Problem, ProcessEntry, Reading, StorageStatus, TemperatureStatus,
};
use dustbunny_core::volumes::VolumeInfo;
use gpui::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, ScrollHandle,
    Subscription, Task, Window, div, prelude::*, px,
};
use gpui_base::LogicalStyledExt as _;
use process::ProcessDialog;
use processes::Processes;
use std::time::Duration;

const LIVE: Duration = Duration::from_secs(2);
/// Rates need two samples, so the second one follows the first closely.
const SECOND_SAMPLE: Duration = Duration::from_millis(500);
const STORAGE: Duration = Duration::from_secs(30);
const MAX_HISTORY: usize = 30;

pub fn ready<T>(reading: &Reading<T>) -> Option<&T> {
    match reading {
        Reading::Ready { value } => Some(value),
        Reading::Measuring | Reading::Unavailable => None,
    }
}

/// Keeps the last figure on screen while a sample starts its rates over.
fn keep<T>(old: Reading<T>, next: Reading<T>) -> Reading<T> {
    match (&old, &next) {
        (Reading::Ready { .. }, Reading::Measuring) => old,
        _ => next,
    }
}

fn keep_some<T>(old: Option<Reading<T>>, next: Option<Reading<T>>) -> Option<Reading<T>> {
    let next = next?;
    Some(match old {
        Some(old) => keep(old, next),
        None => next,
    })
}

fn merge(old: LiveStatus, next: LiveStatus) -> LiveStatus {
    let warmth = old.temperature.unwrap_or(TemperatureStatus {
        processor: None,
        graphics: None,
    });
    LiveStatus {
        processor: keep(old.processor, next.processor),
        memory: keep(old.memory, next.memory),
        network: keep(old.network, next.network),
        disk_activity: keep_some(old.disk_activity, next.disk_activity),
        graphics: keep_some(old.graphics, next.graphics),
        temperature: next.temperature.map(|next| TemperatureStatus {
            processor: keep_some(warmth.processor, next.processor),
            graphics: keep_some(warmth.graphics, next.graphics),
        }),
        fans: keep_some(old.fans, next.fans),
        processes: keep(old.processes, next.processes),
        uptime_seconds: next.uptime_seconds,
        system_info: next.system_info,
        problems: next.problems,
    }
}

/// What the home drive says about itself, on a computer without a battery: a
/// laptop's page is full.
fn home_drive(
    storage: &StorageStatus,
    volumes: &Loaded<Vec<VolumeInfo>>,
    drives: &Loaded<Vec<DiskHealth>>,
) -> Option<Reading<DiskHealth>> {
    if storage.battery.is_some() || matches!(storage.disk, Reading::Unavailable) {
        return None;
    }
    if matches!(storage.disk, Reading::Measuring) || volumes.is_waiting() || drives.is_waiting() {
        return Some(Reading::Measuring);
    }
    let home = &ready(&storage.disk)?.volume_id;
    let volumes = volumes.data.as_ref()?;
    let disk = &volumes.iter().find(|volume| volume.id == *home)?.disk_id;
    let drives = drives.data.as_ref()?;
    drives
        .iter()
        .find(|drive| drive.disk_id == *disk && drive.status != HealthStatus::Unavailable)
        .map(|drive| Reading::Ready {
            value: drive.clone(),
        })
}

fn is_measuring(status: &LiveStatus) -> bool {
    fn waits<T>(reading: &Reading<T>) -> bool {
        matches!(reading, Reading::Measuring)
    }
    let warmth = status.temperature.as_ref();
    waits(&status.processor)
        || waits(&status.network)
        || waits(&status.processes)
        || status.disk_activity.as_ref().is_some_and(waits)
        || status.graphics.as_ref().is_some_and(waits)
        || status.fans.as_ref().is_some_and(waits)
        || warmth.is_some_and(|it| {
            it.processor.as_ref().is_some_and(waits) || it.graphics.as_ref().is_some_and(waits)
        })
}

/// The readings the waves draw, oldest first.
#[derive(Clone, Default)]
pub struct History {
    pub graphics: Vec<f32>,
    pub down: Vec<f32>,
    pub up: Vec<f32>,
    pub disk_read: Vec<f32>,
    pub disk_written: Vec<f32>,
    pub battery: Vec<f32>,
}

fn push(series: &mut Vec<f32>, value: f32) {
    if series.len() >= MAX_HISTORY {
        series.remove(0);
    }
    series.push(value);
}

/// The hottest readings since the page opened.
#[derive(Clone, Copy, Default)]
pub struct Peaks {
    pub processor: Option<f32>,
    pub graphics: Option<f32>,
}

pub struct StatusPage {
    viewer: Viewer,
    session: String,
    live: Option<LiveStatus>,
    storage: Option<StorageStatus>,
    history: History,
    peaks: Peaks,
    paused: bool,
    sampling: Option<[Task<()>; 2]>,
    processes: Entity<Processes>,
    feedback: Entity<Feedback>,
    scroll: ScrollHandle,
    _subscriptions: [Subscription; 2],
}

impl StatusPage {
    pub fn new(viewer: Viewer, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let feedback = cx.new(|_| Feedback::default());
        let page = cx.weak_entity();
        let mut this = Self {
            viewer,
            session: uuid::Uuid::new_v4().to_string(),
            live: None,
            storage: None,
            history: History::default(),
            peaks: Peaks::default(),
            paused: false,
            sampling: None,
            processes: cx.new(|cx| Processes::new(page, feedback.clone(), window, cx)),
            scroll: ScrollHandle::new(),
            _subscriptions: [
                cx.observe(&feedback, |_, _, cx| cx.notify()),
                cx.on_release(|this: &mut Self, cx| {
                    this.release(cx);
                    if !this.paused
                        && let Some(live) = this.live.take()
                    {
                        let history = std::mem::take(&mut this.history);
                        recent::remember(live, this.storage.take(), history, cx);
                    }
                }),
            ],
            feedback,
        };
        if let Some(recent) = recent::recent(cx) {
            this.storage = recent.storage;
            this.history = recent.history;
            this.take(recent.live, cx);
            this.peaks = Peaks::default();
        }
        this.sample(window, cx);
        this
    }

    fn release(&mut self, cx: &mut gpui::App) {
        self.sampling = None;
        let (services, viewer, session) = (services(cx), self.viewer, self.session.clone());
        cx.background_spawn(async move { system_status::release(&services, viewer, &session) })
            .detach();
    }

    /// Starts reading at once, then goes on until the page pauses or closes.
    fn sample(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (app, viewer, session) = (services(cx), self.viewer, self.session.clone());
        let live = cx.spawn_in(window, async move |this, cx| {
            let mut wait = SECOND_SAMPLE;
            while let Ok(on_screen) = cx.update(|window, _| window.is_visible()) {
                let (app, session) = (app.clone(), session.clone());
                let next = cx
                    .background_spawn(async move {
                        system_status::live(&app, viewer, &session, on_screen)
                    })
                    .await;
                if let Some(next) = next {
                    wait = if is_measuring(&next) {
                        SECOND_SAMPLE
                    } else {
                        LIVE
                    };
                    if this.update(cx, |this, cx| this.take(next, cx)).is_err() {
                        return;
                    }
                }
                cx.background_executor().timer(wait).await;
            }
        });
        let (app, session) = (services(cx), self.session.clone());
        let storage = cx.spawn_in(window, async move |this, cx| {
            let mut known = false;
            while let Ok(on_screen) = cx.update(|window, _| window.is_visible()) {
                let (app, session) = (app.clone(), session.clone());
                let next = cx
                    .background_spawn(
                        async move { system_status::storage(&app, &session, on_screen) },
                    )
                    .await;
                if let Some(next) = next {
                    known = true;
                    if this
                        .update(cx, |this, cx| this.take_storage(next, cx))
                        .is_err()
                    {
                        return;
                    }
                }
                let wait = if known { STORAGE } else { LIVE };
                cx.background_executor().timer(wait).await;
            }
        });
        self.sampling = Some([live, storage]);
    }

    fn take(&mut self, next: LiveStatus, cx: &mut Context<Self>) {
        let live = match self.live.take() {
            Some(old) => merge(old, next),
            None => next,
        };
        if let Some(usage) = live.graphics.as_ref().and_then(ready) {
            push(&mut self.history.graphics, *usage);
        }
        if let Some(network) = ready(&live.network) {
            push(&mut self.history.down, network.received_per_second as f32);
            push(&mut self.history.up, network.sent_per_second as f32);
        }
        if let Some(activity) = live.disk_activity.as_ref().and_then(ready) {
            push(&mut self.history.disk_read, activity.read_per_second as f32);
            push(
                &mut self.history.disk_written,
                activity.written_per_second as f32,
            );
        }
        self.push_battery();
        let hotter = |peak: Option<f32>, now: Option<f32>| match (peak, now) {
            (Some(peak), Some(now)) => Some(peak.max(now)),
            (peak, now) => peak.or(now),
        };
        self.peaks.processor = hotter(self.peaks.processor, processor_heat(&live));
        self.peaks.graphics = hotter(self.peaks.graphics, graphics_heat(&live));
        self.processes.update(cx, |processes, cx| {
            processes.set(live.processes.clone(), cx);
        });
        self.live = Some(live);
        cx.notify();
    }

    fn take_storage(&mut self, next: StorageStatus, cx: &mut Context<Self>) {
        let first = self.storage.is_none();
        self.storage = Some(match self.storage.take() {
            Some(old) => StorageStatus {
                disk: keep(old.disk, next.disk),
                battery: keep_some(old.battery, next.battery),
                problems: next.problems,
            },
            None => next,
        });
        if first {
            self.push_battery();
        }
        let battery = self.storage.as_ref().and_then(|it| it.battery.as_ref());
        if battery.is_none() && self.viewer == Viewer::Page {
            store(cx).update(cx, |store, cx| store.load_health(cx));
        }
        cx.notify();
    }

    fn push_battery(&mut self) {
        let battery = self.storage.as_ref().and_then(|it| it.battery.as_ref());
        if let Some(battery) = battery.and_then(ready) {
            let value = battery.power_watts.unwrap_or(battery.level * 100.);
            push(&mut self.history.battery, value);
        }
    }

    fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.paused = !self.paused;
        if self.paused {
            self.release(cx);
        } else {
            self.sample(window, cx);
        }
        cx.notify();
    }

    pub fn show_process(
        &mut self,
        entry: ProcessEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (list, feedback) = (self.processes.clone(), self.feedback.clone());
        ProcessDialog::open(entry, list, feedback, window, cx);
    }

    fn problems(&self) -> Vec<Problem> {
        let storage = self.storage.iter().flat_map(|storage| &storage.problems);
        let live = self.live.iter().flat_map(|live| &live.problems);
        storage.chain(live).cloned().collect()
    }

    /// `None` before the first sample.
    fn readings<'a>(&'a self, problems: &'a [Problem], cx: &App) -> Option<Readings<'a>> {
        let storage = self.storage.as_ref();
        let store = store(cx).read(cx);
        let shared = &store.shared;
        let drive = storage
            .filter(|_| store.settings.disk_health_enabled)
            .and_then(|storage| home_drive(storage, &shared.volumes, &shared.health));
        Some(Readings {
            live: self.live.as_ref()?,
            disk: storage.map_or(&Reading::Measuring, |storage| &storage.disk),
            battery: storage.and_then(|storage| storage.battery.as_ref()),
            drive,
            problems,
            peaks: self.peaks,
            history: &self.history,
        })
    }

    fn live_chip(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = tokens(cx).clone();
        let (label, hint, mark) = if self.paused {
            ("status.paused", "status.resumeHint", LiveState::Paused)
        } else {
            ("status.live", "status.pauseHint", LiveState::Watching)
        };
        let label = t(cx, label);
        div()
            .id("status-live-hint")
            .hinted(Hint::sentence(t(cx, hint)), None)
            .child(
                control("status-live", None, cx)
                    .accessibility_label(label.clone())
                    .aria_selected(self.paused)
                    .h(px(24.))
                    .px(px(10.))
                    .rounded(PILL)
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(6.))
                    .bg(colors.control_bg)
                    .text_size(FS_MICRO)
                    .text_color(colors.text_soft)
                    .hover(|style| style.bg(colors.control_bg_hover).text_color(colors.text))
                    .on_click(cx.listener(|this, _, window, cx| this.toggle(window, cx)))
                    .child(live_mark(mark, cx))
                    .child(label),
            )
    }
}

impl Render for StatusPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.viewer == Viewer::Panel {
            return self.panel(window, cx);
        }
        // A short window scrolls the whole page; otherwise the app list does.
        let short = window.viewport_size().height <= px(680.);
        self.processes
            .update(cx, |processes, _| processes.flowing = short);
        let content = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(20.))
            .pt(px(2.))
            .when(!short, |this| this.flex_1().min_h_0());
        let mut page = Page::new(t(cx, "status.title"), &self.scroll).feedback(&self.feedback);
        if !short {
            page = page.fill();
        }
        let problems = self.problems();
        let Some(readings) = self.readings(&problems, cx) else {
            let waiting = waiting(cx);
            return page
                .child(content.child(waiting).child(self.processes.clone()))
                .into_any_element();
        };
        let up = readings.live.uptime_seconds.filter(|up| *up > 0);
        if let Some(up) = up {
            let duration = uptime(up, cx);
            page = page.meta(t_with(cx, "status.uptime", &[("duration", &duration)]));
        }
        let spoken = problems.split_first().map(|(first, others)| {
            let mut spoken = problem_text(first, true, cx).to_string();
            if !others.is_empty() {
                spoken.push(' ');
                spoken.push_str(&t_count(
                    cx,
                    "status.moreProblems",
                    others.len() as u64,
                    &[],
                ));
            }
            sr_status(spoken)
        });
        let cards = cards(&readings, window, cx);
        page.action(self.live_chip(cx))
            .child(
                content
                    .children(spoken)
                    .child(cards)
                    .child(self.processes.clone()),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dustbunny_core::system_status::DiskSpace;

    #[test]
    fn a_figure_stays_while_its_rate_starts_over() {
        let old = Reading::Ready { value: 3 };
        assert_eq!(
            keep(old.clone(), Reading::Measuring),
            Reading::Ready { value: 3 }
        );
        assert_eq!(
            keep(old.clone(), Reading::Unavailable),
            Reading::Unavailable
        );
        assert_eq!(keep_some(Some(old), None), None);
    }

    #[test]
    fn only_a_computer_without_a_battery_shows_its_home_drive() {
        let volume = |id: &str, disk: &str| -> VolumeInfo {
            serde_json::from_value(serde_json::json!({
                "id": id, "name": id, "mount": "/", "file_system": "apfs",
                "total_bytes": 2, "available_bytes": 1, "used_bytes": 1,
                "removable": false, "network": false, "read_only": false,
                "kind": "ssd", "is_home": false, "disk_id": disk,
            }))
            .unwrap()
        };
        let drive = |id: &str, status| DiskHealth {
            status,
            ..DiskHealth::unavailable(id, "", String::new())
        };
        fn loaded<T>(data: T) -> Loaded<T> {
            let mut loaded = Loaded::default();
            loaded.put(data);
            loaded
        }
        let volumes = loaded(vec![volume("usb", "disk4"), volume("home", "disk0")]);
        let verified = drive("disk0", HealthStatus::Verified);
        let sound = loaded(vec![
            drive("disk4", HealthStatus::Failing),
            verified.clone(),
        ]);
        let mut storage = StorageStatus {
            disk: Reading::Ready {
                value: DiskSpace {
                    volume_id: "home".into(),
                    name: "home".into(),
                    mount: "/".into(),
                    file_system: "apfs".into(),
                    kind: "ssd".into(),
                    available_bytes: 1,
                    total_bytes: 2,
                    purgeable_bytes: None,
                },
            },
            battery: None,
            problems: Vec::new(),
        };
        let shown = Some(Reading::Ready { value: verified });
        assert_eq!(home_drive(&storage, &volumes, &sound), shown);
        let waits = Some(Reading::Measuring);
        assert_eq!(home_drive(&storage, &volumes, &Loaded::default()), waits);
        assert_eq!(home_drive(&storage, &Loaded::default(), &sound), waits);
        let silent = loaded(vec![drive("disk0", HealthStatus::Unavailable)]);
        assert_eq!(home_drive(&storage, &volumes, &silent), None);
        storage.battery = Some(Reading::Unavailable);
        assert_eq!(home_drive(&storage, &volumes, &sound), None);
        assert_eq!(home_drive(&storage, &volumes, &Loaded::default()), None);
    }

    #[test]
    fn a_wave_keeps_its_latest_readings() {
        let mut series = Vec::new();
        (0..40u16).for_each(|value| push(&mut series, value.into()));
        assert_eq!(series.len(), MAX_HISTORY);
        assert_eq!((series[0], series[29]), (10., 39.));
    }
}
