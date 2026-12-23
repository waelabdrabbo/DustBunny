use super::Reading;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Component, Path};
use std::time::{Duration, Instant};
use sysinfo::System;

pub(super) const MAX_ENTRIES: usize = 5;
/// Linux keeps only this much of a process name.
const LINUX_NAME_LIMIT: usize = 15;

/// macOS and Windows list a process they refuse to describe with no processor
/// time and no memory; on Linux that is an ordinary kernel thread.
const REFUSED_READS_ARE_ZERO: bool = cfg!(any(target_os = "macos", windows));

/// One app with its helper processes folded in.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProcessEntry {
    pub name: String,
    /// Share of the whole processor, from 0 to 1.
    pub usage: f64,
    pub memory_bytes: u64,
    pub process_count: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProcessList {
    pub entries: Vec<ProcessEntry>,
    /// The system refused to report on some processes.
    pub partial: bool,
}

#[derive(Clone, Debug)]
pub(super) struct Observed {
    pid: u32,
    started: u64,
    name: String,
    cpu_ms: u64,
    memory_bytes: u64,
}

impl Observed {
    fn is_blank(&self) -> bool {
        self.cpu_ms == 0 && self.memory_bytes == 0
    }
}

pub(super) fn observe(system: &System) -> Vec<Observed> {
    system
        .processes()
        .values()
        .filter(|process| process.pid().as_u32() != 0 && process.thread_kind().is_none())
        .map(|process| Observed {
            pid: process.pid().as_u32(),
            started: process.start_time(),
            name: app_name(&process.name().to_string_lossy(), process.exe()),
            cpu_ms: process.accumulated_cpu_time(),
            memory_bytes: process.memory(),
        })
        .collect()
}

struct Baseline {
    at: Instant,
    cpu_ms: HashMap<(u32, u64), u64>,
}

/// Turns total processor time into shares between two observations. The
/// library's own percentage keeps an old value for a macOS process that has
/// since gone idle.
#[derive(Default)]
pub(super) struct ProcessTracker {
    baseline: Option<Baseline>,
}

impl ProcessTracker {
    pub(super) fn age(&self, now: Instant) -> Option<Duration> {
        self.baseline
            .as_ref()
            .map(|baseline| now.duration_since(baseline.at))
    }

    #[cfg(test)]
    pub(super) fn measured_at(&self) -> Option<Instant> {
        self.baseline.as_ref().map(|baseline| baseline.at)
    }

    pub(super) fn update(
        &mut self,
        now: Instant,
        observed: Vec<Observed>,
        cores: usize,
    ) -> Reading<ProcessList> {
        if observed.is_empty() {
            self.baseline = None;
            return Reading::Unavailable;
        }
        let cpu_ms = observed
            .iter()
            .map(|process| ((process.pid, process.started), process.cpu_ms))
            .collect();
        let Some(previous) = self.baseline.replace(Baseline { at: now, cpu_ms }) else {
            return Reading::Measuring;
        };
        let elapsed_ms = now.duration_since(previous.at).as_secs_f64() * 1_000.0;
        let capacity_ms = elapsed_ms * cores.max(1) as f64;
        if capacity_ms <= 0.0 {
            return Reading::Measuring;
        }
        Reading::Ready {
            value: rank(observed, &previous.cpu_ms, capacity_ms),
        }
    }
}

fn rank(
    observed: Vec<Observed>,
    previous: &HashMap<(u32, u64), u64>,
    capacity_ms: f64,
) -> ProcessList {
    let partial = REFUSED_READS_ARE_ZERO && observed.iter().any(Observed::is_blank);
    let mut apps: HashMap<String, ProcessEntry> = HashMap::new();
    for process in observed {
        // A process first seen now has no interval of its own yet.
        let used_ms = previous
            .get(&(process.pid, process.started))
            .map_or(0, |before| process.cpu_ms.saturating_sub(*before));
        let entry = apps
            .entry(process.name.clone())
            .or_insert_with(|| ProcessEntry {
                name: process.name,
                usage: 0.0,
                memory_bytes: 0,
                process_count: 0,
            });
        entry.usage += used_ms as f64 / capacity_ms;
        entry.memory_bytes = entry.memory_bytes.saturating_add(process.memory_bytes);
        entry.process_count += 1;
    }
    let mut entries: Vec<ProcessEntry> = apps.into_values().collect();
    for entry in &mut entries {
        entry.usage = entry.usage.clamp(0.0, 1.0);
    }
    entries.sort_by(|a, b| {
        b.usage
            .total_cmp(&a.usage)
            .then_with(|| b.memory_bytes.cmp(&a.memory_bytes))
            .then_with(|| a.name.cmp(&b.name))
    });
    entries.truncate(MAX_ENTRIES);
    ProcessList { entries, partial }
}

