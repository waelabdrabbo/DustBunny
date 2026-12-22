//! Low-disk and maintenance reminders.
//!
//! Evaluation is pure so the thresholds, cooldown, and hysteresis can be tested
//! without a window or an OS notification server. The module also persists the
//! per-volume cooldown records next to the settings file.

use crate::commands::{ApiError, ApiResult};
use crate::state::AppState;
use dustbunny_core::forecast::{ForecastConfidence, ForecastTrend, SpaceForecast};
use dustbunny_core::settings::Settings;
use dustbunny_core::volumes::VolumeInfo;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager};
use tauri_plugin_notification::{NotificationExt, PermissionState};

pub const ALERTS_FORMAT_VERSION: u32 = 1;
pub const ALERT_COOLDOWN_SECONDS: i64 = 24 * 60 * 60;
pub const GROWTH_ALERT_COOLDOWN_SECONDS: i64 = 24 * 60 * 60;
pub const FORECAST_ALERT_DAYS: u32 = 7;
pub const FORECAST_ALERT_COOLDOWN_SECONDS: i64 = 24 * 60 * 60;

const BYTES_PER_GB: u64 = 1_000_000_000;
const MIN_ALERTABLE_TOTAL_BYTES: u64 = BYTES_PER_GB;
const HYSTERESIS_PERCENT: u8 = 2;
const HYSTERESIS_BYTES: u64 = 2 * BYTES_PER_GB;
const SECONDS_PER_DAY: i64 = 24 * 60 * 60;
const JOURNAL_TAIL: u64 = 8 * 1024;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AlertsState {
    pub format: u32,
    pub volume_notified: HashMap<String, VolumeAlertRecord>,
    pub last_maintenance_reminder: Option<i64>,
    pub growth_notified: HashMap<String, i64>,
    pub forecast_notified: HashMap<String, i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VolumeAlertRecord {
    pub last_notified_at: i64,
    pub free_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LowDiskAlert {
    pub volume_id: String,
    pub name: String,
    pub mount: String,
    pub free_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Clone, Copy)]
enum Locale {
    En,
    Ar,
}

/// Alerts for the volumes that are below a configured threshold right now and
/// are not inside their cooldown window.
pub fn evaluate_low_disk_alerts(
    volumes: &[VolumeInfo],
    settings: &Settings,
    state: &AlertsState,
    now: i64,
) -> Vec<LowDiskAlert> {
    if !settings.low_disk_alert_enabled {
        return Vec::new();
    }
    volumes
        .iter()
        .filter(|volume| is_alertable_volume(volume))
        .filter(|volume| is_below_threshold(volume, settings))
        .filter(|volume| cooldown_elapsed(state.volume_notified.get(&volume.id), now))
        .map(|volume| LowDiskAlert {
            volume_id: volume.id.clone(),
            name: volume.name.clone(),
            mount: volume.mount.clone(),
            free_bytes: volume.available_bytes,
            total_bytes: volume.total_bytes,
        })
        .collect()
}

pub fn should_remind_maintenance(
    last_cleanup_at: Option<i64>,
    settings: &Settings,
    state: &AlertsState,
    now: i64,
) -> bool {
    if settings.maintenance_reminder_days == 0 {
        return false;
    }
    let window = i64::from(settings.maintenance_reminder_days) * SECONDS_PER_DAY;
    let cleaned_in_window = last_cleanup_at.is_some_and(|at| now.saturating_sub(at) <= window);
    if cleaned_in_window {
        return false;
    }
    state
        .last_maintenance_reminder
        .is_none_or(|reminded_at| now.saturating_sub(reminded_at) >= window)
}

/// A local, writable, mounted filesystem with enough capacity to be worth
/// warning about.
pub fn is_alertable_volume(volume: &VolumeInfo) -> bool {
    !volume.network
        && !volume.removable
        && !volume.read_only
        && volume.total_bytes >= MIN_ALERTABLE_TOTAL_BYTES
}

pub fn is_below_threshold(volume: &VolumeInfo, settings: &Settings) -> bool {
    free_percent(volume) <= f64::from(settings.low_disk_threshold_pct)
        || volume.available_bytes <= threshold_bytes(settings)
}

/// Record the alerts that actually reached the user and forget the volumes
/// whose free space recovered past the hysteresis margin, so the next drop is a
/// new alert instead of a suppressed repeat.
pub fn reconcile_alerts_state(
    state: &mut AlertsState,
    volumes: &[VolumeInfo],
    settings: &Settings,
    fired: &[LowDiskAlert],
    now: i64,
) -> bool {
    let mut changed = false;
    for volume in volumes {
        if !state.volume_notified.contains_key(&volume.id) {
            continue;
        }
        if is_alertable_volume(volume) && has_recovered(volume, settings) {
            state.volume_notified.remove(&volume.id);
            changed = true;
        }
    }
    for alert in fired {
        state.volume_notified.insert(
            alert.volume_id.clone(),
            VolumeAlertRecord {
                last_notified_at: now,
                free_bytes: alert.free_bytes,
            },
        );
        changed = true;
    }
    changed
}

pub fn state_path(data_root: &Path) -> PathBuf {
    data_root.join("alerts-state.json")
}

impl AlertsState {
    /// The persisted cooldown records, or a fresh state when the file is
    /// missing, unreadable, or from a newer format.
    pub fn load(path: &Path) -> Self {
        let Ok(bytes) = std::fs::read(path) else {
            return Self::fresh();
        };
        match serde_json::from_slice::<Self>(&bytes) {
            Ok(mut state) if state.format <= ALERTS_FORMAT_VERSION => {
                state.format = ALERTS_FORMAT_VERSION;
                state
            }
            Ok(state) => {
                tracing::warn!(
                    format = state.format,
                    "alerts state is from a newer format, starting fresh"
                );
                Self::fresh()
            }
            Err(err) => {
                tracing::warn!(?err, "alerts state is corrupt, starting fresh");
                Self::fresh()
            }
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut document = self.clone();
        document.format = ALERTS_FORMAT_VERSION;
        let bytes = serde_json::to_vec_pretty(&document).map_err(std::io::Error::other)?;
        let temporary = path.with_extension("tmp");
        {
            let mut file = std::fs::File::create(&temporary)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
        }
        std::fs::rename(temporary, path)
    }

    fn fresh() -> Self {
        Self {
            format: ALERTS_FORMAT_VERSION,
            ..Self::default()
        }
    }
}

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or_default()
}

/// Human-readable decimal size, matching the thresholds the user sets in GB.
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// Run one alert pass. Called from the volume poller at most once a minute.
pub fn check_and_notify(app: &AppHandle, volumes: &[VolumeInfo]) {
    let state = app.state::<AppState>();
    let settings = state.settings();
    if !settings.low_disk_alert_enabled && settings.maintenance_reminder_days == 0 {
        return;
    }
    let permission_granted = notification_status(app) == "granted";
    if !permission_granted {
        return;
    }
    let _guard = state
        .alerts_lock
        .lock()
        .unwrap_or_else(|err| err.into_inner());
    let path = state_path(&state.store.paths.root);
    let mut alerts = AlertsState::load(&path);
    let now = now_unix();
    let locale = locale_of(&settings);
    let mut changed = false;

    if settings.low_disk_alert_enabled {
        let due = evaluate_low_disk_alerts(volumes, &settings, &alerts, now);
        let mut fired = Vec::new();
        for alert in &due {
            let (title, body) = low_disk_copy(locale, alert);
            match show(app, &title, &body) {
                Ok(()) => fired.push(alert.clone()),
                Err(err) => {
                    tracing::warn!(?err, volume = %alert.name, "cannot show low disk notification");
                }
            }
        }
        changed |= reconcile_alerts_state(&mut alerts, volumes, &settings, &fired, now);
        let forecasts = state.space_forecasts(volumes, now, false);
        let due = evaluate_forecast_alerts(&forecasts, volumes, &alerts, now);
        for forecast in &due {
            let (title, body) = forecast_copy(locale, forecast);
            match show(app, &title, &body) {
                Ok(()) => {
                    alerts
                        .forecast_notified
                        .insert(forecast.volume_id.clone(), now);
                    changed = true;
                }
                Err(err) => {
                    tracing::warn!(?err, volume = %forecast.name, "cannot show forecast notification");
                }
            }
        }
    }

    if settings.maintenance_reminder_days > 0 {
        let last_cleanup = last_cleanup_at(&state.store.paths.root);
        if should_remind_maintenance(last_cleanup, &settings, &alerts, now) {
            let (title, body) = maintenance_copy(locale, settings.maintenance_reminder_days);
            match show(app, &title, &body) {
                Ok(()) => {
                    alerts.last_maintenance_reminder = Some(now);
                    changed = true;
                }
                Err(err) => tracing::warn!(?err, "cannot show maintenance reminder"),
            }
        }
    }

    if changed && let Err(err) = alerts.save(&path) {
        tracing::warn!(?err, "cannot persist alerts state");
    }
}

pub fn notification_status(app: &AppHandle) -> String {
    app.notification()
        .permission_state()
        .map(permission_label)
        .unwrap_or("unknown")
        .to_owned()
}

pub fn request_notification_permission(app: &AppHandle) -> ApiResult<String> {
    app.notification()
        .request_permission()
        .map(permission_label)
        .map(str::to_owned)
        .map_err(notification_error)
}

pub fn send_test_notification(app: &AppHandle) -> ApiResult<()> {
    let settings = app.state::<AppState>().settings();
    let permission = app
        .notification()
        .permission_state()
        .map_err(notification_error)?;
    let permission = if permission == PermissionState::Granted {
        permission
    } else {
        app.notification()
            .request_permission()
            .map_err(notification_error)?
    };
    if permission != PermissionState::Granted {
        return Err(ApiError {
            code: "permission_denied".to_owned(),
            message: "notifications are not allowed for DustBunny in the system settings"
                .to_owned(),
        });
    }
    let (title, body) = test_copy(locale_of(&settings));
    show(app, &title, &body)
}

/// The timestamp of the newest cleanup journal entry, if any.
pub fn last_cleanup_at(data_root: &Path) -> Option<i64> {
    let path = data_root.join("cleanup").join("journal.jsonl");
    let mut file = std::fs::File::open(&path).ok()?;
    let length = file.metadata().ok()?.len();
    if length == 0 {
        return None;
    }
    let mut window = JOURNAL_TAIL;
    loop {
        let start = length.saturating_sub(window);
        let starts_at_line = if start == 0 {
            true
        } else {
            file.seek(SeekFrom::Start(start - 1)).ok()?;
            let mut previous = [0u8; 1];
            file.read_exact(&mut previous).ok()?;
            previous[0] == b'\n'
        };
        file.seek(SeekFrom::Start(start)).ok()?;
        let mut buffer = Vec::with_capacity(usize::try_from(length - start).ok()?);
        file.read_to_end(&mut buffer).ok()?;
        let text = String::from_utf8_lossy(&buffer);
        let mut lines: Vec<&str> = text.split('\n').collect();
        if !starts_at_line && !lines.is_empty() {
            lines.remove(0);
        }
        for line in lines.into_iter().rev() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            if let Some(at) = cleanup_at(line) {
                return Some(at);
            }
        }
        if start == 0 {
            return None;
        }
        window = window.saturating_mul(2).min(length);
    }
}

