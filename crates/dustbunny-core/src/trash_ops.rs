//! Inspect, browse, restore, and empty the OS Trash / Recycle Bin, including
//! per-volume external Trash folders (`.Trashes/<uid>` on macOS and
//! `.Trash-<uid>` on Linux).

use crate::error::{Error, Result};
use crate::now_rfc3339;
use crate::store::{decode_path, encode_path};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_TRASH_ENTRIES: usize = 500;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TrashInfo {
    pub supported: bool,
    pub items: u64,
    pub bytes: u64,
    pub restricted: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TrashEmptyResult {
    pub removed: u64,
    pub bytes: u64,
    pub finished_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TrashVolumeSummary {
    pub volume_id: String,
    pub volume_name: String,
    pub mount: String,
    pub trash_path: String,
    pub items: u64,
    pub bytes: u64,
    pub restricted: bool,
    pub is_external: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TrashEntry {
    pub name: String,
    pub path: String,
    pub path_b64: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_path: Option<String>,
    pub volume_mount: String,
    pub volume_name: String,
    pub is_dir: bool,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_at: Option<i64>,
    pub is_external: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TrashOverview {
    pub supported: bool,
    pub total_items: u64,
    pub total_bytes: u64,
    pub restricted: bool,
    pub volumes: Vec<TrashVolumeSummary>,
    pub entries: Vec<TrashEntry>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TrashRestoreResult {
    pub restored_path: String,
    pub bytes: u64,
}

#[derive(Clone, Debug)]
pub struct TrashLocation {
    pub volume_id: String,
    pub volume_name: String,
    pub mount: PathBuf,
    pub files_dir: PathBuf,
    pub info_dir: Option<PathBuf>,
    pub is_external: bool,
}

/// Measure the current user's OS Trash (including external volumes) without
/// modifying any files.
pub fn inspect_trash() -> TrashInfo {
    let overview = inspect_trash_overview();
    TrashInfo {
        supported: overview.supported,
        items: overview.total_items,
        bytes: overview.total_bytes,
        restricted: overview.restricted,
    }
}

/// List all Trash volumes (system + mounted external drives) and their items.
pub fn inspect_trash_overview() -> TrashOverview {
    #[cfg(target_os = "windows")]
    {
        inspect_windows_recycle_bin_overview()
    }
    #[cfg(not(target_os = "windows"))]
    {
        let locations = discover_trash_locations();
        inspect_trash_locations(&locations)
    }
}

pub fn inspect_trash_locations(locations: &[TrashLocation]) -> TrashOverview {
    let mut volumes = Vec::new();
    let mut entries = Vec::new();
    let mut total_items = 0u64;
    let mut total_bytes = 0u64;
    let mut any_restricted = false;

    for loc in locations {
        let (summary, mut vol_entries) = inspect_single_trash_location(loc);
        total_items = total_items.saturating_add(summary.items);
        total_bytes = total_bytes.saturating_add(summary.bytes);
        any_restricted |= summary.restricted;
        if !loc.is_external || summary.items > 0 || summary.restricted {
            volumes.push(summary);
        }
        entries.append(&mut vol_entries);
    }

    entries.sort_by(|left, right| {
        right
            .bytes
            .cmp(&left.bytes)
            .then_with(|| right.deleted_at.cmp(&left.deleted_at))
            .then_with(|| left.name.cmp(&right.name))
    });
    if entries.len() > MAX_TRASH_ENTRIES {
        entries.truncate(MAX_TRASH_ENTRIES);
    }

    TrashOverview {
        supported: true,
        total_items,
        total_bytes,
        restricted: any_restricted && total_items == 0,
        volumes,
        entries,
    }
}

fn inspect_single_trash_location(loc: &TrashLocation) -> (TrashVolumeSummary, Vec<TrashEntry>) {
    let mut summary = TrashVolumeSummary {
        volume_id: loc.volume_id.clone(),
        volume_name: loc.volume_name.clone(),
        mount: loc.mount.display().to_string(),
        trash_path: loc.files_dir.display().to_string(),
        items: 0,
        bytes: 0,
        restricted: false,
        is_external: loc.is_external,
    };
    let mut entries = Vec::new();

    let dir_entries = match std::fs::read_dir(&loc.files_dir) {
        Ok(rd) => rd,
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            summary.restricted = true;
            return (summary, entries);
        }
        Err(_) => return (summary, entries),
    };

    struct Found {
        name: String,
        path: PathBuf,
        is_dir: bool,
        bytes: u64,
        modified: Option<SystemTime>,
    }
    let mut found = Vec::new();
    for entry in dir_entries.flatten() {
        let name_os = entry.file_name();
        if name_os == ".DS_Store" {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        found.push(Found {
            name: name_os.to_string_lossy().into_owned(),
            path,
            is_dir: meta.is_dir(),
            bytes: if meta.is_dir() { 0 } else { entry_bytes(&meta) },
            modified: meta.modified().ok(),
        });
    }
    let dirs: Vec<(PathBuf, Option<SystemTime>)> = found
        .iter()
        .filter(|item| item.is_dir)
        .map(|item| (item.path.clone(), item.modified))
        .collect();
    let mut dir_sizes = measure_dirs(&loc.files_dir, &dirs).into_iter();

    for item in found {
        let bytes = if item.is_dir {
            dir_sizes.next().unwrap_or(0)
        } else {
            item.bytes
        };
        let mtime = item
            .modified
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64);
        let (original_path, info_deleted_at) = loc
            .info_dir
            .as_ref()
            .and_then(|info_dir| {
                let info_file = info_dir.join(format!("{}.trashinfo", item.name));
                parse_xdg_trashinfo(&info_file, &loc.mount)
            })
            .unwrap_or((None, None));

        summary.items = summary.items.saturating_add(1);
        summary.bytes = summary.bytes.saturating_add(bytes);
        entries.push(TrashEntry {
            name: item.name,
            path: item.path.display().to_string(),
            path_b64: encode_path(&item.path),
            original_path,
            volume_mount: loc.mount.display().to_string(),
            volume_name: loc.volume_name.clone(),
            is_dir: item.is_dir,
            bytes,
            deleted_at: info_deleted_at.or(mtime),
            is_external: loc.is_external,
        });
    }

    (summary, entries)
}

#[cfg(not(target_os = "windows"))]
pub fn discover_trash_locations() -> Vec<TrashLocation> {
    let mut locations = Vec::new();
    let uid = current_uid();

    #[cfg(target_os = "macos")]
    {
        if let Some(home) = crate::volumes::home_dir() {
            locations.push(TrashLocation {
                volume_id: "home-trash".to_owned(),
                volume_name: "Macintosh HD (User Trash)".to_owned(),
                mount: PathBuf::from("/"),
                files_dir: home.join(".Trash"),
                info_dir: None,
                is_external: false,
            });
        }
        for vol in crate::volumes::list_volumes() {
            if vol.read_only || vol.network || vol.mount == "/" {
                continue;
            }
            if vol.mount.starts_with("/System/") || vol.mount.starts_with("/private/") {
                continue;
            }
            let mount_path = PathBuf::from(&vol.mount);
            let trash_dir = mount_path.join(".Trashes").join(uid.to_string());
            if trash_dir.exists() {
                locations.push(TrashLocation {
                    volume_id: vol.id,
                    volume_name: vol.name,
                    mount: mount_path,
                    files_dir: trash_dir,
                    info_dir: None,
                    is_external: true,
                });
            }
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(root) = linux_trash_root() {
            locations.push(TrashLocation {
                volume_id: "xdg-trash".to_owned(),
                volume_name: "Home Trash".to_owned(),
                mount: crate::volumes::home_dir().unwrap_or_else(|| PathBuf::from("/")),
                files_dir: root.join("files"),
                info_dir: Some(root.join("info")),
                is_external: false,
            });
        }
        for vol in crate::volumes::list_volumes() {
            if vol.read_only || vol.network || vol.mount == "/" {
                continue;
            }
            let mount_path = PathBuf::from(&vol.mount);
            let trash_root = mount_path.join(format!(".Trash-{uid}"));
            let files_dir = trash_root.join("files");
            if files_dir.exists() {
                locations.push(TrashLocation {
                    volume_id: vol.id,
                    volume_name: vol.name,
                    mount: mount_path,
                    files_dir,
                    info_dir: Some(trash_root.join("info")),
                    is_external: true,
                });
            }
        }
    }

    locations
}

#[cfg(unix)]
fn current_uid() -> u32 {
    unsafe { libc::geteuid() }
}

/// Restore a single item from Trash back to its original path (when known) or
/// to a safe fallback destination (`destination_override` or `~/Desktop`).
pub fn restore_trash_entry(
    path_b64: &str,
    destination_override: Option<&Path>,
) -> Result<TrashRestoreResult> {
    let target = decode_path(path_b64)?;

    #[cfg(target_os = "windows")]
    {
        restore_windows_recycle_entry(&target, destination_override)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let locations = discover_trash_locations();
        restore_from_locations(&target, &locations, destination_override)
    }
}

pub fn restore_from_locations(
    target: &Path,
    locations: &[TrashLocation],
    destination_override: Option<&Path>,
) -> Result<TrashRestoreResult> {
    let loc = locations
        .iter()
        .find(|loc| target.parent() == Some(loc.files_dir.as_path()))
        .ok_or_else(|| {
            Error::safety(format!(
                "refusing to restore path outside known Trash folders: {}",
                target.display()
            ))
        })?;

    let meta = std::fs::symlink_metadata(target)?;
    let bytes = if meta.is_dir() {
        dir_bytes(target)
    } else {
        entry_bytes(&meta)
    };
    let name = target
        .file_name()
        .ok_or_else(|| Error::InvalidPath("trash item has no file name".to_owned()))?
        .to_string_lossy()
        .into_owned();

    let info_file = loc
        .info_dir
        .as_ref()
        .map(|dir| dir.join(format!("{name}.trashinfo")));
    let xdg_original = info_file
        .as_ref()
        .and_then(|info| parse_xdg_trashinfo(info, &loc.mount))
        .and_then(|(orig, _)| orig)
        .map(PathBuf::from);

    let desired_dest = if let Some(override_dir) = destination_override {
        if !override_dir.is_absolute() {
            return Err(Error::InvalidPath(
                "restore destination must be an absolute path".to_owned(),
            ));
        }
        override_dir.join(&name)
    } else if let Some(orig) = xdg_original {
        orig
    } else {
        let fallback_dir = if loc.is_external {
            loc.mount.join("Restored from Trash")
        } else {
            crate::volumes::home_dir()
                .map(|h| h.join("Desktop"))
                .filter(|d| d.is_dir())
                .or_else(crate::volumes::home_dir)
                .unwrap_or_else(|| loc.mount.clone())
        };
        fallback_dir.join(&name)
    };

    if let Some(parent) = desired_dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let final_dest = unique_restore_destination(&desired_dest);
    std::fs::rename(target, &final_dest)?;

    if let Some(info) = info_file {
        let _ = std::fs::remove_file(info);
    }

    Ok(TrashRestoreResult {
        restored_path: final_dest.display().to_string(),
        bytes,
    })
}

fn unique_restore_destination(desired: &Path) -> PathBuf {
    if !desired.exists() {
        return desired.to_path_buf();
    }
    let parent = desired.parent().unwrap_or_else(|| Path::new("/"));
    let stem = desired
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("restored");
    let ext = desired.extension().and_then(|e| e.to_str());
    for i in 1..=1000u32 {
        let candidate_name = match ext {
            Some(ext) => format!("{stem} (restored {i}).{ext}"),
            None => format!("{stem} (restored {i})"),
        };
        let candidate = parent.join(candidate_name);
        if !candidate.exists() {
            return candidate;
        }
    }
    parent.join(format!("{stem}-{}", uuid::Uuid::now_v7()))
}

/// Permanently delete chosen Trash entries. Each path must sit directly in a
/// known Trash folder; anything else is refused and reported, never removed.
pub fn delete_trash_entries(paths_b64: &[String]) -> crate::cleanup::CleanupResult {
    #[cfg(not(target_os = "windows"))]
    {
        delete_from_locations(paths_b64, &discover_trash_locations())
    }
    #[cfg(target_os = "windows")]
    {
        delete_from_locations(paths_b64, &[])
    }
}

#[cfg_attr(target_os = "windows", allow(unused_variables))]
pub fn delete_from_locations(
    paths_b64: &[String],
    locations: &[TrashLocation],
) -> crate::cleanup::CleanupResult {
    let mut result = crate::cleanup::CleanupResult {
        token: String::new(),
        removed: 0,
        failed: 0,
        bytes: 0,
        errors: Vec::new(),
        finished_at: now_rfc3339(),
    };
    for path_b64 in paths_b64 {
        let outcome = decode_path(path_b64).and_then(|target| {
            #[cfg(not(target_os = "windows"))]
            let companion = trashed_companion(&target, locations)?;
            #[cfg(target_os = "windows")]
            let companion = recycled_companion(&target)?;
            let bytes = delete_trashed(&target)?;
            if let Some(companion) = companion {
                let _ = std::fs::remove_file(companion);
            }
            Ok((target, bytes))
        });
        match outcome {
            Ok((_, bytes)) => {
                result.removed += 1;
                result.bytes = result.bytes.saturating_add(bytes);
            }
            Err(err) => {
                result.failed += 1;
                result.errors.push(crate::cleanup::CleanupFailure {
                    path: decode_path(path_b64)
                        .map(|path| path.display().to_string())
                        .unwrap_or_else(|_| path_b64.clone()),
                    message: err.to_string(),
                });
            }
        }
    }
    result.finished_at = now_rfc3339();
    result
}

fn delete_trashed(target: &Path) -> Result<u64> {
    let meta = std::fs::symlink_metadata(target)?;
    let bytes = if meta.is_dir() {
        dir_bytes(target)
    } else {
        entry_bytes(&meta)
    };
    crate::safe_remove::remove_tree(target, &mut || {})?;
    Ok(bytes)
}

/// The `.trashinfo` record that belongs to `target`, once `target` is known to
/// be a direct child of a Trash folder.
#[cfg(not(target_os = "windows"))]
fn trashed_companion(target: &Path, locations: &[TrashLocation]) -> Result<Option<PathBuf>> {
    let loc = locations
        .iter()
        .find(|loc| target.parent() == Some(loc.files_dir.as_path()))
        .ok_or_else(|| {
            Error::safety(format!(
                "refusing to delete path outside known Trash folders: {}",
                target.display()
            ))
        })?;
    let name = target
        .file_name()
        .ok_or_else(|| Error::InvalidPath("trash item has no file name".to_owned()))?;
    Ok(loc.info_dir.as_ref().map(|dir| {
        let mut info = name.to_os_string();
        info.push(".trashinfo");
        dir.join(info)
    }))
}

/// The `$I` record that belongs to a `$R` item in a `$Recycle.Bin\<SID>`
/// folder; any other path is refused.
#[cfg(target_os = "windows")]
fn recycled_companion(target: &Path) -> Result<Option<PathBuf>> {
    let refuse = || {
        Error::safety(format!(
            "refusing to delete path outside the Recycle Bin: {}",
            target.display()
        ))
    };
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(refuse)?;
    let in_bin = target
        .parent()
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("$Recycle.Bin"));
    let suffix = name
        .strip_prefix("$R")
        .or_else(|| name.strip_prefix("$r"))
        .filter(|_| in_bin)
        .ok_or_else(refuse)?;
    Ok(target.parent().map(|dir| dir.join(format!("$I{suffix}"))))
}

/// Permanently empty the OS Trash after explicit user confirmation.
pub fn empty_trash() -> Result<TrashEmptyResult> {
    empty_trash_volume(None)
}

/// Permanently empty either all Trash or a specific external volume's Trash.
pub fn empty_trash_volume(volume_mount: Option<&str>) -> Result<TrashEmptyResult> {
    if let Some(mount) = volume_mount {
        #[cfg(not(target_os = "windows"))]
        {
            let locations = discover_trash_locations();
            let loc = locations
                .into_iter()
                .find(|l| l.mount == Path::new(mount))
                .ok_or_else(|| {
                    Error::NotFound(format!("no Trash folder found for volume {mount}"))
                })?;
            let (summary, _) = inspect_single_trash_location(&loc);
            empty_dir_contents(&loc.files_dir)?;
            if let Some(info_dir) = &loc.info_dir {
                empty_dir_contents(info_dir)?;
            }
            return Ok(TrashEmptyResult {
                removed: summary.items,
                bytes: summary.bytes,
                finished_at: now_rfc3339(),
            });
        }
        #[cfg(target_os = "windows")]
        {
            let _ = mount;
        }
    }

    let before = inspect_trash();
    #[cfg(target_os = "macos")]
    {
        let output = crate::process::command("osascript")
            .arg("-e")
            .arg("tell application \"Finder\" to empty trash")
            .output()
            .map_err(|err| Error::internal(format!("cannot empty Trash: {err}")))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(Error::internal(if stderr.is_empty() {
                "Finder refused to empty Trash".to_owned()
            } else {
                format!("cannot empty Trash: {stderr}")
            }));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for loc in discover_trash_locations() {
            empty_dir_contents(&loc.files_dir)?;
            if let Some(info_dir) = &loc.info_dir {
                empty_dir_contents(info_dir)?;
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        let output = crate::process::command("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Clear-RecycleBin -Force -ErrorAction Stop",
            ])
            .output()
            .map_err(|err| Error::internal(format!("cannot empty Recycle Bin: {err}")))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(Error::internal(format!(
                "cannot empty Recycle Bin: {stderr}"
            )));
        }
    }

    Ok(TrashEmptyResult {
        removed: before.items,
        bytes: before.bytes,
        finished_at: now_rfc3339(),
    })
}

pub fn parse_xdg_trashinfo(
    path: &Path,
    volume_mount: &Path,
) -> Option<(Option<String>, Option<i64>)> {
    let content = std::fs::read_to_string(path).ok()?;
    let mut orig_path: Option<String> = None;
    let mut deleted_at: Option<i64> = None;
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(raw) = trimmed.strip_prefix("Path=") {
            let decoded = percent_decode(raw);
            let candidate: PathBuf = Path::new(&decoded).components().collect();
            let escapes = candidate
                .components()
                .any(|component| component == Component::ParentDir);
            if !escapes {
                let resolved = if candidate.is_absolute() {
                    candidate
                } else {
                    volume_mount.join(candidate)
                };
                if resolved.starts_with(volume_mount) {
                    orig_path = Some(resolved.display().to_string());
                }
            }
        } else if let Some(raw) = trimmed.strip_prefix("DeletionDate=") {
            let rfc = if raw.ends_with('Z') {
                raw.to_owned()
            } else {
                format!("{raw}Z")
            };
            if let Ok(dt) =
                time::OffsetDateTime::parse(&rfc, &time::format_description::well_known::Rfc3339)
            {
                deleted_at = Some(dt.unix_timestamp());
            }
        }
    }
    Some((orig_path, deleted_at))
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(byte) = u8::from_str_radix(hex_str, 16)
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn inspect_trash_dir(root: &Path) -> TrashInfo {
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return TrashInfo {
                supported: true,
                items: 0,
                bytes: 0,
                restricted: false,
            };
        }
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            return TrashInfo {
                supported: true,
                items: 0,
                bytes: 0,
                restricted: true,
            };
        }
        Err(_) => {
            return TrashInfo {
                supported: true,
                items: 0,
                bytes: 0,
                restricted: false,
            };
        }
    };

    let mut items = 0u64;
    let mut bytes = 0u64;
    let mut stack: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name == ".DS_Store" {
            continue;
        }
        items = items.saturating_add(1);
        let path = entry.path();
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() => stack.push(path),
            Ok(meta) => bytes = bytes.saturating_add(entry_bytes(&meta)),
            Err(_) => {}
        }
    }

    while let Some(dir) = stack.pop() {
        let Ok(children) = std::fs::read_dir(&dir) else {
            continue;
        };
        for child in children.flatten() {
            let path = child.path();
            match std::fs::symlink_metadata(&path) {
                Ok(meta) if meta.is_dir() => stack.push(path),
                Ok(meta) => bytes = bytes.saturating_add(entry_bytes(&meta)),
                Err(_) => {}
            }
        }
    }

    TrashInfo {
        supported: true,
        items,
        bytes,
        restricted: false,
    }
}

