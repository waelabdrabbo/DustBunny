//! Non-destructive space reclamation: verified offload/move, `.zip` and
//! `.tar.zst` archive creation, and OS-native local cloud-copy eviction.

use crate::cleanup::{
    CleanupCategory, CleanupItem, CleanupPlan, CleanupPlanItem, CleanupResult, CleanupValidator,
    SafetyLevel, trash_paths,
};
use crate::cleanup_env::KnownDirs;
use crate::filetypes::classify as classify_file_type;
use crate::platform::{EntryKind, FLAG_PLACEHOLDER};
use crate::store::encode_path;
use crate::tree::Tree;
use crate::volumes::{containing_volume, list_volumes};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const COPY_BUF_SIZE: usize = 256 * 1024;
const MAX_CLOUD_ITEMS: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveFormat {
    Zip,
    TarZst,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReclaimProgress {
    pub op_id: String,
    pub kind: String,
    pub current_path: String,
    pub files_done: u64,
    pub files_total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub finished: bool,
    pub canceled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReclaimResult {
    pub op_id: String,
    pub bytes_reclaimed: u64,
    pub destination_path: Option<String>,
    pub trashed_originals: bool,
    pub warnings: Vec<String>,
}

struct TreeInventory {
    files: u64,
    bytes: u64,
    special: Vec<PathBuf>,
}

fn inventory_sources(sources: &[PathBuf]) -> Result<TreeInventory> {
    let mut files = 0u64;
    let mut bytes = 0u64;
    let mut special = Vec::new();
    let mut stack: Vec<PathBuf> = sources.to_vec();
    while let Some(path) = stack.pop() {
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            files += 1;
            continue;
        }
        if meta.is_dir() {
            for entry in fs::read_dir(&path)? {
                let entry = entry?;
                stack.push(entry.path());
            }
        } else if meta.is_file() {
            files += 1;
            bytes = bytes.saturating_add(meta.len());
        } else {
            special.push(path);
        }
    }
    Ok(TreeInventory {
        files,
        bytes,
        special,
    })
}

fn is_same_or_descendant(candidate: &Path, ancestor: &Path) -> bool {
    let cand = fs::canonicalize(candidate).unwrap_or_else(|_| candidate.to_path_buf());
    let anc = fs::canonicalize(ancestor).unwrap_or_else(|_| ancestor.to_path_buf());
    cand == anc || cand.starts_with(&anc)
}

fn unique_dest_path(dest_dir: &Path, name: &std::ffi::OsStr) -> PathBuf {
    let direct = dest_dir.join(name);
    if !direct.exists() {
        return direct;
    }
    let stem = Path::new(name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("item");
    let ext = Path::new(name).extension().and_then(|e| e.to_str());
    for n in 2..=9999 {
        let candidate_name = match ext {
            Some(ext) if !ext.is_empty() => format!("{stem}-{n}.{ext}"),
            _ => format!("{stem}-{n}"),
        };
        let candidate = dest_dir.join(candidate_name);
        if !candidate.exists() {
            return candidate;
        }
    }
    dest_dir.join(format!("{stem}-{}", uuid::Uuid::now_v7()))
}

fn copy_file_with_crc(
    src: &Path,
    dst: &Path,
    cancel: &AtomicBool,
    on_chunk: &mut dyn FnMut(u64),
) -> Result<(u64, u32)> {
    let mut reader = File::open(src)?;
    let mut writer = File::create(dst)?;
    let mut hasher = crc32fast::Hasher::new();
    let mut buf = vec![0u8; COPY_BUF_SIZE];
    let mut copied = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Canceled);
        }
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
        hasher.update(&buf[..n]);
        copied = copied.saturating_add(n as u64);
        on_chunk(n as u64);
    }
    flush_to_device(&writer)?;
    if let Ok(meta) = fs::metadata(src) {
        let _ = fs::set_permissions(dst, meta.permissions());
    }
    Ok((copied, hasher.finalize()))
}

/// Hand a copied file to the device. On macOS this is plain `fsync`, which does
/// not wait for the drive's cache; [`durable_barrier`] once per source then
/// makes the whole copy durable before anything renames it into place or
/// trashes the original.
fn flush_to_device(file: &File) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        // SAFETY: the descriptor belongs to `file`, which outlives the call.
        if unsafe { libc::fsync(file.as_raw_fd()) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        file.sync_all()
    }
}

