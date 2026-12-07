//! Local baseline and history storage for debloat changes.
//!
//! The baseline is the first state captured for each tweak before DustBunny
//! changed it. History is append-only JSON lines. Both live under the app's
//! data directory, and the baseline is written atomically before any system
//! modification starts.

use super::types::{BaselineEntry, BaselineMap, DesiredEntry, DesiredMap, HistoryRecord};
use crate::{Error, Result};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

pub struct DebloatStore {
    pub root: PathBuf,
    pub baseline_file: PathBuf,
    pub desired_file: PathBuf,
    pub history_file: PathBuf,
}

impl DebloatStore {
    pub fn open(data_root: &Path) -> Result<Self> {
        let root = data_root.join("debloat");
        fs::create_dir_all(&root)?;
        Ok(Self {
            baseline_file: root.join("baseline.json"),
            desired_file: root.join("desired.json"),
            history_file: root.join("history.jsonl"),
            root,
        })
    }

    pub fn load_desired(&self) -> Result<DesiredMap> {
        if !self.desired_file.is_file() {
            return Ok(DesiredMap::new());
        }
        let bytes = fs::read(&self.desired_file)?;
        if bytes.is_empty() {
            return Ok(DesiredMap::new());
        }
        serde_json::from_slice(&bytes).or_else(|err| {
            tracing::warn!(
                ?err,
                "could not read debloat desired state; treating as empty"
            );
            match crate::paths::quarantine_corrupt(&self.desired_file) {
                Ok(moved) => {
                    tracing::warn!(path = %moved.display(), "kept unreadable desired state aside");
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => {
                    tracing::warn!(?err, "cannot set unreadable desired state aside");
                }
            }
            Ok(DesiredMap::new())
        })
    }

    pub fn save_desired(&self, desired: &DesiredMap) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(desired)?;
        write_atomic(&self.desired_file, &bytes)
    }

