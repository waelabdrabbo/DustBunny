//! The Settings dialog. A change is saved as it is made.

mod about;
mod data;
mod general;

use crate::components::{
    DialogFrame, Feedback, FeedbackPlace, IconButton, Modal, Switch, TabDot, TabItem, Tabs,
    dialog_close, dialog_content, icon, inline_feedback, open_overlay, spinner,
};
use crate::features::scan::scan_share;
use crate::features::scan::settings::ScanFields;
use crate::format::{epoch, ltr};
use crate::i18n::{Locale, t};
use crate::services::index::IndexStatus;
use crate::services::shell_integration::{self, ShellIntegrationStatus};
use crate::services::{ApiResult, Services, autostart};
use crate::store::{Loaded, call, failed, load, settings, store};
use crate::theme::{FS_BODY, FS_CARD, FS_HEADING, FS_META, RADIUS_LG, RADIUS_SM, tokens};
use crate::updates::UpdateStatus;
use dustbunny_core::settings::Settings;
use gpui::{
    AnyElement, App, AppContext as _, Context, Div, Entity, FontWeight, IntoElement, Render, Role,
    ScrollHandle, SharedString, Subscription, Task, Window, div, prelude::*, px,
};
use gpui_base::{LayoutDirection, LogicalStyledExt as _, ScrollBounce};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::scroll::ScrollableElement as _;
use std::rc::Rc;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    General,
    Scanning,
    Cleanup,
    Index,
    About,
}

/// A whole number the person types; it is saved on leaving its field.
struct Number {
    label: &'static str,
    range: (u32, u32),
    get: fn(&Settings) -> u32,
    set: fn(&mut Settings, u32),
}

const DISK_PCT: usize = 0;
const DISK_GB: usize = 1;
const GROWTH_GB: usize = 2;
const KEEP_SCANS: usize = 3;
const KEEP_DAYS: usize = 4;

const NUMBERS: [Number; 5] = [
    Number {
        label: "settings.lowDiskThresholdPct",
        range: (2, 40),
        get: |settings| settings.low_disk_threshold_pct.into(),
        set: |settings, value| settings.low_disk_threshold_pct = value as u8,
    },
    Number {
        label: "settings.lowDiskThresholdGb",
        range: (1, 500),
        get: |settings| settings.low_disk_threshold_gb,
        set: |settings, value| settings.low_disk_threshold_gb = value,
    },
    Number {
        label: "settings.growthAlertThresholdGb",
        range: (1, 1000),
        get: |settings| settings.growth_alert_gb,
        set: |settings, value| settings.growth_alert_gb = value,
    },
    Number {
        label: "settings.keepScans",
        range: (1, 500),
        get: |settings| settings.max_snapshots,
        set: |settings, value| settings.max_snapshots = value,
    },
    Number {
        label: "settings.keepDays",
        range: (1, 3650),
        get: |settings| settings.max_snapshot_age_days,
        set: |settings, value| settings.max_snapshot_age_days = value,
    },
];