/// Flush the drive cache behind `path` (`F_FULLFSYNC` on macOS), covering every
/// file written to that device before it. A filesystem that cannot do this has
/// already been given each file through [`flush_to_device`].
fn durable_barrier(path: &Path) {
    if let Ok(file) = File::open(path) {
        let _ = file.sync_all();
    }
}

/// Progress events at most this often while bytes stream; the first, the last
/// of each file set, and every finished or canceled report always go out.
const PROGRESS_INTERVAL: std::time::Duration = std::time::Duration::from_millis(100);

fn throttled(mut inner: impl FnMut(ReclaimProgress)) -> impl FnMut(ReclaimProgress) {
    let mut last: Option<std::time::Instant> = None;
    move |progress: ReclaimProgress| {
        let due = progress.finished
            || progress.canceled
            || progress.files_done == progress.files_total
            || last.is_none_or(|at| at.elapsed() >= PROGRESS_INTERVAL);
        if due {
            last = Some(std::time::Instant::now());
            inner(progress);
        }
    }
}

fn hash_file_crc(path: &Path, cancel: &AtomicBool) -> Result<(u64, u32)> {
    let mut reader = File::open(path)?;
    let mut hasher = crc32fast::Hasher::new();
    let mut buf = vec![0u8; COPY_BUF_SIZE];
    let mut total = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Canceled);
        }
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total = total.saturating_add(n as u64);
    }
    Ok((total, hasher.finalize()))
}

fn copy_and_verify_tree(
    src: &Path,
    dst: &Path,
    cancel: &AtomicBool,
    files_done: &mut u64,
    bytes_done: &mut u64,
    emit: &mut dyn FnMut(&Path, u64, u64),
) -> Result<(u64, u64)> {
    if cancel.load(Ordering::Relaxed) {
        return Err(Error::Canceled);
    }
    let meta = fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() {
        let target = fs::read_link(src)?;
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&target, dst)?;
        }
        #[cfg(windows)]
        {
            if src.is_dir() {
                std::os::windows::fs::symlink_dir(&target, dst)?;
            } else {
                std::os::windows::fs::symlink_file(&target, dst)?;
            }
        }
        *files_done += 1;
        emit(src, *files_done, *bytes_done);
        return Ok((1, 0));
    }

    if meta.is_dir() {
        fs::create_dir_all(dst)?;
        let mut count = 0u64;
        let mut bytes = 0u64;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            let child_src = entry.path();
            let child_dst = dst.join(entry.file_name());
            let (c, b) =
                copy_and_verify_tree(&child_src, &child_dst, cancel, files_done, bytes_done, emit)?;
            count += c;
            bytes = bytes.saturating_add(b);
        }
        if let Ok(perms) = fs::metadata(src).map(|m| m.permissions()) {
            let _ = fs::set_permissions(dst, perms);
        }
        return Ok((count, bytes));
    }

    if !meta.is_file() {
        return Ok((0, 0));
    }
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    let (copied_bytes, src_crc) = copy_file_with_crc(src, dst, cancel, &mut |delta| {
        *bytes_done = bytes_done.saturating_add(delta);
        emit(src, *files_done, *bytes_done);
    })?;
    let (dst_bytes, dst_crc) = hash_file_crc(dst, cancel)?;
    if dst_bytes != copied_bytes || dst_crc != src_crc {
        return Err(Error::internal(format!(
            "Verification failed for {}: checksum mismatch after copy.",
            src.display()
        )));
    }
    *files_done += 1;
    emit(src, *files_done, *bytes_done);
    Ok((1, copied_bytes))
}

