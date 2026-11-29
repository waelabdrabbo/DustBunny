//! Read-only, unprivileged S.M.A.R.T. disk health probing.
//!
//! Probes local physical `disk_id` values concurrently via `std::thread::scope`,
//! caches results for 5 minutes (invalidated on mount/unmount), and degrades
//! cleanly to `HealthStatus::Unavailable` on enclosures, VMs, or permission
//! boundaries without ever prompting for elevation.

use crate::now_rfc3339;
use crate::volumes::{VolumeInfo, list_volumes_with_disks};
use plist::Value as PlistValue;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::io::Cursor;
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const CACHE_TTL: Duration = Duration::from_secs(5 * 60);
const WARNING_WEAR_PCT: u8 = 90;
const WARNING_TEMP_C: i16 = 65;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthStatus {
    Verified,
    Warning,
    Failing,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskHealth {
    pub disk_id: String,
    pub status: HealthStatus,
    pub temperature_c: Option<i16>,
    pub wear_used_pct: Option<u8>,
    pub power_on_hours: Option<u64>,
    pub critical_warning: bool,
    pub source: String,
    pub checked_at: String,
}

impl DiskHealth {
    pub fn unavailable(
        disk_id: impl Into<String>,
        source: impl Into<String>,
        checked_at: String,
    ) -> Self {
        Self {
            disk_id: disk_id.into(),
            status: HealthStatus::Unavailable,
            temperature_c: None,
            wear_used_pct: None,
            power_on_hours: None,
            critical_warning: false,
            source: source.into(),
            checked_at,
        }
    }
}

struct CachedHealth {
    fetched_at: Instant,
    entries: HashMap<String, DiskHealth>,
}

static HEALTH_CACHE: OnceLock<Mutex<Option<CachedHealth>>> = OnceLock::new();

fn cache_slot() -> &'static Mutex<Option<CachedHealth>> {
    HEALTH_CACHE.get_or_init(|| Mutex::new(None))
}

pub fn invalidate_disk_health_cache() {
    if let Ok(mut guard) = cache_slot().lock() {
        *guard = None;
    }
}

pub fn probe_disks_health() -> Vec<DiskHealth> {
    let volumes = list_volumes_with_disks();
    probe_disks_health_for(&volumes)
}

