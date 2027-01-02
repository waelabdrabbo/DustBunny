use super::Reading;
use serde::Serialize;
use std::collections::HashMap;
#[cfg(any(not(windows), test))]
use std::path::PathBuf;
use std::path::{Component, Path};
use std::time::{Duration, Instant};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, Signal, System};

pub(super) const MAX_ENTRIES: usize = 50;
const MAX_CHILDREN: usize = 25;
/// Linux keeps only this much of a process name.
const LINUX_NAME_LIMIT: usize = 15;

/// macOS and Windows list a process they refuse to describe with no processor
/// time and no memory; on Linux that is an ordinary kernel thread.
const REFUSED_READS_ARE_ZERO: bool = cfg!(any(target_os = "macos", windows));

/// One individual process belonging to an app group.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProcessChild {
    pub pid: u32,
    pub name: String,
    /// Share of the whole processor, from 0 to 1.
    pub usage: f64,
    pub memory_bytes: u64,
    pub exe_path: Option<String>,
}

/// One app with its helper processes folded in.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProcessEntry {
    pub pid: u32,
    pub name: String,
    pub app_path: Option<String>,
    pub exe_path: Option<String>,
    /// Share of the whole processor, from 0 to 1.
    pub usage: f64,
    pub memory_bytes: u64,
    /// Relative energy impact score (CPU core-percent + disk activity).
    pub power_impact: f64,
    pub disk_read_bytes_per_sec: f64,
    pub disk_write_bytes_per_sec: f64,
    /// Share of the busiest graphics engine, from 0 to 1; `None` where the
    /// system does not tell.
    pub graphics_usage: Option<f64>,
    /// Received and sent together; `None` where the system does not tell.
    pub network_bytes_per_sec: Option<f64>,
    pub process_count: usize,
    pub children: Vec<ProcessChild>,
}