/// Safely offload files or folders to another directory or external volume.
/// Copies into a staging path, verifies file counts, byte totals, and CRC-32
/// checksums, renames into place, and only then moves originals to Trash when
/// requested. Cancellation cleans up staging copies and leaves sources intact.
#[allow(clippy::too_many_arguments)]
pub fn offload_paths(
    op_id: &str,
    sources: &[PathBuf],
    dest_dir: &Path,
    scan_roots: &[PathBuf],
    data_dir: &Path,
    user_protected: &[PathBuf],
    trash_source: bool,
    cancel: &AtomicBool,
    on_progress: impl FnMut(ReclaimProgress),
) -> Result<ReclaimResult> {
    let mut on_progress = throttled(on_progress);
    if sources.is_empty() {
        return Err(Error::internal("No source paths provided for offload."));
    }
    if !dest_dir.is_dir() {
        return Err(Error::internal(format!(
            "Destination folder does not exist: {}",
            dest_dir.display()
        )));
    }

    let validator = CleanupValidator::new(scan_roots, data_dir, user_protected);
    for src in sources {
        validator.validate(src)?;
        if is_same_or_descendant(dest_dir, src) {
            return Err(Error::safety(format!(
                "Cannot move {} into itself or one of its subfolders.",
                src.display()
            )));
        }
    }

    let inventory = inventory_sources(sources)?;
    let required_bytes = inventory.bytes.saturating_add(inventory.bytes / 20);
    let volumes = list_volumes();
    if let Some(dest_vol) = containing_volume(dest_dir, &volumes)
        && dest_vol.available_bytes < required_bytes
    {
        return Err(Error::safety(format!(
            "Destination volume does not have enough free space ({} available, {} needed with 5% headroom).",
            crate::format_bytes(dest_vol.available_bytes),
            crate::format_bytes(required_bytes)
        )));
    }

    let mut files_done = 0u64;
    let mut bytes_done = 0u64;
    let mut final_destinations = Vec::with_capacity(sources.len());
    let mut staged_paths: Vec<PathBuf> = Vec::new();
    let mut warnings = Vec::new();
    const SPECIAL_REPORTED: usize = 20;
    for path in inventory.special.iter().take(SPECIAL_REPORTED) {
        warnings.push(format!(
            "Left {} in place: only regular files are offloaded.",
            path.display()
        ));
    }
    if inventory.special.len() > SPECIAL_REPORTED {
        warnings.push(format!(
            "Left {} more special files in place.",
            inventory.special.len() - SPECIAL_REPORTED
        ));
    }

    for src in sources {
        let Some(name) = src.file_name() else {
            return Err(Error::safety("Source path has no file name."));
        };
        let stage_name = format!(".dustbunny-offload-{}-{}", op_id, name.to_string_lossy());
        let stage_path = dest_dir.join(stage_name);
        staged_paths.push(stage_path.clone());

        let mut emit = |path: &Path, fd: u64, bd: u64| {
            on_progress(ReclaimProgress {
                op_id: op_id.to_owned(),
                kind: "offload".to_owned(),
                current_path: path.display().to_string(),
                files_done: fd,
                files_total: inventory.files,
                bytes_done: bd,
                bytes_total: inventory.bytes,
                finished: false,
                canceled: false,
            });
        };

        let copy_res = copy_and_verify_tree(
            src,
            &stage_path,
            cancel,
            &mut files_done,
            &mut bytes_done,
            &mut emit,
        );
        if let Err(err) = copy_res {
            for staged in &staged_paths {
                let _ = remove_any(staged);
            }
            if matches!(err, Error::Canceled) {
                on_progress(ReclaimProgress {
                    op_id: op_id.to_owned(),
                    kind: "offload".to_owned(),
                    current_path: String::new(),
                    files_done,
                    files_total: inventory.files,
                    bytes_done,
                    bytes_total: inventory.bytes,
                    finished: true,
                    canceled: true,
                });
            }
            return Err(err);
        }

        durable_barrier(&stage_path);
        let final_path = unique_dest_path(dest_dir, name);
        fs::rename(&stage_path, &final_path)?;
        final_destinations.push(final_path);
    }

    let mut trashed_originals = false;
    if trash_source {
        let res = trash_reclaim_sources(sources);
        if res.failed == 0 && res.removed > 0 {
            trashed_originals = true;
        } else {
            for err in res.errors {
                warnings.push(format!(
                    "Copy succeeded, but moving {} to Trash failed: {}",
                    err.path, err.message
                ));
            }
        }
    }

    on_progress(ReclaimProgress {
        op_id: op_id.to_owned(),
        kind: "offload".to_owned(),
        current_path: String::new(),
        files_done: inventory.files,
        files_total: inventory.files,
        bytes_done: inventory.bytes,
        bytes_total: inventory.bytes,
        finished: true,
        canceled: false,
    });

    let destination_path = if final_destinations.len() == 1 {
        Some(final_destinations[0].display().to_string())
    } else {
        Some(dest_dir.display().to_string())
    };

    Ok(ReclaimResult {
        op_id: op_id.to_owned(),
        bytes_reclaimed: if trashed_originals {
            inventory.bytes
        } else {
            0
        },
        destination_path,
        trashed_originals,
        warnings,
    })
}

