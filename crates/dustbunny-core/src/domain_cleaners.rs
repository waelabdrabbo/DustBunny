//! Domain-specific junk cleaners:
//! - Profile-aware Browser Cleaner (Safari, Chrome, Arc, Brave, Edge, Firefox)
//!   including SQLite VACUUM and running-browser guards
//! - Mail, Messages & Chat attachment / media caches
//! - iOS / iPadOS Device Backups (`MobileSync/Backup`)
//! - Opt-in Scoped System-Wide Cleanup with strict allowlist validation

use crate::apps::AppSizeCache;
use crate::cleanup::{
    CleanupCategory, CleanupFailure, CleanupPlan, CleanupPlanItem, SafetyLevel,
    delete_paths_permanently, trash_paths, validate_path_for_cleanup_with_protected,
};
use crate::error::{Error, Result};
use crate::store::{decode_path, encode_path};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::Read as _;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DomainKind {
    Browser,
    Messaging,
    IosBackup,
    SystemWide,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DomainActionKind {
    DeletePath,
    SqliteVacuum,
    ElevatedDelete,
    ElevatedJournalVacuum,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DomainItemMetadata {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub freelist_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ios_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_backup_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub udid: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DomainCleanerItem {
    pub id: String,
    pub domain: DomainKind,
    pub group: String,
    pub label: String,
    pub detail: String,
    pub path: String,
    pub path_b64: String,
    pub bytes: u64,
    pub safety: SafetyLevel,
    pub action: DomainActionKind,
    pub requires_elevation: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked_by_running_app: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<DomainItemMetadata>,
    /// Set while `bytes` is the last known size (or 0 when there is none)
    /// and a background pass is still measuring the path.
    #[serde(default)]
    pub sizes_pending: bool,
    /// Smallest measured size worth listing; a background pass drops the
    /// item when the path turns out smaller.
    #[serde(skip)]
    pub min_bytes: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DomainCleanerScan {
    pub items: Vec<DomainCleanerItem>,
    pub total_bytes: u64,
    pub running_browsers: Vec<String>,
    pub scanned_at: String,
    /// Set while any item still waits for its size.
    #[serde(default)]
    pub sizes_pending: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DomainCleanSelection {
    pub path_b64: String,
    pub action: DomainActionKind,
    pub domain: DomainKind,
    #[serde(default)]
    pub browser_name: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DomainCleanResult {
    pub cleaned: usize,
    pub failed: usize,
    pub bytes_reclaimed: u64,
    pub errors: Vec<CleanupFailure>,
    pub finished_at: String,
}

#[derive(Clone, Debug)]
pub struct DomainEnvironment {
    pub home_dir: PathBuf,
    pub system_library_caches: Option<PathBuf>,
    pub private_var_folders: Option<PathBuf>,
    pub windows_root: Option<PathBuf>,
    pub linux_apt_archives: Option<PathBuf>,
    pub linux_journal_dir: Option<PathBuf>,
    pub running_processes: HashSet<String>,
}

impl DomainEnvironment {
    pub fn current() -> Self {
        let home_dir = crate::volumes::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let running_processes = detect_running_process_names();
        Self {
            home_dir,
            system_library_caches: if cfg!(target_os = "macos") {
                Some(PathBuf::from("/Library/Caches"))
            } else {
                None
            },
            private_var_folders: if cfg!(target_os = "macos") {
                Some(PathBuf::from("/private/var/folders"))
            } else {
                None
            },
            windows_root: if cfg!(target_os = "windows") {
                Some(PathBuf::from(
                    std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_owned()),
                ))
            } else {
                None
            },
            linux_apt_archives: if cfg!(target_os = "linux") {
                Some(PathBuf::from("/var/cache/apt/archives"))
            } else {
                None
            },
            linux_journal_dir: if cfg!(target_os = "linux") {
                Some(PathBuf::from("/var/log/journal"))
            } else {
                None
            },
            running_processes,
        }
    }
}

/// Full scan that measures every candidate before returning.
pub fn scan_domain_cleaners(include_system_wide: bool) -> DomainCleanerScan {
    let env = DomainEnvironment::current();
    scan_domain_cleaners_in(&env, include_system_wide)
}

pub fn scan_domain_cleaners_in(
    env: &DomainEnvironment,
    include_system_wide: bool,
) -> DomainCleanerScan {
    collect_items(env, include_system_wide, &mut Sizer::measure_now())
}

/// A scan that skips walking folders: sizes come from `cache` when the folder
/// is unchanged, and every other path is listed in `pending_paths` with its
/// last known size so [`finish_domain_sizes`] can measure it in the
/// background.
#[derive(Clone, Debug)]
pub struct FastDomainScan {
    pub scan: DomainCleanerScan,
    pub pending_paths: Vec<PathBuf>,
}

pub fn scan_domain_cleaners_fast(
    include_system_wide: bool,
    cache: &AppSizeCache,
    force: bool,
) -> FastDomainScan {
    let env = DomainEnvironment::current();
    scan_domain_cleaners_fast_in(&env, include_system_wide, cache, force)
}

/// [`scan_domain_cleaners_fast`] for a given environment. With `force`, every
/// path is measured again even when its cached size is still valid.
pub fn scan_domain_cleaners_fast_in(
    env: &DomainEnvironment,
    include_system_wide: bool,
    cache: &AppSizeCache,
    force: bool,
) -> FastDomainScan {
    let mut sizer = Sizer::from_cache(cache, force);
    let scan = collect_items(env, include_system_wide, &mut sizer);
    FastDomainScan {
        scan,
        pending_paths: sizer.pending,
    }
}

/// Measure the paths a fast scan left pending, record them in `cache`, and
/// settle `scan`: items get their real size, and items that turn out too
/// small to list are dropped.
pub fn finish_domain_sizes(
    scan: &mut DomainCleanerScan,
    pending_paths: &[PathBuf],
    cache: &mut AppSizeCache,
) {
    let measured = crate::runtimes::map_bounded(pending_paths, |path| dir_or_file_size(path));
    let mut by_path = std::collections::HashMap::with_capacity(pending_paths.len());
    for (path, bytes) in pending_paths.iter().zip(measured) {
        cache.insert(path, bytes);
        by_path.insert(path.display().to_string(), bytes);
    }
    scan.items.retain_mut(|item| {
        if !item.sizes_pending {
            return true;
        }
        let Some(&bytes) = by_path.get(&item.path) else {
            return true;
        };
        item.bytes = bytes;
        item.sizes_pending = false;
        bytes >= item.min_bytes
    });
    settle_scan(scan);
}

fn collect_items(
    env: &DomainEnvironment,
    include_system_wide: bool,
    sizer: &mut Sizer<'_>,
) -> DomainCleanerScan {
    let mut items = Vec::new();
    let running_browsers = detect_running_browsers(&env.running_processes);

    scan_browsers(env, &running_browsers, sizer, &mut items);
    scan_messaging_and_mail(env, sizer, &mut items);
    scan_ios_backups(env, sizer, &mut items);
    if include_system_wide {
        scan_system_wide(env, sizer, &mut items);
    }

    let mut scan = DomainCleanerScan {
        items,
        total_bytes: 0,
        running_browsers: running_browsers.into_iter().collect(),
        scanned_at: crate::now_rfc3339(),
        sizes_pending: false,
    };
    settle_scan(&mut scan);
    scan
}

/// Re-sort a scan by size and bring its totals in line with its items.
fn settle_scan(scan: &mut DomainCleanerScan) {
    scan.items.sort_by(|left, right| {
        right
            .bytes
            .cmp(&left.bytes)
            .then_with(|| left.group.cmp(&right.group))
            .then_with(|| left.label.cmp(&right.label))
    });
    scan.total_bytes = scan.items.iter().map(|item| item.bytes).sum();
    scan.sizes_pending = scan.items.iter().any(|item| item.sizes_pending);
}

/// Decides how a scan learns a path's size: by walking it now, or from the
/// cache with a background walk queued.
struct Sizer<'a> {
    cache: Option<&'a AppSizeCache>,
    force: bool,
    pending: Vec<PathBuf>,
}

impl<'a> Sizer<'a> {
    fn measure_now() -> Self {
        Self {
            cache: None,
            force: false,
            pending: Vec::new(),
        }
    }

    fn from_cache(cache: &'a AppSizeCache, force: bool) -> Self {
        Self {
            cache: Some(cache),
            force,
            pending: Vec::new(),
        }
    }

    /// The size to list for `path` and whether it is still pending, or
    /// `None` when a measured size is below `min_bytes`. A pending path is
    /// listed with its last known size until the background pass settles it.
    fn measure(&mut self, path: &Path, min_bytes: u64) -> Option<(u64, bool)> {
        let Some(cache) = self.cache else {
            let bytes = dir_or_file_size(path);
            return (bytes >= min_bytes).then_some((bytes, false));
        };
        if !self.force
            && let Some(bytes) = cache.get(path)
        {
            return (bytes >= min_bytes).then_some((bytes, false));
        }
        self.pending.push(path.to_path_buf());
        Some((cache.last_known(path).unwrap_or(0), true))
    }
}

impl DomainCleanerItem {
    fn sized(mut self, sizes_pending: bool, min_bytes: u64) -> Self {
        self.sizes_pending = sizes_pending;
        self.min_bytes = min_bytes;
        self
    }
}

fn detect_running_process_names() -> HashSet<String> {
    let mut sys = sysinfo::System::new();
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    sys.processes()
        .values()
        .map(|proc_info| proc_info.name().to_string_lossy().to_ascii_lowercase())
        .collect()
}

fn detect_running_browsers(procs: &HashSet<String>) -> HashSet<String> {
    let mut running = HashSet::new();
    let specs: &[(&str, &[&str])] = &[
        ("Safari", &["safari"]),
        ("Google Chrome", &["google chrome", "chrome", "chrome.exe"]),
        ("Arc", &["arc", "arc.exe"]),
        ("Brave", &["brave browser", "brave", "brave.exe"]),
        (
            "Microsoft Edge",
            &["microsoft edge", "msedge", "msedge.exe"],
        ),
        ("Firefox", &["firefox", "firefox-bin", "firefox.exe"]),
    ];
    for (label, needles) in specs {
        if procs.iter().any(|p| {
            needles
                .iter()
                .any(|n| p == *n || p.starts_with(&format!("{n} ")))
        }) {
            running.insert((*label).to_owned());
        }
    }
    running
}

fn scan_browsers(
    env: &DomainEnvironment,
    running_browsers: &HashSet<String>,
    sizer: &mut Sizer<'_>,
    out: &mut Vec<DomainCleanerItem>,
) {
    let home = &env.home_dir;
    let running_guard = |browser: &str| -> Option<String> {
        if running_browsers.contains(browser) {
            Some(browser.to_owned())
        } else {
            None
        }
    };

    // Safari (macOS)
    let safari_targets: &[(&str, PathBuf, SafetyLevel, &str)] = &[
        (
            "Safari Cache",
            home.join("Library/Caches/com.apple.Safari"),
            SafetyLevel::Safe,
            "Cached web assets and page previews.",
        ),
        (
            "Safari WebKit Cache",
            home.join("Library/Containers/com.apple.Safari/Data/Library/Caches"),
            SafetyLevel::Safe,
            "Sandboxed WebKit network cache.",
        ),
        (
            "Safari Cookies",
            home.join("Library/Containers/com.apple.Safari/Data/Library/Cookies"),
            SafetyLevel::Risky,
            "Site cookies and login sessions.",
        ),
        (
            "Safari Website Data (IndexedDB & Service Workers)",
            home.join("Library/Safari/Databases"),
            SafetyLevel::Review,
            "Offline site databases and local storage.",
        ),
    ];
    for (label, path, safety, detail) in safari_targets {
        if path.exists()
            && let Some((bytes, pending)) = sizer.measure(path, 1)
        {
            out.push(
                make_browser_item(
                    "Safari",
                    "Default",
                    label,
                    detail,
                    path,
                    bytes,
                    *safety,
                    DomainActionKind::DeletePath,
                    running_guard("Safari"),
                    None,
                )
                .sized(pending, 1),
            );
        }
    }
    let safari_history = home.join("Library/Safari/History.db");
    if let Some(freelist) = sqlite_freelist_bytes(&safari_history)
        && freelist >= 4096
    {
        out.push(make_browser_item(
            "Safari",
            "Default",
            "Compact History database (SQLite VACUUM)",
            "Reclaims unused freelist pages without deleting browsing history.",
            &safari_history,
            freelist,
            SafetyLevel::Safe,
            DomainActionKind::SqliteVacuum,
            running_guard("Safari"),
            Some(freelist),
        ));
    }

    // Chromium-family browsers across macOS, Linux, and Windows
    let chromium_roots: Vec<(&str, Vec<PathBuf>, Vec<PathBuf>)> = vec![
        (
            "Google Chrome",
            vec![
                home.join("Library/Application Support/Google/Chrome"),
                home.join(".config/google-chrome"),
                home.join("AppData/Local/Google/Chrome/User Data"),
            ],
            vec![
                home.join("Library/Caches/Google/Chrome"),
                home.join(".cache/google-chrome"),
            ],
        ),
        (
            "Arc",
            vec![
                home.join("Library/Application Support/Arc/User Data"),
                home.join("AppData/Local/Packages/TheBrowserCompany.Arc_ttt1ap7aakyb4/LocalCache/Local/Arc/User Data"),
            ],
            vec![home.join("Library/Caches/company.thebrowser.Browser")],
        ),
        (
            "Brave",
            vec![
                home.join("Library/Application Support/BraveSoftware/Brave-Browser"),
                home.join(".config/BraveSoftware/Brave-Browser"),
                home.join("AppData/Local/BraveSoftware/Brave-Browser/User Data"),
            ],
            vec![
                home.join("Library/Caches/BraveSoftware/Brave-Browser"),
                home.join(".cache/BraveSoftware/Brave-Browser"),
            ],
        ),
        (
            "Microsoft Edge",
            vec![
                home.join("Library/Application Support/Microsoft Edge"),
                home.join(".config/microsoft-edge"),
                home.join("AppData/Local/Microsoft/Edge/User Data"),
            ],
            vec![
                home.join("Library/Caches/Microsoft Edge"),
                home.join(".cache/microsoft-edge"),
            ],
        ),
    ];

    for (browser, data_roots, cache_roots) in chromium_roots {
        let blocked = running_guard(browser);
        for cache_root in cache_roots {
            if !cache_root.is_dir() {
                continue;
            }
            for profile in chromium_profiles(&cache_root) {
                let profile_name = profile
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Default")
                    .to_owned();
                for sub in ["Cache", "Code Cache", "GPUCache"] {
                    let target = profile.join(sub);
                    if target.exists()
                        && let Some((bytes, pending)) = sizer.measure(&target, 1)
                    {
                        out.push(
                            make_browser_item(
                                browser,
                                &profile_name,
                                &format!("{sub} (System Cache)"),
                                "Cached scripts, images, and compiled shaders.",
                                &target,
                                bytes,
                                SafetyLevel::Safe,
                                DomainActionKind::DeletePath,
                                blocked.clone(),
                                None,
                            )
                            .sized(pending, 1),
                        );
                    }
                }
            }
        }

        for data_root in data_roots {
            if !data_root.is_dir() {
                continue;
            }
            for profile in chromium_profiles(&data_root) {
                let profile_name = profile
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Default")
                    .to_owned();
                let profile_targets: &[(&str, &str, SafetyLevel, &str)] = &[
                    (
                        "Cache",
                        "HTTP Cache",
                        SafetyLevel::Safe,
                        "Temporary cached web resources.",
                    ),
                    (
                        "Code Cache",
                        "JavaScript & WASM Code Cache",
                        SafetyLevel::Safe,
                        "Compiled script cache that regenerates automatically.",
                    ),
                    (
                        "GPUCache",
                        "GPU Shader Cache",
                        SafetyLevel::Safe,
                        "Compiled GPU pipeline cache.",
                    ),
                    (
                        "Service Worker",
                        "Service Workers",
                        SafetyLevel::Review,
                        "Offline web app workers and cached bundles.",
                    ),
                    (
                        "IndexedDB",
                        "IndexedDB Site Storage",
                        SafetyLevel::Review,
                        "Per-site structured databases; may reset offline web apps.",
                    ),
                    (
                        "Sessions",
                        "Open Tab Sessions",
                        SafetyLevel::Risky,
                        "Saved open tabs and window restore state.",
                    ),
                    (
                        "Cookies",
                        "Cookies",
                        SafetyLevel::Risky,
                        "Site cookies; clearing signs you out of websites.",
                    ),
                ];
                for (sub, label, safety, detail) in profile_targets {
                    let target = profile.join(sub);
                    if target.exists()
                        && let Some((bytes, pending)) = sizer.measure(&target, 1)
                    {
                        out.push(
                            make_browser_item(
                                browser,
                                &profile_name,
                                label,
                                detail,
                                &target,
                                bytes,
                                *safety,
                                DomainActionKind::DeletePath,
                                blocked.clone(),
                                None,
                            )
                            .sized(pending, 1),
                        );
                    }
                }
                for db_name in ["History", "Favicons", "Web Data"] {
                    let db_path = profile.join(db_name);
                    if let Some(freelist) = sqlite_freelist_bytes(&db_path)
                        && freelist >= 4096
                    {
                        out.push(make_browser_item(
                            browser,
                            &profile_name,
                            &format!("Compact {db_name} database (SQLite VACUUM)"),
                            "Reclaims empty SQLite pages without removing your data.",
                            &db_path,
                            freelist,
                            SafetyLevel::Safe,
                            DomainActionKind::SqliteVacuum,
                            blocked.clone(),
                            Some(freelist),
                        ));
                    }
                }
            }
        }
    }

    // Firefox profiles across macOS, Linux, and Windows
    let firefox_roots = [
        home.join("Library/Application Support/Firefox/Profiles"),
        home.join(".mozilla/firefox"),
        home.join("AppData/Roaming/Mozilla/Firefox/Profiles"),
    ];
    let firefox_cache_roots = [
        home.join("Library/Caches/Firefox/Profiles"),
        home.join(".cache/mozilla/firefox"),
        home.join("AppData/Local/Mozilla/Firefox/Profiles"),
    ];
    let ff_blocked = running_guard("Firefox");

    for root in firefox_cache_roots {
        if let Ok(entries) = std::fs::read_dir(&root) {
            for entry in entries.flatten() {
                let profile_dir = entry.path();
                if !profile_dir.is_dir() {
                    continue;
                }
                let profile_name = entry.file_name().to_string_lossy().into_owned();
                let cache2 = profile_dir.join("cache2");
                if cache2.exists()
                    && let Some((bytes, pending)) = sizer.measure(&cache2, 1)
                {
                    out.push(
                        make_browser_item(
                            "Firefox",
                            &profile_name,
                            "Disk Cache (cache2)",
                            "Cached web content that Firefox rebuilds automatically.",
                            &cache2,
                            bytes,
                            SafetyLevel::Safe,
                            DomainActionKind::DeletePath,
                            ff_blocked.clone(),
                            None,
                        )
                        .sized(pending, 1),
                    );
                }
            }
        }
    }

    for root in firefox_roots {
        if let Ok(entries) = std::fs::read_dir(&root) {
            for entry in entries.flatten() {
                let profile_dir = entry.path();
                if !profile_dir.is_dir() {
                    continue;
                }
                let profile_name = entry.file_name().to_string_lossy().into_owned();
                if !profile_dir.join("places.sqlite").is_file()
                    && !profile_dir.join("cookies.sqlite").is_file()
                    && !profile_dir.join("storage").is_dir()
                {
                    continue;
                }
                let targets: &[(&str, &str, SafetyLevel, &str)] = &[
                    (
                        "sessionstore-backups",
                        "Session Restore Backups",
                        SafetyLevel::Review,
                        "Previous tab session recovery files.",
                    ),
                    (
                        "storage/default",
                        "IndexedDB & Service Workers",
                        SafetyLevel::Review,
                        "Offline website databases and cached workers.",
                    ),
                    (
                        "cookies.sqlite",
                        "Cookies",
                        SafetyLevel::Risky,
                        "Site cookies; clearing signs you out of websites.",
                    ),
                ];
                for (sub, label, safety, detail) in targets {
                    let target = profile_dir.join(sub);
                    if target.exists()
                        && let Some((bytes, pending)) = sizer.measure(&target, 1)
                    {
                        out.push(
                            make_browser_item(
                                "Firefox",
                                &profile_name,
                                label,
                                detail,
                                &target,
                                bytes,
                                *safety,
                                DomainActionKind::DeletePath,
                                ff_blocked.clone(),
                                None,
                            )
                            .sized(pending, 1),
                        );
                    }
                }
                for db_name in ["places.sqlite", "favicons.sqlite"] {
                    let db_path = profile_dir.join(db_name);
                    if let Some(freelist) = sqlite_freelist_bytes(&db_path)
                        && freelist >= 4096
                    {
                        out.push(make_browser_item(
                            "Firefox",
                            &profile_name,
                            &format!("Compact {db_name} (SQLite VACUUM)"),
                            "Reclaims empty SQLite pages while preserving bookmarks and history.",
                            &db_path,
                            freelist,
                            SafetyLevel::Safe,
                            DomainActionKind::SqliteVacuum,
                            ff_blocked.clone(),
                            Some(freelist),
                        ));
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn make_browser_item(
    browser: &str,
    profile: &str,
    label: &str,
    detail: &str,
    path: &Path,
    bytes: u64,
    safety: SafetyLevel,
    action: DomainActionKind,
    blocked_by_running_app: Option<String>,
    freelist_bytes: Option<u64>,
) -> DomainCleanerItem {
    let path_b64 = encode_path(path);
    DomainCleanerItem {
        id: format!("browser:{browser}:{profile}:{label}:{path_b64}"),
        domain: DomainKind::Browser,
        group: format!("{browser} ({profile})"),
        label: label.to_owned(),
        detail: detail.to_owned(),
        path: path.display().to_string(),
        path_b64,
        bytes,
        safety,
        action,
        requires_elevation: false,
        blocked_by_running_app,
        metadata: Some(DomainItemMetadata {
            browser_name: Some(browser.to_owned()),
            profile_name: Some(profile.to_owned()),
            freelist_bytes,
            ..Default::default()
        }),
        sizes_pending: false,
        min_bytes: 0,
    }
}

fn chromium_profiles(root: &Path) -> Vec<PathBuf> {
    let mut profiles = Vec::new();
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == "Default" || name.starts_with("Profile ") || name == "Guest Profile" {
                profiles.push(path);
            }
        }
    }
    profiles.sort();
    profiles
}

fn scan_messaging_and_mail(
    env: &DomainEnvironment,
    sizer: &mut Sizer<'_>,
    out: &mut Vec<DomainCleanerItem>,
) {
    let home = &env.home_dir;
    let specs: &[(&str, &str, PathBuf, SafetyLevel, &str)] = &[
        (
            "Apple Mail",
            "Mail Downloads",
            home.join("Library/Containers/com.apple.mail/Data/Library/Mail Downloads"),
            SafetyLevel::Safe,
            "Local copies of email attachments opened from Mail; originals remain on the mail server.",
        ),
        (
            "Apple Mail",
            "Legacy Mail Downloads",
            home.join("Library/Mail Downloads"),
            SafetyLevel::Safe,
            "Cached email attachment downloads.",
        ),
        (
            "Apple Messages",
            "Messages Attachments",
            home.join("Library/Messages/Attachments"),
            SafetyLevel::Review,
            "Photos, videos, and files received in Messages. Back up anything you want to keep.",
        ),
        (
            "Slack",
            "Slack Media & Web Cache",
            home.join("Library/Application Support/Slack/Cache"),
            SafetyLevel::Safe,
            "Cached images and workspace assets downloaded by Slack.",
        ),
        (
            "Slack",
            "Slack Service Worker Cache",
            home.join("Library/Application Support/Slack/Service Worker/CacheStorage"),
            SafetyLevel::Safe,
            "Offline service-worker bundles for Slack.",
        ),
        (
            "Slack",
            "Slack Cache (Windows/Linux)",
            home.join("AppData/Roaming/Slack/Cache"),
            SafetyLevel::Safe,
            "Cached Slack media and web assets.",
        ),
        (
            "Discord",
            "Discord Media Cache",
            home.join("Library/Application Support/discord/Cache"),
            SafetyLevel::Safe,
            "Cached images, emojis, and embedded media from Discord channels.",
        ),
        (
            "Discord",
            "Discord Code Cache",
            home.join("Library/Application Support/discord/Code Cache"),
            SafetyLevel::Safe,
            "Compiled JavaScript cache for Discord.",
        ),
        (
            "Discord",
            "Discord Cache (Windows)",
            home.join("AppData/Roaming/discord/Cache"),
            SafetyLevel::Safe,
            "Cached Discord media assets.",
        ),
        (
            "Discord",
            "Discord Cache (Linux)",
            home.join(".config/discord/Cache"),
            SafetyLevel::Safe,
            "Cached Discord media assets.",
        ),
        (
            "Telegram",
            "Telegram Desktop Media Cache",
            home.join("Library/Application Support/Telegram Desktop/tdata/user_data"),
            SafetyLevel::Safe,
            "Locally cached Telegram photos, voice messages, and videos.",
        ),
        (
            "Telegram",
            "Telegram macOS Media Cache",
            home.join(
                "Library/Group Containers/6N38VWS5BX.ru.keepcoder.Telegram/account-0/postbox/media",
            ),
            SafetyLevel::Safe,
            "Cached media downloaded by Telegram for macOS.",
        ),
        (
            "WhatsApp",
            "WhatsApp Media Cache",
            home.join("Library/Group Containers/group.net.whatsapp.WhatsApp.shared/Message/Media"),
            SafetyLevel::Review,
            "Downloaded photos, videos, and documents from WhatsApp chats.",
        ),
        (
            "WhatsApp",
            "WhatsApp Web Cache",
            home.join("Library/Application Support/WhatsApp/Cache"),
            SafetyLevel::Safe,
            "Temporary media cache for WhatsApp Desktop.",
        ),
    ];

    for (group, label, path, safety, detail) in specs {
        if !path.exists() {
            continue;
        }
        let min_bytes = 1;
        let Some((bytes, sizes_pending)) = sizer.measure(path, min_bytes) else {
            continue;
        };
        let path_b64 = encode_path(path);
        out.push(DomainCleanerItem {
            id: format!("messaging:{group}:{label}:{path_b64}"),
            domain: DomainKind::Messaging,
            group: (*group).to_owned(),
            label: (*label).to_owned(),
            detail: (*detail).to_owned(),
            path: path.display().to_string(),
            path_b64,
            bytes,
            safety: *safety,
            action: DomainActionKind::DeletePath,
            requires_elevation: false,
            blocked_by_running_app: None,
            metadata: None,
            sizes_pending,
            min_bytes,
        });
    }
}

fn scan_ios_backups(
    env: &DomainEnvironment,
    sizer: &mut Sizer<'_>,
    out: &mut Vec<DomainCleanerItem>,
) {
    let home = &env.home_dir;
    let backup_roots = [
        home.join("Library/Application Support/MobileSync/Backup"),
        home.join("AppData/Roaming/Apple Computer/MobileSync/Backup"),
        home.join("Apple/MobileSync/Backup"),
    ];

    for root in backup_roots {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let backup_dir = entry.path();
            if !backup_dir.is_dir() {
                continue;
            }
            let udid = entry.file_name().to_string_lossy().into_owned();
            let info_plist = backup_dir.join("Info.plist");
            let meta = parse_ios_backup_info(&info_plist, &udid);
            let min_bytes = 1;
            let Some((bytes, sizes_pending)) = sizer.measure(&backup_dir, min_bytes) else {
                continue;
            };
            let device_name = meta
                .device_name
                .clone()
                .unwrap_or_else(|| format!("iOS Device ({udid})"));
            let mut subtitle_parts = Vec::new();
            if let Some(product) = &meta.product_name {
                subtitle_parts.push(product.clone());
            }
            if let Some(version) = &meta.ios_version {
                subtitle_parts.push(format!("iOS {version}"));
            }
            if let Some(date) = &meta.last_backup_date {
                subtitle_parts.push(format!("Last backup {date}"));
            }
            let detail = if subtitle_parts.is_empty() {
                format!("Local iOS/iPadOS backup ({udid}).")
            } else {
                subtitle_parts.join(" · ")
            };
            let path_b64 = encode_path(&backup_dir);
            out.push(DomainCleanerItem {
                id: format!("ios_backup:{udid}"),
                domain: DomainKind::IosBackup,
                group: "iOS / iPadOS Device Backups".to_owned(),
                label: device_name,
                detail,
                path: backup_dir.display().to_string(),
                path_b64,
                bytes,
                safety: SafetyLevel::Review,
                action: DomainActionKind::DeletePath,
                requires_elevation: false,
                blocked_by_running_app: None,
                metadata: Some(meta),
                sizes_pending,
                min_bytes,
            });
        }
    }
}

pub fn parse_ios_backup_info(info_plist: &Path, udid: &str) -> DomainItemMetadata {
    let mut meta = DomainItemMetadata {
        udid: Some(udid.to_owned()),
        ..Default::default()
    };
    let Ok(value) = plist::Value::from_file(info_plist) else {
        return meta;
    };
    let Some(dict) = value.as_dictionary() else {
        return meta;
    };
    meta.device_name = dict
        .get("Device Name")
        .and_then(|v| v.as_string())
        .map(str::to_owned);
    meta.product_name = dict
        .get("Product Name")
        .or_else(|| dict.get("Product Type"))
        .and_then(|v| v.as_string())
        .map(str::to_owned);
    meta.ios_version = dict
        .get("Product Version")
        .and_then(|v| v.as_string())
        .map(str::to_owned);
    meta.last_backup_date = dict.get("Last Backup Date").and_then(|v| {
        v.as_date()
            .map(|date| date.to_xml_format())
            .or_else(|| v.as_string().map(str::to_owned))
    });
    meta
}

fn scan_system_wide(
    env: &DomainEnvironment,
    sizer: &mut Sizer<'_>,
    out: &mut Vec<DomainCleanerItem>,
) {
    // macOS /Library/Caches (third-party subdirs only)
    if let Some(sys_caches) = &env.system_library_caches
        && let Ok(entries) = std::fs::read_dir(sys_caches)
    {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if is_apple_system_name(&name) {
                continue;
            }
            let min_bytes = 1024 * 1024;
            let Some((bytes, sizes_pending)) = sizer.measure(&path, min_bytes) else {
                continue;
            };
            let path_b64 = encode_path(&path);
            out.push(DomainCleanerItem {
                id: format!("sys:macos-cache:{path_b64}"),
                domain: DomainKind::SystemWide,
                group: "System-Wide Caches (Elevated)".to_owned(),
                label: format!("/Library/Caches/{name}"),
                detail: "Third-party system cache under /Library/Caches. Requires administrator confirmation.".to_owned(),
                path: path.display().to_string(),
                path_b64,
                bytes,
                safety: SafetyLevel::Review,
                action: DomainActionKind::ElevatedDelete,
                requires_elevation: true,
                blocked_by_running_app: None,
                metadata: None,
                sizes_pending,
                min_bytes,
            });
        }
    }

    // macOS /private/var/folders user cache (`C` dir)
    if let Some(var_folders) = &env.private_var_folders
        && let Ok(top) = std::fs::read_dir(var_folders)
    {
        for bucket in top.flatten() {
            let Ok(subs) = std::fs::read_dir(bucket.path()) else {
                continue;
            };
            for sub in subs.flatten() {
                let c_dir = sub.path().join("C");
                if !c_dir.is_dir() {
                    continue;
                }
                let min_bytes = 10 * 1024 * 1024;
                let Some((bytes, sizes_pending)) = sizer.measure(&c_dir, min_bytes) else {
                    continue;
                };
                let path_b64 = encode_path(&c_dir);
                out.push(DomainCleanerItem {
                    id: format!("sys:var-folders:{path_b64}"),
                    domain: DomainKind::SystemWide,
                    group: "System-Wide Caches (Elevated)".to_owned(),
                    label: format!("Per-user cache ({})", c_dir.display()),
                    detail: "macOS per-user temporary cache directory under /private/var/folders."
                        .to_owned(),
                    path: c_dir.display().to_string(),
                    path_b64,
                    bytes,
                    safety: SafetyLevel::Review,
                    action: DomainActionKind::ElevatedDelete,
                    requires_elevation: true,
                    blocked_by_running_app: None,
                    metadata: None,
                    sizes_pending,
                    min_bytes,
                });
            }
        }
    }

    // Windows C:\Windows\Temp and SoftwareDistribution\Download
    if let Some(win_root) = &env.windows_root {
        let win_targets = [
            (
                "Windows Temp Folder",
                win_root.join("Temp"),
                "System-wide temporary files in Windows\\Temp.",
            ),
            (
                "Windows Update Download Cache",
                win_root.join("SoftwareDistribution").join("Download"),
                "Downloaded Windows Update payloads that have already been installed.",
            ),
        ];
        for (label, path, detail) in win_targets {
            if !path.is_dir() {
                continue;
            }
            let min_bytes = 1;
            let Some((bytes, sizes_pending)) = sizer.measure(&path, min_bytes) else {
                continue;
            };
            let path_b64 = encode_path(&path);
            out.push(DomainCleanerItem {
                id: format!("sys:win:{label}"),
                domain: DomainKind::SystemWide,
                group: "System-Wide Caches (Elevated)".to_owned(),
                label: label.to_owned(),
                detail: detail.to_owned(),
                path: path.display().to_string(),
                path_b64,
                bytes,
                safety: SafetyLevel::Review,
                action: DomainActionKind::ElevatedDelete,
                requires_elevation: true,
                blocked_by_running_app: None,
                metadata: None,
                sizes_pending,
                min_bytes,
            });
        }
    }

    // Linux /var/cache/apt/archives and /var/log/journal
    if let Some(apt_dir) = &env.linux_apt_archives
        && apt_dir.is_dir()
    {
        let min_bytes = 1;
        if let Some((bytes, sizes_pending)) = sizer.measure(apt_dir, min_bytes) {
            let path_b64 = encode_path(apt_dir);
            out.push(DomainCleanerItem {
                id: "sys:linux:apt-archives".to_owned(),
                domain: DomainKind::SystemWide,
                group: "System-Wide Caches (Elevated)".to_owned(),
                label: "APT Package Cache (/var/cache/apt/archives)".to_owned(),
                detail: "Downloaded .deb packages cached by APT.".to_owned(),
                path: apt_dir.display().to_string(),
                path_b64,
                bytes,
                safety: SafetyLevel::Safe,
                action: DomainActionKind::ElevatedDelete,
                requires_elevation: true,
                blocked_by_running_app: None,
                metadata: None,
                sizes_pending,
                min_bytes,
            });
        }
    }
    if let Some(journal_dir) = &env.linux_journal_dir
        && journal_dir.is_dir()
    {
        let min_bytes = 1;
        if let Some((bytes, sizes_pending)) = sizer.measure(journal_dir, min_bytes) {
            let path_b64 = encode_path(journal_dir);
            out.push(DomainCleanerItem {
                id: "sys:linux:journald".to_owned(),
                domain: DomainKind::SystemWide,
                group: "System-Wide Caches (Elevated)".to_owned(),
                label: "systemd Journal Logs (vacuum older than 7 days)".to_owned(),
                detail: "Runs journalctl --vacuum-time=7d to trim archived system logs.".to_owned(),
                path: journal_dir.display().to_string(),
                path_b64,
                bytes,
                safety: SafetyLevel::Safe,
                action: DomainActionKind::ElevatedJournalVacuum,
                requires_elevation: true,
                blocked_by_running_app: None,
                metadata: None,
                sizes_pending,
                min_bytes,
            });
        }
    }
}

/// Inspect the 100-byte SQLite header to measure reclaimable freelist bytes
/// without opening a write lock on the database.
pub fn sqlite_freelist_bytes(path: &Path) -> Option<u64> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut header = [0u8; 100];
    file.read_exact(&mut header).ok()?;
    if &header[0..16] != b"SQLite format 3\0" {
        return None;
    }
    let raw_page_size = u16::from_be_bytes([header[16], header[17]]);
    let page_size: u64 = if raw_page_size == 1 {
        65_536
    } else {
        u64::from(raw_page_size)
    };
    let freelist_pages = u32::from_be_bytes([header[36], header[37], header[38], header[39]]);
    Some(page_size.saturating_mul(u64::from(freelist_pages)))
}

/// Strict allowlist for opt-in elevated system-wide cleanup targets.
pub fn is_allowed_system_wide_path(path: &Path) -> bool {
    // `..` resolves to a path the allowlist never named, so it never passes.
    if path
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return false;
    }
    let normalized = path.to_string_lossy();

    #[cfg(target_os = "macos")]
    {
        if let Ok(rel) = path.strip_prefix("/Library/Caches") {
            let mut comps = rel.components();
            if let Some(std::path::Component::Normal(first)) = comps.next() {
                let name = first.to_string_lossy();
                if !is_apple_system_name(&name) && comps.next().is_none() {
                    return true;
                }
            }
        }
        if let Ok(rel) = path.strip_prefix("/private/var/folders") {
            let parts: Vec<_> = rel.components().collect();
            if parts.len() == 3 && matches!(parts[2], std::path::Component::Normal(c) if c == "C") {
                return true;
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        let root = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        let lower = normalized.replace('/', "\\").to_ascii_lowercase();
        let temp = root.join("Temp").to_string_lossy().to_ascii_lowercase();
        let download = root
            .join("SoftwareDistribution")
            .join("Download")
            .to_string_lossy()
            .to_ascii_lowercase();
        if lower.trim_end_matches('\\') == temp.trim_end_matches('\\')
            || lower.trim_end_matches('\\') == download.trim_end_matches('\\')
        {
            return true;
        }
    }

    #[cfg(target_os = "linux")]
    {
        if normalized == "/var/cache/apt/archives" || normalized == "/var/log/journal" {
            return true;
        }
    }

    let _ = normalized;
    false
}

/// An elevated delete target as the root shell will see it: resolved on disk,
/// with no parent component and no symlinked ancestor, and still matching the
/// allowlist. The shell expands `path/*` as root, so a target that resolves
/// somewhere else would delete somewhere else.
fn checked_system_wide_path(path: &Path) -> Result<PathBuf> {
    if path
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(Error::Safety(format!(
            "elevated cleanup path contains a parent component: {}",
            path.display()
        )));
    }
    let ancestors: Vec<&Path> = path.ancestors().collect();
    for ancestor in ancestors.into_iter().rev() {
        if ancestor.as_os_str().is_empty() {
            continue;
        }
        if std::fs::symlink_metadata(ancestor).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return Err(Error::Safety(format!(
                "elevated cleanup path runs through a symlink: {}",
                ancestor.display()
            )));
        }
    }
    let canonical = std::fs::canonicalize(path).map_err(|err| {
        Error::Safety(format!(
            "elevated cleanup path cannot be resolved: {}: {err}",
            path.display()
        ))
    })?;
    // Windows resolves to `\\?\C:\…`, which the allow-list never names.
    let canonical = crate::paths::strip_verbatim(&canonical);
    if !is_allowed_system_wide_path(&canonical) {
        return Err(Error::Safety(format!(
            "path is outside the allowed system-wide cleanup list: {}",
            canonical.display()
        )));
    }
    Ok(canonical)
}

fn is_apple_system_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("com.apple.")
        || lower == "apple"
        || lower.starts_with("apple ")
        || lower == "crashreporter"
        || lower == "cloudkit"
}

pub fn execute_domain_clean(
    selections: &[DomainCleanSelection],
    permanent: bool,
    data_dir: &Path,
    user_protected: &[PathBuf],
) -> Result<DomainCleanResult> {
    let env = DomainEnvironment::current();
    execute_domain_clean_in(&env, selections, permanent, data_dir, user_protected)
}

pub fn execute_domain_clean_in(
    env: &DomainEnvironment,
    selections: &[DomainCleanSelection],
    permanent: bool,
    data_dir: &Path,
    user_protected: &[PathBuf],
) -> Result<DomainCleanResult> {
    let running_browsers = detect_running_browsers(&env.running_processes);
    let mut cleaned = 0usize;
    let mut failed = 0usize;
    let mut bytes_reclaimed = 0u64;
    let mut errors = Vec::new();
    let mut delete_items: Vec<CleanupPlanItem> = Vec::new();
    let mut elevated_paths: Vec<PathBuf> = Vec::new();
    let mut run_journal_vacuum = false;
    let scope_roots = vec![env.home_dir.clone()];

    for sel in selections {
        let path = match decode_path(&sel.path_b64) {
            Ok(p) => p,
            Err(err) => {
                failed += 1;
                errors.push(CleanupFailure {
                    path: sel.path_b64.clone(),
                    message: err.to_string(),
                });
                continue;
            }
        };

        if sel.domain == DomainKind::Browser
            && let Some(browser) = &sel.browser_name
            && running_browsers.contains(browser)
        {
            failed += 1;
            errors.push(CleanupFailure {
                path: path.display().to_string(),
                message: format!("Quit {browser} before cleaning or compacting its profile."),
            });
            continue;
        }

        match sel.action {
            DomainActionKind::DeletePath => {
                if let Err(err) = validate_path_for_cleanup_with_protected(
                    &path,
                    &scope_roots,
                    data_dir,
                    user_protected,
                ) {
                    failed += 1;
                    errors.push(CleanupFailure {
                        path: path.display().to_string(),
                        message: err.to_string(),
                    });
                    continue;
                }
                let size_before = dir_or_file_size(&path);
                let is_dir = std::fs::symlink_metadata(&path)
                    .map(|m| m.is_dir())
                    .unwrap_or(false);
                delete_items.push(CleanupPlanItem {
                    node_id: 0,
                    path: path.display().to_string(),
                    path_b64: sel.path_b64.clone(),
                    resolved_b64: String::new(),
                    category: CleanupCategory::Caches,
                    safety: SafetyLevel::Review,
                    allocated: size_before,
                    is_dir,
                });
            }
            DomainActionKind::SqliteVacuum => {
                if let Err(err) = validate_path_for_cleanup_with_protected(
                    &path,
                    &scope_roots,
                    data_dir,
                    user_protected,
                ) {
                    failed += 1;
                    errors.push(CleanupFailure {
                        path: path.display().to_string(),
                        message: err.to_string(),
                    });
                    continue;
                }
                match vacuum_sqlite_database(&path) {
                    Ok(saved) => {
                        cleaned += 1;
                        bytes_reclaimed = bytes_reclaimed.saturating_add(saved);
                    }
                    Err(err) => {
                        failed += 1;
                        errors.push(CleanupFailure {
                            path: path.display().to_string(),
                            message: err.to_string(),
                        });
                    }
                }
            }
            DomainActionKind::ElevatedDelete => match checked_system_wide_path(&path) {
                Ok(path) => elevated_paths.push(path),
                Err(err) => {
                    failed += 1;
                    errors.push(CleanupFailure {
                        path: path.display().to_string(),
                        message: err.to_string(),
                    });
                }
            },
            DomainActionKind::ElevatedJournalVacuum => {
                if !is_allowed_system_wide_path(&path) {
                    failed += 1;
                    errors.push(CleanupFailure {
                        path: path.display().to_string(),
                        message: "journald vacuum target rejected".to_owned(),
                    });
                    continue;
                }
                run_journal_vacuum = true;
            }
        }
    }

    if !delete_items.is_empty() {
        let total_allocated = delete_items
            .iter()
            .fold(0u64, |sum, item| sum.saturating_add(item.allocated));
        let plan = CleanupPlan {
            token: uuid::Uuid::now_v7().to_string(),
            scan_id: String::new(),
            items: delete_items,
            total_allocated,
            warnings: Vec::new(),
        };
        let batch_res = if permanent {
            delete_paths_permanently(&plan)
        } else {
            trash_paths(&plan)
        };
        cleaned += batch_res.removed;
        failed += batch_res.failed;
        bytes_reclaimed = bytes_reclaimed.saturating_add(batch_res.bytes);
        errors.extend(batch_res.errors);
    }

    if !elevated_paths.is_empty() || run_journal_vacuum {
        let before_total: u64 = elevated_paths.iter().map(|p| dir_or_file_size(p)).sum();
        match run_elevated_system_cleanup(&elevated_paths, run_journal_vacuum) {
            Ok(()) => {
                let after_total: u64 = elevated_paths.iter().map(|p| dir_or_file_size(p)).sum();
                cleaned += elevated_paths.len() + usize::from(run_journal_vacuum);
                bytes_reclaimed =
                    bytes_reclaimed.saturating_add(before_total.saturating_sub(after_total));
            }
            Err(err) => {
                failed += elevated_paths.len() + usize::from(run_journal_vacuum);
                errors.push(CleanupFailure {
                    path: "system-wide cleanup".to_owned(),
                    message: err.to_string(),
                });
            }
        }
    }

    Ok(DomainCleanResult {
        cleaned,
        failed,
        bytes_reclaimed,
        errors,
        finished_at: crate::now_rfc3339(),
    })
}

pub fn vacuum_sqlite_database(path: &Path) -> Result<u64> {
    let before = std::fs::metadata(path)?.len();
    let output = std::process::Command::new("sqlite3")
        .arg(path)
        .arg("VACUUM;")
        .output()
        .map_err(|err| Error::internal(format!("sqlite3 is required for VACUUM: {err}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(Error::internal(if stderr.is_empty() {
            "sqlite3 VACUUM failed".to_owned()
        } else {
            stderr
        }));
    }
    let after = std::fs::metadata(path)?.len();
    Ok(before.saturating_sub(after))
}

fn run_elevated_system_cleanup(paths: &[PathBuf], journal_vacuum: bool) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let _ = journal_vacuum;
        if paths.is_empty() {
            return Ok(());
        }
        let mut commands = Vec::new();
        for path in paths {
            let quoted = shell_single_quote(&path.display().to_string());
            commands.push(format!(
                "rm -rf -- {quoted}/* 2>/dev/null || rm -rf -- {quoted}"
            ));
        }
        let script = commands.join(" ; ");
        let apple_escaped = script.replace('\\', "\\\\").replace('"', "\\\"");
        let output = std::process::Command::new("osascript")
            .args([
                "-e",
                &format!("do shell script \"{apple_escaped}\" with administrator privileges"),
            ])
            .output()
            .map_err(|err| Error::internal(format!("cannot elevate system cleanup: {err}")))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(Error::internal(if stderr.is_empty() {
                "administrator authorization canceled".to_owned()
            } else {
                stderr
            }));
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    {
        let mut commands = Vec::new();
        for path in paths {
            if path == Path::new("/var/cache/apt/archives") {
                commands.push("rm -f /var/cache/apt/archives/*.deb".to_owned());
            }
        }
        if journal_vacuum {
            commands.push("journalctl --vacuum-time=7d".to_owned());
        }
        if commands.is_empty() {
            return Ok(());
        }
        let joined = commands.join(" && ");
        let output = std::process::Command::new("pkexec")
            .args(["sh", "-c", &joined])
            .output()
            .map_err(|err| Error::internal(format!("pkexec unavailable: {err}")))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(Error::internal(if stderr.is_empty() {
                "elevated cleanup failed or canceled".to_owned()
            } else {
                stderr
            }));
        }
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        let _ = journal_vacuum;
        if paths.is_empty() {
            return Ok(());
        }
        let mut statements = Vec::new();
        for path in paths {
            let escaped = path.display().to_string().replace('\'', "''");
            statements.push(format!(
                "Get-ChildItem -LiteralPath '{escaped}' -Force -ErrorAction SilentlyContinue | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue"
            ));
        }
        let script = statements.join("; ");
        let ps = format!(
            "Start-Process powershell -Verb RunAs -Wait -ArgumentList @('-NoProfile','-NonInteractive','-Command',\"{}\")",
            script.replace('"', "`\"")
        );
        let output = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &ps])
            .output()
            .map_err(|err| Error::internal(format!("elevated cleanup failed: {err}")))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(Error::internal(if stderr.is_empty() {
                "elevated cleanup canceled".to_owned()
            } else {
                stderr
            }));
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
fn shell_single_quote(input: &str) -> String {
    format!("'{}'", input.replace('\'', "'\\''"))
}