/// The app a process belongs to: its outermost macOS bundle, or its own name
/// without the Windows extension.
fn app_name(name: &str, exe: Option<&Path>) -> String {
    let bundle = exe.and_then(|exe| {
        exe.components().find_map(|part| match part {
            Component::Normal(part) => part.to_str()?.strip_suffix(".app").map(str::to_owned),
            _ => None,
        })
    });
    if let Some(bundle) = bundle {
        return bundle;
    }
    let file = exe
        .and_then(Path::file_name)
        .and_then(|file| file.to_str())
        .unwrap_or_default();
    let full = if name.len() >= LINUX_NAME_LIMIT && file.starts_with(name) {
        file
    } else {
        name
    };
    match full
        .len()
        .checked_sub(4)
        .and_then(|at| full.split_at_checked(at))
    {
        Some((stem, extension)) if !stem.is_empty() && extension.eq_ignore_ascii_case(".exe") => {
            stem.to_owned()
        }
        _ => full.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: u32, name: &str, cpu_ms: u64, memory_bytes: u64) -> Observed {
        Observed {
            pid,
            started: 1,
            name: name.to_owned(),
            cpu_ms,
            memory_bytes,
        }
    }

    #[test]
    fn helpers_fold_into_the_app_that_owns_them() {
        let helper = Path::new(
            "/Applications/Google Chrome.app/Contents/Frameworks/Helper.app/Contents/MacOS/Helper",
        );
        assert_eq!(app_name("Helper", Some(helper)), "Google Chrome");
        assert_eq!(app_name("chrome.exe", None), "chrome");
        assert_eq!(app_name("Setup.EXE", None), "Setup");
        assert_eq!(
            app_name("mysqld", Some(Path::new("/usr/bin/mysqld"))),
            "mysqld"
        );
        assert_eq!(
            app_name(
                "gnome-terminal-",
                Some(Path::new("/usr/libexec/gnome-terminal-server"))
            ),
            "gnome-terminal-server"
        );
        assert_eq!(app_name("é", None), "é");
    }

    #[test]
    fn usage_is_a_share_of_the_whole_processor() {
        let start = Instant::now();
        let mut tracker = ProcessTracker::default();
        let first = vec![process(1, "app", 1_000, 10), process(2, "app", 0, 5)];
        assert_eq!(tracker.update(start, first, 4), Reading::Measuring);
        let next = vec![
            process(1, "app", 2_000, 10),
            process(2, "app", 1_000, 5),
            process(3, "idle", 90_000, 50),
        ];
        let Reading::Ready { value } = tracker.update(start + Duration::from_secs(1), next, 4)
        else {
            panic!("a second observation gives a reading");
        };
        assert_eq!(value.entries[0].name, "app");
        assert!((value.entries[0].usage - 0.5).abs() < 1e-9);
        assert_eq!(value.entries[0].memory_bytes, 15);
        assert_eq!(value.entries[0].process_count, 2);
        assert_eq!(value.entries[1].usage, 0.0);
    }

    #[test]
    fn a_reused_pid_does_not_inherit_processor_time() {
        let previous = HashMap::from([((7, 1), 100)]);
        let mut reused = process(7, "new", 900, 1);
        reused.started = 2;
        assert_eq!(rank(vec![reused], &previous, 1_000.0).entries[0].usage, 0.0);
    }

    #[test]
    fn a_process_the_system_hides_marks_the_list_partial() {
        let shown = || process(1, "app", 0, 10);
        let hidden = process(2, "MsMpEng", 0, 0);
        let rank = |observed| rank(observed, &HashMap::new(), 1.0).partial;
        assert!(!rank(vec![shown()]));
        assert_eq!(rank(vec![shown(), hidden]), REFUSED_READS_ARE_ZERO);
    }

    #[test]
    fn ties_keep_a_stable_order_and_the_list_stays_short() {
        let observed = ["f", "e", "d", "c", "b", "a"]
            .iter()
            .enumerate()
            .map(|(pid, name)| process(pid as u32 + 1, name, 0, 1))
            .collect();
        let names: Vec<_> = rank(observed, &HashMap::new(), 1.0)
            .entries
            .into_iter()
            .map(|entry| entry.name)
            .collect();
        assert_eq!(names, ["a", "b", "c", "d", "e"]);
    }
}