fn trash_reclaim_sources(sources: &[PathBuf]) -> CleanupResult {
    let items: Vec<CleanupPlanItem> = sources
        .iter()
        .map(|src| {
            let is_dir = fs::symlink_metadata(src)
                .map(|m| m.is_dir())
                .unwrap_or(false);
            CleanupPlanItem {
                node_id: 0,
                path: src.display().to_string(),
                path_b64: encode_path(src),
                resolved_b64: String::new(),
                category: CleanupCategory::Manual,
                safety: SafetyLevel::Review,
                allocated: 0,
                is_dir,
            }
        })
        .collect();
    let plan = CleanupPlan {
        token: uuid::Uuid::now_v7().to_string(),
        scan_id: String::new(),
        items,
        total_allocated: 0,
        warnings: Vec::new(),
        blocked: Vec::new(),
    };
    trash_paths(&plan)
}

fn remove_any(path: &Path) -> io::Result<()> {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return Ok(());
    };
    if meta.is_dir() && !meta.file_type().is_symlink() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

fn collect_archive_entries(
    base_name: &Path,
    src: &Path,
    out: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<()> {
    let meta = fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    if meta.is_dir() {
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            let child_src = entry.path();
            let child_rel = base_name.join(entry.file_name());
            collect_archive_entries(&child_rel, &child_src, out)?;
        }
    } else {
        out.push((base_name.to_path_buf(), src.to_path_buf()));
    }
    Ok(())
}

/// Pack selected files or folders into a verified `.zip` or `.tar.zst` archive
/// and optionally move originals to Trash after archive verification succeeds.
#[allow(clippy::too_many_arguments)]
pub fn archive_paths(
    op_id: &str,
    sources: &[PathBuf],
    dest_archive: &Path,
    format: ArchiveFormat,
    scan_roots: &[PathBuf],
    data_dir: &Path,
    user_protected: &[PathBuf],
    trash_source: bool,
    cancel: &AtomicBool,
    on_progress: impl FnMut(ReclaimProgress),
) -> Result<ReclaimResult> {
    let mut on_progress = throttled(on_progress);
    if sources.is_empty() {
        return Err(Error::internal("No source paths provided for archive."));
    }
    let validator = CleanupValidator::new(scan_roots, data_dir, user_protected);
    for src in sources {
        validator.validate(src)?;
        if let Some(parent) = dest_archive.parent()
            && is_same_or_descendant(parent, src)
        {
            return Err(Error::safety(format!(
                "Cannot write archive inside {}. Choose a parent or separate folder.",
                src.display()
            )));
        }
    }

    let mut entries = Vec::new();
    for src in sources {
        let Some(name) = src.file_name() else {
            return Err(Error::safety("Source path has no file name."));
        };
        collect_archive_entries(Path::new(name), src, &mut entries)?;
    }

    let files_total = entries.len() as u64;
    let bytes_total: u64 = entries
        .iter()
        .filter_map(|(_, path)| fs::metadata(path).ok().map(|m| m.len()))
        .sum();

    let Some(parent) = dest_archive.parent() else {
        return Err(Error::internal("Archive destination has no parent folder."));
    };
    fs::create_dir_all(parent)?;
    let temp_archive = parent.join(format!(".dustbunny-archive-{op_id}.tmp"));

    let write_res: Result<()> = match format {
        ArchiveFormat::TarZst => {
            let file = File::create(&temp_archive)?;
            let encoder = zstd::Encoder::new(file, 3)?;
            let mut tar = tar::Builder::new(encoder);
            let mut bytes_done = 0u64;
            for (index, (rel, src)) in entries.iter().enumerate() {
                let files_done = index as u64;
                if cancel.load(Ordering::Relaxed) {
                    return cleanup_cancelled_archive(
                        &temp_archive,
                        op_id,
                        files_done,
                        files_total,
                        bytes_done,
                        bytes_total,
                        &mut on_progress,
                    );
                }
                let size = fs::metadata(src).map(|m| m.len()).unwrap_or(0);
                tar.append_path_with_name(src, rel)?;
                bytes_done = bytes_done.saturating_add(size);
                on_progress(ReclaimProgress {
                    op_id: op_id.to_owned(),
                    kind: "archive".to_owned(),
                    current_path: src.display().to_string(),
                    files_done: files_done + 1,
                    files_total,
                    bytes_done,
                    bytes_total,
                    finished: false,
                    canceled: false,
                });
            }
            let encoder = tar.into_inner()?;
            let file = encoder.finish()?;
            file.sync_all()?;
            Ok(())
        }
        ArchiveFormat::Zip => {
            let file = File::create(&temp_archive)?;
            let mut zip_writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            let mut bytes_done = 0u64;
            let mut buf = vec![0u8; COPY_BUF_SIZE];
            for (index, (rel, src)) in entries.iter().enumerate() {
                let files_done = index as u64;
                if cancel.load(Ordering::Relaxed) {
                    return cleanup_cancelled_archive(
                        &temp_archive,
                        op_id,
                        files_done,
                        files_total,
                        bytes_done,
                        bytes_total,
                        &mut on_progress,
                    );
                }
                let name = rel.to_string_lossy().replace('\\', "/");
                zip_writer
                    .start_file(name, options)
                    .map_err(|err| Error::internal(format!("ZIP write error: {err}")))?;
                let mut reader = File::open(src)?;
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        return cleanup_cancelled_archive(
                            &temp_archive,
                            op_id,
                            files_done,
                            files_total,
                            bytes_done,
                            bytes_total,
                            &mut on_progress,
                        );
                    }
                    let n = reader.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    zip_writer.write_all(&buf[..n])?;
                    bytes_done = bytes_done.saturating_add(n as u64);
                }
                on_progress(ReclaimProgress {
                    op_id: op_id.to_owned(),
                    kind: "archive".to_owned(),
                    current_path: src.display().to_string(),
                    files_done: files_done + 1,
                    files_total,
                    bytes_done,
                    bytes_total,
                    finished: false,
                    canceled: false,
                });
            }
            let file = zip_writer
                .finish()
                .map_err(|err| Error::internal(format!("ZIP finish error: {err}")))?;
            file.sync_all()?;
            Ok(())
        }
    };

    if let Err(err) = write_res {
        let _ = fs::remove_file(&temp_archive);
        return Err(err);
    }

    if let Err(err) = verify_archive(&temp_archive, format, entries.len()) {
        let _ = fs::remove_file(&temp_archive);
        return Err(err);
    }

    fs::rename(&temp_archive, dest_archive)?;
    let archive_size = fs::metadata(dest_archive).map(|m| m.len()).unwrap_or(0);

    let mut warnings = Vec::new();
    let mut trashed_originals = false;
    if trash_source {
        let res = trash_reclaim_sources(sources);
        if res.failed == 0 && res.removed > 0 {
            trashed_originals = true;
        } else {
            for err in res.errors {
                warnings.push(format!(
                    "Archive verified, but moving {} to Trash failed: {}",
                    err.path, err.message
                ));
            }
        }
    }

    on_progress(ReclaimProgress {
        op_id: op_id.to_owned(),
        kind: "archive".to_owned(),
        current_path: String::new(),
        files_done: files_total,
        files_total,
        bytes_done: bytes_total,
        bytes_total,
        finished: true,
        canceled: false,
    });

    let bytes_reclaimed = if trashed_originals {
        bytes_total.saturating_sub(archive_size)
    } else {
        0
    };

    Ok(ReclaimResult {
        op_id: op_id.to_owned(),
        bytes_reclaimed,
        destination_path: Some(dest_archive.display().to_string()),
        trashed_originals,
        warnings,
    })
}