fn cleanup_at(line: &str) -> Option<i64> {
    let entry: serde_json::Value = serde_json::from_str(line).ok()?;
    let at = entry.get("at")?.as_str()?;
    let at = time::OffsetDateTime::parse(at.trim(), &time::format_description::well_known::Rfc3339)
        .ok()?;
    Some(at.unix_timestamp())
}

fn show(app: &AppHandle, title: &str, body: &str) -> ApiResult<()> {
    app.notification()
        .builder()
        .title(title)
        .body(body)
        .show()
        .map_err(notification_error)
}

fn notification_error(err: tauri_plugin_notification::Error) -> ApiError {
    ApiError {
        code: "notification".to_owned(),
        message: err.to_string(),
    }
}

fn permission_label(state: PermissionState) -> &'static str {
    match state {
        PermissionState::Granted => "granted",
        PermissionState::Denied => "denied",
        PermissionState::Prompt | PermissionState::PromptWithRationale => "prompt",
    }
}

fn threshold_bytes(settings: &Settings) -> u64 {
    u64::from(settings.low_disk_threshold_gb) * BYTES_PER_GB
}

fn free_percent(volume: &VolumeInfo) -> f64 {
    if volume.total_bytes == 0 {
        return 0.0;
    }
    volume.available_bytes as f64 * 100.0 / volume.total_bytes as f64
}

