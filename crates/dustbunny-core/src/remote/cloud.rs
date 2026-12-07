//! rclone-backed cloud scans.
//!
//! `rclone lsjson --recursive` writes one JSON object per line; the walker
//! parses that stream and inserts batches into the shared tree. The listing is
//! read-only and never downloads file contents.

use super::rclone::{self, RcloneItem};
use super::{RemoteRun, remote_root};
use crate::platform::{EntryKind, FLAG_HIDDEN};
use crate::scan::{PreparedScan, ScanOutcome, ScanStatus};
use crate::source::RemoteSpec;
use crate::tree::{NewEntry, NodeId, Tree};
use crate::{Error, Result};
use crossbeam_channel::bounded;
use globset::{GlobSet, GlobSetBuilder};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const BATCH_ITEMS: usize = 4096;

pub(crate) fn run<F>(prepared: &PreparedScan, mut on_progress: F) -> Result<ScanOutcome>
where
    F: FnMut(&crate::scan::ScanProgress),
{
    let (remote, path, provider) = match &prepared.remote {
        Some(RemoteSpec::Cloud(cloud)) => (
            cloud.remote.clone(),
            cloud.path.clone(),
            cloud.provider.clone(),
        ),
        _ => return Err(Error::internal("cloud scan has no cloud target")),
    };
    let display = remote_root(prepared)?;
    let bin = rclone::detect().ok_or_else(|| {
        Error::Remote("rclone is not installed or is not on PATH; install it and try again".into())
    })?;
    let about_bin = bin.clone();
    let about_remote = remote.clone();
    let expected_bytes = Arc::new(AtomicU64::new(0));
    let about_expected = Arc::clone(&expected_bytes);
    let about_handle = thread::Builder::new()
        .name("dustbunny-rclone-about".to_owned())
        .spawn(move || {
            let quota = rclone::about(&about_bin, &about_remote);
            if let Some(quota) = &quota {
                let used = quota.used.unwrap_or_else(|| {
                    quota
                        .total
                        .unwrap_or(0)
                        .saturating_sub(quota.free.unwrap_or(0))
                });
                about_expected.store(used, Ordering::Relaxed);
            }
            quota
        })
        .ok();
    let args = rclone::scan_args_for(&remote, &path, provider.as_deref())?;
    let mut command = rclone::command(&bin);
    command
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|err| Error::Remote(format!("cannot start rclone: {err}")))?;
    let Some(stdout) = child.stdout.take() else {
        return Err(Error::Remote("rclone produced no output pipe".into()));
    };
    let Some(stderr) = child.stderr.take() else {
        return Err(Error::Remote("rclone produced no error pipe".into()));
    };

    let (line_tx, line_rx) = bounded::<String>(BATCH_ITEMS);
    let stdout_reader = thread::Builder::new()
        .name("dustbunny-rclone-out".to_owned())
        .spawn(move || {
            let mut reader = BufReader::with_capacity(1024 * 1024, stdout);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => break,
                    Ok(_) => {
                        if line_tx.send(std::mem::take(&mut line)).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        })
        .map_err(Error::Io)?;
    let stderr_lines: Arc<Mutex<VecDeque<String>>> = Arc::new(Mutex::new(VecDeque::new()));
    let stderr_sink = Arc::clone(&stderr_lines);
    let stderr_reader = thread::Builder::new()
        .name("dustbunny-rclone-err".to_owned())
        .spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines().map_while(std::result::Result::ok) {
                if let Ok(mut slot) = stderr_sink.lock() {
                    if slot.len() >= 20 {
                        slot.pop_front();
                    }
                    slot.push_back(redact(&line));
                }
            }
        })
        .map_err(Error::Io)?;

    let globs = build_globs(&prepared.options.exclude_patterns)?;
    let root_id = prepared
        .roots
        .first()
        .map(|root| root.node_id)
        .ok_or_else(|| Error::internal("cloud scan has no root node"))?;
    let mut builder = Builder {
        root_id,
        display: display.clone(),
        include_hidden: prepared.options.include_hidden,
        globs,
        excluded_dirs: Vec::new(),
        entries: HashMap::new(),
        last_parent_path: String::new(),
        last_parent_id: root_id,
    };
    let root_mtime = 0;
    if let Ok(mut tree) = prepared.tree.write() {
        tree.set_mtime(root_id, root_mtime);
    }

    let mut state = RemoteRun::new();
    state.progress.dirs_visited = 1;
    state.set_current_path(display.clone());
    state.maybe_emit(prepared, &mut on_progress, true);

    let mut batch: Vec<RcloneItem> = Vec::with_capacity(BATCH_ITEMS);
    let mut canceled = false;
    let mut parse_error: Option<Error> = None;
    let mut last_item = Instant::now();

    loop {
        if prepared.is_canceled() {
            canceled = true;
            let _ = child.kill();
            break;
        }
        match line_rx.recv_timeout(Duration::from_millis(150)) {
            Ok(line) => match rclone::parse_lsjson_line(&line) {
                Ok(Some(item)) => {
                    last_item = Instant::now();
                    batch.push(item);
                    if batch.len() >= BATCH_ITEMS {
                        if let Some(last) = batch.last() {
                            state.set_current_path(builder.full_display(&last.path));
                        }
                        if let Err(err) = flush(prepared, &mut builder, &mut batch, &mut state) {
                            parse_error = Some(err);
                            let _ = child.kill();
                            break;
                        }
                        state.progress.expected_bytes = expected_bytes.load(Ordering::Relaxed);
                        state.maybe_emit(prepared, &mut on_progress, false);
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    parse_error = Some(err);
                    let _ = child.kill();
                    break;
                }
            },
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                if let Err(err) = flush(prepared, &mut builder, &mut batch, &mut state) {
                    parse_error = Some(err);
                    let _ = child.kill();
                    break;
                }
                state.progress.expected_bytes = expected_bytes.load(Ordering::Relaxed);
                state.maybe_emit(prepared, &mut on_progress, false);
                if last_item.elapsed() > Duration::from_secs(30)
                    && child.try_wait().ok().flatten().is_some()
                {
                    break;
                }
            }
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
        }
    }

    if let Err(err) = flush(prepared, &mut builder, &mut batch, &mut state) {
        let _ = child.kill();
        parse_error.get_or_insert(err);
    }
    drop(line_rx);
    let status = child.wait();
    let _ = stdout_reader.join();
    let _ = stderr_reader.join();

    if let Some(err) = parse_error {
        return Err(err);
    }
    if let Some(quota) = about_handle.and_then(|handle| handle.join().ok().flatten()) {
        let total = quota.total.unwrap_or_else(|| {
            quota
                .used
                .unwrap_or(0)
                .saturating_add(quota.free.unwrap_or(0))
        });
        let used = quota
            .used
            .unwrap_or_else(|| total.saturating_sub(quota.free.unwrap_or(0)));
        let available = quota.free.unwrap_or_else(|| total.saturating_sub(used));
        if total > 0 || used > 0 {
            let fs = provider
                .as_deref()
                .map(rclone::provider_name)
                .unwrap_or("rclone")
                .to_owned();
            state.volume = Some(crate::volumes::VolumeSnapshot {
                volume_id: format!("cloud:{remote}"),
                name: remote.clone(),
                mount: rclone::target(&remote, "").unwrap_or_default(),
                file_system: fs,
                total_bytes: total,
                available_bytes: available,
                used_bytes: used,
            });
        }
    }
    if canceled || prepared.is_canceled() {
        state.progress.errors = state.issue_count;
        return Ok(state.finish(prepared, on_progress, ScanStatus::Canceled, true));
    }
    match status {
        Ok(status) if status.success() => {
            state.maybe_emit(prepared, &mut on_progress, true);
            Ok(state.finish(prepared, on_progress, ScanStatus::Complete, false))
        }
        Ok(status) => {
            let message = stderr_tail(&stderr_lines);
            Err(Error::Remote(format!(
                "rclone exited with {}: {message}",
                status.code().unwrap_or(-1)
            )))
        }
        Err(err) => Err(Error::Remote(format!("cannot wait for rclone: {err}"))),
    }
}

