//! Free-space history and disk-full forecasting.
//!
//! The desktop app records one reading per volume per hour while it runs. A
//! linear fit over the recent readings turns those samples into a growth rate
//! and, when free space is shrinking, the day the volume would fill at that
//! pace.

use crate::error::{Error, Result};
use crate::volumes::VolumeInfo;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const SPACE_HISTORY_DIR: &str = "space";
pub const SPACE_HISTORY_FILE: &str = "history.json";
pub const SPACE_HISTORY_FORMAT: u32 = 1;
pub const RETENTION_DAYS: i64 = 90;
pub const SAMPLE_INTERVAL_SECS: i64 = 60 * 60;
const MAX_SAMPLES_PER_VOLUME: usize = 2400;
const FORECAST_WINDOW_DAYS: i64 = 14;
const MIN_SPAN_SECS: i64 = 24 * 60 * 60;
const SECONDS_PER_DAY: i64 = 86_400;
const MAX_FORECAST_DAYS: f64 = 3650.0;
const MIN_CHANGE_FRACTION: f64 = 0.005;
const MIN_CHANGE_BYTES: f64 = 32.0 * 1024.0 * 1024.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForecastTrend {
    #[default]
    Stable,
    Filling,
    Freeing,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForecastConfidence {
    #[default]
    None,
    Low,
    Medium,
    High,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceSample {
    pub at: i64,
    pub volume_id: String,
    pub mount: String,
    pub name: String,
    pub total_bytes: u64,
    pub available_bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SpaceForecast {
    pub volume_id: String,
    pub name: String,
    pub mount: String,
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub trend: ForecastTrend,
    /// Estimated change in used bytes per day; negative when space returns.
    pub bytes_per_day: i64,
    pub days_until_full: Option<u32>,
    pub projected_full_at: Option<i64>,
    pub confidence: ForecastConfidence,
    pub sample_count: usize,
    pub span_hours: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct SpaceHistory {
    pub format: u32,
    pub samples: Vec<SpaceSample>,
}

impl Default for SpaceHistory {
    fn default() -> Self {
        Self {
            format: SPACE_HISTORY_FORMAT,
            samples: Vec::new(),
        }
    }
}

pub fn history_path(data_root: &Path) -> PathBuf {
    data_root.join(SPACE_HISTORY_DIR).join(SPACE_HISTORY_FILE)
}

impl SpaceHistory {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.is_file() {
            return Ok(Self::default());
        }
        let bytes = fs::read(path)?;
        let history: Self = serde_json::from_slice(&bytes)?;
        if history.format > SPACE_HISTORY_FORMAT {
            return Err(Error::UnsupportedFormat(format!(
                "space history format {} is newer than this app supports ({SPACE_HISTORY_FORMAT})",
                history.format
            )));
        }
        Ok(history)
    }

    pub fn load_lenient(path: &Path) -> Self {
        Self::load(path).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut document = self.clone();
        document.format = SPACE_HISTORY_FORMAT;
        let bytes = serde_json::to_vec_pretty(&document)?;
        let temporary = path.with_extension("tmp");
        {
            let mut file = fs::File::create(&temporary)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
        }
        fs::rename(temporary, path)?;
        Ok(())
    }

    /// Append a reading for every local volume that has not been read in the
    /// last hour, dropping samples outside the retention window.
    pub fn record(&mut self, volumes: &[VolumeInfo], now: i64) -> bool {
        let mut changed = self.tidy(now);
        for volume in volumes {
            if volume.network || volume.total_bytes == 0 {
                continue;
            }
            let recently_read = self
                .samples
                .iter()
                .rev()
                .find(|sample| sample.volume_id == volume.id)
                .is_some_and(|sample| now.saturating_sub(sample.at) < SAMPLE_INTERVAL_SECS);
            if recently_read {
                continue;
            }
            self.samples.push(SpaceSample {
                at: now,
                volume_id: volume.id.clone(),
                mount: volume.mount.clone(),
                name: volume.name.clone(),
                total_bytes: volume.total_bytes,
                available_bytes: volume.available_bytes,
            });
            changed = true;
        }
        changed
    }

    fn tidy(&mut self, now: i64) -> bool {
        let oldest = now - RETENTION_DAYS * SECONDS_PER_DAY;
        let mut counts: HashMap<String, usize> = HashMap::new();
        let mut kept: Vec<SpaceSample> = Vec::with_capacity(self.samples.len());
        for sample in self.samples.iter().rev() {
            if sample.at < oldest {
                continue;
            }
            let count = counts.entry(sample.volume_id.clone()).or_default();
            if *count >= MAX_SAMPLES_PER_VOLUME {
                continue;
            }
            *count += 1;
            kept.push(sample.clone());
        }
        kept.reverse();
        let changed = kept.len() != self.samples.len();
        self.samples = kept;
        changed
    }

    pub fn forecasts(&self, volumes: &[VolumeInfo], now: i64) -> Vec<SpaceForecast> {
        volumes
            .iter()
            .map(|volume| forecast_from_samples(volume, &self.samples, now))
            .collect()
    }
}

pub fn forecast_from_samples(
    volume: &VolumeInfo,
    samples: &[SpaceSample],
    now: i64,
) -> SpaceForecast {
    let base = SpaceForecast {
        volume_id: volume.id.clone(),
        name: volume.name.clone(),
        mount: volume.mount.clone(),
        total_bytes: volume.total_bytes,
        available_bytes: volume.available_bytes,
        trend: ForecastTrend::Stable,
        bytes_per_day: 0,
        days_until_full: None,
        projected_full_at: None,
        confidence: ForecastConfidence::None,
        sample_count: 0,
        span_hours: 0,
    };
    let cutoff = now - FORECAST_WINDOW_DAYS * SECONDS_PER_DAY;
    let mut recent: Vec<&SpaceSample> = samples
        .iter()
        .filter(|sample| sample.volume_id == volume.id && sample.at >= cutoff && sample.at <= now)
        .collect();
    recent.sort_by_key(|sample| sample.at);
    recent.dedup_by_key(|sample| sample.at);
    if recent.len() < 2 {
        return SpaceForecast {
            sample_count: recent.len(),
            ..base
        };
    }
    let first = recent[0];
    let last = recent[recent.len() - 1];
    let span_secs = last.at - first.at;
    let span_hours = u32::try_from(span_secs / 3600).unwrap_or(u32::MAX);
    let span_days = span_secs as f64 / SECONDS_PER_DAY as f64;
    let confidence = if span_secs < MIN_SPAN_SECS {
        ForecastConfidence::None
    } else if span_days >= 7.0 && recent.len() >= 3 {
        ForecastConfidence::High
    } else if span_days >= 3.0 && recent.len() >= 3 {
        ForecastConfidence::Medium
    } else {
        ForecastConfidence::Low
    };
    if confidence == ForecastConfidence::None {
        return SpaceForecast {
            sample_count: recent.len(),
            span_hours,
            confidence,
            ..base
        };
    }
    let count = recent.len() as f64;
    let mean_x = recent
        .iter()
        .map(|sample| (sample.at - first.at) as f64 / SECONDS_PER_DAY as f64)
        .sum::<f64>()
        / count;
    let mean_y = recent
        .iter()
        .map(|sample| sample.available_bytes as f64)
        .sum::<f64>()
        / count;
    let mut covariance = 0.0;
    let mut variance = 0.0;
    for sample in &recent {
        let x = (sample.at - first.at) as f64 / SECONDS_PER_DAY as f64 - mean_x;
        let y = sample.available_bytes as f64 - mean_y;
        covariance += x * y;
        variance += x * x;
    }
    if variance <= 0.0 {
        return SpaceForecast {
            sample_count: recent.len(),
            span_hours,
            confidence: ForecastConfidence::None,
            ..base
        };
    }
    let used_slope = -(covariance / variance);
    let predicted_used_change = used_slope * span_days;
    let threshold = (volume.total_bytes as f64 * MIN_CHANGE_FRACTION).max(MIN_CHANGE_BYTES);
    if predicted_used_change >= threshold && used_slope > 0.0 {
        let mut forecast = SpaceForecast {
            trend: ForecastTrend::Filling,
            bytes_per_day: used_slope.round() as i64,
            confidence,
            sample_count: recent.len(),
            span_hours,
            ..base
        };
        let available = volume.available_bytes as f64;
        let days = available / used_slope;
        if days.is_finite() && days > 0.0 && days <= MAX_FORECAST_DAYS {
            let rounded = (days.ceil() as u32).max(1);
            forecast.days_until_full = Some(rounded);
            forecast.projected_full_at = Some(now + (days * SECONDS_PER_DAY as f64) as i64);
        }
        return forecast;
    }
    if predicted_used_change <= -threshold && used_slope < 0.0 {
        return SpaceForecast {
            trend: ForecastTrend::Freeing,
            bytes_per_day: used_slope.round() as i64,
            confidence,
            sample_count: recent.len(),
            span_hours,
            ..base
        };
    }
    SpaceForecast {
        confidence,
        sample_count: recent.len(),
        span_hours,
        ..base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1_000_000_000;
    const MIB: u64 = 1024 * 1024;

    fn volume(id: &str, total: u64, available: u64) -> VolumeInfo {
        VolumeInfo {
            id: id.to_owned(),
            name: "Macintosh HD".to_owned(),
            mount: "/".to_owned(),
            file_system: "apfs".to_owned(),
            total_bytes: total,
            available_bytes: available,
            used_bytes: total.saturating_sub(available),
            removable: false,
            network: false,
            read_only: false,
            kind: "ssd".to_owned(),
            is_home: true,
            disk_id: String::new(),
            disk_name: String::new(),
            disk_index: None,
            purgeable_bytes: None,
        }
    }

    fn sample(at: i64, id: &str, total: u64, available: u64) -> SpaceSample {
        SpaceSample {
            at,
            volume_id: id.to_owned(),
            mount: "/".to_owned(),
            name: "Macintosh HD".to_owned(),
            total_bytes: total,
            available_bytes: available,
        }
    }

    #[test]
    fn forecasts_a_steady_fill() {
        let total = 1000 * GB;
        let hour = 3600;
        let per_hour = GB;
        let samples: Vec<SpaceSample> = (0..=168)
            .map(|index| sample(index * hour, "v", total, 500 * GB - index as u64 * per_hour))
            .collect();
        let now = 168 * hour;
        let live = volume("v", total, 500 * GB - 168 * per_hour);
        let forecast = forecast_from_samples(&live, &samples, now);
        assert_eq!(forecast.trend, ForecastTrend::Filling);
        assert_eq!(forecast.confidence, ForecastConfidence::High);
        assert_eq!(forecast.bytes_per_day, (24 * GB) as i64);
        let available = live.available_bytes;
        let expected_days = (available as f64 / (24 * GB) as f64).ceil() as u32;
        assert_eq!(forecast.days_until_full, Some(expected_days));
        assert!(forecast.projected_full_at.is_some());
        assert_eq!(forecast.span_hours, 168);
    }

    #[test]
    fn ignores_noise_and_reports_stable() {
        let total = 500 * GB;
        let hour = 3600;
        let samples: Vec<SpaceSample> = (0..=48)
            .map(|index| {
                let jitter = if index % 2 == 0 { 0 } else { 10 * MIB };
                sample(index * hour, "v", total, 100 * GB + jitter)
            })
            .collect();
        let live = volume("v", total, 100 * GB);
        let forecast = forecast_from_samples(&live, &samples, 48 * hour);
        assert_eq!(forecast.trend, ForecastTrend::Stable);
        assert_eq!(forecast.bytes_per_day, 0);
        assert!(forecast.days_until_full.is_none());
        assert!(forecast.confidence != ForecastConfidence::None);
    }

    #[test]
    fn reports_freeing_when_space_returns() {
        let total = 500 * GB;
        let hour = 3600;
        let samples: Vec<SpaceSample> = (0..=72)
            .map(|index| sample(index * hour, "v", total, 50 * GB + index as u64 * GB))
            .collect();
        let live = volume("v", total, 122 * GB);
        let forecast = forecast_from_samples(&live, &samples, 72 * hour);
        assert_eq!(forecast.trend, ForecastTrend::Freeing);
        assert!(forecast.bytes_per_day < 0);
        assert!(forecast.days_until_full.is_none());
    }

    #[test]
    fn needs_more_than_a_day_of_samples() {
        let total = 500 * GB;
        let hour = 3600;
        let samples = vec![
            sample(0, "v", total, 200 * GB),
            sample(6 * hour, "v", total, 199 * GB),
        ];
        let live = volume("v", total, 199 * GB);
        let forecast = forecast_from_samples(&live, &samples, 6 * hour);
        assert_eq!(forecast.trend, ForecastTrend::Stable);
        assert_eq!(forecast.confidence, ForecastConfidence::None);
        assert!(forecast.days_until_full.is_none());

        let single = forecast_from_samples(&live, &samples[..1], 6 * hour);
        assert_eq!(single.sample_count, 1);
        assert!(single.days_until_full.is_none());
    }

    #[test]
    fn ignores_other_volumes_and_old_samples() {
        let total = 500 * GB;
        let hour = 3600;
        let now = 100 * 24 * hour;
        let mut samples = vec![
            sample(now - 200 * 24 * hour, "v", total, 200 * GB),
            sample(now - 20 * 24 * hour, "v", total, 200 * GB),
        ];
        for day in 0..8 {
            samples.push(sample(
                now - (7 - day) * 24 * hour,
                "v",
                total,
                150 * GB - day as u64 * 5 * GB,
            ));
        }
        for day in 0..8 {
            samples.push(sample(now - (7 - day) * 24 * hour, "other", total, 10 * GB));
        }
        let live = volume("v", total, 150 * GB - 7 * 5 * GB);
        let forecast = forecast_from_samples(&live, &samples, now);
        assert_eq!(forecast.sample_count, 8);
        assert_eq!(forecast.bytes_per_day, (5 * GB) as i64);
        assert_eq!(forecast.trend, ForecastTrend::Filling);
    }

    #[test]
    fn record_throttles_samples_and_prunes_old_ones() {
        let total = 100 * GB;
        let live = volume("v", total, 50 * GB);
        let mut history = SpaceHistory::default();
        let hourly = SAMPLE_INTERVAL_SECS;
        assert!(history.record(std::slice::from_ref(&live), 0));
        assert_eq!(history.samples.len(), 1);
        assert!(!history.record(std::slice::from_ref(&live), hourly - 1));
        assert_eq!(history.samples.len(), 1);
        assert!(history.record(std::slice::from_ref(&live), hourly));
        assert_eq!(history.samples.len(), 2);

        let later = RETENTION_DAYS * SECONDS_PER_DAY + hourly;
        assert!(history.record(&[live], later));
        assert_eq!(history.samples.len(), 2);
        assert!(
            history
                .samples
                .iter()
                .all(|s| s.at >= later - RETENTION_DAYS * SECONDS_PER_DAY)
        );

        let network = VolumeInfo {
            network: true,
            ..volume("net", total, 50 * GB)
        };
        let mut fresh = SpaceHistory::default();
        assert!(!fresh.record(&[network], now_placeholder()));
    }

    fn now_placeholder() -> i64 {
        10_000
    }

    #[test]
    fn rounds_trip_through_disk() {
        let dir = std::env::temp_dir().join(format!("dustbunny-space-{}", uuid::Uuid::now_v7()));
        let path = history_path(&dir);
        let mut history = SpaceHistory::default();
        let live = volume("v", 100 * GB, 50 * GB);
        history.record(&[live], 1_000);
        history.save(&path).unwrap();
        let loaded = SpaceHistory::load(&path).unwrap();
        assert_eq!(loaded.samples, history.samples);
        assert_eq!(loaded.format, SPACE_HISTORY_FORMAT);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn forecasts_stay_in_volume_order() {
        let history = SpaceHistory::default();
        let a = volume("a", 100 * GB, 50 * GB);
        let b = volume("b", 100 * GB, 60 * GB);
        let forecasts = history.forecasts(&[a, b], 1_000);
        assert_eq!(forecasts.len(), 2);
        assert_eq!(forecasts[0].volume_id, "a");
        assert_eq!(forecasts[1].volume_id, "b");
        assert!(forecasts.iter().all(|f| f.days_until_full.is_none()));
    }

    #[test]
    fn already_full_volume_does_not_report_zero_days() {
        let total = 500 * GB;
        let hour = 3600;
        let samples: Vec<SpaceSample> = (0..=72)
            .map(|index| sample(index * hour, "v", total, 100 * GB - index as u64 * GB))
            .collect();
        let full = volume("v", total, 0);
        let forecast = forecast_from_samples(&full, &samples, 72 * hour);
        assert_eq!(forecast.trend, ForecastTrend::Filling);
        assert_eq!(forecast.days_until_full, None);

        let nearly_full = volume("v", total, 5 * GB);
        let forecast = forecast_from_samples(&nearly_full, &samples, 72 * hour);
        assert_eq!(forecast.days_until_full, Some(1));
    }
}
