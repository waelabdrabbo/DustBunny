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

/// Quiet time that ends a burst of Trash events.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const SETTLE: std::time::Duration = std::time::Duration::from_millis(350);
/// Longest a steady stream of events delays the listing.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MAX_SETTLE: std::time::Duration = std::time::Duration::from_secs(3);

/// Whether an event could mean an app bundle arrived in the Trash: something
/// created or changed at a `.app` directly inside it, or a change reported
/// for the folder as a whole.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn touches_an_app(trash_dir: &std::path::Path, event: notify::Result<notify::Event>) -> bool {
    let Ok(event) = event else {
        return false;
    };
    if !matches!(
        event.kind,
        notify::EventKind::Create(_) | notify::EventKind::Modify(_) | notify::EventKind::Any
    ) {
        return false;
    }
    event.paths.iter().any(|path| {
        let Ok(relative) = path.strip_prefix(trash_dir) else {
            return path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().ends_with(".app"));
        };
        match relative.components().next() {
            None => true,
            Some(first) => first.as_os_str().to_string_lossy().ends_with(".app"),
        }
    })
}

#[cfg(target_os = "macos")]
pub fn start(app: AppHandle) {
    use dustbunny_core::apps::{
        AppEnvironment, find_companions_for_trashed_app, read_bundle_identity,
    };
    use notify::{RecursiveMode, Watcher};
    use std::collections::HashSet;
    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::time::Instant;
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

            while let Ok(first) = rx.recv() {
                if crate::is_quitting() {
                    break;
                }
                // A cleanup drops thousands of items in a burst: gather the
                // burst and list the folder once when it has settled.
                let mut relevant = touches_an_app(&trash_dir, first);
                let started = Instant::now();
                loop {
                    let left = MAX_SETTLE.saturating_sub(started.elapsed());
                    if left.is_zero() {
                        break;
                    }
                    match rx.recv_timeout(SETTLE.min(left)) {
                        Ok(event) => relevant |= touches_an_app(&trash_dir, event),
                        Err(mpsc::RecvTimeoutError::Timeout) => break,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    }
                }
                if !relevant || crate::is_quitting() {
                    continue;
                }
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

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{CreateKind, EventKind, ModifyKind, RemoveKind};
    use std::path::{Path, PathBuf};

    fn event(kind: EventKind, path: &str) -> notify::Result<notify::Event> {
        Ok(notify::Event::new(kind).add_path(PathBuf::from(path)))
    }

    #[test]
    fn only_app_arrivals_in_the_trash_need_a_listing() {
        let trash = Path::new("/Users/me/.Trash");
        let create = EventKind::Create(CreateKind::Any);
        assert!(touches_an_app(
            trash,
            event(create, "/Users/me/.Trash/Foo.app")
        ));
        assert!(touches_an_app(
            trash,
            event(create, "/Users/me/.Trash/Foo.app/Contents/Info.plist")
        ));
        assert!(touches_an_app(
            trash,
            event(EventKind::Modify(ModifyKind::Any), "/Users/me/.Trash")
        ));
        assert!(!touches_an_app(
            trash,
            event(create, "/Users/me/.Trash/cache.bin")
        ));
        assert!(!touches_an_app(
            trash,
            event(
                EventKind::Remove(RemoveKind::Any),
                "/Users/me/.Trash/Foo.app"
            )
        ));
    }
}
