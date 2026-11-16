//! Whether this Mac's privacy controls let DustBunny see protected folders.
//!
//! Full Disk Access has no API, so the probe reads a few locations that only
//! that grant unlocks. The result is advisory: a scan or a cleanup runs whatever
//! it reports.

use crate::commands::{ApiError, ApiResult, off_thread};
use dustbunny_core::volumes::home_dir;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Command;
use tauri::AppHandle;

const PRIVACY_ALL_FILES: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles";
const PRIVACY_PANE: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AccessProbe {
    pub path: String,
    pub label: String,
    pub exists: bool,
    pub readable: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct AccessStatus {
    pub platform: String,
    pub full_disk_access: Option<bool>,
    pub checked_at: String,
    pub probes: Vec<AccessProbe>,
}

impl AccessStatus {
    fn unknown(platform: &str) -> Self {
        Self {
            platform: platform.to_owned(),
            full_disk_access: None,
            checked_at: dustbunny_core::now_rfc3339(),
            probes: Vec::new(),
        }
    }
}

#[derive(Clone, Copy)]
enum ProbeKind {
    Directory,
    File,
}

struct ProbeSpec {
    path: PathBuf,
    label: &'static str,
    kind: ProbeKind,
}

fn specs(home: &Path) -> Vec<ProbeSpec> {
    vec![
        ProbeSpec {
            path: home.join("Library").join("Mail"),
            label: "Mail",
            kind: ProbeKind::Directory,
        },
        ProbeSpec {
            path: home.join("Library").join("Messages"),
            label: "Messages",
            kind: ProbeKind::Directory,
        },
        ProbeSpec {
            path: home
                .join("Library")
                .join("Application Support")
                .join("com.apple.TCC")
                .join("TCC.db"),
            label: "App privacy database",
            kind: ProbeKind::File,
        },
    ]
}

fn read_probe(spec: &ProbeSpec) -> AccessProbe {
    let exists = spec.path.exists();
    let readable = match spec.kind {
        ProbeKind::Directory => std::fs::read_dir(&spec.path).is_ok(),
        ProbeKind::File => std::fs::File::open(&spec.path).is_ok(),
    };
    AccessProbe {
        path: spec.path.display().to_string(),
        label: spec.label.to_owned(),
        exists,
        readable,
    }
}

fn probe_at(home: &Path) -> Vec<AccessProbe> {
    specs(home).iter().map(read_probe).collect()
}

/// Any readable probe proves the grant; a probe that exists but cannot be read
/// proves it is missing; no probe at all leaves the question open, because a
/// managed or brand-new account may not carry any of these locations.
pub fn classify(probes: &[AccessProbe]) -> Option<bool> {
    if probes.iter().any(|probe| probe.readable) {
        return Some(true);
    }
    if probes.iter().any(|probe| probe.exists) {
        return Some(false);
    }
    None
}

pub fn probe() -> AccessStatus {
    let platform = std::env::consts::OS;
    if platform != "macos" {
        return AccessStatus::unknown(platform);
    }
    #[cfg(feature = "e2e-testing")]
    if let Some(value) = e2e_override() {
        return AccessStatus {
            platform: platform.to_owned(),
            full_disk_access: value,
            checked_at: dustbunny_core::now_rfc3339(),
            probes: Vec::new(),
        };
    }
    let probes = home_dir().map(|home| probe_at(&home)).unwrap_or_default();
    AccessStatus {
        platform: platform.to_owned(),
        full_disk_access: classify(&probes),
        checked_at: dustbunny_core::now_rfc3339(),
        probes,
    }
}

#[cfg(feature = "e2e-testing")]
fn e2e_override() -> Option<Option<bool>> {
    match std::env::var("DUSTBUNNY_E2E_ACCESS").ok()?.as_str() {
        "granted" => Some(Some(true)),
        "denied" => Some(Some(false)),
        "unknown" => Some(None),
        _ => None,
    }
}

fn open_settings_url(url: &str) -> std::io::Result<()> {
    let status = Command::new("open").arg(url).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other("System Settings refused the link"))
    }
}

#[tauri::command]
pub async fn access_status() -> AccessStatus {
    match off_thread("access probe", || Ok(probe())).await {
        Ok(status) => status,
        Err(err) => {
            tracing::warn!(?err, "cannot probe Full Disk Access");
            AccessStatus::unknown(std::env::consts::OS)
        }
    }
}

#[tauri::command]
pub async fn open_privacy_settings() -> ApiResult<()> {
    off_thread("open privacy settings", || {
        if std::env::consts::OS != "macos" {
            return Err(ApiError::from(
                "Full Disk Access is a macOS privacy setting".to_owned(),
            ));
        }
        if open_settings_url(PRIVACY_ALL_FILES).is_ok() {
            return Ok(());
        }
        open_settings_url(PRIVACY_PANE).map_err(ApiError::from)
    })
    .await
}

#[tauri::command]
pub fn app_relaunch(app: AppHandle) {
    app.restart();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "dustbunny-access-{name}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample(path: PathBuf, exists: bool, readable: bool) -> AccessProbe {
        AccessProbe {
            path: path.display().to_string(),
            label: "probe".to_owned(),
            exists,
            readable,
        }
    }

    #[test]
    fn classifies_a_readable_location_as_granted() {
        let dir = temp_dir("granted");
        let readable = read_probe(&ProbeSpec {
            path: dir.clone(),
            label: "Mail",
            kind: ProbeKind::Directory,
        });
        assert!(readable.exists);
        assert!(readable.readable);
        assert_eq!(classify(&[readable]), Some(true));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn classifies_a_present_but_unreadable_location_as_denied() {
        let dir = temp_dir("denied");
        let file = dir.join("not-a-folder");
        std::fs::write(&file, b"placeholder").unwrap();
        let denied = read_probe(&ProbeSpec {
            path: file.clone(),
            label: "Mail",
            kind: ProbeKind::Directory,
        });
        assert!(denied.exists);
        assert!(!denied.readable);
        assert_eq!(classify(&[denied]), Some(false));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_locations_leave_access_unknown() {
        let dir = temp_dir("unknown");
        let probes = probe_at(&dir);
        assert_eq!(probes.len(), 3);
        assert!(probes.iter().all(|probe| !probe.exists));
        assert_eq!(classify(&probes), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_empty_probe_set_is_unknown() {
        assert_eq!(classify(&[]), None);
    }

    #[test]
    fn a_readable_probe_wins_over_a_missing_one() {
        let probes = [
            sample(PathBuf::from("/missing"), false, false),
            sample(PathBuf::from("/readable"), true, true),
        ];
        assert_eq!(classify(&probes), Some(true));
    }

    #[test]
    fn other_platforms_report_no_access_state() {
        if std::env::consts::OS == "macos" {
            return;
        }
        let status = probe();
        assert_eq!(status.full_disk_access, None);
        assert!(status.probes.is_empty());
    }
}