type SizeCache = HashMap<PathBuf, (SystemTime, u64)>;

/// Sizes of Trash folders already measured, keyed by the folder and its
/// modification time. Items rarely change once trashed, so a second visit
/// measures only what is new.
static DIR_SIZE_CACHE: Mutex<Option<SizeCache>> = Mutex::new(None);

/// Size every folder in `dirs`, in order: cached sizes first, the rest
/// measured concurrently. Cache entries under `files_dir` that are no longer
/// in `dirs` are dropped.
fn measure_dirs(files_dir: &Path, dirs: &[(PathBuf, Option<SystemTime>)]) -> Vec<u64> {
    let mut sizes = vec![0u64; dirs.len()];
    let mut pending = Vec::new();
    {
        let mut guard = DIR_SIZE_CACHE.lock().unwrap_or_else(|err| err.into_inner());
        let cache = guard.get_or_insert_with(HashMap::new);
        let current: HashSet<&Path> = dirs.iter().map(|(path, _)| path.as_path()).collect();
        cache.retain(|path, _| !path.starts_with(files_dir) || current.contains(path.as_path()));
        for (index, (path, modified)) in dirs.iter().enumerate() {
            match (cache.get(path), modified) {
                (Some((cached_at, bytes)), Some(modified)) if cached_at == modified => {
                    sizes[index] = *bytes;
                }
                _ => pending.push(index),
            }
        }
    }
    if pending.is_empty() {
        return sizes;
    }
    let workers = std::thread::available_parallelism()
        .map_or(4, |count| count.get())
        .clamp(1, 8)
        .min(pending.len());
    let next = AtomicUsize::new(0);
    let measured: Vec<(usize, u64)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut local = Vec::new();
                    while let Some(&index) = pending.get(next.fetch_add(1, Ordering::Relaxed)) {
                        local.push((index, dir_bytes(&dirs[index].0)));
                    }
                    local
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| handle.join().unwrap_or_default())
            .collect()
    });
    let mut guard = DIR_SIZE_CACHE.lock().unwrap_or_else(|err| err.into_inner());
    let cache = guard.get_or_insert_with(HashMap::new);
    for (index, bytes) in measured {
        sizes[index] = bytes;
        if let Some(modified) = dirs[index].1 {
            cache.insert(dirs[index].0.clone(), (modified, bytes));
        }
    }
    sizes
}