fn cleanup_cancelled_archive<T>(
    temp_archive: &Path,
    op_id: &str,
    files_done: u64,
    files_total: u64,
    bytes_done: u64,
    bytes_total: u64,
    on_progress: &mut dyn FnMut(ReclaimProgress),
) -> Result<T> {
    let _ = fs::remove_file(temp_archive);
    on_progress(ReclaimProgress {
        op_id: op_id.to_owned(),
        kind: "archive".to_owned(),
        current_path: String::new(),
        files_done,
        files_total,
        bytes_done,
        bytes_total,
        finished: true,
        canceled: true,
    });
    Err(Error::Canceled)
}

fn verify_archive(path: &Path, format: ArchiveFormat, expected_entries: usize) -> Result<()> {
    let actual = match format {
        ArchiveFormat::TarZst => {
            let file = File::open(path)?;
            let decoder = zstd::Decoder::new(file)?;
            let mut archive = tar::Archive::new(decoder);
            let mut count = 0usize;
            for entry in archive.entries()? {
                let _ = entry?;
                count += 1;
            }
            count
        }
        ArchiveFormat::Zip => {
            let file = File::open(path)?;
            let archive = zip::ZipArchive::new(file)
                .map_err(|err| Error::internal(format!("Archive verification failed: {err}")))?;
            archive.len()
        }
    };
    if actual < expected_entries {
        return Err(Error::internal(format!(
            "Archive verification failed: expected {expected_entries} entries, found {actual}."
        )));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Cloud eviction (macOS iCloud Drive + Windows OneDrive)
// ---------------------------------------------------------------------------

pub fn cloud_sync_roots(known: &KnownDirs) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = &known.home {
        let icloud = home.join("Library/Mobile Documents");
        if icloud.is_dir() {
            roots.push(icloud);
        }
    }
    for var in ["OneDrive", "OneDriveCommercial", "OneDriveConsumer"] {
        if let Some(val) = std::env::var_os(var) {
            let p = PathBuf::from(val);
            if p.is_dir() && !roots.contains(&p) {
                roots.push(p);
            }
        }
    }
    roots
}

pub fn is_cloud_sync_path(path: &Path) -> bool {
    let text = path.to_string_lossy();
    let lower = text.to_ascii_lowercase();
    lower.contains("/library/mobile documents/")
        || lower.ends_with("/library/mobile documents")
        || lower.contains("\\onedrive")
        || lower.contains("/onedrive")
}

/// Detect hydrated local copies under iCloud Drive or OneDrive that can be
/// evicted to reclaim local SSD space without deleting cloud data.
pub fn detect_evictable_cloud_items(
    tree: &Tree,
    scan_id: &str,
    known: &KnownDirs,
) -> Vec<CleanupItem> {
    let roots = cloud_sync_roots(known);
    if roots.is_empty() {
        return Vec::new();
    }
    let mut candidates: Vec<(u64, CleanupItem)> = Vec::new();
    for (id, node) in tree.nodes.iter().enumerate() {
        if node.dead
            || node.kind != EntryKind::File
            || (node.flags & FLAG_PLACEHOLDER) != 0
            || node.allocated < 5 * 1024 * 1024
        {
            continue;
        }
        let node_id = id as u32;
        let path = tree.path(node_id);
        if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|name| name.ends_with(".icloud"))
        {
            continue;
        }
        if !roots.iter().any(|root| path.starts_with(root)) {
            continue;
        }
        candidates.push((
            node.allocated,
            CleanupItem {
                node_id,
                scan_id: scan_id.to_owned(),
                category: CleanupCategory::CloudLocalCopies,
                safety: SafetyLevel::Safe,
                name: tree.name(node_id),
                path: path.display().to_string(),
                path_b64: crate::store::encode_path(&path),
                size: node.size,
                allocated: node.allocated,
                mtime: node.mtime,
                is_dir: false,
                file_type: classify_file_type(tree.name_bytes(node_id)),
                reason: "Downloaded cloud copy — stays in iCloud / OneDrive".to_owned(),
                duplicate: None,
            },
        ));
    }
    candidates.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    candidates.truncate(MAX_CLOUD_ITEMS);
    candidates.into_iter().map(|(_, item)| item).collect()
}

