//! Store sizes measured by an earlier probe.
//!
//! Sizing a package store walks every file it holds, so a probe first answers
//! from this cache and measures the paths it has no fresh size for in the
//! background. A recorded size stays valid while the measured directory keeps
//! its modification time and is younger than [`SIZE_TTL`].

use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

/// How long a measured size is reused before a measuring pass walks it again.
pub const SIZE_TTL: i64 = 60 * 60;

/// How a probe treats a path it has no recorded size for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SizeMode {
    /// Report recorded sizes only; unknown paths stay unmeasured.
    Cached,
    /// Walk paths without a recorded size.
    Measure,
    /// Walk every path, replacing what was recorded.
    Refresh,
}

pub type SharedSizeCache = Arc<Mutex<SizeCache>>;

pub fn shared_size_cache() -> SharedSizeCache {
    Arc::new(Mutex::new(SizeCache::default()))
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SizeCache {
    #[serde(default)]
    entries: HashMap<String, SizeEntry>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct SizeEntry {
    mtime_secs: i64,
    allocated: u64,
    measured_at: i64,
}

impl SizeCache {
    const RELATIVE_PATH: &'static str = "runtimes/size-cache.json";

    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join(Self::RELATIVE_PATH);
        let Ok(bytes) = std::fs::read(&path) else {
            return Self::default();
        };
        serde_json::from_slice(&bytes).unwrap_or_default()
    }

    pub fn save(&self, data_dir: &Path) -> Result<()> {
        use std::io::Write as _;

        let path = data_dir.join(Self::RELATIVE_PATH);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(Error::from)?;
        }
        let encoded = serde_json::to_vec(self).map_err(Error::from)?;
        let temp = path.with_file_name(format!(".size-cache.{}.tmp", uuid::Uuid::now_v7()));
        {
            let mut file = std::fs::File::create(&temp).map_err(Error::from)?;
            file.write_all(&encoded).map_err(Error::from)?;
            file.sync_all().map_err(Error::from)?;
        }
        std::fs::rename(&temp, &path).map_err(|err| {
            let _ = std::fs::remove_file(&temp);
            Error::Io(std::io::Error::new(
                err.kind(),
                format!("cannot replace {}: {err}", path.display()),
            ))
        })?;
        Ok(())
    }

    pub fn get(&self, path: &Path) -> Option<u64> {
        let mtime_secs = path_mtime_secs(path)?;
        let entry = self.entries.get(path.to_string_lossy().as_ref())?;
        let fresh = now_secs().saturating_sub(entry.measured_at) <= SIZE_TTL;
        (entry.mtime_secs == mtime_secs && fresh).then_some(entry.allocated)
    }

    /// The modification time to record with a size measured from now on. Read
    /// it before walking the path: whatever changes the path also moves that
    /// mtime, and a size measured before the change must not look fresh after it.
    pub fn mtime_stamp(path: &Path) -> Option<i64> {
        path_mtime_secs(path)
    }

    pub fn insert(&mut self, path: &Path, mtime_secs: Option<i64>, allocated: u64) {
        let Some(mtime_secs) = mtime_secs else {
            return;
        };
        self.entries.insert(
            path.to_string_lossy().into_owned(),
            SizeEntry {
                mtime_secs,
                allocated,
                measured_at: now_secs(),
            },
        );
    }

    /// Drop sizes for paths this cleanup could change, and for their ancestors:
    /// a parent's total no longer holds once a child is gone.
    pub fn remove_under(&mut self, roots: &[PathBuf]) {
        self.entries.retain(|key, _| {
            let path = Path::new(key);
            !roots
                .iter()
                .any(|root| path.starts_with(root) || root.starts_with(path))
        });
    }
}

