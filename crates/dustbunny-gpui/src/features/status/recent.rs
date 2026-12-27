//! The latest readings, so that the page and the tray's panel open on figures
//! instead of placeholders.

use super::processes::{SHOWN, process_icon};
use super::{History, SECOND_SAMPLE, is_measuring, merge, ready};
use crate::services::system_status::{self, Viewer};
use crate::store::services;
use dustbunny_core::system_status::{LiveStatus, StorageStatus};
use gpui::{App, AppContext as _, Global, Task};
use std::time::{Duration, Instant};

/// A sensor that never answers must not keep the first readings waiting.
const WARM_TRIES: usize = 10;
/// Waves older than this start over instead of joining across the gap.
const WAVES_LAST: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub struct Recent {
    pub live: LiveStatus,
    pub storage: Option<StorageStatus>,
    pub history: History,
    taken: Instant,
}

#[derive(Default)]
struct Kept {
    recent: Option<Recent>,
    warming: Option<Task<()>>,
}

impl Global for Kept {}

pub fn recent(cx: &mut App) -> Option<Recent> {
    let mut recent = cx.default_global::<Kept>().recent.clone()?;
    if recent.taken.elapsed() > WAVES_LAST {
        recent.history = History::default();
    }
    Some(recent)
}

pub fn remember(live: LiveStatus, storage: Option<StorageStatus>, history: History, cx: &mut App) {
    cx.default_global::<Kept>().recent = Some(Recent {
        live,
        storage,
        history,
        taken: Instant::now(),
    });
}

/// Takes one set of readings at launch, for whichever view opens first. The
/// sensors close again after it.
pub fn warm(cx: &mut App) {
    let app = services(cx);
    let clock = cx.background_executor().clone();
    let readings = cx.background_spawn(async move {
        const SESSION: &str = "warm";
        let read = || system_status::live(&app, Viewer::Panel, SESSION, true);
        let mut live = read()?;
        for _ in 0..WARM_TRIES {
            if !is_measuring(&live) {
                break;
            }
            clock.timer(SECOND_SAMPLE).await;
            if let Some(next) = read() {
                live = merge(live, next);
            }
        }
        system_status::release(&app, Viewer::Panel, SESSION);
        Some((live, system_status::storage(&app, SESSION, true)))
    });
    let warming = cx.spawn(async move |cx| {
        let Some((live, storage)) = readings.await else {
            return;
        };
        cx.update(|cx| {
            if let Some(list) = ready(&live.processes) {
                for entry in list.entries.iter().take(SHOWN) {
                    process_icon(entry, false, cx);
                }
            }
            let known = cx.default_global::<Kept>().recent.as_ref();
            if known.is_none_or(|known| is_measuring(&known.live)) {
                remember(live, storage, History::default(), cx);
            }
        });
    });
    cx.default_global::<Kept>().warming = Some(warming);
}

/// The panel reads through the same sampler, and the two would keep starting
/// its rates over.
pub fn stop_warming(cx: &mut App) {
    cx.default_global::<Kept>().warming = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::launch;
    use crate::features::status::StatusPage;
    use dustbunny_core::settings::Settings;
    use gpui::TestAppContext;

    /// Without earlier readings the first sample has no processor use to show.
    #[gpui::test]
    fn both_views_open_on_the_latest_readings(cx: &mut TestAppContext) {
        let paths = launch("status-warm", Settings::default(), cx);
        cx.executor().allow_parking();
        cx.update(warm);
        for _ in 0..500 {
            cx.run_until_parked();
            if cx.update(|cx| recent(cx).is_some()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
            cx.executor().advance_clock(Duration::from_millis(100));
        }
        for viewer in [Viewer::Page, Viewer::Panel, Viewer::Page] {
            let window = cx.add_window(|window, cx| StatusPage::new(viewer, window, cx));
            window
                .update(cx, |page, window, _| {
                    let live = page.live.as_ref().unwrap();
                    assert!(ready(&live.processor).is_some());
                    assert!(ready(&live.processes).is_some());
                    assert!(page.storage.is_some());
                    window.remove_window();
                })
                .unwrap();
            cx.run_until_parked();
        }
        std::fs::remove_dir_all(&paths.root).unwrap();
    }
}