fn cooldown_elapsed(record: Option<&VolumeAlertRecord>, now: i64) -> bool {
    record
        .is_none_or(|record| now.saturating_sub(record.last_notified_at) >= ALERT_COOLDOWN_SECONDS)
}

fn has_recovered(volume: &VolumeInfo, settings: &Settings) -> bool {
    let recovered_percent = f64::from(
        settings
            .low_disk_threshold_pct
            .saturating_add(HYSTERESIS_PERCENT),
    );
    let recovered_bytes = threshold_bytes(settings).saturating_add(HYSTERESIS_BYTES);
    free_percent(volume) > recovered_percent && volume.available_bytes > recovered_bytes
}

fn locale_of(settings: &Settings) -> Locale {
    match settings.locale.as_deref().map(str::trim) {
        Some("ar") => Locale::Ar,
        _ => Locale::En,
    }
}

fn low_disk_copy(locale: Locale, alert: &LowDiskAlert) -> (String, String) {
    let free = format_bytes(alert.free_bytes);
    let body = match locale {
        Locale::En => format!(
            "{} is down to {} free — open DustBunny to see what's using space.",
            alert.name, free
        ),
        Locale::Ar => format!(
            "‏{}: تبقّت {} مساحة حرة — افتح DustBunny لمعرفة ما يستهلك المساحة.",
            alert.name, free
        ),
    };
    ("DustBunny".to_owned(), body)
}

