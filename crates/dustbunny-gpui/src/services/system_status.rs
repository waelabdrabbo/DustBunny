//! The System status page's readings.
//!
//! The page pulls each sample, so nothing runs once it stops asking. A window
//! that is hidden or minimised gets `None` and no sample is taken.

use super::state::AppState;
use super::{ApiResult, app_icon};
use dustbunny_core::system_status::{LiveSampler, LiveStatus, StorageSampler, StorageStatus};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{LazyLock, Mutex, PoisonError, TryLockError};

#[derive(Default)]
pub struct SystemStatusState {
    live: Mutex<LiveSampler>,
    /// The tray panel's own, so that it and the page can both be open: a sampler
    /// starts its rates over whenever the session changes.
    panel: LazyLock<Mutex<LiveSampler>>,
    storage: Mutex<StorageSampler>,
    icons: Mutex<HashMap<String, Option<String>>>,
}

/// Who asks for a live sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Viewer {
    Page,
    Panel,
}

impl SystemStatusState {
    fn sampler(&self, viewer: Viewer) -> &Mutex<LiveSampler> {
        match viewer {
            Viewer::Page => &self.live,
            Viewer::Panel => &self.panel,
        }
    }
}

const ICON_PIXELS: u32 = 48;

/// Run one sample, or none while an earlier one is still blocked, so a dead
/// network mount cannot pile up threads.
fn with_sampler<S, T>(sampler: &Mutex<S>, sample: impl FnOnce(&mut S) -> T) -> Option<T> {
    match sampler.try_lock() {
        Ok(mut sampler) => Some(sample(&mut sampler)),
        Err(TryLockError::Poisoned(poisoned)) => Some(sample(&mut poisoned.into_inner())),
        Err(TryLockError::WouldBlock) => None,
    }
}

pub fn live(
    state: &AppState,
    viewer: Viewer,
    session: &str,
    on_screen: bool,
) -> Option<LiveStatus> {
    with_sampler(state.system_status.sampler(viewer), |sampler| {
        if on_screen {
            Some(sampler.sample(session))
        } else {
            sampler.release(session);
            None
        }
    })?
}

/// The page closed or went out of sight, so its sensors close too. Unlike a
/// sample this waits for one in progress, which would otherwise keep them open.
pub fn release(state: &AppState, viewer: Viewer, session: &str) {
    state
        .system_status
        .sampler(viewer)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .release(session);
}

pub fn storage(state: &AppState, session: &str, on_screen: bool) -> Option<StorageStatus> {
    if !on_screen {
        return None;
    }
    let settings = state.settings();
    with_sampler(&state.system_status.storage, |sampler| {
        sampler.sample(session, &settings)
    })
}

pub fn app_icon(state: &AppState, path: &str) -> Option<String> {
    if path.trim().is_empty() {
        return None;
    }
    let icons = &state.system_status.icons;
    if let Ok(cache) = icons.lock()
        && let Some(cached) = cache.get(path)
    {
        return cached.clone();
    }
    let icon = app_icon::icon_data_url_for_app(Path::new(path), None, ICON_PIXELS);
    if let Ok(mut cache) = icons.lock() {
        if cache.len() >= 256 {
            cache.clear();
        }
        cache.insert(path.to_owned(), icon.clone());
    }
    icon
}

pub fn terminate(pids: &[u32], force: bool) -> ApiResult<usize> {
    Ok(dustbunny_core::system_status::signal_processes(
        pids, force,
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blocked_sample_is_skipped_instead_of_queued() {
        let sampler = Mutex::new(0);
        let held = sampler.lock().unwrap();
        assert_eq!(with_sampler(&sampler, |value| *value), None);
        drop(held);
        assert_eq!(with_sampler(&sampler, |value| *value), Some(0));
    }
}