#[cfg(target_os = "macos")]
fn check_cloud_file_uploaded(path: &Path) -> std::result::Result<bool, String> {
    use objc2_foundation::{
        NSNumber, NSString, NSURL, NSURLUbiquitousItemIsUploadedKey,
        NSURLUbiquitousItemUploadingErrorKey,
    };

    let ns_path = NSString::from_str(&path.to_string_lossy());
    let url = NSURL::fileURLWithPath(&ns_path);

    let mut upload_err_val = None;
    let err_ok = unsafe {
        url.getResourceValue_forKey_error(&mut upload_err_val, NSURLUbiquitousItemUploadingErrorKey)
    };
    if err_ok.is_ok() && upload_err_val.is_some() {
        return Ok(false);
    }

    let mut uploaded_val = None;
    let ok = unsafe {
        url.getResourceValue_forKey_error(&mut uploaded_val, NSURLUbiquitousItemIsUploadedKey)
    };
    if ok.is_err() {
        return Ok(false);
    }
    let Some(obj) = uploaded_val else {
        return Ok(false);
    };
    match obj.downcast::<NSNumber>() {
        Ok(num) => Ok(num.boolValue()),
        Err(_) => Ok(false),
    }
}

#[cfg(target_os = "windows")]
fn check_cloud_file_uploaded(path: &Path) -> std::result::Result<bool, String> {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
    const FILE_ATTRIBUTE_PINNED: u32 = 0x0008_0000;
    let meta = fs::metadata(path).map_err(|err| err.to_string())?;
    let attrs = meta.file_attributes();
    if (attrs & FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS) != 0 {
        return Ok(false);
    }
    if (attrs & FILE_ATTRIBUTE_PINNED) != 0 {
        return Ok(false);
    }
    Ok(true)
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn check_cloud_file_uploaded(_path: &Path) -> std::result::Result<bool, String> {
    Err(
        "Cloud local eviction is supported on macOS (iCloud Drive) and Windows (OneDrive)."
            .to_owned(),
    )
}

fn evict_single_cloud_path(path: &Path) -> std::result::Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let out = crate::process::command("/usr/bin/brctl")
            .arg("evict")
            .arg(path)
            .output()
            .map_err(|err| err.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
        }
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        let out = crate::process::command("attrib")
            .args(["+U", "-P"])
            .arg(path)
            .output()
            .map_err(|err| err.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
        }
        Ok(())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = path;
        Err("Cloud local eviction is not supported on this OS.".to_owned())
    }
}

