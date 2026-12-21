//! Local application settings, shared by the GUI and CLI.

use crate::automation::{HygieneRule, ScheduledScanConfig};
use crate::duplicates::{DuplicateKeepRule, SimilarMediaOptions};
use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::Path;

pub const SETTINGS_FORMAT_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    System,
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChartKind {
    Sunburst,
    Treemap,
    Table,
    Columns,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChartMetric {
    Allocated,
    Logical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeleteMode {
    Trash,
    Permanent,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub format: u32,
    pub theme: Theme,
    pub locale: Option<String>,
    pub chart: ChartKind,
    pub chart_depth: u32,
    pub chart_max_children: u32,
    pub chart_metric: ChartMetric,
    pub include_hidden: bool,
    pub cross_filesystems: bool,
    pub exclude_patterns: Vec<String>,
    pub live_updates: bool,
    pub auto_update_check: bool,
    pub delete_mode: DeleteMode,
    pub protect_user_paths: Vec<String>,
    pub cleanup_large_file_mb: u64,
    pub cleanup_old_file_days: u32,
    pub cleanup_old_download_days: u32,
    pub duplicate_keep_rule: DuplicateKeepRule,
    pub similar_media_enabled: bool,
    pub similar_media_options: SimilarMediaOptions,
    pub index_enabled: bool,
    pub index_auto_sync: bool,
    pub index_roots: Vec<String>,
    pub index_exclude_patterns: Vec<String>,
    pub last_scan_root: Option<String>,
    pub max_snapshots: u32,
    pub max_snapshot_age_days: u32,
    pub global_search_shortcut: Option<String>,
    pub os_context_menu_enabled: bool,
    pub tray_enabled: bool,
    pub launch_at_login: bool,
    pub low_disk_alert_enabled: bool,
    pub low_disk_threshold_pct: u8,
    pub low_disk_threshold_gb: u32,
    pub growth_alert_enabled: bool,
    pub growth_alert_gb: u32,
    pub maintenance_reminder_days: u32,
    pub disk_health_enabled: bool,
    pub scheduled_scan: ScheduledScanConfig,
    pub hygiene_rules: Vec<HygieneRule>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            format: SETTINGS_FORMAT_VERSION,
            theme: Theme::System,
            locale: None,
            chart: ChartKind::Sunburst,
            chart_depth: 4,
            chart_max_children: 12,
            chart_metric: ChartMetric::Allocated,
            include_hidden: true,
            cross_filesystems: false,
            exclude_patterns: Vec::new(),
            live_updates: true,
            auto_update_check: true,
            delete_mode: DeleteMode::Trash,
            protect_user_paths: Vec::new(),
            cleanup_large_file_mb: 500,
            cleanup_old_file_days: 365,
            cleanup_old_download_days: 30,
            duplicate_keep_rule: DuplicateKeepRule::Oldest,
            similar_media_enabled: false,
            similar_media_options: SimilarMediaOptions::default(),
            index_enabled: false,
            index_auto_sync: true,
            index_roots: Vec::new(),
            index_exclude_patterns: Vec::new(),
            last_scan_root: None,
            max_snapshots: 25,
            max_snapshot_age_days: 180,
            global_search_shortcut: None,
            os_context_menu_enabled: false,
            tray_enabled: false,
            launch_at_login: false,
            low_disk_alert_enabled: false,
            low_disk_threshold_pct: 10,
            low_disk_threshold_gb: 15,
            growth_alert_enabled: false,
            growth_alert_gb: 5,
            maintenance_reminder_days: 0,
            disk_health_enabled: true,
            scheduled_scan: ScheduledScanConfig::default(),
            hygiene_rules: Vec::new(),
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.is_file() {
            return Ok(Self::default());
        }
        let bytes = fs::read(path)?;
        let mut settings: Settings = serde_json::from_slice(&bytes)?;
        if settings.format > SETTINGS_FORMAT_VERSION {
            return Err(Error::UnsupportedFormat(format!(
                "settings format {} is newer than supported ({SETTINGS_FORMAT_VERSION})",
                settings.format
            )));
        }
        settings.format = SETTINGS_FORMAT_VERSION;
        settings.sanitize();
        Ok(settings)
    }

    pub fn load_or_default(path: &Path) -> Self {
        Self::load(path).unwrap_or_else(|err| {
            tracing::warn!(?err, "cannot read settings, using defaults");
            // A file from a newer release is readable in principle, so it is
            // kept in place for that release to read again.
            if !matches!(err, Error::UnsupportedFormat(_)) {
                match crate::paths::quarantine_corrupt(path) {
                    Ok(moved) => {
                        tracing::warn!(path = %moved.display(), "kept unreadable settings aside");
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                    Err(err) => {
                        tracing::warn!(?err, "cannot set unreadable settings aside");
                    }
                }
            }
            Self::default()
        })
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(stored) = stored_format(path)
            && stored > SETTINGS_FORMAT_VERSION
        {
            return Err(Error::UnsupportedFormat(format!(
                "settings format {stored} is newer than supported ({SETTINGS_FORMAT_VERSION})"
            )));
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let bytes = serde_json::to_vec_pretty(self)?;
        let tmp = path.with_extension("tmp");
        {
            let mut file = fs::File::create(&tmp)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
        }
        fs::rename(tmp, path)?;
        Ok(())
    }

    pub fn sanitize(&mut self) {
        self.chart_depth = self.chart_depth.clamp(2, 7);
        self.chart_max_children = self.chart_max_children.clamp(3, 60);
        self.max_snapshots = self.max_snapshots.clamp(1, 500);
        self.max_snapshot_age_days = self.max_snapshot_age_days.clamp(1, 3650);
        self.cleanup_large_file_mb = self.cleanup_large_file_mb.clamp(10, 100_000);
        self.cleanup_old_file_days = self.cleanup_old_file_days.clamp(30, 3650);
        self.cleanup_old_download_days = self.cleanup_old_download_days.clamp(7, 3650);
        self.low_disk_threshold_pct = self.low_disk_threshold_pct.clamp(2, 40);
        self.low_disk_threshold_gb = self.low_disk_threshold_gb.clamp(1, 500);
        self.growth_alert_gb = self.growth_alert_gb.clamp(1, 1000);
        self.maintenance_reminder_days = self.maintenance_reminder_days.clamp(0, 365);
        let mut seen_protected = std::collections::HashSet::new();
        self.protect_user_paths.retain(|path| {
            let trimmed = path.trim();
            !trimmed.is_empty() && seen_protected.insert(trimmed.to_owned())
        });
        self.exclude_patterns
            .retain(|pattern| !pattern.trim().is_empty());
        self.index_exclude_patterns
            .retain(|pattern| !pattern.trim().is_empty());
        if let Some(locale) = &self.locale
            && locale.trim().is_empty()
        {
            self.locale = None;
        }
        if let Some(chord) = &self.global_search_shortcut {
            self.global_search_shortcut = normalize_shortcut_chord(chord).ok();
        }
        self.similar_media_options.threshold_pct =
            self.similar_media_options.clamped_threshold_pct();
        self.scheduled_scan.sanitize();
        for rule in &mut self.hygiene_rules {
            rule.sanitize();
        }
        self.hygiene_rules.retain(|rule| !rule.folder.is_empty());
    }

    /// Keep the run stamps the app wrote. A settings save carries a copy the
    /// page read earlier, which may predate a rule or a scheduled scan that has
    /// run since, so the stored stamps stay authoritative.
    pub fn keep_run_stamps_from(&mut self, stored: &Settings) {
        self.scheduled_scan.last_run_at = stored.scheduled_scan.last_run_at;
        for rule in &mut self.hygiene_rules {
            if let Some(previous) = stored.hygiene_rules.iter().find(|r| r.id == rule.id) {
                rule.last_run_at = previous.last_run_at;
            }
        }
    }

    pub fn to_scan_options(&self) -> crate::scan::ScanOptions {
        crate::scan::ScanOptions {
            include_hidden: self.include_hidden,
            cross_filesystems: self.cross_filesystems,
            follow_symlinks: false,
            use_mft: false,
            privileged: false,
            exclude_patterns: self.exclude_patterns.clone(),
            exclude_app_data: true,
            workers: crate::scan::default_workers(),
            live_updates: self.live_updates,
        }
    }

    pub fn to_index_scan_options(&self) -> crate::scan::ScanOptions {
        let mut options = self.to_scan_options();
        options.live_updates = false;
        options.exclude_app_data = true;
        for pattern in &self.index_exclude_patterns {
            if !options.exclude_patterns.contains(pattern) {
                options.exclude_patterns.push(pattern.clone());
            }
        }
        options
    }
}

/// Validate and normalize a global shortcut chord such as
/// `"CommandOrControl+Shift+Space"` or `"Alt+Space"`. Rejects bare keys without
/// at least one modifier so a global hotkey never hijacks normal typing.
pub fn normalize_shortcut_chord(raw: &str) -> Result<String> {
    let mut has_cmd_ctrl = false;
    let mut has_ctrl = false;
    let mut has_alt = false;
    let mut has_shift = false;
    let mut key: Option<String> = None;

    for part in raw.split('+').map(str::trim).filter(|p| !p.is_empty()) {
        match part.to_ascii_lowercase().as_str() {
            "commandorcontrol" | "cmdorctrl" | "cmd" | "command" | "meta" | "super" => {
                has_cmd_ctrl = true;
            }
            "ctrl" | "control" => has_ctrl = true,
            "alt" | "option" | "opt" => has_alt = true,
            "shift" => has_shift = true,
            other => {
                if key.is_some() {
                    return Err(Error::InvalidPath(
                        "shortcut may only include one primary key".to_owned(),
                    ));
                }
                let normalized = match other {
                    "space" | " " => "Space".to_owned(),
                    "slash" | "/" => "/".to_owned(),
                    k if k.len() == 1 && k.as_bytes()[0].is_ascii_alphanumeric() => {
                        k.to_ascii_uppercase()
                    }
                    k if k.starts_with('f')
                        && k[1..].parse::<u8>().is_ok_and(|n| (1..=12).contains(&n)) =>
                    {
                        k.to_ascii_uppercase()
                    }
                    _ => {
                        return Err(Error::InvalidPath(format!(
                            "unsupported shortcut key: {part}"
                        )));
                    }
                };
                key = Some(normalized);
            }
        }
    }

    let Some(primary) = key else {
        return Err(Error::InvalidPath(
            "shortcut must include a key alongside a modifier".to_owned(),
        ));
    };
    if !(has_cmd_ctrl || has_ctrl || has_alt || has_shift) {
        return Err(Error::InvalidPath(
            "shortcut must include at least one modifier (Cmd/Ctrl/Alt/Shift)".to_owned(),
        ));
    }

    let mut parts: Vec<String> = Vec::new();
    if has_cmd_ctrl {
        parts.push("CommandOrControl".to_owned());
    }
    if has_ctrl {
        parts.push("Control".to_owned());
    }
    if has_alt {
        parts.push("Alt".to_owned());
    }
    if has_shift {
        parts.push("Shift".to_owned());
    }
    parts.push(primary);
    Ok(parts.join("+"))
}

fn stored_format(path: &Path) -> Option<u32> {
    #[derive(Deserialize)]
    struct Probe {
        #[serde(default)]
        format: u32,
    }
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice::<Probe>(&bytes)
        .ok()
        .map(|probe| probe.format)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn every_chart_kind_round_trips_as_snake_case() {
        for (kind, text) in [
            (ChartKind::Sunburst, "\"sunburst\""),
            (ChartKind::Treemap, "\"treemap\""),
            (ChartKind::Table, "\"table\""),
            (ChartKind::Columns, "\"columns\""),
        ] {
            assert_eq!(serde_json::to_string(&kind).unwrap(), text);
            assert_eq!(serde_json::from_str::<ChartKind>(text).unwrap(), kind);
        }
    }

    #[test]
    fn retires_the_content_search_setting_without_a_load_failure() {
        let path = std::env::temp_dir().join(format!(
            "dustbunny-settings-retired-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::write(&path, br#"{"format":1,"index_content":true}"#).unwrap();
        let settings = Settings::load(&path).expect("an older settings file loads");
        settings.save(&path).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(!saved.contains("index_content"));
        let _ = fs::remove_file(path);
    }

    fn temp_settings_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "dustbunny-settings-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn an_unreadable_settings_file_is_kept_instead_of_overwritten() {
        let dir = temp_settings_dir("corrupt");
        let path = dir.join("settings.json");
        fs::write(&path, b"{ not settings").unwrap();

        let settings = Settings::load_or_default(&path);
        assert_eq!(settings.chart_depth, Settings::default().chart_depth);
        assert!(
            !path.exists(),
            "the unreadable file must move aside before the next save"
        );
        let kept: Vec<PathBuf> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("settings.json.corrupt-"))
            })
            .collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(fs::read(&kept[0]).unwrap(), b"{ not settings");

        settings.save(&path).unwrap();
        assert!(Settings::load(&path).is_ok());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn refuses_to_overwrite_settings_from_a_newer_format() {
        let dir = temp_settings_dir("newer-format");
        let path = dir.join("settings.json");
        let newer = format!(r#"{{"format":{}}}"#, SETTINGS_FORMAT_VERSION + 1);
        fs::write(&path, &newer).unwrap();

        let settings = Settings::load_or_default(&path);
        assert_eq!(settings.chart_depth, Settings::default().chart_depth);
        assert!(path.exists(), "a newer release's file must stay in place");
        let err = settings
            .save(&path)
            .expect_err("a newer format must not be overwritten");
        assert!(matches!(err, Error::UnsupportedFormat(_)));
        assert_eq!(fs::read_to_string(&path).unwrap(), newer);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn round_trips_and_sanitizes() {
        let mut settings = Settings {
            chart_depth: 999,
            chart_max_children: 0,
            locale: Some("ar".to_owned()),
            exclude_patterns: vec!["node_modules".to_owned(), " ".to_owned()],
            ..Settings::default()
        };
        settings.sanitize();
        assert_eq!(settings.chart_depth, 7);
        assert_eq!(settings.chart_max_children, 3);
        assert_eq!(settings.exclude_patterns, vec!["node_modules".to_owned()]);
        let path = std::env::temp_dir().join(format!(
            "dustbunny-settings-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        settings.save(&path).unwrap();
        let loaded = Settings::load(&path).unwrap();
        assert_eq!(loaded.locale.as_deref(), Some("ar"));
        let _ = fs::remove_file(path);
    }

    #[test]
    fn sanitizes_cleanup_thresholds_and_protected_paths() {
        let mut settings = Settings {
            cleanup_large_file_mb: 1,
            cleanup_old_file_days: 5,
            cleanup_old_download_days: 9999,
            protect_user_paths: vec![
                "/Users/me/keep".to_owned(),
                " ".to_owned(),
                "/Users/me/keep".to_owned(),
            ],
            ..Settings::default()
        };
        settings.sanitize();
        assert_eq!(settings.cleanup_large_file_mb, 10);
        assert_eq!(settings.cleanup_old_file_days, 30);
        assert_eq!(settings.cleanup_old_download_days, 3650);
        assert_eq!(settings.protect_user_paths, vec!["/Users/me/keep"]);
    }

    #[test]
    fn clamps_tray_and_alert_thresholds() {
        let defaults = Settings::default();
        assert!(!defaults.tray_enabled);
        assert!(!defaults.launch_at_login);
        assert!(!defaults.low_disk_alert_enabled);
        assert_eq!(defaults.low_disk_threshold_pct, 10);
        assert_eq!(defaults.low_disk_threshold_gb, 15);
        assert_eq!(defaults.maintenance_reminder_days, 0);

        let mut settings = Settings {
            low_disk_threshold_pct: 0,
            low_disk_threshold_gb: 0,
            maintenance_reminder_days: 9999,
            ..Settings::default()
        };
        settings.sanitize();
        assert_eq!(settings.low_disk_threshold_pct, 2);
        assert_eq!(settings.low_disk_threshold_gb, 1);
        assert_eq!(settings.maintenance_reminder_days, 365);

        let mut settings = Settings {
            low_disk_threshold_pct: 100,
            low_disk_threshold_gb: 9999,
            ..Settings::default()
        };
        settings.sanitize();
        assert_eq!(settings.low_disk_threshold_pct, 40);
        assert_eq!(settings.low_disk_threshold_gb, 500);
    }

    #[test]
    fn round_trips_duplicate_preferences() {
        let mut settings = Settings {
            duplicate_keep_rule: DuplicateKeepRule::Newest,
            similar_media_enabled: true,
            ..Settings::default()
        };
        settings.sanitize();
        assert_eq!(settings.duplicate_keep_rule, DuplicateKeepRule::Newest);
        assert!(settings.similar_media_enabled);
        let path = std::env::temp_dir().join(format!(
            "dustbunny-settings-duplicates-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        settings.save(&path).unwrap();
        let loaded = Settings::load(&path).unwrap();
        assert_eq!(loaded.duplicate_keep_rule, DuplicateKeepRule::Newest);
        assert!(loaded.similar_media_enabled);
        let _ = fs::remove_file(path);

        let defaults = Settings::default();
        assert_eq!(defaults.duplicate_keep_rule, DuplicateKeepRule::Oldest);
        assert!(!defaults.similar_media_enabled);
    }

    #[test]
    fn normalizes_and_validates_shortcut_chords() {
        assert_eq!(
            normalize_shortcut_chord("cmd+shift+space").unwrap(),
            "CommandOrControl+Shift+Space"
        );
        assert_eq!(normalize_shortcut_chord("alt+k").unwrap(), "Alt+K");
        assert!(normalize_shortcut_chord("k").is_err());
        assert!(normalize_shortcut_chord("Shift").is_err());
        assert!(normalize_shortcut_chord("Ctrl+Enter").is_err());
    }

    #[test]
    fn stored_run_stamps_win_over_a_copy_that_predates_them() {
        let ran = HygieneRule {
            folder: "/tmp/inbox".to_owned(),
            last_run_at: Some(500),
            ..HygieneRule::default()
        };
        let stored = Settings {
            scheduled_scan: ScheduledScanConfig {
                last_run_at: Some(1_000),
                ..ScheduledScanConfig::default()
            },
            hygiene_rules: vec![ran.clone()],
            ..Settings::default()
        };

        let mut from_page = Settings {
            hygiene_rules: vec![
                HygieneRule {
                    min_age_days: 7,
                    ..ran
                },
                HygieneRule {
                    folder: "/tmp/other".to_owned(),
                    ..HygieneRule::default()
                },
            ],
            ..Settings::default()
        };

        from_page.keep_run_stamps_from(&stored);

        assert_eq!(from_page.scheduled_scan.last_run_at, Some(1_000));
        assert_eq!(
            from_page.hygiene_rules[0].last_run_at,
            Some(500),
            "editing a rule keeps when it last ran"
        );
        assert_eq!(from_page.hygiene_rules[0].min_age_days, 7);
        assert_eq!(from_page.hygiene_rules[1].last_run_at, None);
    }

    #[test]
    fn to_index_scan_options_merges_index_exclude_patterns() {
        let settings = Settings {
            exclude_patterns: vec!["node_modules".to_owned(), "target".to_owned()],
            index_exclude_patterns: vec!["target".to_owned(), ".git".to_owned()],
            ..Settings::default()
        };
        let options = settings.to_index_scan_options();
        assert_eq!(
            options.exclude_patterns,
            vec![
                "node_modules".to_owned(),
                "target".to_owned(),
                ".git".to_owned()
            ]
        );
    }
}