impl ProcessEntry {
    pub fn disk_bytes_per_sec(&self) -> f64 {
        self.disk_read_bytes_per_sec + self.disk_write_bytes_per_sec
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProcessList {
    pub entries: Vec<ProcessEntry>,
    pub by_memory: Vec<ProcessEntry>,
    pub by_power: Vec<ProcessEntry>,
    pub by_disk: Vec<ProcessEntry>,
    /// Empty where the system tells no app's graphics use.
    pub by_graphics: Vec<ProcessEntry>,
    /// Empty where the system tells no app's network use.
    pub by_network: Vec<ProcessEntry>,
    /// The system refused to report on some processes.
    pub partial: bool,
}

/// What a process has used since it started.
#[derive(Clone, Copy, Debug, Default)]
struct Totals {
    cpu_ms: u64,
    disk_read_bytes: u64,
    disk_written_bytes: u64,
    network_bytes: Option<u64>,
}

#[derive(Clone, Debug)]
pub(super) struct Observed {
    pid: u32,
    started: u64,
    name: String,
    raw_name: String,
    app_path: Option<String>,
    exe_path: Option<String>,
    memory_bytes: u64,
    graphics: Option<f32>,
    totals: Totals,
}

/// A process the graphics counters leave out does not use graphics.
fn graphics_share(graphics: Option<&HashMap<u32, f32>>, pid: u32) -> Option<f32> {
    graphics.map(|shares| shares.get(&pid).copied().unwrap_or_default())
}

impl Observed {
    fn is_blank(&self) -> bool {
        self.totals.cpu_ms == 0 && self.memory_bytes == 0
    }
}

#[cfg(not(windows))]
pub(super) fn observe(system: &System, graphics: Option<&HashMap<u32, f32>>) -> Vec<Observed> {
    system
        .processes()
        .values()
        .filter(|process| process.pid().as_u32() != 0 && process.thread_kind().is_none())
        .map(|process| {
            let raw_name = process.name().to_string_lossy().into_owned();
            let exe = process.exe();
            let disk = process.disk_usage();
            Observed {
                pid: process.pid().as_u32(),
                started: process.start_time(),
                name: app_name(&raw_name, exe),
                raw_name,
                app_path: bundle_path(exe)
                    .or_else(|| exe.map(|p| p.to_string_lossy().into_owned())),
                exe_path: exe.map(|p| p.to_string_lossy().into_owned()),
                memory_bytes: process.memory(),
                graphics: graphics_share(graphics, process.pid().as_u32()),
                totals: Totals {
                    cpu_ms: process.accumulated_cpu_time(),
                    disk_read_bytes: disk.total_read_bytes,
                    disk_written_bytes: disk.total_written_bytes,
                    network_bytes: None,
                },
            }
        })
        .collect()
}

/// Reads every Windows process via `NtQuerySystemInformation(SystemProcessInformation)`
/// so protected/elevated processes (Hyper-V, Defender, hardened VM helpers, System)
/// report real CPU time, disk transfers and Private Working Set memory without administrator rights.
#[cfg(windows)]
pub(super) fn observe(system: &System, graphics: Option<&HashMap<u32, f32>>) -> Vec<Observed> {
    use windows_sys::Wdk::System::SystemInformation::{
        NtQuerySystemInformation, SystemProcessInformation,
    };
    use windows_sys::Win32::Foundation::{STATUS_INFO_LENGTH_MISMATCH, UNICODE_STRING};

    #[repr(C)]
    struct SystemProcessInfo {
        next_entry_offset: u32,
        number_of_threads: u32,
        working_set_private_size: i64,
        hard_fault_count: u32,
        number_of_threads_high_watermark: u32,
        cycle_time: u64,
        create_time: i64,
        user_time: i64,
        kernel_time: i64,
        image_name: UNICODE_STRING,
        base_priority: i32,
        unique_process_id: *mut core::ffi::c_void,
        inherited_from_unique_process_id: *mut core::ffi::c_void,
        handle_count: u32,
        session_id: u32,
        unique_process_key: usize,
        peak_virtual_size: usize,
        virtual_size: usize,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_page_count: usize,
        read_operation_count: i64,
        write_operation_count: i64,
        other_operation_count: i64,
        read_transfer_count: i64,
        write_transfer_count: i64,
    }

    let mut size: u32 = 512 * 1024;
    let mut buf: Vec<u8> = Vec::new();
    let ok = loop {
        buf.resize(size as usize, 0);
        let mut needed: u32 = 0;
        // SAFETY: `buf` is writable for `size` bytes and `needed` receives the required size.
        let status = unsafe {
            NtQuerySystemInformation(
                SystemProcessInformation,
                buf.as_mut_ptr().cast(),
                size,
                &raw mut needed,
            )
        };
        if status == STATUS_INFO_LENGTH_MISMATCH {
            size = needed.saturating_add(64 * 1024).max(size.saturating_mul(2));
            if size > 64 * 1024 * 1024 {
                break false;
            }
            continue;
        }
        break status >= 0;
    };
    if !ok {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut offset = 0usize;
    while offset + std::mem::size_of::<SystemProcessInfo>() <= buf.len() {
        // SAFETY: `offset` is bounded within `buf` and `SystemProcessInfo` is read unaligned.
        let info = unsafe {
            std::ptr::read_unaligned(buf.as_ptr().add(offset).cast::<SystemProcessInfo>())
        };
        let pid = info.unique_process_id as usize as u32;
        if pid != 0 {
            let raw_name = if !info.image_name.Buffer.is_null() && info.image_name.Length > 0 {
                let len = usize::from(info.image_name.Length) / 2;
                // SAFETY: `NtQuerySystemInformation` points `Buffer` inside `buf` for `Length` bytes.
                let slice = unsafe { std::slice::from_raw_parts(info.image_name.Buffer, len) };
                String::from_utf16_lossy(slice)
            } else if pid == 4 {
                "System".to_owned()
            } else {
                String::new()
            };
            let proc_info = system.process(Pid::from_u32(pid));
            let exe = proc_info.and_then(|p| p.exe());
            let cpu_100ns = info.user_time.max(0) as u64 + info.kernel_time.max(0) as u64;
            let private_ws = info.working_set_private_size.max(0) as u64;
            let memory_bytes = if private_ws > 0 {
                private_ws
            } else {
                info.working_set_size as u64
            };
            out.push(Observed {
                pid,
                started: info.create_time.max(0) as u64,
                name: app_name(&raw_name, exe),
                raw_name,
                app_path: exe.map(|p| p.to_string_lossy().into_owned()),
                exe_path: exe.map(|p| p.to_string_lossy().into_owned()),
                memory_bytes,
                graphics: graphics_share(graphics, pid),
                totals: Totals {
                    cpu_ms: cpu_100ns / 10_000,
                    disk_read_bytes: info.read_transfer_count.max(0) as u64,
                    disk_written_bytes: info.write_transfer_count.max(0) as u64,
                    network_bytes: network_bytes(pid),
                },
            });
        }
        if info.next_entry_offset == 0 {
            break;
        }
        offset = match offset.checked_add(info.next_entry_offset as usize) {
            Some(next) if next > offset => next,
            _ => break,
        };
    }
    out
}

/// The bytes a process has received and sent, loopback left out, from the
/// counters Windows keeps to estimate its energy use. A standard user may read
/// them, but not for a service or another account's process.
#[cfg(windows)]
fn network_bytes(pid: u32) -> Option<u64> {
    use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, PROCESSINFOCLASS};
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, GetLastError};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    const PROCESS_ENERGY_VALUES: PROCESSINFOCLASS = 76;
    const NETWORK_TX_RX_BYTES: usize = 11;

    // SAFETY: the call takes no pointers, and a null handle is handled below.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        // The process ended after it was listed.
        // SAFETY: reads the calling thread's last error.
        let ended = unsafe { GetLastError() } == ERROR_INVALID_PARAMETER;
        return ended.then_some(0);
    }
    let mut values = [0u64; 128];
    let mut length = 0u32;
    // SAFETY: `values` is writable for the size passed, and `handle` is open.
    let status = unsafe {
        let status = NtQueryInformationProcess(
            handle,
            PROCESS_ENERGY_VALUES,
            values.as_mut_ptr().cast(),
            size_of_val(&values) as u32,
            &raw mut length,
        );
        CloseHandle(handle);
        status
    };
    (status >= 0 && length as usize >= (NETWORK_TX_RX_BYTES + 1) * size_of::<u64>())
        .then_some(values[NETWORK_TX_RX_BYTES])
}