fn dir_bytes(root: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(children) = std::fs::read_dir(&dir) else {
            continue;
        };
        for child in children.flatten() {
            let path = child.path();
            match std::fs::symlink_metadata(&path) {
                Ok(meta) if meta.is_dir() => stack.push(path),
                Ok(meta) => total = total.saturating_add(entry_bytes(&meta)),
                Err(_) => {}
            }
        }
    }
    total
}

fn entry_bytes(meta: &std::fs::Metadata) -> u64 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let allocated = meta.blocks().saturating_mul(512);
        if allocated > 0 { allocated } else { meta.len() }
    }
    #[cfg(not(unix))]
    {
        meta.len()
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn linux_trash_root() -> Option<PathBuf> {
    let home = crate::volumes::home_dir()?;
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".local").join("share"));
    Some(data.join("Trash"))
}

#[cfg(not(target_os = "windows"))]
fn empty_dir_contents(dir: &Path) -> Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(Error::Io(err)),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_name() == ".DS_Store" {
            continue;
        }
        let meta = std::fs::symlink_metadata(&path)?;
        if meta.is_dir() {
            std::fs::remove_dir_all(&path)?;
        } else {
            std::fs::remove_file(&path)?;
        }
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn inspect_windows_recycle_bin_overview() -> TrashOverview {
    let script = r#"
$s = New-Object -ComObject Shell.Application
$b = $s.NameSpace(0xa)
$items = @($b.Items())
$out = @()
foreach ($it in $items) {
  $origDir = $b.GetDetailsOf($it, 1)
  $origPath = if ($origDir) { Join-Path $origDir $it.Name } else { $null }
  $out += [PSCustomObject]@{
    name = $it.Name
    path = $it.Path
    original_path = $origPath
    is_dir = [bool]$it.IsFolder
    bytes = [int64]$it.Size
  }
}
$out | ConvertTo-Json -Compress -Depth 3
"#;
    let Ok(output) = crate::process::command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
    else {
        return TrashOverview {
            supported: true,
            ..Default::default()
        };
    };
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let parsed: Vec<serde_json::Value> = if text.starts_with('[') {
        serde_json::from_str(&text).unwrap_or_default()
    } else if text.starts_with('{') {
        serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .into_iter()
            .collect()
    } else {
        Vec::new()
    };

    let mut entries = Vec::new();
    let mut total_bytes = 0u64;
    for row in parsed {
        let name = row
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_owned();
        let path = row
            .get("path")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_owned();
        if path.is_empty() {
            continue;
        }
        let bytes = row.get("bytes").and_then(|v| v.as_u64()).unwrap_or(0);
        total_bytes = total_bytes.saturating_add(bytes);
        entries.push(TrashEntry {
            name,
            path_b64: encode_path(Path::new(&path)),
            path,
            original_path: row
                .get("original_path")
                .and_then(|v| v.as_str())
                .map(str::to_owned),
            volume_mount: "C:\\".to_owned(),
            volume_name: "Recycle Bin".to_owned(),
            is_dir: row.get("is_dir").and_then(|v| v.as_bool()).unwrap_or(false),
            bytes,
            deleted_at: None,
            is_external: false,
        });
    }
    let total_items = entries.len() as u64;
    let volumes = vec![TrashVolumeSummary {
        volume_id: "recycle-bin".to_owned(),
        volume_name: "Recycle Bin".to_owned(),
        mount: "C:\\".to_owned(),
        trash_path: "$Recycle.Bin".to_owned(),
        items: total_items,
        bytes: total_bytes,
        restricted: false,
        is_external: false,
    }];
    TrashOverview {
        supported: true,
        total_items,
        total_bytes,
        restricted: false,
        volumes,
        entries,
    }
}