impl Number {
    fn read(&self, typed: &str) -> Option<u32> {
        let typed: f64 = typed
            .trim()
            .parse()
            .ok()
            .filter(|it: &f64| it.is_finite())?;
        Some(
            typed
                .round()
                .clamp(self.range.0.into(), self.range.1.into()) as u32,
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SaveState {
    Idle,
    Saving,
    Saved,
    Error,
}

/// What one of the dialog's own buttons is doing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Busy {
    Shell,
    Autostart,
    Notify,
    History,
    Index,
}

pub struct SettingsDialog {
    section: Section,
    feedback: Entity<Feedback>,
    fields: Entity<ScanFields>,
    numbers: Vec<Entity<InputState>>,
    scroll: ScrollHandle,
    save: SaveState,
    save_run: u64,
    busy: Vec<Busy>,
    shell: Loaded<ShellIntegrationStatus>,
    autostart: Loaded<bool>,
    /// How many history records there are and what they take.
    usage: Loaded<(usize, u64)>,
    recorder: general::Recorder,
    /// The folders the next index build covers.
    roots: Vec<String>,
    index: Option<Rc<IndexStatus>>,
    /// How far a build has come; it only moves forwards.
    index_share: f64,
    copied: bool,
    _tick: Task<()>,
    _subscriptions: Vec<Subscription>,
}

pub fn open(section: Section, window: &mut Window, cx: &mut App) {
    let dialog = cx.new(|cx| SettingsDialog::new(section, window, cx));
    open_overlay(dialog, window, cx);
}

impl SettingsDialog {
    fn new(section: Section, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let numbers: Vec<_> = NUMBERS
            .iter()
            .map(|number| {
                let value = (number.get)(settings(cx)).to_string();
                cx.new(|cx| InputState::new(window, cx).default_value(value))
            })
            .collect();
        let mut subscriptions: Vec<_> = numbers
            .iter()
            .enumerate()
            .map(|(at, input)| {
                cx.subscribe_in(
                    input,
                    window,
                    move |this: &mut Self, _, event, window, cx| {
                        if matches!(event, InputEvent::Blur) {
                            this.leave_number(at, window, cx);
                        }
                    },
                )
            })
            .collect();
        subscriptions.push(cx.observe(&store(cx), |this, store, cx| {
            this.follow_index(store.read(cx).shared.index.clone());
            cx.notify();
        }));
        subscriptions.push(cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.recorder.stop();
                cx.notify();
            }
        }));
        subscriptions.push(cx.observe_global_in::<Locale>(window, |this, window, cx| {
            this.fields = Self::scan_fields(window, cx);
            cx.notify();
        }));
        cx.on_release(|this, cx| this.flush(cx)).detach();
        let tick = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(30))
                    .await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        });
        let fields = Self::scan_fields(window, cx);
        let index = store(cx).read(cx).shared.index.clone();
        let mut this = Self {
            section,
            feedback: cx.new(|_| Feedback::default()),
            fields,
            numbers,
            scroll: ScrollHandle::new(),
            save: SaveState::Idle,
            save_run: 0,
            busy: Vec::new(),
            shell: Loaded::default(),
            autostart: Loaded::default(),
            usage: Loaded::default(),
            recorder: general::Recorder::new(cx),
            roots: Vec::new(),
            index: None,
            index_share: 0.,
            copied: false,
            _tick: tick,
            _subscriptions: subscriptions,
        };
        this.follow_index(index);
        load(
            &mut this,
            |this| &mut this.shell,
            cx,
            |_| Ok(shell_integration::status()),
        );
        load(
            &mut this,
            |this| &mut this.autostart,
            cx,
            |_| autostart::status(),
        );
        this.load_usage(cx);
        this.entered(cx);
        this
    }

    fn scan_fields(window: &mut Window, cx: &mut Context<Self>) -> Entity<ScanFields> {
        let fields = cx.new(|cx| ScanFields::new(true, window, cx));
        cx.observe(&fields, |this, fields, cx| {
            let draft = fields.read(cx).draft.clone();
            let saved = settings(cx);
            let options = |settings: &Settings| {
                (
                    settings.include_hidden,
                    settings.cross_filesystems,
                    settings.live_updates,
                    settings.exclude_patterns.clone(),
                )
            };
            if options(&draft) != options(saved) {
                this.change(
                    move |settings| {
                        settings.include_hidden = draft.include_hidden;
                        settings.cross_filesystems = draft.cross_filesystems;
                        settings.live_updates = draft.live_updates;
                        settings.exclude_patterns = draft.exclude_patterns;
                    },
                    cx,
                );
            }
        })
        .detach();
        fields
    }

    fn load_usage(&mut self, cx: &mut Context<Self>) {
        load(
            self,
            |this| &mut this.usage,
            cx,
            |app| Ok(app.store.usage()?),
        );
    }

    /// Keeps the typed list of folders until the index itself covers others.
    fn follow_index(&mut self, index: Option<Rc<IndexStatus>>) {
        let paths = |index: &Option<Rc<IndexStatus>>| -> Vec<String> {
            let roots = index.iter().flat_map(|index| &index.roots);
            roots.map(|root| root.display_path.clone()).collect()
        };
        let next = paths(&index);
        if !next.is_empty() && next != paths(&self.index) {
            self.roots = next;
        }
        self.index_share = index
            .as_ref()
            .filter(|index| index.state == "building")
            .and_then(|index| index.progress.as_ref())
            .map_or(0., |progress| {
                scan_share(progress, None)
                    .unwrap_or(0.)
                    .max(self.index_share)
            });
        self.index = index;
    }

    /// Notes are not kept between launches, so About asks for them again.
    fn entered(&mut self, cx: &mut Context<Self>) {
        let store = store(cx);
        let updates = &store.read(cx).updates;
        if self.section == Section::About
            && updates.status == UpdateStatus::Available
            && updates.notes.is_none()
        {
            store.update(cx, |store, cx| store.check_update(true, cx));
        }
    }

    fn enter(&mut self, section: Section, cx: &mut Context<Self>) {
        self.section = section;
        self.scroll = ScrollHandle::new();
        self.recorder.stop();
        self.entered(cx);
        cx.notify();
    }

    fn change(
        &mut self,
        change: impl FnOnce(&mut Settings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.save_run += 1;
        let run = self.save_run;
        self.save = SaveState::Saving;
        cx.notify();
        let saved = store(cx).update(cx, |store, cx| store.change_settings(change, cx));
        cx.spawn(async move |this, cx| {
            let saved = saved.await;
            let current = this.update(cx, |this, cx| {
                if this.save_run != run {
                    return false;
                }
                this.feedback.update(cx, |feedback, cx| {
                    feedback.dismiss(&Some("save".into()), cx);
                });
                this.save = match saved {
                    Ok(()) => SaveState::Saved,
                    Err(error) => {
                        this.tell("save", "settings.saveError", error.message, cx);
                        SaveState::Error
                    }
                };
                cx.notify();
                this.save == SaveState::Saved
            });
            if current.unwrap_or(false) {
                cx.background_executor()
                    .timer(Duration::from_millis(2400))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if this.save_run == run {
                        this.save = SaveState::Idle;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn typed(&self, at: usize, cx: &App) -> Option<u32> {
        let value = NUMBERS[at].read(&self.numbers[at].read(cx).value())?;
        (value != (NUMBERS[at].get)(settings(cx))).then_some(value)
    }

    fn leave_number(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let changed = self.typed(at, cx);
        let shown = changed.unwrap_or_else(|| (NUMBERS[at].get)(settings(cx)));
        self.numbers[at].update(cx, |input, cx| {
            input.set_value(shown.to_string(), window, cx);
        });
        if let Some(value) = changed {
            self.change(move |settings| (NUMBERS[at].set)(settings, value), cx);
        }
    }

    /// Saves a number still being typed when the dialog closes.
    fn flush(&mut self, cx: &mut App) {
        let typed: Vec<_> = (0..NUMBERS.len())
            .filter_map(|at| Some((at, self.typed(at, cx)?)))
            .collect();
        if typed.is_empty() {
            return;
        }
        let saved = store(cx).update(cx, |store, cx| {
            store.change_settings(
                move |settings| {
                    for (at, value) in typed {
                        (NUMBERS[at].set)(settings, value);
                    }
                },
                cx,
            )
        });
        saved.detach();
    }

    fn tell(
        &mut self,
        slot: &'static str,
        title: &'static str,
        text: String,
        cx: &mut Context<Self>,
    ) {
        let message = failed(t(cx, title), text);
        self.feedback.update(cx, |feedback, cx| {
            feedback.notify(Some(slot.into()), message, cx);
        });
    }

    fn note(&self, slot: &'static str, cx: &App) -> Option<AnyElement> {
        inline_feedback(
            &self.feedback,
            Some(slot.into()),
            FeedbackPlace::Section,
            cx,
        )
    }

    /// Runs one of the dialog's own jobs, and tells its section of a failure.
    fn run<R: Send + 'static>(
        &mut self,
        (busy, slot, title): (Busy, &'static str, &'static str),
        work: impl FnOnce(&Services) -> ApiResult<R> + Send + 'static,
        then: impl FnOnce(&mut Self, R, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.busy.push(busy);
        self.feedback.update(cx, |feedback, cx| {
            feedback.dismiss(&Some(slot.into()), cx);
        });
        cx.notify();
        call(cx, work, move |this, result, cx| {
            this.busy.retain(|it| *it != busy);
            cx.notify();
            match result {
                Ok(answer) => then(this, answer, cx),
                Err(error) => this.tell(slot, title, error.message, cx),
            }
        });
    }

    fn switch(
        &self,
        id: &'static str,
        on: bool,
        cx: &mut Context<Self>,
        set: impl Fn(&mut Self, bool, &mut Context<Self>) + 'static,
    ) -> Switch {
        let this = cx.weak_entity();
        Switch::new(id, t(cx, id), on).on_change(move |on, _, cx| {
            let _ = this.update(cx, |this, cx| set(this, on, cx));
        })
    }

    fn save_state(&self, cx: &App) -> impl IntoElement + use<> {
        let colors = tokens(cx);
        let (key, ink) = match self.save {
            SaveState::Idle => ("settings.autoSave", colors.muted),
            SaveState::Saving => ("settings.saving", colors.muted),
            SaveState::Saved => ("common.saved", colors.positive),
            SaveState::Error => ("settings.saveError", colors.negative),
        };
        let text = t(cx, key);
        div()
            .id("save-state")
            .role(Role::Status)
            .aria_label(text.clone())
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(6.))
            .text_size(FS_META)
            .text_color(ink)
            .children(match self.save {
                SaveState::Saving => Some(spinner(px(14.), ink)),
                SaveState::Saved => Some(icon("check-bold", px(14.), ink).into_any_element()),
                _ => None,
            })
            .child(text)
    }

    fn tabs(&self, cx: &mut Context<Self>) -> Tabs<Section> {
        let store = store(cx).read(cx);
        let denied = store.full_disk_access() == Some(false);
        let update = matches!(
            store.updates.status,
            UpdateStatus::Available | UpdateStatus::Installed
        );
        let tab = |section, key, icon| TabItem::new(section, t(cx, key)).icon(icon);
        let items = [
            tab(Section::General, "settings.tabGeneral", "gear-six-bold"),
            tab(Section::Scanning, "settings.scanning", "scan-bold")
                .dot(denied.then_some(TabDot::Warning)),
            tab(Section::Cleanup, "settings.tabCleanup", "shield-bold"),
            tab(Section::Index, "settings.indexTitle", "database-bold"),
            tab(Section::About, "settings.about", "info-bold")
                .dot(update.then_some(TabDot::Accent)),
        ];
        let this = cx.weak_entity();
        Tabs::new(
            "settings-tabs",
            t(cx, "settings.title"),
            self.section,
            items,
            move |section, _, cx| {
                let _ = this.update(cx, |this, cx| this.enter(section, cx));
            },
        )
        .vertical()
    }
}

/// The side column and main area Settings and Help share.
pub(super) fn dialog_split(
    title: impl IntoElement,
    tabs: impl IntoElement,
    head: impl IntoElement,
    scroll: &ScrollHandle,
    content: impl IntoElement,
    cx: &App,
) -> Div {
    let rtl = LayoutDirection::global(cx).is_rtl();
    div()
        .flex_1()
        .min_h_0()
        .flex_row_dir(cx)
        .child(
            div()
                .flex_none()
                .w(px(216.))
                .flex()
                .flex_col()
                .gap(px(16.))
                .py(px(20.))
                .px(px(12.))
                .child(
                    div()
                        .px(px(10.))
                        .text_size(FS_HEADING)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(tabs),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex_none()
                        .flex_row_dir(cx)
                        .items_center()
                        .gap(px(12.))
                        .py(px(12.))
                        .ps(px(24.), cx)
                        .pe(px(16.), cx)
                        .child(head)
                        .child(dialog_close(false, cx)),
                )
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .bg(tokens(cx).bg)
                        .map(|this| {
                            if rtl {
                                this.rounded_bl(RADIUS_LG)
                            } else {
                                this.rounded_br(RADIUS_LG)
                            }
                        })
                        .child(ScrollBounce::new(
                            "bounce",
                            scroll,
                            div()
                                .id("dialog-scroll")
                                .size_full()
                                .overflow_y_scroll()
                                .track_scroll(scroll)
                                .pt(px(20.))
                                .px(px(24.))
                                .pb(px(24.))
                                .child(content),
                        ))
                        .vertical_scrollbar(scroll),
                ),
        )
}

pub(super) fn split_frame(title: SharedString, window: &Window) -> DialogFrame {
    let room = window.viewport_size();
    DialogFrame {
        bare: true,
        flush: true,
        width: px(1000.).min(room.width - px(48.)),
        height: Some(px(720.).min(room.height - crate::chrome::TITLEBAR_HEIGHT - px(48.))),
        ..DialogFrame::new(title)
    }
}

/// A bounded list of folders, each with a button that takes it off.
fn folder_list(
    id: &'static str,
    folders: &[String],
    (empty, remove): (&'static str, &'static str),
    cx: &mut Context<SettingsDialog>,
    on_remove: fn(&mut SettingsDialog, &str, &mut Context<SettingsDialog>),
) -> AnyElement {
    let colors = tokens(cx).clone();
    if folders.is_empty() {
        return div()
            .px(px(8.))
            .py(px(18.))
            .text_size(FS_BODY)
            .text_color(colors.muted)
            .child(t(cx, empty))
            .into_any_element();
    }
    let rows: Vec<_> = folders
        .iter()
        .map(|folder| {
            let target = folder.clone();
            div()
                .flex_none()
                .flex_row_dir(cx)
                .items_center()
                .gap(px(10.))
                .px(px(12.))
                .py(px(10.))
                .rounded(RADIUS_SM)
                .bg(colors.control_bg)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(FS_META)
                        .child(ltr(folder)),
                )
                .child(
                    IconButton::new(SharedString::from(folder.clone()), "x-bold", t(cx, remove))
                        .small()
                        .on_click(cx.listener(move |this, _, _, cx| on_remove(this, &target, cx))),
                )
        })
        .collect();
    div()
        .id(id)
        .flex()
        .flex_col()
        .gap(px(6.))
        .max_h(px(200.))
        .overflow_y_scrollbar()
        .children(rows)
        .into_any_element()
}

/// When the index was last brought up to date.
pub(super) fn index_stamp(index: &IndexStatus) -> Option<&str> {
    index.updated_at.as_deref().or(index.built_at.as_deref())
}

/// An index nothing keeps up to date goes stale after a week.
pub(super) fn index_is_stale(index: &IndexStatus, now: i64) -> bool {
    match index.live_state.as_str() {
        "watching" | "syncing" => false,
        "out_of_sync" => true,
        _ => index_stamp(index)
            .and_then(epoch)
            .is_some_and(|built| now - built >= 7 * 24 * 60 * 60),
    }
}

impl Modal for SettingsDialog {
    fn frame(&self, window: &Window, cx: &App) -> DialogFrame {
        split_frame(t(cx, "settings.title"), window)
    }
}

impl Render for SettingsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = match self.section {
            Section::General => "settings.tabGeneral",
            Section::Scanning => "settings.scanning",
            Section::Cleanup => "settings.tabCleanup",
            Section::Index => "settings.indexTitle",
            Section::About => "settings.about",
        };
        let groups = match self.section {
            Section::General => self.general(window, cx),
            Section::Scanning => self.scanning(cx),
            Section::Cleanup => self.cleanup(cx),
            Section::Index => self.indexing(cx),
            Section::About => self.about(cx),
        };
        let head = div()
            .flex_1()
            .min_w_0()
            .flex_row_dir(cx)
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(FS_CARD)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t(cx, title)),
            )
            .child(self.save_state(cx));
        let content = div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .children(self.note("save", cx))
            .children(groups);
        dialog_content().child(dialog_split(
            t(cx, "settings.title"),
            self.tabs(cx),
            head,
            &self.scroll,
            content,
            cx,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_number_is_rounded_into_its_range() {
        let pct = &NUMBERS[DISK_PCT];
        assert_eq!(pct.read(" 12.4 "), Some(12));
        assert_eq!(pct.read("900"), Some(40));
        assert_eq!(pct.read("-3"), Some(2));
        assert_eq!(pct.read(""), None);
        assert_eq!(pct.read("NaN"), None);
        for number in &NUMBERS {
            let mut settings = Settings::default();
            (number.set)(&mut settings, number.range.1);
            settings.sanitize();
            assert_eq!((number.get)(&settings), number.range.1, "{}", number.label);
        }
    }

    #[test]
    fn a_watched_index_never_goes_stale() {
        let mut index = IndexStatus {
            built_at: Some("2026-01-01T00:00:00Z".to_owned()),
            live_state: "off".to_owned(),
            ..IndexStatus::empty(true)
        };
        let built = epoch("2026-01-01T00:00:00Z").unwrap();
        assert!(!index_is_stale(&index, built + 6 * 86_400));
        assert!(index_is_stale(&index, built + 7 * 86_400));
        index.live_state = "watching".to_owned();
        assert!(!index_is_stale(&index, built + 70 * 86_400));
        index.live_state = "out_of_sync".to_owned();
        assert!(index_is_stale(&index, built));
    }
}
