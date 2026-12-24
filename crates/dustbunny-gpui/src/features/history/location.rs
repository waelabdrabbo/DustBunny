use crate::components::{
    ConfirmRequest, Feedback, LiveState, MenuEntry, MenuItem, confirm, live_mark, reveal_label,
};
use crate::features::connections::open_origin;
use crate::format::{count, short_name};
use crate::i18n::{t, t_count};
use crate::services::history::{HistoryEntry, history_delete_location};
use crate::services::open::reveal_path;
use crate::store::{
    Go, call, copy_paths, entry_roots, failed, go, location_key, root_label, store,
};
use dustbunny_core::source::RootSource;
use dustbunny_core::store::LiveStateMeta;
use dustbunny_core::volumes::VolumeInfo;
use gpui::{
    AnyElement, App, Entity, IntoElement as _, ParentElement as _, SharedString, Styled as _,
    Window, div, px,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::WindowExt as _;
use std::path::Path;

/// How a recorded run's live state reads. A run that is not loaded has nothing
/// watching it, whatever its record says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Live {
    Watching,
    Degraded,
    Paused,
    OutOfSync,
    Off,
    RecordOnly,
}

impl Live {
    pub fn of(live: &LiveStateMeta, available: bool) -> Self {
        if !available {
            return Self::RecordOnly;
        }
        if !live.enabled {
            return Self::Off;
        }
        match live.state.as_str() {
            "watching" | "pending" => Self::Watching,
            "degraded" => Self::Degraded,
            "paused" => Self::Paused,
            "out_of_sync" => Self::OutOfSync,
            _ => Self::Off,
        }
    }

    pub fn label(self, cx: &App) -> SharedString {
        t(
            cx,
            match self {
                Self::Watching => "history.live",
                Self::Degraded => "scan.liveDegraded",
                Self::Paused => "common.paused",
                Self::OutOfSync => "scan.outOfSync",
                Self::Off => "common.off",
                Self::RecordOnly => "history.recordOnly",
            },
        )
    }

    pub fn mark(self) -> Option<LiveState> {
        match self {
            Self::Watching => Some(LiveState::Watching),
            Self::Paused => Some(LiveState::Paused),
            Self::OutOfSync => Some(LiveState::OutOfSync),
            _ => None,
        }
    }

    /// The mark, and the words when it is anything but a healthy watcher.
    pub fn badge(self, cx: &App) -> Option<AnyElement> {
        if self == Self::RecordOnly {
            return None;
        }
        let words = self != Self::Watching;
        Some(
            div()
                .flex_none()
                .flex_row_dir(cx)
                .items_center()
                .gap(px(4.))
                .children(self.mark().map(|mark| live_mark(mark, cx)))
                .children(words.then(|| self.label(cx)))
                .into_any_element(),
        )
    }
}

pub fn is_remote(entry: &HistoryEntry) -> bool {
    entry.meta.origin.is_remote()
        || entry
            .meta
            .roots
            .iter()
            .any(|root| root.read_only || root.source != RootSource::Local)
}

/// Opens a recorded run, or measures its place again when it is only a record.
pub fn open_entry(entry: &HistoryEntry, window: &mut Window, cx: &mut App) {
    if entry.available {
        let id = entry.meta.id.clone();
        go(Go::Scan { id, tab: None }, cx);
    } else if is_remote(entry) {
        open_origin(&entry.meta.origin, window, cx);
    } else {
        let roots = entry_roots(entry).map(str::to_owned).collect();
        let options = entry.meta.options.clone();
        store(cx).update(cx, |store, cx| store.rescan(roots, &options, cx));
    }
}

/// A run's name as its row reads it, and its folder when that adds something.
pub fn entry_name(entry: &HistoryEntry, mounted: &[VolumeInfo]) -> (SharedString, Option<String>) {
    let roots = &entry.meta.roots;
    let labels: Vec<SharedString> = roots
        .iter()
        .map(|root| match root.source {
            RootSource::Local => root_label(&root.display_path, Some(mounted)),
            _ => root
                .display_path
                .trim_start_matches("ssh://")
                .to_owned()
                .into(),
        })
        .collect();
    let folder = match roots.as_slice() {
        [root] if root.source == RootSource::Local => {
            let path = &root.display_path;
            let named = mounted
                .iter()
                .any(|it| it.mount == *path && !it.name.is_empty());
            (!named && short_name(path) != path).then(|| path.clone())
        }
        _ => None,
    };
    (labels.join(", ").into(), folder)
}

/// What opening a recorded run will do.
pub fn open_label(entry: &HistoryEntry) -> &'static str {
    match (entry.available, is_remote(entry)) {
        (true, _) => "common.open",
        (_, true) => "connections.reconnectTitle",
        _ => "scan.rescan",
    }
}