#[cfg(target_os = "windows")]
fn restore_windows_recycle_entry(
    target: &Path,
    destination_override: Option<&Path>,
) -> Result<TrashRestoreResult> {
    let target_str = target.display().to_string();
    let meta = std::fs::metadata(target)?;
    let bytes = meta.len();
    if let Some(dest_dir) = destination_override {
        std::fs::create_dir_all(dest_dir)?;
        let name = target
            .file_name()
            .ok_or_else(|| Error::InvalidPath("invalid recycle bin target".to_owned()))?;
        let dest = unique_restore_destination(&dest_dir.join(name));
        std::fs::rename(target, &dest)?;
        return Ok(TrashRestoreResult {
            restored_path: dest.display().to_string(),
            bytes,
        });
    }
    let escaped = target_str.replace('\'', "''");
    let script = format!(
        "$s = New-Object -ComObject Shell.Application; $b = $s.NameSpace(0xa); $it = @($b.Items()) | Where-Object {{ $_.Path -eq '{escaped}' }} | Select-Object -First 1; if (-not $it) {{ exit 2 }}; $it.InvokeVerb('undelete')"
    );
    let output = crate::process::command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .map_err(|err| Error::internal(format!("cannot restore Recycle Bin item: {err}")))?;
    if !output.status.success() {
        return Err(Error::internal(
            "Recycle Bin refused to restore the item".to_owned(),
        ));
    }
    Ok(TrashRestoreResult {
        restored_path: target_str,
        bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_os = "windows"))]
    fn temp_trash(label: &str) -> (PathBuf, TrashLocation) {
        let root =
            std::env::temp_dir().join(format!("dustbunny-trash-{label}-{}", uuid::Uuid::now_v7()));
        let files = root.join("files");
        let info = root.join("info");
        std::fs::create_dir_all(&files).unwrap();
        std::fs::create_dir_all(&info).unwrap();
        let root = crate::paths::strip_verbatim(&std::fs::canonicalize(&root).unwrap());
        let location = TrashLocation {
            volume_id: "test".to_owned(),
            volume_name: "Test".to_owned(),
            mount: root.clone(),
            files_dir: root.join("files"),
            info_dir: Some(root.join("info")),
            is_external: false,
        };
        (root, location)
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn deleting_chosen_entries_removes_them_and_their_records_only() {
        let (root, location) = temp_trash("delete");
        let files = &location.files_dir;
        std::fs::create_dir_all(files.join("project/src")).unwrap();
        std::fs::write(files.join("project/src/main.rs"), vec![1u8; 4096]).unwrap();
        std::fs::write(files.join("keep.txt"), b"keep").unwrap();
        let info = location.info_dir.clone().unwrap();
        std::fs::write(info.join("project.trashinfo"), b"[Trash Info]").unwrap();
        std::fs::write(info.join("keep.txt.trashinfo"), b"[Trash Info]").unwrap();
        let outside = root.join("outside.txt");
        std::fs::write(&outside, b"outside").unwrap();

        let result = delete_from_locations(
            &[
                encode_path(&files.join("project")),
                encode_path(&outside),
                encode_path(&files.join("project/src")),
            ],
            std::slice::from_ref(&location),
        );

        assert_eq!(
            (result.removed, result.failed),
            (1, 2),
            "{:?}",
            result.errors
        );
        assert!(result.bytes >= 4096);
        assert!(!files.join("project").exists());
        assert!(!info.join("project.trashinfo").exists());
        assert!(files.join("keep.txt").is_file());
        assert!(info.join("keep.txt.trashinfo").is_file());
        assert!(outside.is_file());
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn overview_sizes_each_trashed_folder_and_reuses_the_measurement() {
        let (root, location) = temp_trash("sizes");
        for (index, kib) in [4usize, 64, 16, 128, 8, 32].iter().enumerate() {
            let dir = location.files_dir.join(format!("dir{index}"));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("data.bin"), vec![7u8; kib * 1024]).unwrap();
        }

        let first = inspect_trash_locations(std::slice::from_ref(&location));
        let second = inspect_trash_locations(std::slice::from_ref(&location));

        let sizes = |overview: &TrashOverview| {
            let mut sizes: Vec<(String, u64)> = overview
                .entries
                .iter()
                .map(|entry| (entry.name.clone(), entry.bytes))
                .collect();
            sizes.sort();
            sizes
        };
        for (name, bytes) in sizes(&first) {
            let index: usize = name.trim_start_matches("dir").parse().unwrap();
            let kib = [4u64, 64, 16, 128, 8, 32][index];
            assert!(bytes >= kib * 1024, "{name} measured {bytes}");
            assert!(bytes < kib * 1024 + 64 * 1024, "{name} measured {bytes}");
        }
        assert_eq!(sizes(&first), sizes(&second));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn inspect_trash_dir_counts_top_level_items_and_nested_bytes() {
        let dir =
            std::env::temp_dir().join(format!("dustbunny-trash-test-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(dir.join("folder")).unwrap();
        std::fs::write(dir.join("one.bin"), vec![1u8; 4096]).unwrap();
        std::fs::write(dir.join("folder/two.bin"), vec![2u8; 8192]).unwrap();
        std::fs::write(dir.join(".DS_Store"), b"skip").unwrap();

        let info = inspect_trash_dir(&dir);
        assert!(info.supported);
        assert!(!info.restricted);
        assert_eq!(info.items, 2);
        assert!(info.bytes >= 4096 + 8192);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn inspect_missing_trash_dir_is_empty_and_not_restricted() {
        let dir =
            std::env::temp_dir().join(format!("dustbunny-trash-missing-{}", uuid::Uuid::now_v7()));
        let info = inspect_trash_dir(&dir);
        assert!(info.supported);
        assert!(!info.restricted);
        assert_eq!(info.items, 0);
        assert_eq!(info.bytes, 0);
    }

    #[test]
    fn inspects_external_volume_trash_and_restores_via_trashinfo() {
        let root =
            std::env::temp_dir().join(format!("dustbunny-ext-trash-{}", uuid::Uuid::now_v7()));
        let ext_mount = root.join("ExtDrive");
        let files_dir = ext_mount.join(".Trash-501/files");
        let info_dir = ext_mount.join(".Trash-501/info");
        let orig_dir = ext_mount.join("Documents");
        std::fs::create_dir_all(&files_dir).unwrap();
        std::fs::create_dir_all(&info_dir).unwrap();
        std::fs::create_dir_all(&orig_dir).unwrap();

        let trashed = files_dir.join("budget 2026.csv");
        std::fs::write(&trashed, b"a,b,c\n1,2,3\n").unwrap();
        std::fs::write(
            info_dir.join("budget 2026.csv.trashinfo"),
            "[Trash Info]\nPath=Documents/budget%202026.csv\nDeletionDate=2026-06-15T10:30:00\n",
        )
        .unwrap();

        let loc = TrashLocation {
            volume_id: "ext-1".to_owned(),
            volume_name: "External SSD".to_owned(),
            mount: ext_mount.clone(),
            files_dir: files_dir.clone(),
            info_dir: Some(info_dir.clone()),
            is_external: true,
        };

        let overview = inspect_trash_locations(std::slice::from_ref(&loc));
        assert_eq!(overview.total_items, 1);
        assert_eq!(overview.volumes.len(), 1);
        assert!(overview.volumes[0].is_external);
        assert_eq!(overview.entries.len(), 1);
        assert_eq!(
            overview.entries[0].original_path.as_deref(),
            Some(orig_dir.join("budget 2026.csv").to_string_lossy().as_ref())
        );

        let restored = restore_from_locations(&trashed, std::slice::from_ref(&loc), None).unwrap();
        let expected_dest = orig_dir.join("budget 2026.csv");
        assert_eq!(PathBuf::from(&restored.restored_path), expected_dest);
        assert!(expected_dest.is_file());
        assert!(!trashed.exists());
        assert!(!info_dir.join("budget 2026.csv.trashinfo").exists());

        // Reject restoring a file outside any known Trash directory.
        assert!(restore_from_locations(&expected_dest, &[loc], None).is_err());

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn trashinfo_paths_must_stay_inside_their_volume() {
        let root =
            std::env::temp_dir().join(format!("dustbunny-trashinfo-{}", uuid::Uuid::now_v7()));
        let volume = root.join("ExtDrive");
        std::fs::create_dir_all(volume.join("Documents")).unwrap();
        let info = root.join("item.trashinfo");
        let inside = volume.join("Documents").join("a.txt");
        let inside_text = inside.to_string_lossy().into_owned();
        let parse = |body: &str| {
            std::fs::write(&info, body).unwrap();
            parse_xdg_trashinfo(&info, &volume).and_then(|(orig, _)| orig)
        };

        assert_eq!(
            parse("[Trash Info]\nPath=../../etc/passwd\n").as_deref(),
            None,
            "a parent component must not leave the volume"
        );
        assert_eq!(
            parse("[Trash Info]\nPath=%2E%2E/%2E%2E/etc/passwd\n").as_deref(),
            None,
            "percent-encoded parent components count too"
        );
        assert_eq!(
            parse("[Trash Info]\nPath=/etc/passwd\n").as_deref(),
            None,
            "an absolute path outside the volume is rejected"
        );
        assert_eq!(
            parse("[Trash Info]\nPath=Documents/a.txt\n").as_deref(),
            Some(inside_text.as_str())
        );
        assert_eq!(
            parse(&format!("[Trash Info]\nPath={inside_text}\n")).as_deref(),
            Some(inside_text.as_str())
        );

        let _ = std::fs::remove_dir_all(root);
    }
}