pub fn probe_disks_health_for(volumes: &[VolumeInfo]) -> Vec<DiskHealth> {
    let disk_ids: Vec<String> = volumes
        .iter()
        .filter(|volume| !volume.network && !volume.disk_id.trim().is_empty())
        .map(|volume| volume.disk_id.trim().to_owned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    if disk_ids.is_empty() {
        return Vec::new();
    }

    if let Ok(guard) = cache_slot().lock()
        && let Some(cached) = guard.as_ref()
        && cached.fetched_at.elapsed() < CACHE_TTL
        && disk_ids.iter().all(|id| cached.entries.contains_key(id))
    {
        return disk_ids
            .iter()
            .filter_map(|id| cached.entries.get(id).cloned())
            .collect();
    }

    let checked_at = now_rfc3339();
    let results: Vec<DiskHealth> = std::thread::scope(|scope| {
        let handles: Vec<_> = disk_ids
            .iter()
            .map(|disk_id| {
                let id = disk_id.clone();
                let ts = checked_at.clone();
                scope.spawn(move || probe_single_disk(&id, &ts))
            })
            .collect();
        handles
            .into_iter()
            .filter_map(|handle| handle.join().ok())
            .collect()
    });

    if let Ok(mut guard) = cache_slot().lock() {
        let mut entries = HashMap::with_capacity(results.len());
        for entry in &results {
            entries.insert(entry.disk_id.clone(), entry.clone());
        }
        *guard = Some(CachedHealth {
            fetched_at: Instant::now(),
            entries,
        });
    }

    results
}

pub fn classify_health(
    smart_passed: Option<bool>,
    temperature_c: Option<i16>,
    wear_used_pct: Option<u8>,
    critical_warning: bool,
) -> HealthStatus {
    if smart_passed == Some(false) || critical_warning || wear_used_pct.is_some_and(|w| w >= 100) {
        return HealthStatus::Failing;
    }
    if wear_used_pct.is_some_and(|w| w >= WARNING_WEAR_PCT)
        || temperature_c.is_some_and(|t| t >= WARNING_TEMP_C)
    {
        return HealthStatus::Warning;
    }
    if smart_passed == Some(true) || wear_used_pct.is_some() || temperature_c.is_some() {
        return HealthStatus::Verified;
    }
    HealthStatus::Unavailable
}

pub fn parse_diskutil_smart_plist(bytes: &[u8], disk_id: &str, checked_at: &str) -> DiskHealth {
    let Ok(PlistValue::Dictionary(dict)) = PlistValue::from_reader(Cursor::new(bytes)) else {
        return DiskHealth::unavailable(disk_id, "diskutil", checked_at.to_owned());
    };
    let raw = dict
        .get("SMARTStatus")
        .and_then(PlistValue::as_string)
        .map(str::trim)
        .unwrap_or("");
    let lower = raw.to_ascii_lowercase();
    let (smart_passed, critical_warning) = match lower.as_str() {
        "verified" => (Some(true), false),
        "failing" | "failed" => (Some(false), true),
        _ => (None, false),
    };
    DiskHealth {
        disk_id: disk_id.to_owned(),
        status: classify_health(smart_passed, None, None, critical_warning),
        temperature_c: None,
        wear_used_pct: None,
        power_on_hours: None,
        critical_warning,
        source: "diskutil".to_owned(),
        checked_at: checked_at.to_owned(),
    }
}

pub fn parse_smartctl_json(raw: &str, disk_id: &str, checked_at: &str) -> Option<DiskHealth> {
    let value: serde_json::Value = serde_json::from_str(raw).ok()?;
    let smart_passed = value
        .get("smart_status")
        .and_then(|s| s.get("passed"))
        .and_then(serde_json::Value::as_bool);

    let nvme = value.get("nvme_smart_health_information_log");
    let wear_used_pct = nvme
        .and_then(|n| n.get("percentage_used"))
        .and_then(serde_json::Value::as_u64)
        .map(|v| v.min(u8::MAX as u64) as u8);
    let temperature_c = nvme
        .and_then(|n| n.get("temperature"))
        .and_then(serde_json::Value::as_i64)
        .or_else(|| {
            value
                .get("temperature")
                .and_then(|t| t.get("current"))
                .and_then(serde_json::Value::as_i64)
        })
        .and_then(|v| i16::try_from(v).ok());
    let power_on_hours = nvme
        .and_then(|n| n.get("power_on_hours"))
        .and_then(serde_json::Value::as_u64)
        .or_else(|| {
            value
                .get("power_on_time")
                .and_then(|p| p.get("hours"))
                .and_then(serde_json::Value::as_u64)
        });
    let critical_warning = nvme
        .and_then(|n| n.get("critical_warning"))
        .and_then(serde_json::Value::as_u64)
        .is_some_and(|bits| bits != 0);

    let status = classify_health(smart_passed, temperature_c, wear_used_pct, critical_warning);
    if status == HealthStatus::Unavailable {
        return None;
    }
    Some(DiskHealth {
        disk_id: disk_id.to_owned(),
        status,
        temperature_c,
        wear_used_pct,
        power_on_hours,
        critical_warning,
        source: "smartctl".to_owned(),
        checked_at: checked_at.to_owned(),
    })
}

pub fn parse_windows_storage_json(
    raw: &str,
    disk_id: &str,
    checked_at: &str,
) -> Option<DiskHealth> {
    let value: serde_json::Value = serde_json::from_str(raw.trim()).ok()?;
    let health_str = value
        .get("HealthStatus")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    let smart_passed = match health_str.as_str() {
        "healthy" => Some(true),
        "unhealthy" => Some(false),
        "warning" => None,
        _ => None,
    };
    let temperature_c = value
        .get("Temperature")
        .and_then(serde_json::Value::as_i64)
        .filter(|&v| v > 0 && v < 150)
        .and_then(|v| i16::try_from(v).ok());
    let wear_used_pct = value
        .get("Wear")
        .and_then(serde_json::Value::as_u64)
        .filter(|&v| v <= 100)
        .map(|v| v as u8);
    let power_on_hours = value
        .get("PowerOnHours")
        .and_then(serde_json::Value::as_u64)
        .filter(|&v| v > 0);
    let critical_warning = health_str == "unhealthy";
    let status = if health_str == "warning" && !critical_warning {
        HealthStatus::Warning
    } else {
        classify_health(smart_passed, temperature_c, wear_used_pct, critical_warning)
    };
    if status == HealthStatus::Unavailable {
        return None;
    }
    Some(DiskHealth {
        disk_id: disk_id.to_owned(),
        status,
        temperature_c,
        wear_used_pct,
        power_on_hours,
        critical_warning,
        source: "win_storage".to_owned(),
        checked_at: checked_at.to_owned(),
    })
}

fn try_smartctl(device: &str, disk_id: &str, checked_at: &str) -> Option<DiskHealth> {
    let output = Command::new("smartctl")
        .args(["-H", "-A", "-j", device])
        .output()
        .ok()?;
    if output.stdout.is_empty() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    parse_smartctl_json(&text, disk_id, checked_at)
}

#[cfg(target_os = "macos")]
fn probe_single_disk(disk_id: &str, checked_at: &str) -> DiskHealth {
    let base = Command::new("/usr/sbin/diskutil")
        .args(["info", "-plist", disk_id])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| parse_diskutil_smart_plist(&out.stdout, disk_id, checked_at))
        .unwrap_or_else(|| DiskHealth::unavailable(disk_id, "diskutil", checked_at.to_owned()));

    let dev = if disk_id.starts_with("/dev/") {
        disk_id.to_owned()
    } else {
        format!("/dev/{disk_id}")
    };
    if let Some(mut rich) = try_smartctl(&dev, disk_id, checked_at) {
        if base.status == HealthStatus::Failing {
            rich.status = HealthStatus::Failing;
            rich.critical_warning = true;
        }
        return rich;
    }
    base
}