fn maintenance_copy(locale: Locale, days: u32) -> (String, String) {
    let body = match locale {
        Locale::En if days == 1 => {
            "DustBunny hasn't checked for reclaimable space in 1 day — open Cleanup to review."
                .to_owned()
        }
        Locale::En => format!(
            "DustBunny hasn't checked for reclaimable space in {days} days — open Cleanup to review."
        ),
        Locale::Ar => format!(
            "لم يفحص DustBunny المساحة القابلة للاستعادة منذ {days} يوماً — افتح صفحة التنظيف للمراجعة."
        ),
    };
    ("DustBunny".to_owned(), body)
}

fn test_copy(locale: Locale) -> (String, String) {
    let body = match locale {
        Locale::En => {
            "Notifications are on. DustBunny will only speak up when disk space gets tight."
        }
        Locale::Ar => "الإشعارات مفعّلة. لن يزعجك DustBunny إلا عند اقتراب نفاد مساحة القرص.",
    };
    ("DustBunny".to_owned(), body.to_owned())
}

pub fn evaluate_forecast_alerts(
    forecasts: &[SpaceForecast],
    volumes: &[VolumeInfo],
    state: &AlertsState,
    now: i64,
) -> Vec<SpaceForecast> {
    forecasts
        .iter()
        .filter(|forecast| forecast.trend == ForecastTrend::Filling)
        .filter(|forecast| {
            matches!(
                forecast.confidence,
                ForecastConfidence::Medium | ForecastConfidence::High
            )
        })
        .filter(|forecast| {
            forecast
                .days_until_full
                .is_some_and(|days| days <= FORECAST_ALERT_DAYS)
        })
        .filter(|forecast| {
            volumes
                .iter()
                .any(|volume| volume.id == forecast.volume_id && is_alertable_volume(volume))
        })
        .filter(|forecast| {
            state
                .forecast_notified
                .get(&forecast.volume_id)
                .is_none_or(|last| now.saturating_sub(*last) >= FORECAST_ALERT_COOLDOWN_SECONDS)
        })
        .cloned()
        .collect()
}