fn path_mtime_secs(path: &Path) -> Option<i64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let secs = modified.duration_since(UNIX_EPOCH).ok()?.as_secs();
    i64::try_from(secs).ok()
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_secs()).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_save_leaves_the_destination_untouched() {
        let root = std::env::temp_dir().join(format!(
            "dustbunny-size-cache-fail-{}",
            uuid::Uuid::now_v7()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let target = root.join("sample");
        std::fs::create_dir_all(&target).unwrap();
        let mut cache = SizeCache::default();
        cache.insert(&target, SizeCache::mtime_stamp(&target), 1024);
        cache.save(&root).unwrap();

        let path = root.join(SizeCache::RELATIVE_PATH);
        let before = std::fs::read(&path).unwrap();
        let blocked = path.parent().unwrap().join("size-cache.json");
        std::fs::rename(&blocked, blocked.with_extension("json.saved")).unwrap();
        std::fs::create_dir_all(&blocked).unwrap();
        std::fs::write(blocked.join("marker"), b"keep").unwrap();

        assert!(cache.save(&root).is_err());

        assert!(blocked.join("marker").is_file());
        let saved = blocked.with_extension("json.saved");
        assert_eq!(std::fs::read(&saved).unwrap(), before);
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    fn set_mtime_secs(path: &Path, secs: i64) {
        use std::os::unix::ffi::OsStrExt;
        let c_path = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        let times = [
            libc::timespec {
                tv_sec: secs,
                tv_nsec: 0,
            },
            libc::timespec {
                tv_sec: secs,
                tv_nsec: 0,
            },
        ];
        let rc = unsafe { libc::utimensat(libc::AT_FDCWD, c_path.as_ptr(), times.as_ptr(), 0) };
        assert_eq!(rc, 0, "cannot set the mtime of {}", path.display());
    }

    #[cfg(unix)]
    #[test]
    fn a_size_from_before_a_change_is_not_reused() {
        let root = std::env::temp_dir().join(format!(
            "dustbunny-size-cache-stamp-{}",
            uuid::Uuid::now_v7()
        ));
        let store = root.join("store");
        std::fs::create_dir_all(&store).unwrap();
        std::fs::write(store.join("payload.bin"), vec![0u8; 64]).unwrap();

        let now = now_secs();
        set_mtime_secs(&store, now - 10);
        let stamp = SizeCache::mtime_stamp(&store);
        // The walk is still running when the store changes.
        set_mtime_secs(&store, now);

        let mut cache = SizeCache::default();
        cache.insert(&store, stamp, 1024);
        assert_eq!(
            cache.get(&store),
            None,
            "a size measured before the change must not outlive it"
        );

        cache.insert(&store, SizeCache::mtime_stamp(&store), 2048);
        assert_eq!(cache.get(&store), Some(2048));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn removing_a_nested_path_drops_its_ancestors_too() {
        let root = std::env::temp_dir().join(format!(
            "dustbunny-size-cache-ancestor-{}",
            uuid::Uuid::now_v7()
        ));
        let store = root.join("store");
        let nested = store.join("Cellar");
        std::fs::create_dir_all(&nested).unwrap();

        let mut cache = SizeCache::default();
        cache.insert(&store, SizeCache::mtime_stamp(&store), 4096);
        cache.insert(&nested, SizeCache::mtime_stamp(&nested), 1024);

        cache.remove_under(std::slice::from_ref(&nested));

        assert_eq!(cache.get(&nested), None);
        assert_eq!(
            cache.get(&store),
            None,
            "a parent's recorded size no longer holds once a child is removed"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn save_overwrites_existing_cache_file_cleanly() {
        let root =
            std::env::temp_dir().join(format!("dustbunny-size-cache-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&root).unwrap();
        let target = root.join("sample");
        std::fs::create_dir_all(&target).unwrap();

        let mut cache = SizeCache::default();
        cache.insert(&target, SizeCache::mtime_stamp(&target), 1024);
        cache.save(&root).unwrap();
        cache.insert(&target, SizeCache::mtime_stamp(&target), 2048);
        cache.save(&root).unwrap();

        let loaded = SizeCache::load(&root);
        assert_eq!(loaded.get(&target), Some(2048));
        let _ = std::fs::remove_dir_all(root);
    }
}