pub fn evict_cloud_paths(
    op_id: &str,
    paths: &[PathBuf],
    scan_roots: &[PathBuf],
    data_dir: &Path,
    user_protected: &[PathBuf],
) -> Result<ReclaimResult> {
    let validator = CleanupValidator::new(scan_roots, data_dir, user_protected);
    for path in paths {
        validator.validate(path)?;
    }
    evict_cloud_paths_with(
        op_id,
        paths,
        check_cloud_file_uploaded,
        evict_single_cloud_path,
    )
}

pub fn evict_cloud_paths_with(
    op_id: &str,
    paths: &[PathBuf],
    is_uploaded: impl Fn(&Path) -> std::result::Result<bool, String>,
    mut evict: impl FnMut(&Path) -> std::result::Result<(), String>,
) -> Result<ReclaimResult> {
    let mut bytes_reclaimed = 0u64;
    let mut warnings = Vec::new();
    for path in paths {
        match is_uploaded(path) {
            Ok(true) => {
                let before = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                match evict(path) {
                    Ok(()) => {
                        bytes_reclaimed = bytes_reclaimed.saturating_add(before);
                    }
                    Err(err) => {
                        warnings.push(format!("Could not evict {}: {err}", path.display()));
                    }
                }
            }
            Ok(false) => {
                warnings.push(format!(
                    "Skipped {} because it is not fully uploaded to the cloud.",
                    path.display()
                ));
            }
            Err(err) => {
                warnings.push(format!(
                    "Skipped {} (could not verify cloud sync status: {err}).",
                    path.display()
                ));
            }
        }
    }
    Ok(ReclaimResult {
        op_id: op_id.to_owned(),
        bytes_reclaimed,
        destination_path: None,
        trashed_originals: false,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "dustbunny-reclaim-{label}-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn offload_rejects_moving_parent_into_child_and_preserves_contents() {
        let root = temp_dir("offload");
        let data_dir = root.join("data");
        let src = root.join("project");
        let nested = src.join("sub");
        let dest = root.join("external");
        fs::create_dir_all(&nested).unwrap();
        fs::create_dir_all(&dest).unwrap();
        fs::write(nested.join("clip.bin"), vec![42u8; 4096]).unwrap();

        let cancel = AtomicBool::new(false);
        assert!(
            offload_paths(
                "op-self",
                std::slice::from_ref(&src),
                &nested,
                std::slice::from_ref(&root),
                &data_dir,
                &[],
                false,
                &cancel,
                |_| {},
            )
            .is_err()
        );

        let res = offload_paths(
            "op-ok",
            std::slice::from_ref(&src),
            &dest,
            std::slice::from_ref(&root),
            &data_dir,
            &[],
            false,
            &cancel,
            |_| {},
        )
        .unwrap();
        assert_eq!(res.warnings, Vec::<String>::new());
        let copied = dest.join("project/sub/clip.bin");
        assert_eq!(fs::read(&copied).unwrap(), vec![42u8; 4096]);
        assert!(src.exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn offload_leaves_special_files_in_place_instead_of_blocking() {
        use std::os::unix::ffi::OsStrExt;
        let root = temp_dir("offload-fifo");
        let src = root.join("project");
        let dest = root.join("external");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dest).unwrap();
        fs::write(src.join("clip.bin"), vec![9u8; 2048]).unwrap();
        let fifo = src.join("pipe");
        let c_path = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);

        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let thread_root = root.clone();
        let thread_src = src.clone();
        let thread_dest = dest.clone();
        std::thread::spawn(move || {
            let cancel = AtomicBool::new(false);
            let result = offload_paths(
                "op-fifo",
                std::slice::from_ref(&thread_src),
                &thread_dest,
                std::slice::from_ref(&thread_root),
                &thread_root.join("data"),
                &[],
                false,
                &cancel,
                |_| {},
            );
            let _ = done_tx.send(result.map(|result| result.warnings));
        });

        let warnings = done_rx
            .recv_timeout(std::time::Duration::from_secs(15))
            .expect("offload blocked on a special file")
            .unwrap();
        assert!(
            warnings.iter().any(|warning| warning.contains("pipe")),
            "the skipped FIFO must be reported: {warnings:?}"
        );
        assert_eq!(
            fs::read(dest.join("project/clip.bin")).unwrap(),
            vec![9u8; 2048]
        );
        assert!(!dest.join("project/pipe").exists());
        assert!(src.join("pipe").exists(), "the source must be untouched");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn offload_cancels_cleanly_without_touching_source() {
        let root = temp_dir("offload-cancel");
        let data_dir = root.join("data");
        let src = root.join("movie.bin");
        let dest = root.join("dest");
        fs::create_dir_all(&dest).unwrap();
        fs::write(&src, vec![7u8; 1024]).unwrap();

        let cancel = AtomicBool::new(true);
        let err = offload_paths(
            "op-cancel",
            std::slice::from_ref(&src),
            &dest,
            std::slice::from_ref(&root),
            &data_dir,
            &[],
            true,
            &cancel,
            |_| {},
        )
        .unwrap_err();
        assert!(matches!(err, Error::Canceled));
        assert!(src.exists());
        assert!(fs::read_dir(&dest).unwrap().next().is_none());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn archive_creates_and_verifies_zip_and_tar_zst() {
        let root = temp_dir("archive");
        let data_dir = root.join("data");
        let src = root.join("logs");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("a.log"), b"hello world log a").unwrap();
        fs::write(src.join("b.log"), b"hello world log b").unwrap();

        let cancel = AtomicBool::new(false);
        let zip_path = root.join("logs.zip");
        let zip_res = archive_paths(
            "op-zip",
            std::slice::from_ref(&src),
            &zip_path,
            ArchiveFormat::Zip,
            std::slice::from_ref(&root),
            &data_dir,
            &[],
            false,
            &cancel,
            |_| {},
        )
        .unwrap();
        assert!(zip_path.is_file());
        assert_eq!(
            zip_res.destination_path.as_deref(),
            Some(zip_path.to_str().unwrap())
        );

        let tz_path = root.join("logs.tar.zst");
        let tz_res = archive_paths(
            "op-tz",
            std::slice::from_ref(&src),
            &tz_path,
            ArchiveFormat::TarZst,
            std::slice::from_ref(&root),
            &data_dir,
            &[],
            false,
            &cancel,
            |_| {},
        )
        .unwrap();
        assert!(tz_path.is_file());
        assert_eq!(
            tz_res.destination_path.as_deref(),
            Some(tz_path.to_str().unwrap())
        );

        let cancel_flag = AtomicBool::new(true);
        let cancelled_path = root.join("cancelled.zip");
        let err = archive_paths(
            "op-cancel-zip",
            std::slice::from_ref(&src),
            &cancelled_path,
            ArchiveFormat::Zip,
            std::slice::from_ref(&root),
            &data_dir,
            &[],
            true,
            &cancel_flag,
            |_| {},
        )
        .unwrap_err();
        assert!(matches!(err, Error::Canceled));
        assert!(!cancelled_path.exists());
        assert!(src.exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cloud_eviction_skips_unuploaded_files_with_warning() {
        let root = temp_dir("cloud");
        let synced = root.join("synced.mov");
        let dirty = root.join("dirty.mov");
        fs::write(&synced, vec![1u8; 2048]).unwrap();
        fs::write(&dirty, vec![2u8; 4096]).unwrap();

        let mut evicted = Vec::new();
        let res = evict_cloud_paths_with(
            "op-cloud",
            &[synced.clone(), dirty.clone()],
            |p| Ok(p == synced),
            |p| {
                evicted.push(p.to_path_buf());
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(evicted, vec![synced]);
        assert_eq!(res.bytes_reclaimed, 2048);
        assert_eq!(res.warnings.len(), 1);
        assert!(res.warnings[0].contains("not fully uploaded"));

        let _ = fs::remove_dir_all(&root);
    }
}
