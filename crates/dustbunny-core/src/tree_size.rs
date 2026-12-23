//! Sizes of whole folders, measured by a pool that shares one directory queue.
//!
//! Handing each worker a whole folder leaves the largest one to a single
//! thread while the rest sit idle; sharing single directories keeps every
//! worker busy until the last folder is done.

use crate::platform::sized_meta;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};

/// Each walk is bound by the kernel, so more threads only contend for the same
/// directory locks.
const WORKERS: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SizeMetric {
    /// Bytes on disk; folders mounted inside the tree are left out.
    Allocated,
    /// Bytes the files hold.
    Logical,
    /// Bytes on disk, or the bytes held by files that report none. Windows
    /// reads the size on disk with a call per file, so it uses the bytes held.
    AllocatedOrLogical,
}

impl SizeMetric {
    fn pick(self, allocated: u64, logical: u64) -> u64 {
        match self {
            Self::Allocated => allocated,
            Self::Logical => logical,
            Self::AllocatedOrLogical if allocated > 0 => allocated,
            Self::AllocatedOrLogical => logical,
        }
    }

    fn of(self, metadata: &std::fs::Metadata, path: &Path) -> u64 {
        match self {
            Self::Logical => metadata.len(),
            Self::AllocatedOrLogical if cfg!(windows) => metadata.len(),
            _ => self.pick(sized_meta(metadata, path).allocated, metadata.len()),
        }
    }
}

struct Directory {
    root: usize,
    path: PathBuf,
}

#[derive(Default)]
struct Queue {
    waiting: Vec<Directory>,
    /// Directories waiting or being read.
    open: usize,
}

struct Walk {
    queue: Mutex<Queue>,
    changed: Condvar,
    totals: Vec<AtomicU64>,
    metric: SizeMetric,
}

/// The size of every path, in the order given. Folders are walked without
/// following symlinks; what cannot be read counts as zero.
pub(crate) fn tree_sizes(paths: &[PathBuf], metric: SizeMetric) -> Vec<u64> {
    let mut waiting = Vec::new();
    let mut totals = Vec::with_capacity(paths.len());
    for (root, path) in paths.iter().enumerate() {
        let mut total = 0;
        match std::fs::symlink_metadata(path) {
            Ok(metadata) if metadata.is_dir() => waiting.push(Directory {
                root,
                path: path.clone(),
            }),
            Ok(metadata) => total = metric.of(&metadata, path),
            Err(_) => {}
        }
        totals.push(AtomicU64::new(total));
    }
    if !waiting.is_empty() {
        let walk = Walk {
            queue: Mutex::new(Queue {
                open: waiting.len(),
                waiting,
            }),
            changed: Condvar::new(),
            totals,
            metric,
        };
        let workers = std::thread::available_parallelism()
            .map_or(4, std::num::NonZeroUsize::get)
            .min(WORKERS);
        std::thread::scope(|scope| {
            for _ in 1..workers {
                scope.spawn(|| walk.work());
            }
            walk.work();
        });
        totals = walk.totals;
    }
    totals.into_iter().map(AtomicU64::into_inner).collect()
}

/// Closes its directory when dropped, so a worker that panics cannot leave the
/// others waiting for it.
struct Reading<'a> {
    walk: &'a Walk,
    children: Vec<Directory>,
}

impl Drop for Reading<'_> {
    fn drop(&mut self) {
        let mut queue = self.walk.lock();
        queue.open = queue.open + self.children.len() - 1;
        let added = self.children.len();
        queue.waiting.append(&mut self.children);
        let finished = queue.open == 0;
        drop(queue);
        if finished || added > 1 {
            self.walk.changed.notify_all();
        } else if added == 1 {
            self.walk.changed.notify_one();
        }
    }
}

