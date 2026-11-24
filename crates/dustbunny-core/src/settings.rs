//! Local application settings, shared by the GUI and CLI.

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
    pub index_enabled: bool,
    pub index_auto_sync: bool,
    pub index_roots: Vec<String>,
    pub index_exclude_patterns: Vec<String>,
    pub last_scan_root: Option<String>,
    pub max_snapshots: u32,
    pub max_snapshot_age_days: u32,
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
            index_enabled: false,
            index_auto_sync: true,
            index_roots: Vec::new(),
            index_exclude_patterns: Vec::new(),
            last_scan_root: None,
            max_snapshots: 25,
            max_snapshot_age_days: 180,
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
            Self::default()
        })
    }

    pub fn save(&self, path: &Path) -> Result<()> {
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
        self.exclude_patterns
            .retain(|pattern| !pattern.trim().is_empty());
        self.index_exclude_patterns
            .retain(|pattern| !pattern.trim().is_empty());
        if let Some(locale) = &self.locale
            && locale.trim().is_empty()
        {
            self.locale = None;
        }
    }

    pub fn to_scan_options(&self) -> crate::scan::ScanOptions {
        crate::scan::ScanOptions {
            include_hidden: self.include_hidden,
            cross_filesystems: self.cross_filesystems,
            follow_symlinks: false,
            exclude_patterns: self.exclude_patterns.clone(),
            exclude_app_data: true,
            workers: crate::scan::default_workers(),
            live_updates: self.live_updates,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
}
