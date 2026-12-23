//! Tauri commands for the System status page.
//!
//! The page pulls each sample, so nothing runs once it stops asking. A window
//! that is hidden or minimised gets `None` and no sample is taken, whatever
//! the webview believes about its own visibility.

use crate::commands::{ApiResult, off_thread};
use crate::state::AppState;
use dustbunny_core::system_status::{LiveSampler, LiveStatus, StorageSampler, StorageStatus};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError, TryLockError};
use tauri::{AppHandle, Manager, State, WebviewWindow};

#[derive(Default)]
pub struct SystemStatusState {
    live: Arc<Mutex<LiveSampler>>,
    storage: Arc<Mutex<StorageSampler>>,
    icons: Arc<Mutex<HashMap<String, Option<String>>>>,
}

fn is_on_screen(window: &WebviewWindow) -> bool {
    window.is_visible().unwrap_or(true) && !window.is_minimized().unwrap_or(false)
}

/// Run one sample, or none while an earlier one is still blocked, so a dead
/// network mount cannot pile up threads.
fn with_sampler<S, T>(sampler: &Mutex<S>, sample: impl FnOnce(&mut S) -> T) -> Option<T> {
    match sampler.try_lock() {
        Ok(mut sampler) => Some(sample(&mut sampler)),
        Err(TryLockError::Poisoned(poisoned)) => Some(sample(&mut poisoned.into_inner())),
        Err(TryLockError::WouldBlock) => None,
    }
}

#[tauri::command]
pub async fn system_status_live(
    window: WebviewWindow,
    state: State<'_, SystemStatusState>,
    session: String,
) -> ApiResult<Option<LiveStatus>> {
    let sampler = Arc::clone(&state.live);
    if !is_on_screen(&window) {
        with_sampler(&sampler, |sampler| sampler.release(&session));
        return Ok(None);
    }
    off_thread("system status", move || {
        Ok(with_sampler(&sampler, |sampler| sampler.sample(&session)))
    })
    .await
}

/// The page closed or went out of sight, so its sensors close too. Unlike a
/// sample this waits for one in progress, which would otherwise keep them open.
#[tauri::command]
pub async fn system_status_release(
    state: State<'_, SystemStatusState>,
    session: String,
) -> ApiResult<()> {
    let sampler = Arc::clone(&state.live);
    off_thread("system status release", move || {
        sampler
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .release(&session);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn system_status_storage(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, SystemStatusState>,
    session: String,
) -> ApiResult<Option<StorageStatus>> {
    if !is_on_screen(&window) {
        return Ok(None);
    }
    let sampler = Arc::clone(&state.storage);
    off_thread("system status storage", move || {
        let settings = app.state::<AppState>().settings();
        Ok(with_sampler(&sampler, |sampler| {
            sampler.sample(&session, &settings)
        }))
    })
    .await
}

#[tauri::command]
pub async fn system_status_app_icon(
    state: State<'_, SystemStatusState>,
    path: String,
    size_px: Option<u32>,
) -> ApiResult<Option<String>> {
    let icons = Arc::clone(&state.icons);
    off_thread("system status icon", move || {
        if path.trim().is_empty() {
            return Ok(None);
        }
        let size = size_px.unwrap_or(48).clamp(16, 128);
        let key = format!("{path}:{size}");
        if let Ok(cache) = icons.lock()
            && let Some(cached) = cache.get(&key)
        {
            return Ok(cached.clone());
        }
        let icon = crate::app_icon::icon_data_url_for_app(Path::new(&path), None, size);
        if let Ok(mut cache) = icons.lock() {
            if cache.len() >= 256 {
                cache.clear();
            }
            cache.insert(key, icon.clone());
        }
        Ok(icon)
    })
    .await
}

#[tauri::command]
pub async fn system_status_terminate(pids: Vec<u32>, force: bool) -> ApiResult<usize> {
    off_thread("system status terminate", move || {
        dustbunny_core::system_status::signal_processes(&pids, force).map_err(Into::into)
    })
    .await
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