    pub fn set_desired(&self, entries: Vec<DesiredEntry>) -> Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        let mut desired = self.load_desired()?;
        for entry in entries {
            desired.insert(entry.tweak_id.clone(), entry);
        }
        self.save_desired(&desired)
    }

    pub fn remove_desired(&self, tweak_ids: &[String]) -> Result<()> {
        if tweak_ids.is_empty() {
            return Ok(());
        }
        let mut desired = self.load_desired()?;
        let mut changed = false;
        for id in tweak_ids {
            changed |= desired.remove(id).is_some();
        }
        if changed {
            self.save_desired(&desired)?;
        }
        Ok(())
    }

    pub fn load_baseline(&self) -> Result<BaselineMap> {
        if !self.baseline_file.is_file() {
            return Ok(BaselineMap::new());
        }
        let bytes = fs::read(&self.baseline_file)?;
        if bytes.is_empty() {
            return Ok(BaselineMap::new());
        }
        serde_json::from_slice(&bytes).map_err(|err| {
            Error::DataCorrupt(format!(
                "the debloat baseline could not be read: {err}. Changes can still be reviewed, but Restore All is unavailable until the file is repaired."
            ))
        })
    }

    pub fn save_baseline(&self, baseline: &BaselineMap) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(baseline)?;
        write_atomic(&self.baseline_file, &bytes)
    }

    /// Insert each entry only if that tweak has never been captured. Returns
    /// the number of new baselines. The whole map is written before the caller
    /// is allowed to modify the system.
    pub fn insert_baselines(&self, entries: Vec<BaselineEntry>) -> Result<usize> {
        if entries.is_empty() {
            return Ok(0);
        }
        let mut baseline = self.load_baseline()?;
        let mut added = 0;
        for entry in entries {
            if !baseline.contains_key(&entry.tweak_id) {
                baseline.insert(entry.tweak_id.clone(), entry);
                added += 1;
            }
        }
        if added > 0 {
            self.save_baseline(&baseline)?;
        }
        Ok(added)
    }

    pub fn remove_baselines(&self, tweak_ids: &[String]) -> Result<()> {
        if tweak_ids.is_empty() {
            return Ok(());
        }
        let mut baseline = self.load_baseline()?;
        let mut changed = false;
        for id in tweak_ids {
            changed |= baseline.remove(id).is_some();
        }
        if changed {
            self.save_baseline(&baseline)?;
        }
        Ok(())
    }

    pub fn append_history(&self, record: &HistoryRecord) -> Result<()> {
        let line = serde_json::to_string(record)?;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.history_file)?;
        file.write_all(line.as_bytes())?;
        file.write_all(b"\n")?;
        file.flush()?;
        Ok(())
    }

    /// Newest first, optionally limited. A corrupt line is skipped rather than
    /// making every past change unreadable.
    pub fn read_history(&self, limit: usize) -> Result<Vec<HistoryRecord>> {
        if !self.history_file.is_file() {
            return Ok(Vec::new());
        }
        let file = fs::File::open(&self.history_file)?;
        if limit > 0 {
            let mut ring = std::collections::VecDeque::with_capacity(limit.saturating_add(1));
            for line in BufReader::new(file).lines() {
                let line = line?;
                if line.trim().is_empty() {
                    continue;
                }
                if ring.len() == limit * 2 {
                    ring.pop_front();
                }
                ring.push_back(line);
            }
            let mut records = Vec::with_capacity(limit);
            while let Some(line) = ring.pop_back() {
                if let Ok(record) = serde_json::from_str::<HistoryRecord>(&line) {
                    records.push(record);
                    if records.len() >= limit {
                        break;
                    }
                }
            }
            return Ok(records);
        }
        let mut records = Vec::new();
        for line in BufReader::new(file).lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            if let Ok(record) = serde_json::from_str::<HistoryRecord>(&line) {
                records.push(record);
            }
        }
        records.reverse();
        Ok(records)
    }

    pub fn find_history(&self, id: &str) -> Result<Option<HistoryRecord>> {
        if !self.history_file.is_file() {
            return Ok(None);
        }
        let file = fs::File::open(&self.history_file)?;
        let mut lines = Vec::new();
        for line in BufReader::new(file).lines() {
            let line = line?;
            if line.contains(id) {
                lines.push(line);
            }
        }
        for line in lines.into_iter().rev() {
            if let Ok(record) = serde_json::from_str::<HistoryRecord>(&line)
                && record.id == id
            {
                return Ok(Some(record));
            }
        }
        Ok(None)
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| Error::internal("debloat store path has no parent"))?;
    fs::create_dir_all(parent)?;
    let temporary = parent.join(format!(
        ".{}.{}.tmp",
        path.file_name().unwrap_or_default().to_string_lossy(),
        uuid::Uuid::now_v7()
    ));
    {
        let mut file = fs::File::create(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    fs::rename(&temporary, path).map_err(|err| {
        let _ = fs::remove_file(&temporary);
        if err.kind() == std::io::ErrorKind::PermissionDenied {
            Error::Permission(format!("cannot write {}", path.display()))
        } else {
            Error::Io(std::io::Error::new(
                err.kind(),
                format!("cannot replace {}: {err}", path.display()),
            ))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debloat::catalog::catalog_for;
    use crate::debloat::types::{
        BaselineEntry, CapturedState, HistoryItem, HistoryKind, HistoryRecord, ItemStatus,
        RecordStatus, Restart, TargetPlatform,
    };

    fn temp_root(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("dustbunny-debloat-{name}-{}", uuid::Uuid::now_v7()));
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn an_unreadable_desired_file_is_kept_beside_the_new_state() {
        let root = temp_root("desired-corrupt");
        let store = DebloatStore::open(&root).unwrap();
        fs::write(&store.desired_file, b"{ not desired state").unwrap();

        let loaded = store.load_desired().unwrap();
        assert!(loaded.is_empty());
        assert!(
            !store.desired_file.exists(),
            "the unreadable file must move aside before the next save"
        );
        let kept: Vec<PathBuf> = fs::read_dir(&store.root)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("desired.json.corrupt-"))
            })
            .collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(fs::read(&kept[0]).unwrap(), b"{ not desired state");

        store.save_desired(&DesiredMap::new()).unwrap();
        assert_eq!(fs::read(&kept[0]).unwrap(), b"{ not desired state");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_failed_write_leaves_the_destination_untouched() {
        let root = temp_root("write-failure");
        let blocked = root.join("baseline.json");
        fs::create_dir_all(&blocked).unwrap();
        fs::write(blocked.join("marker"), b"keep").unwrap();

        assert!(write_atomic(&blocked, b"new state").is_err());

        assert!(blocked.join("marker").is_file());
        assert!(!root.read_dir().unwrap().any(|entry| {
            entry
                .map(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
                .unwrap_or(false)
        }));
        let _ = fs::remove_dir_all(root);
    }

    fn baseline_entry(id: &str, enabled: bool) -> BaselineEntry {
        let catalog = catalog_for(TargetPlatform::MacOs);
        let tweak = catalog.tweaks[0].clone();
        BaselineEntry {
            tweak_id: id.to_owned(),
            name: tweak.name.clone(),
            captured_at: "2026-01-01T00:00:00Z".to_owned(),
            state: CapturedState::WinStartup {
                exists: enabled,
                value: None,
                kind: None,
            },
            tweak,
        }
    }

    #[test]
    fn baseline_keeps_the_first_capture() {
        let root = temp_root("baseline");
        let store = DebloatStore::open(&root).unwrap();
        assert_eq!(
            store
                .insert_baselines(vec![baseline_entry("a", true)])
                .unwrap(),
            1
        );
        assert_eq!(
            store
                .insert_baselines(vec![baseline_entry("a", false)])
                .unwrap(),
            0
        );
        let loaded = store.load_baseline().unwrap();
        assert_eq!(
            loaded
                .get("a")
                .unwrap()
                .state
                .enabled(&loaded.get("a").unwrap().tweak),
            Some(true)
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn removing_a_baseline_is_exact() {
        let root = temp_root("remove");
        let store = DebloatStore::open(&root).unwrap();
        store
            .insert_baselines(vec![baseline_entry("a", true), baseline_entry("b", false)])
            .unwrap();
        store.remove_baselines(&["a".to_owned()]).unwrap();
        let loaded = store.load_baseline().unwrap();
        assert!(!loaded.contains_key("a"));
        assert!(loaded.contains_key("b"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn history_round_trips_newest_first_and_skips_corrupt_lines() {
        let root = temp_root("history");
        let store = DebloatStore::open(&root).unwrap();
        let catalog = catalog_for(TargetPlatform::MacOs);
        let tweak = catalog.tweaks[0].clone();
        let item = HistoryItem {
            tweak_id: tweak.id.clone(),
            name: tweak.name.clone(),
            category: tweak.category.clone(),
            risk: tweak.risk,
            before_label: "Enabled".to_owned(),
            after_label: "Disabled".to_owned(),
            status: ItemStatus::Changed,
            message: String::new(),
            tweak: tweak.clone(),
            before_state: CapturedState::WinStartup {
                exists: true,
                value: None,
                kind: None,
            },
            after_state: None,
        };
        let record = HistoryRecord {
            id: "one".to_owned(),
            kind: HistoryKind::Apply,
            started_at: "2026-01-01T00:00:00Z".to_owned(),
            finished_at: "2026-01-01T00:00:01Z".to_owned(),
            platform: TargetPlatform::MacOs,
            os_name: "macOS".to_owned(),
            dry_run: false,
            status: RecordStatus::Completed,
            items: vec![item],
            warnings: Vec::new(),
            requires_restart: Restart::None,
            requested: 1,
        };
        store.append_history(&record).unwrap();
        fs::OpenOptions::new()
            .append(true)
            .open(&store.history_file)
            .unwrap()
            .write_all(b"{not json}\n")
            .unwrap();
        let mut second = record.clone();
        second.id = "two".to_owned();
        store.append_history(&second).unwrap();
        let history = store.read_history(10).unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].id, "two");
        assert_eq!(history[1].id, "one");
        assert_eq!(store.find_history("one").unwrap().unwrap().id, "one");
        let _ = fs::remove_dir_all(root);
    }
}