fn flush(
    prepared: &PreparedScan,
    builder: &mut Builder,
    batch: &mut Vec<RcloneItem>,
    state: &mut RemoteRun,
) -> Result<()> {
    if batch.is_empty() {
        return Ok(());
    }
    let mut tree = prepared
        .tree
        .write()
        .map_err(|_| Error::internal("scan tree lock poisoned"))?;
    for item in batch.drain(..) {
        builder.insert(&mut tree, item, state);
    }
    Ok(())
}

fn build_globs(patterns: &[String]) -> Result<Arc<GlobSet>> {
    let mut builder = GlobSetBuilder::new();
    crate::scan::add_exclude_patterns(&mut builder, patterns)?;
    builder
        .build()
        .map(Arc::new)
        .map_err(|err| Error::InvalidPath(format!("invalid excludes: {err}")))
}

struct Builder {
    root_id: NodeId,
    display: String,
    include_hidden: bool,
    globs: Arc<GlobSet>,
    excluded_dirs: Vec<String>,
    /// Every inserted path so a duplicate listing cannot create two nodes.
    entries: HashMap<NodeId, HashMap<Box<[u8]>, NodeId>>,
    last_parent_path: String,
    last_parent_id: NodeId,
}

impl Builder {
    fn insert(&mut self, tree: &mut Tree, item: RcloneItem, state: &mut RemoteRun) {
        let relative = match normalize(&item.path) {
            Some(value) => value,
            None => return,
        };
        if relative.is_empty() {
            return;
        }
        if self.is_excluded(&relative) {
            if item.is_dir {
                let mut prefix = String::with_capacity(relative.len() + 1);
                prefix.push_str(&relative);
                prefix.push('/');
                self.excluded_dirs.push(prefix);
            }
            return;
        }
        if !self.include_hidden && has_hidden_component(&relative) {
            return;
        }
        let (parent_path, name) = match relative.rsplit_once('/') {
            Some((parent, name)) => (parent, name),
            None => ("", relative.as_str()),
        };
        if name.is_empty() {
            return;
        }
        let Some(parent_id) = self.ensure_parent_path(tree, parent_path) else {
            return;
        };
        let name_bytes = name.as_bytes();
        if self
            .entries
            .get(&parent_id)
            .is_some_and(|children| children.contains_key(name_bytes))
        {
            return;
        }
        if item.is_dir {
            let id = match tree.insert_entry(
                parent_id,
                NewEntry {
                    name: name_bytes.to_vec(),
                    kind: EntryKind::Directory,
                    flags: 0,
                    size: 0,
                    allocated: 0,
                    mtime: item.mtime_seconds(),
                },
            ) {
                Some(id) => id,
                None => return,
            };
            self.entries
                .entry(parent_id)
                .or_default()
                .insert(name_bytes.into(), id);
            state.progress.dirs_visited = state.progress.dirs_visited.saturating_add(1);
        } else {
            let size = item.size;
            let flags = if name.starts_with('.') {
                FLAG_HIDDEN
            } else {
                0
            };
            let id = match tree.insert_entry(
                parent_id,
                NewEntry {
                    name: name_bytes.to_vec(),
                    kind: EntryKind::File,
                    flags,
                    size,
                    allocated: size,
                    mtime: item.mtime_seconds(),
                },
            ) {
                Some(id) => id,
                None => return,
            };
            self.entries
                .entry(parent_id)
                .or_default()
                .insert(name_bytes.into(), id);
            state.progress.files = state.progress.files.saturating_add(1);
        }
    }