fn dir_or_file_size(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if !meta.is_dir() {
        return meta.len();
    }
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let child = entry.path();
            if let Ok(m) = std::fs::symlink_metadata(&child) {
                if m.is_dir() {
                    stack.push(child);
                } else {
                    total = total.saturating_add(m.len());
                }
            }
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_dir(label: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("dustbunny-domain-{label}-{}", uuid::Uuid::now_v7()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn scans_browser_profiles_running_guard_messaging_and_ios_backups() {
        let home = temp_dir("home");
        let chrome_default = home.join("Library/Application Support/Google/Chrome/Default");
        fs::create_dir_all(chrome_default.join("Cache")).unwrap();
        fs::write(chrome_default.join("Cache/entry"), vec![1u8; 8192]).unwrap();
        fs::write(chrome_default.join("Cookies"), vec![2u8; 4096]).unwrap();

        // Fake SQLite header with page size 4096 and 12 freelist pages = 49152 bytes.
        let mut fake_sqlite = vec![0u8; 100];
        fake_sqlite[0..16].copy_from_slice(b"SQLite format 3\0");
        fake_sqlite[16..18].copy_from_slice(&4096u16.to_be_bytes());
        fake_sqlite[36..40].copy_from_slice(&12u32.to_be_bytes());
        fs::write(chrome_default.join("History"), &fake_sqlite).unwrap();

        let mail_dl = home.join("Library/Mail Downloads");
        fs::create_dir_all(&mail_dl).unwrap();
        fs::write(mail_dl.join("invoice.pdf"), vec![3u8; 16_384]).unwrap();

        let ios_backup = home.join("Library/Application Support/MobileSync/Backup/00008130-TEST");
        fs::create_dir_all(&ios_backup).unwrap();
        fs::write(ios_backup.join("Manifest.db"), vec![4u8; 32_768]).unwrap();
        let plist_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Device Name</key><string>Wael's iPhone</string>
  <key>Product Name</key><string>iPhone 16 Pro</string>
  <key>Product Version</key><string>18.2</string>
</dict></plist>"#;
        fs::write(ios_backup.join("Info.plist"), plist_xml).unwrap();

        let mut procs = HashSet::new();
        procs.insert("google chrome".to_owned());

        let env = DomainEnvironment {
            home_dir: home.clone(),
            system_library_caches: None,
            private_var_folders: None,
            windows_root: None,
            linux_apt_archives: None,
            linux_journal_dir: None,
            running_processes: procs,
        };

        let scan = scan_domain_cleaners_in(&env, false);
        assert!(scan.running_browsers.contains(&"Google Chrome".to_owned()));
        let chrome_cache = scan
            .items
            .iter()
            .find(|i| i.domain == DomainKind::Browser && i.label == "HTTP Cache")
            .expect("chrome cache detected");
        assert_eq!(
            chrome_cache.blocked_by_running_app.as_deref(),
            Some("Google Chrome")
        );

        let vacuum = scan
            .items
            .iter()
            .find(|i| i.action == DomainActionKind::SqliteVacuum)
            .expect("sqlite vacuum candidate");
        assert_eq!(vacuum.bytes, 4096 * 12);

        assert!(
            scan.items
                .iter()
                .any(|i| i.domain == DomainKind::Messaging && i.group == "Apple Mail")
        );

        let backup = scan
            .items
            .iter()
            .find(|i| i.domain == DomainKind::IosBackup)
            .expect("iOS backup detected");
        assert_eq!(backup.label, "Wael's iPhone");
        assert!(backup.detail.contains("iOS 18.2"));

        // Running-browser guard must block execution while Chrome is running.
        let data_dir = temp_dir("data");
        let exec = execute_domain_clean_in(
            &env,
            &[DomainCleanSelection {
                path_b64: chrome_cache.path_b64.clone(),
                action: DomainActionKind::DeletePath,
                domain: DomainKind::Browser,
                browser_name: Some("Google Chrome".to_owned()),
            }],
            true,
            &data_dir,
            &[],
        )
        .unwrap();
        assert_eq!(exec.cleaned, 0);
        assert_eq!(exec.failed, 1);
        assert!(chrome_default.join("Cache/entry").exists());

        let _ = fs::remove_dir_all(home);
        let _ = fs::remove_dir_all(data_dir);
    }

    fn home_env(home: &Path) -> DomainEnvironment {
        DomainEnvironment {
            home_dir: home.to_path_buf(),
            system_library_caches: None,
            private_var_folders: None,
            windows_root: None,
            linux_apt_archives: None,
            linux_journal_dir: None,
            running_processes: HashSet::new(),
        }
    }

    fn item<'a>(scan: &'a DomainCleanerScan, label: &str) -> Option<&'a DomainCleanerItem> {
        scan.items.iter().find(|item| item.label == label)
    }

    #[test]
    fn fast_scan_lists_items_before_sizing_and_finish_settles_them() {
        let home = temp_dir("fast");
        let mail = home.join("Library/Mail Downloads");
        fs::create_dir_all(&mail).unwrap();
        fs::write(mail.join("invoice.pdf"), vec![3u8; 16_384]).unwrap();
        // An empty cache folder is listed while pending, then dropped once
        // it measures as empty, as the full scan would have skipped it.
        fs::create_dir_all(home.join("Library/Application Support/Slack/Cache")).unwrap();
        let env = home_env(&home);
        let full = scan_domain_cleaners_in(&env, false);

        let mut cache = AppSizeCache::default();
        let mut fast = scan_domain_cleaners_fast_in(&env, false, &cache, false);
        assert!(fast.scan.sizes_pending);
        assert_eq!(fast.pending_paths.len(), 2);
        let pending = item(&fast.scan, "Legacy Mail Downloads").expect("listed before sizing");
        assert!(pending.sizes_pending);
        assert_eq!(pending.bytes, 0);
        assert!(item(&fast.scan, "Slack Media & Web Cache").is_some());

        finish_domain_sizes(&mut fast.scan, &fast.pending_paths, &mut cache);
        assert!(!fast.scan.sizes_pending);
        assert!(item(&fast.scan, "Slack Media & Web Cache").is_none());
        assert_eq!(fast.scan.items.len(), full.items.len());
        assert_eq!(fast.scan.total_bytes, full.total_bytes);
        assert_eq!(
            item(&fast.scan, "Legacy Mail Downloads").unwrap().bytes,
            item(&full, "Legacy Mail Downloads").unwrap().bytes
        );

        // An unchanged folder comes straight from the cache.
        let warm = scan_domain_cleaners_fast_in(&env, false, &cache, false);
        assert!(
            warm.pending_paths
                .iter()
                .all(|path| !path.ends_with("Mail Downloads"))
        );
        let cached = item(&warm.scan, "Legacy Mail Downloads").unwrap();
        assert!(!cached.sizes_pending);
        assert_eq!(cached.bytes, 16_384);

        // A forced refresh measures again but keeps the last size on screen.
        let forced = scan_domain_cleaners_fast_in(&env, false, &cache, true);
        let refreshing = item(&forced.scan, "Legacy Mail Downloads").unwrap();
        assert!(refreshing.sizes_pending);
        assert_eq!(refreshing.bytes, 16_384);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn changed_folder_shows_last_known_size_until_measured() {
        let home = temp_dir("changed");
        let mail = home.join("Library/Mail Downloads");
        fs::create_dir_all(&mail).unwrap();
        fs::write(mail.join("a.pdf"), vec![1u8; 4096]).unwrap();
        let env = home_env(&home);
        let mut cache = AppSizeCache::default();
        let mut first = scan_domain_cleaners_fast_in(&env, false, &cache, false);
        finish_domain_sizes(&mut first.scan, &first.pending_paths, &mut cache);

        fs::write(mail.join("b.pdf"), vec![2u8; 8192]).unwrap();
        let mut second = scan_domain_cleaners_fast_in(&env, false, &cache, false);
        let stale = item(&second.scan, "Legacy Mail Downloads").unwrap();
        assert!(stale.sizes_pending);
        assert_eq!(stale.bytes, 4096);
        finish_domain_sizes(&mut second.scan, &second.pending_paths, &mut cache);
        assert_eq!(
            item(&second.scan, "Legacy Mail Downloads").unwrap().bytes,
            4096 + 8192
        );
        assert_eq!(second.scan.total_bytes, 4096 + 8192);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn system_wide_allowlist_blocks_apple_and_root_paths() {
        assert!(!is_allowed_system_wide_path(Path::new("/")));
        assert!(!is_allowed_system_wide_path(Path::new("/Library/Caches")));
        assert!(!is_allowed_system_wide_path(Path::new(
            "/Library/Caches/com.apple.Safari"
        )));
        assert!(!is_allowed_system_wide_path(Path::new("/System/Library")));
        assert!(!is_allowed_system_wide_path(Path::new(
            "/private/var/folders/../../C"
        )));
        #[cfg(target_os = "macos")]
        {
            assert!(is_allowed_system_wide_path(Path::new(
                "/Library/Caches/com.adobe.acc"
            )));
            assert!(is_allowed_system_wide_path(Path::new(
                "/private/var/folders/ab/cd1234/C"
            )));
        }
    }

    #[cfg(windows)]
    #[test]
    fn elevated_cleanup_accepts_the_windows_temp_folder() {
        let root = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        let temp = root.join("Temp");
        let checked = checked_system_wide_path(&temp).expect("Windows Temp is allowed");
        assert!(
            !checked.to_string_lossy().starts_with(r"\\?\"),
            "{}",
            checked.display()
        );
    }

    #[test]
    fn elevated_cleanup_refuses_traversal_and_symlinked_targets() {
        assert!(checked_system_wide_path(Path::new("/private/var/folders/../../C")).is_err());
        #[cfg(unix)]
        {
            let dir = temp_dir("elevated-symlink");
            let real = dir.join("real");
            fs::create_dir_all(&real).unwrap();
            let link = dir.join("link");
            std::os::unix::fs::symlink(&real, &link).unwrap();
            let refused = checked_system_wide_path(&link);
            assert!(
                matches!(refused, Err(Error::Safety(ref message)) if message.contains("symlink")),
                "a symlinked elevated target must be refused: {refused:?}"
            );
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn permanent_domain_clean_batches_paths_and_never_follows_symlinks() {
        let home = temp_dir("domain-batch");
        let data_dir = temp_dir("domain-batch-data");
        let cache_a = home.join("Library/Caches/TestA");
        let target_dir = home.join("Documents/KeepMe");
        #[cfg(unix)]
        let link_b = home.join("Library/Caches/TestLink");
        fs::create_dir_all(&cache_a).unwrap();
        fs::create_dir_all(&target_dir).unwrap();
        fs::write(cache_a.join("blob"), vec![1u8; 2048]).unwrap();
        fs::write(target_dir.join("precious.txt"), b"keep").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target_dir, &link_b).unwrap();

        let env = DomainEnvironment {
            home_dir: home.clone(),
            system_library_caches: None,
            private_var_folders: None,
            windows_root: None,
            linux_apt_archives: None,
            linux_journal_dir: None,
            running_processes: HashSet::new(),
        };
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut selections = vec![DomainCleanSelection {
            path_b64: encode_path(&cache_a),
            action: DomainActionKind::DeletePath,
            domain: DomainKind::Browser,
            browser_name: None,
        }];
        #[cfg(unix)]
        selections.push(DomainCleanSelection {
            path_b64: encode_path(&link_b),
            action: DomainActionKind::DeletePath,
            domain: DomainKind::Browser,
            browser_name: None,
        });

        let res = execute_domain_clean_in(&env, &selections, true, &data_dir, &[]).unwrap();
        assert_eq!(res.failed, 0);
        assert_eq!(res.cleaned, selections.len());
        assert!(!cache_a.exists());
        assert!(target_dir.join("precious.txt").exists());
        #[cfg(unix)]
        assert!(fs::symlink_metadata(&link_b).is_err());

        let _ = fs::remove_dir_all(home);
        let _ = fs::remove_dir_all(data_dir);
    }
}