/// What a recorded place offers from its row.
pub fn location_menu(
    runs: &[HistoryEntry],
    feedback: &Entity<Feedback>,
    in_dialog: bool,
    cx: &App,
) -> Vec<MenuEntry> {
    let entry = runs[0].clone();
    let paths: Vec<String> = entry_roots(&entry).map(str::to_owned).collect();
    let opened = entry.clone();
    let open = t(cx, open_label(&entry));
    let revealed = (paths.len() == 1 && !is_remote(&entry)).then(|| paths[0].clone());
    let (slot, rows) = (SharedString::from(entry.meta.id.clone()), feedback.clone());
    let can_copy = !paths.is_empty();
    let (deleted, rows_deleted) = (runs.to_vec(), feedback.clone());
    vec![
        MenuItem::new(open, move |window, cx| {
            if in_dialog {
                window.close_dialog(cx);
            }
            open_entry(&opened, window, cx);
        })
        .into(),
        MenuItem::new(reveal_label(cx), {
            let revealed = revealed.clone();
            move |_, cx| {
                if let Some(path) = revealed.clone() {
                    reveal(path, slot.clone(), &rows, cx);
                }
            }
        })
        .disabled(revealed.is_none())
        .into(),
        MenuItem::new(t(cx, "shortcuts.copyPath"), move |_, cx| {
            copy_paths(&[paths.join(", ")], cx);
        })
        .disabled(!can_copy)
        .into(),
        MenuEntry::Separator,
        MenuItem::new(t(cx, "history.deleteLocation"), move |window, cx| {
            delete_location(&deleted, &rows_deleted, window, cx);
        })
        .icon("trash-bold")
        .danger()
        .disabled(!can_copy || is_scanning(&entry, cx))
        .into(),
    ]
}

/// Shows a path in the file manager; a failure reads in its own row.
pub fn reveal(path: String, slot: SharedString, rows: &Entity<Feedback>, cx: &mut App) {
    rows.update(cx, |_, cx| {
        call(
            cx,
            move |_| reveal_path(Path::new(&path)),
            |rows, result, cx| {
                if let Err(error) = result {
                    let message = failed(t(cx, "errors.pathMissing"), error.to_string());
                    rows.notify(Some(slot), message, cx);
                }
            },
        );
    });
}

/// Whether a scan of the same place is running, which would record a new run.
pub fn is_scanning(entry: &HistoryEntry, cx: &App) -> bool {
    let key = location_key(&entry.meta.id, entry_roots(entry));
    let running = store(cx).read(cx).shared.running.data.clone();
    let running = running.iter().flat_map(|list| list.iter());
    let mut running = running.map(|scan| {
        location_key(
            &scan.id,
            scan.roots.iter().map(|root| root.display_path.as_str()),
        )
    });
    running.any(|other| other == key)
}

/// Forgets every recorded run of one place at once: a place's row stands for
/// all its runs, so removing only the newest would leave the row there.
pub fn delete_location(
    runs: &[HistoryEntry],
    feedback: &Entity<Feedback>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(latest) = runs.first().filter(|run| !run.meta.roots.is_empty()) else {
        return;
    };
    let roots: Vec<String> = entry_roots(latest).map(str::to_owned).collect();
    let path = roots.join(", ");
    let pinned = runs.iter().filter(|run| run.meta.pinned).count() as u64;
    let total = runs.len() as u64;
    let mut message = t_count(
        cx,
        "history.deleteLocationConfirm",
        total,
        &[("formatted", &count(total)), ("path", &path)],
    )
    .to_string();
    if pinned > 0 {
        message.push(' ');
        message.push_str(&t_count(
            cx,
            "history.deleteLocationPinned",
            pinned,
            &[("formatted", &count(pinned))],
        ));
    }
    message.push(' ');
    message.push_str(&t(cx, "history.deleteLocationSafe"));
    let confirmed = confirm(
        ConfirmRequest {
            title: t(cx, "history.deleteLocationTitle"),
            message: message.into(),
            ok_label: t(cx, "common.delete"),
            danger: true,
        },
        window,
        cx,
    );
    let slot = SharedString::from(latest.meta.id.clone());
    let feedback = feedback.clone();
    cx.spawn(async move |cx| {
        if !confirmed.await {
            return;
        }
        cx.update(|cx| {
            store(cx).update(cx, |_, cx| {
                call(
                    cx,
                    move |app| history_delete_location(app, roots),
                    move |store, result, cx| {
                        store.load_history(cx);
                        if let Err(error) = result {
                            let message = failed(t(cx, "errors.history"), error.message);
                            feedback.update(cx, |feedback, cx| {
                                feedback.notify(Some(slot), message, cx);
                            });
                        }
                    },
                );
            });
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_that_is_not_loaded_is_only_a_record() {
        let live = |enabled, state: &str| LiveStateMeta {
            enabled,
            state: state.to_owned(),
            ..LiveStateMeta::default()
        };
        assert_eq!(Live::of(&live(true, "watching"), false), Live::RecordOnly);
        assert_eq!(Live::of(&live(true, "pending"), true), Live::Watching);
        assert_eq!(Live::of(&live(false, "watching"), true), Live::Off);
        assert_eq!(Live::of(&live(true, "out_of_sync"), true), Live::OutOfSync);
        assert_eq!(Live::of(&live(true, "off"), true), Live::Off);
    }
}