    fn ensure_parent_path(&mut self, tree: &mut Tree, parent_path: &str) -> Option<NodeId> {
        if parent_path.is_empty() {
            return Some(self.root_id);
        }
        if self.last_parent_path == parent_path {
            return Some(self.last_parent_id);
        }
        let mut parent = self.root_id;
        for component in parent_path.split('/') {
            if component.is_empty() {
                continue;
            }
            let comp_bytes = component.as_bytes();
            if let Some(id) = self
                .entries
                .get(&parent)
                .and_then(|children| children.get(comp_bytes))
                .copied()
            {
                if tree.nodes.get(id as usize).map(|node| node.kind) != Some(EntryKind::Directory) {
                    return None;
                }
                parent = id;
                continue;
            }
            let id = tree.insert_entry(
                parent,
                NewEntry {
                    name: comp_bytes.to_vec(),
                    kind: EntryKind::Directory,
                    flags: 0,
                    size: 0,
                    allocated: 0,
                    mtime: 0,
                },
            )?;
            self.entries
                .entry(parent)
                .or_default()
                .insert(comp_bytes.into(), id);
            parent = id;
        }
        self.last_parent_path.clear();
        self.last_parent_path.push_str(parent_path);
        self.last_parent_id = parent;
        Some(parent)
    }

    fn is_excluded(&self, relative: &str) -> bool {
        if self.excluded_dirs.iter().any(|prefix| {
            relative.starts_with(prefix.as_str())
                || (relative.len() + 1 == prefix.len()
                    && prefix.as_bytes()[relative.len()] == b'/'
                    && prefix.starts_with(relative))
        }) {
            return true;
        }
        if self.globs.is_empty() {
            return false;
        }
        let full = self.full_display(relative);
        self.globs.is_match(&full) || self.globs.is_match(relative)
    }

    fn full_display(&self, relative: &str) -> String {
        if self.display.ends_with(':') {
            format!("{}{}", self.display, relative)
        } else {
            format!("{}/{}", self.display.trim_end_matches('/'), relative)
        }
    }
}

fn normalize(path: &str) -> Option<String> {
    let normalized = path.replace('\\', "/");
    let mut parts = Vec::new();
    for part in normalized.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return None;
        }
        parts.push(part);
    }
    Some(parts.join("/"))
}

fn has_hidden_component(path: &str) -> bool {
    path.split('/')
        .any(|part| part.starts_with('.') && part != "." && part != "..")
}

fn redact(line: &str) -> String {
    let lower = line.to_lowercase();
    if ["token", "pass", "secret", "private", "key_file"]
        .iter()
        .any(|needle| lower.contains(needle))
    {
        "[redacted]".to_owned()
    } else {
        line.trim().to_owned()
    }
}