struct Baseline {
    at: Instant,
    totals: HashMap<(u32, u64), Totals>,
}

/// Turns running totals into shares and rates between two observations. The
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
        let totals = observed
            .iter()
            .map(|process| ((process.pid, process.started), process.totals))
            .collect();
        let Some(previous) = self.baseline.replace(Baseline { at: now, totals }) else {
            return Reading::Measuring;
        };
        let elapsed_secs = now.duration_since(previous.at).as_secs_f64();
        let cores = cores.max(1);
        let capacity_ms = elapsed_secs * 1_000.0 * cores as f64;
        if capacity_ms <= 0.0 || elapsed_secs <= 0.0 {
            return Reading::Measuring;
        }
        Reading::Ready {
            value: rank(observed, &previous.totals, capacity_ms, elapsed_secs, cores),
        }
    }
}

fn rank(
    observed: Vec<Observed>,
    previous: &HashMap<(u32, u64), Totals>,
    capacity_ms: f64,
    elapsed_secs: f64,
    cores: usize,
) -> ProcessList {
    let partial = REFUSED_READS_ARE_ZERO && observed.iter().any(Observed::is_blank);
    let mut apps: HashMap<String, ProcessEntry> = HashMap::new();
    for process in observed {
        // A process first seen now has no interval of its own yet.
        let now = process.totals;
        let before = previous
            .get(&(process.pid, process.started))
            .copied()
            .unwrap_or(now);
        let used_ms = now.cpu_ms.saturating_sub(before.cpu_ms);
        let proc_usage = (used_ms as f64 / capacity_ms).clamp(0.0, 1.0);
        let per_second = |now: u64, before: u64| now.saturating_sub(before) as f64 / elapsed_secs;
        let network_bps = now
            .network_bytes
            .map(|bytes| per_second(bytes, before.network_bytes.unwrap_or(bytes)));
        let entry = apps
            .entry(process.name.clone())
            .or_insert_with(|| ProcessEntry {
                pid: process.pid,
                name: process.name.clone(),
                app_path: process.app_path.clone(),
                exe_path: process.exe_path.clone(),
                usage: 0.0,
                memory_bytes: 0,
                power_impact: 0.0,
                disk_read_bytes_per_sec: 0.0,
                disk_write_bytes_per_sec: 0.0,
                graphics_usage: Some(0.0),
                network_bytes_per_sec: Some(0.0),
                process_count: 0,
                children: Vec::new(),
            });
        if entry.app_path.is_none() && process.app_path.is_some() {
            entry.app_path = process.app_path.clone();
        }
        if entry.exe_path.is_none() && process.exe_path.is_some() {
            entry.exe_path = process.exe_path.clone();
        }
        entry.usage += proc_usage;
        entry.memory_bytes = entry.memory_bytes.saturating_add(process.memory_bytes);
        entry.disk_read_bytes_per_sec += per_second(now.disk_read_bytes, before.disk_read_bytes);
        entry.disk_write_bytes_per_sec +=
            per_second(now.disk_written_bytes, before.disk_written_bytes);
        entry.graphics_usage = entry
            .graphics_usage
            .zip(process.graphics)
            .map(|(sum, share)| (sum + f64::from(share)).min(1.0));
        // One process the system hides would make the app's sum too low.
        entry.network_bytes_per_sec = entry
            .network_bytes_per_sec
            .zip(network_bps)
            .map(|(sum, rate)| sum + rate);
        entry.process_count += 1;
        entry.children.push(ProcessChild {
            pid: process.pid,
            name: process.raw_name,
            usage: proc_usage,
            memory_bytes: process.memory_bytes,
            exe_path: process.exe_path,
        });
    }
    let mut entries: Vec<ProcessEntry> = apps.into_values().collect();
    for entry in &mut entries {
        entry.usage = entry.usage.clamp(0.0, 1.0);
        let io_impact = (entry.disk_bytes_per_sec() / (10.0 * 1024.0 * 1024.0)).min(25.0);
        entry.power_impact = entry.usage * cores as f64 * 100.0 + io_impact;
        entry.children.sort_by(|a, b| {
            b.usage
                .total_cmp(&a.usage)
                .then_with(|| b.memory_bytes.cmp(&a.memory_bytes))
                .then_with(|| a.pid.cmp(&b.pid))
        });
        if let Some(lead) = entry.children.first() {
            entry.pid = lead.pid;
            if lead.exe_path.is_some() {
                entry.exe_path = lead.exe_path.clone();
            }
        }
        entry.children.truncate(MAX_CHILDREN);
    }

    let mut by_memory = entries.clone();
    let mut by_power = entries.clone();
    let by_disk = busiest(&entries, ProcessEntry::disk_bytes_per_sec);
    let by_graphics = busiest_known(&entries, |entry| entry.graphics_usage);
    let by_network = busiest_known(&entries, |entry| entry.network_bytes_per_sec);

    entries.sort_by(|a, b| {
        b.usage
            .total_cmp(&a.usage)
            .then_with(|| b.memory_bytes.cmp(&a.memory_bytes))
            .then_with(|| a.name.cmp(&b.name))
    });
    entries.truncate(MAX_ENTRIES);

    by_memory.sort_by(|a, b| {
        b.memory_bytes
            .cmp(&a.memory_bytes)
            .then_with(|| b.usage.total_cmp(&a.usage))
            .then_with(|| a.name.cmp(&b.name))
    });
    by_memory.truncate(MAX_ENTRIES);

    by_power.sort_by(|a, b| {
        b.power_impact
            .total_cmp(&a.power_impact)
            .then_with(|| b.usage.total_cmp(&a.usage))
            .then_with(|| a.name.cmp(&b.name))
    });
    by_power.truncate(MAX_ENTRIES);

    ProcessList {
        entries,
        by_memory,
        by_power,
        by_disk,
        by_graphics,
        by_network,
        partial,
    }
}