impl Walk {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|err| err.into_inner())
    }

    fn next(&self) -> Option<Directory> {
        let mut queue = self.lock();
        loop {
            if let Some(directory) = queue.waiting.pop() {
                return Some(directory);
            }
            if queue.open == 0 {
                return None;
            }
            queue = self
                .changed
                .wait(queue)
                .unwrap_or_else(|err| err.into_inner());
        }
    }

    fn work(&self) {
        let mut buffer = Vec::new();
        while let Some(directory) = self.next() {
            let mut reading = Reading {
                walk: self,
                children: Vec::new(),
            };
            let bytes = self.read(&directory, &mut reading.children, &mut buffer);
            self.totals[directory.root].fetch_add(bytes, Ordering::Relaxed);
        }
    }

    fn read(
        &self,
        directory: &Directory,
        children: &mut Vec<Directory>,
        buffer: &mut Vec<u8>,
    ) -> u64 {
        #[cfg(target_os = "macos")]
        if let Some(bytes) = self.read_bulk(directory, children, buffer) {
            return bytes;
        }
        let _ = buffer;
        let Ok(entries) = std::fs::read_dir(&directory.path) else {
            return 0;
        };
        let mut bytes = 0u64;
        for entry in entries.flatten() {
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            let path = entry.path();
            if metadata.is_dir() {
                children.push(Directory {
                    root: directory.root,
                    path,
                });
            } else {
                bytes = bytes.saturating_add(self.metric.of(&metadata, &path));
            }
        }
        bytes
    }

    /// `None` when the filesystem cannot list in bulk.
    #[cfg(target_os = "macos")]
    fn read_bulk(
        &self,
        directory: &Directory,
        children: &mut Vec<Directory>,
        buffer: &mut Vec<u8>,
    ) -> Option<u64> {
        use crate::dir_bulk::{BulkError, BulkItem, read_dir_bulk};
        use crate::platform::EntryKind;
        use std::os::unix::ffi::OsStrExt;

        let mut bytes = 0u64;
        let outcome = read_dir_bulk(&directory.path, buffer, |item| {
            if let BulkItem::Entry {
                name,
                meta,
                mount_point,
            } = item
            {
                if meta.kind != EntryKind::Directory {
                    bytes = bytes.saturating_add(self.metric.pick(meta.allocated, meta.size));
                } else if !mount_point || self.metric != SizeMetric::Allocated {
                    children.push(Directory {
                        root: directory.root,
                        path: directory.path.join(std::ffi::OsStr::from_bytes(&name)),
                    });
                }
            }
            true
        });
        (!matches!(outcome, Err(BulkError::Unsupported))).then_some(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("dustbunny-size-{label}-{}", uuid::Uuid::now_v7()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write(path: &Path, bytes: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![1u8; bytes]).unwrap();
    }

    #[test]
    fn sizes_keep_the_order_and_boundaries_of_their_paths() {
        let dir = TempDir::new("order");
        let wide = dir.0.join("wide");
        for index in 0..200 {
            write(&wide.join(format!("d{index}")).join("f"), index);
        }
        let mut deep = dir.0.join("deep");
        for _ in 0..40 {
            deep = deep.join("n");
        }
        write(&deep.join("leaf"), 7_000);
        write(&dir.0.join("file"), 123);
        let paths = [
            dir.0.join("deep"),
            dir.0.join("missing"),
            wide.clone(),
            dir.0.join("file"),
            wide,
        ];
        let wide_bytes = (0..200).sum::<usize>() as u64;
        assert_eq!(
            tree_sizes(&paths, SizeMetric::Logical),
            [7_000, 0, wide_bytes, 123, wide_bytes]
        );
        assert!(tree_sizes(&[], SizeMetric::Logical).is_empty());
    }

    #[test]
    fn allocated_sizes_match_a_plain_walk() {
        let dir = TempDir::new("allocated");
        for index in 0..30 {
            write(
                &dir.0.join(format!("a{}/b{index}/f", index % 3)),
                index * 900,
            );
        }
        let expected = crate::apps::allocated_size(&dir.0);
        assert!(expected > 0);
        assert_eq!(
            tree_sizes(std::slice::from_ref(&dir.0), SizeMetric::Allocated),
            [expected]
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_folders_are_not_followed() {
        let dir = TempDir::new("links");
        write(&dir.0.join("real/f"), 50_000);
        fs::create_dir(dir.0.join("tree")).unwrap();
        let link = dir.0.join("tree/link");
        std::os::unix::fs::symlink(dir.0.join("real"), &link).unwrap();
        let length = fs::symlink_metadata(&link).unwrap().len();
        assert_eq!(
            tree_sizes(&[dir.0.join("tree"), link], SizeMetric::Logical),
            [length, length]
        );
    }

    #[test]
    fn a_panicking_reader_releases_the_other_workers() {
        let walk = Walk {
            queue: Mutex::new(Queue {
                waiting: vec![Directory {
                    root: 0,
                    path: PathBuf::from("gone"),
                }],
                open: 1,
            }),
            changed: Condvar::new(),
            totals: vec![AtomicU64::new(0)],
            metric: SizeMetric::Logical,
        };
        let directory = walk.next().unwrap();
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _reading = Reading {
                walk: &walk,
                children: Vec::new(),
            };
            panic!("{}", directory.path.display());
        }));
        assert!(panicked.is_err());
        assert!(walk.next().is_none());
    }
}