fn stderr_tail(lines: &Arc<Mutex<VecDeque<String>>>) -> String {
    let Ok(slot) = lines.lock() else {
        return "no error output".to_owned();
    };
    let text = slot
        .iter()
        .rev()
        .take(2)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join(" ");
    if text.is_empty() {
        "no error output".to_owned()
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::scan::run_scan;
    use crate::scan::{ScanOptions, prepare_remote_scan};
    use crate::source::{CloudTarget, RemoteSpec, ScanOrigin};

    fn prepared(remote: &str, path: &str) -> PreparedScan {
        let origin = ScanOrigin::Cloud {
            remote: remote.into(),
            path: path.into(),
            provider: Some("drive".into()),
        };
        prepare_remote_scan(
            origin,
            RemoteSpec::Cloud(CloudTarget::new(remote, path, Some("drive".into()))),
            ScanOptions::default(),
        )
        .unwrap()
    }

    #[test]
    fn normalizes_paths_and_rejects_parent_components() {
        assert_eq!(normalize("/a//b/").as_deref(), Some("a/b"));
        assert_eq!(normalize("a/../b"), None);
    }

    #[cfg(unix)]
    #[test]
    fn streams_a_fake_rclone_listing_into_the_tree() {
        use std::os::unix::fs::PermissionsExt;
        use std::sync::Mutex;
        static ENV_LOCK: Mutex<()> = Mutex::new(());
        struct EnvGuard;
        impl Drop for EnvGuard {
            fn drop(&mut self) {
                unsafe { std::env::remove_var("DUSTBUNNY_RCLONE") };
            }
        }
        let _lock = ENV_LOCK.lock().unwrap();
        let dir = std::env::temp_dir().join(format!(
            "dustbunny-fake-rclone-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let binary = dir.join("rclone");
        std::fs::write(
            &binary,
            "#!/bin/sh\nprintf '[\\n{\"Path\":\"docs/a.txt\",\"Size\":12,\"ModTime\":\"2024-01-02T03:04:05Z\",\"IsDir\":false}\\n,\\n{\"Path\":\"docs\",\"Size\":0,\"IsDir\":true}\\n,\\n{\"Path\":\"empty\",\"Size\":0,\"IsDir\":true}\\n]\\n'\n",
        )
        .unwrap();
        let mut permissions = std::fs::metadata(&binary).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&binary, permissions).unwrap();
        unsafe { std::env::set_var("DUSTBUNNY_RCLONE", &binary) };
        let _guard = EnvGuard;
        let prepared = prepared("gdrive", "Media");
        let outcome = run_scan(&prepared, |_| {}).unwrap();
        assert_eq!(outcome.status, crate::scan::ScanStatus::Complete);
        let tree = prepared.tree.read().unwrap();
        assert_eq!(tree.total_files, 1);
        assert_eq!(tree.total_logical, 12);
        assert_eq!(outcome.coverage.volumes.len(), 0);
        assert_eq!(outcome.coverage.volume_coverage, None);
        drop(tree);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn builder_handles_child_before_parent_and_empty_dirs() {
        let prepared = prepared("gdrive", "Media");
        let mut tree = prepared.tree.write().unwrap();
        let root = prepared.roots[0].node_id;
        let mut state = RemoteRun::new();
        let mut builder = Builder {
            root_id: root,
            display: "gdrive:Media".into(),
            include_hidden: true,
            globs: Arc::new(GlobSetBuilder::new().build().unwrap()),
            excluded_dirs: Vec::new(),
            entries: HashMap::new(),
            last_parent_path: String::new(),
            last_parent_id: root,
        };
        for item in [
            RcloneItem {
                path: "photos/2024/a.jpg".into(),
                size: 10,
                mod_time: String::new(),
                is_dir: false,
                is_bucket: false,
            },
            RcloneItem {
                path: "photos".into(),
                size: 0,
                mod_time: String::new(),
                is_dir: true,
                is_bucket: false,
            },
            RcloneItem {
                path: "empty".into(),
                size: 0,
                mod_time: String::new(),
                is_dir: true,
                is_bucket: false,
            },
        ] {
            builder.insert(&mut tree, item, &mut state);
        }
        assert_eq!(tree.total_files, 1);
        assert_eq!(tree.total_dirs, 4);
        assert_eq!(tree.total_logical, 10);
        assert_eq!(state.progress.files, 1);
        assert_eq!(tree.display_path(root), "gdrive:Media");
        let photos = tree.find_child(root, b"photos").unwrap();
        let year = tree.find_child(photos, b"2024").unwrap();
        assert!(tree.find_child(year, b"a.jpg").is_some());
    }
}