/// The entries with the highest rates first.
fn busiest(entries: &[ProcessEntry], rate: impl Fn(&ProcessEntry) -> f64) -> Vec<ProcessEntry> {
    let mut ranked = entries.to_vec();
    ranked.sort_by(|a, b| {
        rate(b)
            .total_cmp(&rate(a))
            .then_with(|| b.usage.total_cmp(&a.usage))
            .then_with(|| a.name.cmp(&b.name))
    });
    ranked.truncate(MAX_ENTRIES);
    ranked
}

/// The same for a rate not every entry has, or nothing when none has it.
fn busiest_known(
    entries: &[ProcessEntry],
    rate: impl Fn(&ProcessEntry) -> Option<f64>,
) -> Vec<ProcessEntry> {
    if entries.iter().all(|entry| rate(entry).is_none()) {
        return Vec::new();
    }
    busiest(entries, |entry| rate(entry).unwrap_or(-1.0))
}

/// The outermost `.app` bundle path on macOS, if the executable lives inside one.
#[cfg(any(not(windows), test))]
fn bundle_path(exe: Option<&Path>) -> Option<String> {
    let exe = exe?;
    let mut prefix = PathBuf::new();
    for part in exe.components() {
        prefix.push(part.as_os_str());
        if let Component::Normal(segment) = part
            && segment.to_str().is_some_and(|s| s.ends_with(".app"))
        {
            return Some(prefix.to_string_lossy().into_owned());
        }
    }
    None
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

/// Sends a graceful termination signal (`force = false`) or immediate kill
/// (`force = true`) to the given PIDs, refusing system PIDs (0, 1) and this
/// process itself.
pub fn signal_processes(pids: &[u32], force: bool) -> Result<usize, String> {
    let self_pid = std::process::id();
    let targets: Vec<Pid> = pids
        .iter()
        .copied()
        .filter(|&pid| pid > 1 && pid != self_pid)
        .map(Pid::from_u32)
        .collect();
    if targets.is_empty() {
        return Err("Refusing to terminate a protected or current process.".to_owned());
    }
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&targets),
        true,
        ProcessRefreshKind::nothing(),
    );
    let signal = if force { Signal::Kill } else { Signal::Term };
    let mut signaled = 0usize;
    let mut found = 0usize;
    for pid in targets {
        if let Some(process) = system.process(pid) {
            found += 1;
            let sent = process
                .kill_with(signal)
                .unwrap_or_else(|| force && process.kill());
            if sent {
                signaled += 1;
            }
        }
    }
    if signaled > 0 {
        Ok(signaled)
    } else if found == 0 {
        Err("The process is no longer running.".to_owned())
    } else {
        Err("Permission denied while signalling this process.".to_owned())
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
            raw_name: name.to_owned(),
            app_path: None,
            exe_path: None,
            memory_bytes,
            graphics: None,
            totals: used(cpu_ms),
        }
    }

    fn used(cpu_ms: u64) -> Totals {
        Totals {
            cpu_ms,
            ..Totals::default()
        }
    }

    #[test]
    fn disk_and_network_rates_cover_the_time_between_observations() {
        let start = Instant::now();
        let moved = |pid, name, disk, network| {
            let mut process = process(pid, name, 0, 1);
            process.totals.disk_read_bytes = disk;
            process.totals.disk_written_bytes = disk;
            process.totals.network_bytes = network;
            process
        };
        let mut tracker = ProcessTracker::default();
        let first = vec![
            moved(1, "browser", 500, Some(1_000)),
            moved(2, "browser", 0, Some(0)),
            moved(3, "service", 0, Some(0)),
            moved(4, "service", 0, None),
        ];
        assert_eq!(tracker.update(start, first, 1), Reading::Measuring);
        let next = vec![
            moved(1, "browser", 600, Some(5_000)),
            moved(2, "browser", 0, Some(2_000)),
            moved(3, "service", 4_000, Some(9_000)),
            moved(4, "service", 0, None),
            moved(5, "new", 70_000, Some(70_000)),
        ];
        let Reading::Ready { value } = tracker.update(start + Duration::from_secs(2), next, 1)
        else {
            panic!("a second observation gives a reading");
        };
        let shown = |entries: &[ProcessEntry]| -> Vec<_> {
            entries
                .iter()
                .map(|it| {
                    (
                        it.name.clone(),
                        it.disk_bytes_per_sec(),
                        it.network_bytes_per_sec,
                    )
                })
                .collect()
        };
        let browser = ("browser".to_owned(), 100.0, Some(3_000.0));
        let service = ("service".to_owned(), 4_000.0, None);
        let new = ("new".to_owned(), 0.0, Some(0.0));
        assert_eq!(
            shown(&value.by_disk),
            [service.clone(), browser.clone(), new.clone()]
        );
        assert_eq!(shown(&value.by_network), [browser, new, service]);
    }

    #[test]
    fn graphics_use_adds_up_over_an_app() {
        let shares = HashMap::from([(1, 0.25), (2, 0.5), (3, 0.5)]);
        let drawn = |pid, name| {
            let mut process = process(pid, name, 0, 1);
            process.graphics = graphics_share(Some(&shares), pid);
            process
        };
        let observed = vec![
            drawn(1, "editor"),
            drawn(2, "game"),
            drawn(3, "game"),
            drawn(4, "idle"),
        ];
        let ranked = rank(observed, &HashMap::new(), 1.0, 1.0, 1);
        let shown: Vec<_> = ranked
            .by_graphics
            .iter()
            .map(|entry| (entry.name.as_str(), entry.graphics_usage))
            .collect();
        assert_eq!(
            shown,
            [
                ("game", Some(1.0)),
                ("editor", Some(0.25)),
                ("idle", Some(0.0))
            ]
        );
    }

    #[test]
    fn no_ranking_where_the_system_tells_nothing() {
        let ranked = rank(vec![process(1, "app", 0, 1)], &HashMap::new(), 1.0, 1.0, 1);
        assert!(ranked.by_network.is_empty());
        assert!(ranked.by_graphics.is_empty());
        assert_eq!(ranked.by_disk.len(), 1);
    }

    #[test]
    fn helpers_fold_into_the_app_that_owns_them() {
        let helper = Path::new(
            "/Applications/Google Chrome.app/Contents/Frameworks/Helper.app/Contents/MacOS/Helper",
        );
        assert_eq!(app_name("Helper", Some(helper)), "Google Chrome");
        assert_eq!(
            bundle_path(Some(helper)).map(PathBuf::from),
            Some(PathBuf::from("/Applications").join("Google Chrome.app"))
        );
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
        assert_eq!(value.entries[0].pid, 1);
        assert!((value.entries[0].usage - 0.5).abs() < 1e-9);
        assert!((value.entries[0].power_impact - 200.0).abs() < 1e-6);
        assert_eq!(value.entries[0].memory_bytes, 15);
        assert_eq!(value.entries[0].process_count, 2);
        assert_eq!(value.entries[0].children.len(), 2);
        assert_eq!(value.entries[1].usage, 0.0);
    }

    #[test]
    fn a_reused_pid_does_not_inherit_processor_time() {
        let previous = HashMap::from([((7, 1), used(100))]);
        let mut reused = process(7, "new", 900, 1);
        reused.started = 2;
        assert_eq!(
            rank(vec![reused], &previous, 1_000.0, 1.0, 1).entries[0].usage,
            0.0
        );
    }

    #[test]
    fn a_process_the_system_hides_marks_the_list_partial() {
        let shown = || process(1, "app", 0, 10);
        let hidden = process(2, "MsMpEng", 0, 0);
        let rank = |observed| rank(observed, &HashMap::new(), 1.0, 1.0, 1).partial;
        assert!(!rank(vec![shown()]));
        assert_eq!(rank(vec![shown(), hidden]), REFUSED_READS_ARE_ZERO);
    }

    #[test]
    fn ties_keep_a_stable_order_and_the_list_stays_capped() {
        let observed = (0..60)
            .map(|index| process(index as u32 + 1, &format!("app-{index:02}"), 0, 1))
            .collect();
        let ranked = rank(observed, &HashMap::new(), 1.0, 1.0, 1);
        assert_eq!(ranked.entries.len(), MAX_ENTRIES);
        assert_eq!(ranked.entries[0].name, "app-00");
    }

    #[test]
    fn memory_ranking_keeps_large_idle_apps() {
        let mut previous = HashMap::new();
        let mut observed = Vec::new();
        for index in 1..=55u32 {
            previous.insert((index, 1), used(0));
            observed.push(process(
                index,
                &format!("busy-{index:02}"),
                100 + index as u64,
                10,
            ));
        }
        previous.insert((99, 1), used(0));
        observed.push(process(99, "heavy-idle", 0, 9_000));
        let ranked = rank(observed, &previous, 10_000.0, 1.0, 4);
        assert!(
            !ranked
                .entries
                .iter()
                .any(|entry| entry.name == "heavy-idle")
        );
        assert_eq!(ranked.by_memory[0].name, "heavy-idle");
        assert_eq!(ranked.by_memory.len(), MAX_ENTRIES);
    }

    #[test]
    fn refuses_to_signal_protected_or_self_pids() {
        assert!(signal_processes(&[0, 1], false).is_err());
        assert!(signal_processes(&[std::process::id()], true).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn windows_observe_reads_self_and_system_processes() {
        let system = System::new();
        let observed = observe(&system, None);
        let me = observed
            .iter()
            .find(|p| p.pid == std::process::id())
            .expect("current process must be listed");
        assert!(me.memory_bytes > 0);
        assert!(me.totals.network_bytes.is_some());
        assert!(me.totals.disk_read_bytes > 0);
        if let Some(sys) = observed.iter().find(|p| p.pid == 4) {
            assert!(sys.totals.cpu_ms > 0 || sys.memory_bytes > 0);
        }
    }
}