#[cfg(target_os = "windows")]
fn probe_single_disk(disk_id: &str, checked_at: &str) -> DiskHealth {
    let digits: String = disk_id
        .chars()
        .rev()
        .take_while(|ch| ch.is_ascii_digit())
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    if digits.is_empty() {
        return DiskHealth::unavailable(disk_id, "win_storage", checked_at.to_owned());
    }
    let script = format!(
        "$d = Get-PhysicalDisk | Where-Object {{ $_.DeviceId -eq '{digits}' }} | Select-Object -First 1; \
         if (-not $d) {{ exit 1 }}; \
         $r = $null; try {{ $r = $d | Get-StorageReliabilityCounter -ErrorAction Stop }} catch {{}}; \
         [PSCustomObject]@{{ HealthStatus = [string]$d.HealthStatus; Temperature = if ($r) {{ $r.Temperature }} else {{ $null }}; Wear = if ($r) {{ $r.Wear }} else {{ $null }}; PowerOnHours = if ($r) {{ $r.PowerOnHours }} else {{ $null }} }} | ConvertTo-Json -Compress"
    );
    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .ok();
    if let Some(out) = output
        && out.status.success()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        if let Some(parsed) = parse_windows_storage_json(&text, disk_id, checked_at) {
            return parsed;
        }
    }
    DiskHealth::unavailable(disk_id, "win_storage", checked_at.to_owned())
}

#[cfg(target_os = "linux")]
fn probe_single_disk(disk_id: &str, checked_at: &str) -> DiskHealth {
    let dev_name = disk_id.strip_prefix("/dev/").unwrap_or(disk_id);
    let dev_path = format!("/dev/{dev_name}");
    if let Some(rich) = try_smartctl(&dev_path, disk_id, checked_at) {
        return rich;
    }
    probe_linux_sysfs(dev_name, disk_id, checked_at)
}

