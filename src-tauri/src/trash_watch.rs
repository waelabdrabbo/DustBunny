//! Background `~/.Trash` watcher ("Smart Delete") on macOS.
//!
//! Watches the user's Trash folder for newly dropped `.app` bundles and emits
//! `"smart-delete-app"` when orphaned companion artifacts remain in `~/Library`.

use serde::Serialize;
use tauri::AppHandle;

#[derive(Clone, Debug, Serialize)]
pub struct SmartDeleteEvent {
    pub app_id: String,
    pub app_name: String,
    pub trashed_path: String,
    pub artifact_count: usize,
    pub total_bytes: u64,
}

#[cfg(target_os = "macos")]
pub fn start(app: AppHandle) {
    use dustbunny_core::apps::{
        AppEnvironment, find_companions_for_trashed_app, read_bundle_identity,
    };
    use notify::{EventKind, RecursiveMode, Watcher};
    use std::collections::HashSet;
    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::time::Duration;
    use tauri::Emitter;

    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return;
    };
    let trash_dir = home.join(".Trash");
    if !trash_dir.is_dir() {
        return;
    }

    std::thread::Builder::new()
        .name("dustbunny-trash-watch".to_owned())
        .spawn(move || {
            let mut seen: HashSet<String> = std::fs::read_dir(&trash_dir)
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect();

            let (tx, rx) = mpsc::channel();
            let Ok(mut watcher) = notify::recommended_watcher(move |res| {
                let _ = tx.send(res);
            }) else {
                return;
            };
            if watcher
                .watch(&trash_dir, RecursiveMode::NonRecursive)
                .is_err()
            {
                return;
            }

            while let Ok(event) = rx.recv() {
                if crate::is_quitting() {
                    break;
                }
                let Ok(ev) = event else {
                    continue;
                };
                if !matches!(ev.kind, EventKind::Create(_) | EventKind::Modify(_)) {
                    continue;
                }
                std::thread::sleep(Duration::from_millis(350));
                let Ok(entries) = std::fs::read_dir(&trash_dir) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let file_name = entry.file_name().to_string_lossy().into_owned();
                    if !file_name.ends_with(".app") || !seen.insert(file_name) {
                        continue;
                    }
                    let path = entry.path();
                    if !path.is_dir() {
                        continue;
                    }
                    let Some((app_id, app_name)) = read_bundle_identity(&path) else {
                        continue;
                    };
                    if app_id.to_ascii_lowercase().starts_with("com.apple.")
                        || app_id.eq_ignore_ascii_case("com.dustbunny.app")
                    {
                        continue;
                    }
                    let env = AppEnvironment::discover();
                    let companions =
                        find_companions_for_trashed_app(&env, &app_id, &app_name, &path);
                    if companions.is_empty() {
                        continue;
                    }
                    let total_bytes = companions
                        .iter()
                        .fold(0u64, |sum, item| sum.saturating_add(item.allocated));
                    let payload = SmartDeleteEvent {
                        app_id,
                        app_name,
                        trashed_path: path.display().to_string(),
                        artifact_count: companions.len(),
                        total_bytes,
                    };
                    let _ = app.emit("smart-delete-app", payload);
                }
            }
        })
        .ok();
}

#[cfg(not(target_os = "macos"))]
pub fn start(_app: AppHandle) {}