fn forecast_copy(locale: Locale, forecast: &SpaceForecast) -> (String, String) {
    let days = forecast.days_until_full.unwrap_or(1).max(1);
    let body = match locale {
        Locale::En if days == 1 => format!(
            "{} is filling up — about 1 day of free space left at the current pace.",
            forecast.name
        ),
        Locale::En => format!(
            "{} is filling up — about {} days of free space left at the current pace.",
            forecast.name, days
        ),
        Locale::Ar if days == 1 => format!(
            "‏{} على وشك الامتلاء — تبقّى نحو يوم واحد من المساحة الحرة بهذا المعدل.",
            forecast.name
        ),
        Locale::Ar => format!(
            "‏{} على وشك الامتلاء — تبقّى نحو {} يومًا من المساحة الحرة بهذا المعدل.",
            forecast.name, days
        ),
    };
    ("DustBunny".to_owned(), body)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrowthAlert {
    pub location_key: String,
    pub delta: u64,
}

pub fn evaluate_growth_alert(
    growth: &dustbunny_core::growth::LocationGrowth,
    threshold_bytes: u64,
    state: &AlertsState,
    now: i64,
) -> Option<GrowthAlert> {
    if growth.delta <= 0 {
        return None;
    }
    let delta = growth.delta as u64;
    if delta < threshold_bytes {
        return None;
    }
    if state
        .growth_notified
        .get(&growth.location_key)
        .is_some_and(|last| now.saturating_sub(*last) < GROWTH_ALERT_COOLDOWN_SECONDS)
    {
        return None;
    }
    Some(GrowthAlert {
        location_key: growth.location_key.clone(),
        delta,
    })
}

fn english_amount(delta: i64, at_least: bool) -> String {
    let size = format_bytes(delta.max(0) as u64);
    if at_least {
        format!("at least {size}")
    } else {
        size
    }
}

fn arabic_amount(delta: i64, at_least: bool) -> String {
    let size = format_bytes(delta.max(0) as u64);
    if at_least {
        format!("{size} على الأقل")
    } else {
        size
    }
}

fn growth_copy(
    locale: Locale,
    growth: &dustbunny_core::growth::LocationGrowth,
    delta: u64,
) -> (String, String) {
    let location = growth.roots.join(", ");
    let size = format_bytes(delta);
    let body = match locale {
        Locale::En => {
            let mut text = format!("{location} grew {size} since the previous scan.");
            if let Some(folder) = growth.folders.first() {
                text.push_str(&format!(
                    " {} grew by {}",
                    folder.path,
                    english_amount(folder.delta, folder.at_least)
                ));
                if let Some(child) = &folder.top_child {
                    text.push_str(&format!(
                        ", including {} ({})",
                        child.name,
                        english_amount(child.delta, child.at_least)
                    ));
                }
                text.push('.');
            }
            text
        }
        Locale::Ar => {
            let mut text = format!("\u{200f}{location} زاد بمقدار {size} منذ الفحص السابق.");
            if let Some(folder) = growth.folders.first() {
                text.push_str(&format!(
                    " وزاد {} بمقدار {}",
                    folder.path,
                    arabic_amount(folder.delta, folder.at_least)
                ));
                if let Some(child) = &folder.top_child {
                    text.push_str(&format!("، بما في ذلك {}", child.name));
                }
                text.push('.');
            }
            text
        }
    };
    ("DustBunny".to_owned(), body)
}

pub fn check_growth_alert(
    app: &AppHandle,
    growth: &dustbunny_core::growth::LocationGrowth,
    now: i64,
) {
    let state = app.state::<AppState>();
    let settings = state.settings();
    if !settings.growth_alert_enabled || notification_status(app) != "granted" {
        return;
    }
    let threshold = u64::from(settings.growth_alert_gb) * BYTES_PER_GB;
    let _guard = state
        .alerts_lock
        .lock()
        .unwrap_or_else(|err| err.into_inner());
    let path = state_path(&state.store.paths.root);
    let mut alerts = AlertsState::load(&path);
    let Some(alert) = evaluate_growth_alert(growth, threshold, &alerts, now) else {
        return;
    };
    let (title, body) = growth_copy(locale_of(&settings), growth, alert.delta);
    match show(app, &title, &body) {
        Ok(()) => {
            alerts.growth_notified.insert(alert.location_key, now);
            if let Err(err) = alerts.save(&path) {
                tracing::warn!(?err, "cannot persist alerts state");
            }
        }
        Err(err) => tracing::warn!(?err, "cannot show growth notification"),
    }
}

/// Compare a freshly saved record with the previous run of the same location
/// and notify when it grew past the configured threshold.
pub fn check_growth_after_scan(app: &AppHandle, saved: &dustbunny_core::store::SnapshotMeta) {
    let state = app.state::<AppState>();
    if !state.settings().growth_alert_enabled {
        return;
    }
    let Ok(metas) = state.store.list() else {
        return;
    };
    let Some(key) = saved.location_key() else {
        return;
    };
    let Some(previous) = metas.iter().find(|meta| {
        meta.id != saved.id
            && meta.status == dustbunny_core::scan::ScanStatus::Complete
            && meta.location_key().as_deref() == Some(key.as_str())
            && meta.created_at < saved.created_at
    }) else {
        return;
    };
    let Some(growth) = dustbunny_core::growth::between_runs(previous, saved, 3) else {
        return;
    };
    check_growth_alert(app, &growth, now_unix());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn alerting_settings() -> Settings {
        Settings {
            low_disk_alert_enabled: true,
            low_disk_threshold_pct: 10,
            low_disk_threshold_gb: 15,
            ..Settings::default()
        }
    }

    fn volume(id: &str, total_bytes: u64, free_bytes: u64) -> VolumeInfo {
        VolumeInfo {
            id: id.to_owned(),
            name: format!("Volume {id}"),
            mount: format!("/Volumes/{id}"),
            file_system: "apfs".to_owned(),
            total_bytes,
            available_bytes: free_bytes,
            used_bytes: total_bytes.saturating_sub(free_bytes),
            removable: false,
            network: false,
            read_only: false,
            kind: "ssd".to_owned(),
            is_home: false,
            disk_id: String::new(),
            disk_name: String::new(),
            disk_index: None,
            purgeable_bytes: None,
        }
    }

    fn gb(value: u64) -> u64 {
        value * BYTES_PER_GB
    }

    fn state() -> AlertsState {
        AlertsState::fresh()
    }

    fn temp_dir(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "dustbunny-alerts-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn triggers_on_free_percentage() {
        let settings = Settings {
            low_disk_threshold_gb: 1,
            ..alerting_settings()
        };
        let alerts =
            evaluate_low_disk_alerts(&[volume("a", gb(100), gb(5))], &settings, &state(), 0);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].volume_id, "a");
        assert_eq!(alerts[0].free_bytes, gb(5));
        assert_eq!(alerts[0].total_bytes, gb(100));

        let healthy =
            evaluate_low_disk_alerts(&[volume("a", gb(100), gb(11))], &settings, &state(), 0);
        assert!(healthy.is_empty());
    }

    #[test]
    fn triggers_on_free_bytes() {
        let settings = alerting_settings();
        let alerts =
            evaluate_low_disk_alerts(&[volume("a", gb(100), gb(12))], &settings, &state(), 0);
        assert_eq!(alerts.len(), 1);

        let healthy =
            evaluate_low_disk_alerts(&[volume("a", gb(100), gb(16))], &settings, &state(), 0);
        assert!(healthy.is_empty());
    }

    #[test]
    fn one_alert_per_volume_when_both_triggers_apply() {
        let alerts = evaluate_low_disk_alerts(
            &[volume("a", gb(100), gb(5))],
            &alerting_settings(),
            &state(),
            0,
        );
        assert_eq!(alerts.len(), 1);
    }

    #[test]
    fn ignores_network_removable_read_only_and_small_volumes() {
        let mut network = volume("network", gb(100), gb(1));
        network.network = true;
        let mut removable = volume("usb", gb(100), gb(1));
        removable.removable = true;
        let mut read_only = volume("snapshot", gb(100), gb(1));
        read_only.read_only = true;
        let small = volume("small", BYTES_PER_GB - 1, 0);
        let local = volume("local", gb(100), gb(1));

        let alerts = evaluate_low_disk_alerts(
            &[network, removable, read_only, small, local],
            &alerting_settings(),
            &state(),
            0,
        );

        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].volume_id, "local");
    }

    #[test]
    fn keeps_one_alert_per_volume_per_day() {
        let settings = alerting_settings();
        let volumes = [volume("a", gb(100), gb(5))];
        let now = 1_000_000_000;
        let mut alerts = state();
        alerts.volume_notified.insert(
            "a".to_owned(),
            VolumeAlertRecord {
                last_notified_at: now - 60,
                free_bytes: gb(5),
            },
        );
        assert!(evaluate_low_disk_alerts(&volumes, &settings, &alerts, now).is_empty());

        alerts.volume_notified.insert(
            "a".to_owned(),
            VolumeAlertRecord {
                last_notified_at: now - ALERT_COOLDOWN_SECONDS,
                free_bytes: gb(5),
            },
        );
        assert_eq!(
            evaluate_low_disk_alerts(&volumes, &settings, &alerts, now).len(),
            1
        );
    }

    #[test]
    fn clears_the_cooldown_only_after_hysteresis_recovery() {
        let settings = Settings {
            low_disk_threshold_gb: 1,
            ..alerting_settings()
        };
        let now = 1_000_000_000;
        let mut state = state();
        state.volume_notified.insert(
            "a".to_owned(),
            VolumeAlertRecord {
                last_notified_at: now - 60,
                free_bytes: gb(5),
            },
        );

        let barely_recovered = [volume("a", gb(100), gb(11))];
        assert!(
            evaluate_low_disk_alerts(&barely_recovered, &settings, &state, now + 60).is_empty()
        );
        assert!(!reconcile_alerts_state(
            &mut state,
            &barely_recovered,
            &settings,
            &[],
            now + 60
        ));
        assert!(state.volume_notified.contains_key("a"));
        assert!(
            evaluate_low_disk_alerts(&[volume("a", gb(100), gb(8))], &settings, &state, now + 120)
                .is_empty()
        );

        let recovered = [volume("a", gb(100), gb(13))];
        assert!(reconcile_alerts_state(
            &mut state,
            &recovered,
            &settings,
            &[],
            now + 120
        ));
        assert!(!state.volume_notified.contains_key("a"));
        assert_eq!(
            evaluate_low_disk_alerts(&[volume("a", gb(100), gb(8))], &settings, &state, now + 180)
                .len(),
            1
        );
    }

    #[test]
    fn records_the_alerts_that_fired() {
        let settings = alerting_settings();
        let volumes = [volume("a", gb(100), gb(5))];
        let now = 500;
        let due = evaluate_low_disk_alerts(&volumes, &settings, &state(), now);
        let mut state = state();
        assert!(reconcile_alerts_state(
            &mut state, &volumes, &settings, &due, now
        ));
        let record = state.volume_notified.get("a").unwrap();
        assert_eq!(record.last_notified_at, now);
        assert_eq!(record.free_bytes, gb(5));
        assert!(evaluate_low_disk_alerts(&volumes, &settings, &state, now + 60).is_empty());
    }

    #[test]
    fn maintenance_reminder_is_off_by_default() {
        assert!(!should_remind_maintenance(
            None,
            &Settings::default(),
            &state(),
            0
        ));
    }

    #[test]
    fn maintenance_reminder_follows_the_cleanup_window() {
        let settings = Settings {
            maintenance_reminder_days: 14,
            ..Settings::default()
        };
        let now = 2_000_000_000;
        let window = 14 * SECONDS_PER_DAY;

        assert!(should_remind_maintenance(None, &settings, &state(), now));
        assert!(!should_remind_maintenance(
            Some(now - window + 60),
            &settings,
            &state(),
            now
        ));
        assert!(should_remind_maintenance(
            Some(now - window - 60),
            &settings,
            &state(),
            now
        ));

        let reminded = AlertsState {
            last_maintenance_reminder: Some(now - window + 60),
            ..AlertsState::fresh()
        };
        assert!(!should_remind_maintenance(
            Some(now - window - 60),
            &settings,
            &reminded,
            now
        ));
        let stale = AlertsState {
            last_maintenance_reminder: Some(now - window),
            ..AlertsState::fresh()
        };
        assert!(should_remind_maintenance(
            Some(now - window - 60),
            &settings,
            &stale,
            now
        ));
        assert!(!should_remind_maintenance(
            Some(now),
            &settings,
            &stale,
            now
        ));
    }

    #[test]
    fn alerts_state_round_trips_and_tolerates_corruption() {
        let dir = temp_dir("state");
        let path = dir.join("alerts-state.json");
        let mut state = AlertsState::fresh();
        state.volume_notified.insert(
            "a".to_owned(),
            VolumeAlertRecord {
                last_notified_at: 42,
                free_bytes: 1_234,
            },
        );
        state.last_maintenance_reminder = Some(99);
        state.save(&path).unwrap();

        let loaded = AlertsState::load(&path);
        assert_eq!(loaded.format, ALERTS_FORMAT_VERSION);
        assert_eq!(loaded.last_maintenance_reminder, Some(99));
        let record = loaded.volume_notified.get("a").unwrap();
        assert_eq!(record.last_notified_at, 42);
        assert_eq!(record.free_bytes, 1_234);

        std::fs::write(&path, b"{not json").unwrap();
        let reset = AlertsState::load(&path);
        assert_eq!(reset.format, ALERTS_FORMAT_VERSION);
        assert!(reset.volume_notified.is_empty());
        assert_eq!(reset.last_maintenance_reminder, None);

        std::fs::write(&path, br#"{"format":9}"#).unwrap();
        assert_eq!(AlertsState::load(&path).format, ALERTS_FORMAT_VERSION);
        struct_assert_default(&AlertsState::load(&dir.join("missing.json")));

        std::fs::remove_dir_all(dir).unwrap();
    }

    fn struct_assert_default(state: &AlertsState) {
        assert!(state.volume_notified.is_empty());
        assert_eq!(state.last_maintenance_reminder, None);
    }

    #[test]
    fn reads_the_newest_cleanup_entry_from_the_journal() {
        let dir = temp_dir("journal");
        let cleanup = dir.join("cleanup");
        std::fs::create_dir_all(&cleanup).unwrap();
        let path = cleanup.join("journal.jsonl");
        assert_eq!(last_cleanup_at(&dir), None);

        std::fs::write(
            &path,
            concat!(
                r#"{"at":"2026-01-02T00:00:00Z","bytes":10}"#,
                "\n",
                r#"{"at":"2026-01-03T00:00:00Z","bytes":20}"#,
                "\n",
                "{broken",
            ),
        )
        .unwrap();
        let expected = time::OffsetDateTime::parse(
            "2026-01-03T00:00:00Z",
            &time::format_description::well_known::Rfc3339,
        )
        .unwrap()
        .unix_timestamp();
        assert_eq!(last_cleanup_at(&dir), Some(expected));

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn formats_sizes_decimal() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(999), "999 B");
        assert_eq!(format_bytes(1_500_000_000), "1.5 GB");
        assert_eq!(format_bytes(42_300_000_000), "42.3 GB");
        assert_eq!(format_bytes(2_000_000_000_000), "2.0 TB");
    }

    fn filling_forecast(
        id: &str,
        days: Option<u32>,
        confidence: ForecastConfidence,
    ) -> SpaceForecast {
        let volume = volume(id, gb(500), gb(60));
        SpaceForecast {
            volume_id: volume.id.clone(),
            name: volume.name.clone(),
            mount: volume.mount.clone(),
            total_bytes: volume.total_bytes,
            available_bytes: volume.available_bytes,
            trend: ForecastTrend::Filling,
            bytes_per_day: gb(2) as i64,
            days_until_full: days,
            projected_full_at: None,
            confidence,
            sample_count: 24,
            span_hours: 24,
        }
    }

    #[test]
    fn forecast_alerts_only_when_a_volume_fills_soon() {
        let volumes = [volume("a", gb(500), gb(60)), volume("b", gb(500), gb(60))];
        let soon = filling_forecast("a", Some(5), ForecastConfidence::High);
        let later = filling_forecast("b", Some(30), ForecastConfidence::High);
        let unsure = filling_forecast("b", Some(5), ForecastConfidence::Low);
        let state = state();
        let due = evaluate_forecast_alerts(
            &[soon.clone(), later, unsure.clone()],
            &volumes,
            &state,
            1_000,
        );
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].volume_id, "a");

        let mut cooldown = state.clone();
        cooldown.forecast_notified.insert("a".to_owned(), 1_000);
        assert!(
            evaluate_forecast_alerts(std::slice::from_ref(&soon), &volumes, &cooldown, 1_060)
                .is_empty()
        );
        assert!(
            evaluate_forecast_alerts(
                std::slice::from_ref(&soon),
                &volumes,
                &cooldown,
                1_000 + FORECAST_ALERT_COOLDOWN_SECONDS
            )
            .len()
                == 1
        );
        assert!(evaluate_forecast_alerts(&[unsure], &volumes, &state, 1_000).is_empty());

        let (_, body) = forecast_copy(Locale::En, &due[0]);
        assert!(body.contains("about 5 days"));
        let (_, arabic) = forecast_copy(Locale::Ar, &due[0]);
        assert!(arabic.contains("5"));
        let one_day = filling_forecast("a", Some(1), ForecastConfidence::High);
        let (_, body_one) = forecast_copy(Locale::En, &one_day);
        assert!(body_one.contains("about 1 day "));
        let (_, arabic_one) = forecast_copy(Locale::Ar, &one_day);
        assert!(arabic_one.contains("يوم واحد"));
    }

    fn sample_growth() -> dustbunny_core::growth::LocationGrowth {
        use dustbunny_core::growth::{FolderGrowth, GrowthChild, LocationGrowth};
        LocationGrowth {
            location_key: "/Users/me".to_owned(),
            roots: vec!["/Users/me".to_owned()],
            span_days: 7.0,
            base_scan_id: "base".to_owned(),
            target_scan_id: "target".to_owned(),
            base_at: "2026-12-01T00:00:00Z".to_owned(),
            target_at: "2026-12-08T00:00:00Z".to_owned(),
            base_allocated: 100_000_000_000,
            target_allocated: 108_000_000_000,
            delta: 8_000_000_000,
            folders_recorded: true,
            folders: vec![FolderGrowth {
                path: "/Users/me/Library/Caches".to_owned(),
                name: "Caches".to_owned(),
                base_allocated: 1_000_000_000,
                target_allocated: 7_000_000_000,
                delta: 6_000_000_000,
                at_least: false,
                points: Vec::new(),
                top_child: Some(GrowthChild {
                    path: "/Users/me/Library/Caches/com.foo.app".to_owned(),
                    name: "com.foo.app".to_owned(),
                    delta: 5_000_000_000,
                    allocated: 6_000_000_000,
                    at_least: true,
                }),
            }],
        }
    }

    #[test]
    fn growth_alert_respects_threshold_and_cooldown() {
        let growth = sample_growth();
        let state = state();
        assert!(evaluate_growth_alert(&growth, gb(9), &state, 1_000).is_none());
        let alert = evaluate_growth_alert(&growth, gb(5), &state, 1_000).expect("alert");
        assert_eq!(alert.location_key, "/Users/me");
        assert_eq!(alert.delta, gb(8));

        let mut cooldown = state.clone();
        cooldown
            .growth_notified
            .insert("/Users/me".to_owned(), 1_000);
        assert!(evaluate_growth_alert(&growth, gb(5), &cooldown, 1_060).is_none());
        assert!(
            evaluate_growth_alert(
                &growth,
                gb(5),
                &cooldown,
                1_000 + GROWTH_ALERT_COOLDOWN_SECONDS
            )
            .is_some()
        );

        let shrinking = dustbunny_core::growth::LocationGrowth {
            delta: -(gb(8) as i64),
            ..growth
        };
        assert!(evaluate_growth_alert(&shrinking, gb(5), &state, 1_000).is_none());
    }

    #[test]
    fn growth_copy_names_the_folder_and_child() {
        let growth = sample_growth();
        let (title, body) = growth_copy(Locale::En, &growth, gb(8));
        assert_eq!(title, "DustBunny");
        assert!(body.contains("/Users/me grew 8.0 GB since the previous scan."));
        assert!(body.contains("/Users/me/Library/Caches"));
        assert!(body.contains("including com.foo.app (at least 5.0 GB)"));
        let (_, arabic) = growth_copy(Locale::Ar, &growth, gb(8));
        assert!(arabic.contains("com.foo.app"));
        assert!(arabic.contains("8.0 GB"));
    }
}