#[cfg(target_os = "linux")]
fn probe_linux_sysfs(dev_name: &str, disk_id: &str, checked_at: &str) -> DiskHealth {
    let mut temperature_c: Option<i16> = None;
    let state_path = format!("/sys/block/{dev_name}/device/state");
    let state_raw = std::fs::read_to_string(&state_path).ok();
    let state_lower = state_raw
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();

    let nvme_ctrl = dev_name.split('n').next().filter(|s| s.starts_with("nvme"));
    if let Some(ctrl) = nvme_ctrl {
        let hwmon_dir = format!("/sys/class/nvme/{ctrl}");
        if let Ok(entries) = std::fs::read_dir(&hwmon_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with("hwmon")
                    && let Ok(millideg) = std::fs::read_to_string(entry.path().join("temp1_input"))
                    && let Ok(parsed) = millideg.trim().parse::<i64>()
                {
                    temperature_c = i16::try_from(parsed / 1000).ok();
                    break;
                }
            }
        }
    }

    let smart_passed = match state_lower.as_str() {
        "live" | "running" => Some(true),
        "dead" | "offline" => Some(false),
        _ => None,
    };
    let status = classify_health(
        smart_passed,
        temperature_c,
        None,
        smart_passed == Some(false),
    );
    DiskHealth {
        disk_id: disk_id.to_owned(),
        status,
        temperature_c,
        wear_used_pct: None,
        power_on_hours: None,
        critical_warning: smart_passed == Some(false),
        source: "sysfs".to_owned(),
        checked_at: checked_at.to_owned(),
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn probe_single_disk(disk_id: &str, checked_at: &str) -> DiskHealth {
    DiskHealth::unavailable(disk_id, "unsupported", checked_at.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERIFIED_PLIST: &[u8] = br#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>DeviceIdentifier</key>
    <string>disk0</string>
    <key>SMARTStatus</key>
    <string>Verified</string>
</dict>
</plist>"#;

    const FAILING_PLIST: &[u8] = br#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
    <key>SMARTStatus</key>
    <string>Failing</string>
</dict>
</plist>"#;

    const UNSUPPORTED_PLIST: &[u8] = br#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
    <key>SMARTStatus</key>
    <string>Not Supported</string>
</dict>
</plist>"#;

    #[test]
    fn parses_diskutil_smart_status_variants() {
        let verified = parse_diskutil_smart_plist(VERIFIED_PLIST, "disk0", "2026-11-29T00:00:00Z");
        assert_eq!(verified.status, HealthStatus::Verified);
        assert!(!verified.critical_warning);
        assert_eq!(verified.source, "diskutil");

        let failing = parse_diskutil_smart_plist(FAILING_PLIST, "disk0", "2026-11-29T00:00:00Z");
        assert_eq!(failing.status, HealthStatus::Failing);
        assert!(failing.critical_warning);

        let unsup = parse_diskutil_smart_plist(UNSUPPORTED_PLIST, "disk4", "2026-11-29T00:00:00Z");
        assert_eq!(unsup.status, HealthStatus::Unavailable);
    }

    #[test]
    fn parses_smartctl_json_verified_warning_and_failing() {
        let healthy = r#"{
            "smart_status": { "passed": true },
            "nvme_smart_health_information_log": {
                "critical_warning": 0,
                "temperature": 38,
                "percentage_used": 12,
                "power_on_hours": 1420
            }
        }"#;
        let h = parse_smartctl_json(healthy, "disk0", "2026-11-29T00:00:00Z").unwrap();
        assert_eq!(h.status, HealthStatus::Verified);
        assert_eq!(h.temperature_c, Some(38));
        assert_eq!(h.wear_used_pct, Some(12));
        assert_eq!(h.power_on_hours, Some(1420));

        let hot = r#"{
            "smart_status": { "passed": true },
            "nvme_smart_health_information_log": {
                "critical_warning": 0,
                "temperature": 68,
                "percentage_used": 40,
                "power_on_hours": 3000
            }
        }"#;
        let w = parse_smartctl_json(hot, "disk0", "2026-11-29T00:00:00Z").unwrap();
        assert_eq!(w.status, HealthStatus::Warning);

        let worn = r#"{
            "smart_status": { "passed": true },
            "nvme_smart_health_information_log": {
                "critical_warning": 0,
                "temperature": 42,
                "percentage_used": 92
            }
        }"#;
        assert_eq!(
            parse_smartctl_json(worn, "disk0", "2026-11-29T00:00:00Z")
                .unwrap()
                .status,
            HealthStatus::Warning
        );

        let failing = r#"{
            "smart_status": { "passed": false },
            "nvme_smart_health_information_log": {
                "critical_warning": 4,
                "temperature": 45,
                "percentage_used": 100
            }
        }"#;
        let f = parse_smartctl_json(failing, "disk0", "2026-11-29T00:00:00Z").unwrap();
        assert_eq!(f.status, HealthStatus::Failing);
        assert!(f.critical_warning);
    }

    #[test]
    fn parses_windows_storage_json() {
        let raw = r#"{"HealthStatus":"Healthy","Temperature":41,"Wear":8,"PowerOnHours":910}"#;
        let parsed = parse_windows_storage_json(raw, "disk0", "2026-11-29T00:00:00Z").unwrap();
        assert_eq!(parsed.status, HealthStatus::Verified);
        assert_eq!(parsed.temperature_c, Some(41));
        assert_eq!(parsed.wear_used_pct, Some(8));
        assert_eq!(parsed.power_on_hours, Some(910));

        let warn = r#"{"HealthStatus":"Warning","Temperature":50,"Wear":91,"PowerOnHours":5000}"#;
        assert_eq!(
            parse_windows_storage_json(warn, "disk0", "2026-11-29T00:00:00Z")
                .unwrap()
                .status,
            HealthStatus::Warning
        );
    }
}
