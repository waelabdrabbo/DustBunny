//! Minimal rclone integration: detection, remote discovery, folder listing,
//! and the streamed metadata command used by the cloud scan.

use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Debug, Serialize)]
pub struct CloudRemote {
    pub name: String,
    pub provider: String,
    pub description: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct CloudDir {
    pub name: String,
    pub path: String,
    pub is_bucket: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct LocalSync {
    pub name: String,
    pub provider: String,
    pub path: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct CloudStatus {
    pub installed: bool,
    pub version: Option<String>,
    pub path: Option<String>,
    pub config_path: Option<String>,
    pub remotes: Vec<CloudRemote>,
    pub local_sync: Vec<LocalSync>,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct RcloneItem {
    pub path: String,
    pub size: u64,
    pub mod_time: String,
    pub is_dir: bool,
    pub is_bucket: bool,
}

impl RcloneItem {
    pub fn mtime_seconds(&self) -> i64 {
        if self.mod_time.is_empty() {
            return 0;
        }
        time::OffsetDateTime::parse(
            &self.mod_time,
            &time::format_description::well_known::Rfc3339,
        )
        .map(|value| value.unix_timestamp())
        .unwrap_or(0)
    }
}

pub fn detect() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("DUSTBUNNY_RCLONE") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Some(path);
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(path) = which("rclone") {
        candidates.push(path);
    }
    #[cfg(target_os = "macos")]
    {
        candidates.push(PathBuf::from("/opt/homebrew/bin/rclone"));
        candidates.push(PathBuf::from("/usr/local/bin/rclone"));
    }
    #[cfg(target_os = "linux")]
    {
        candidates.push(PathBuf::from("/usr/local/bin/rclone"));
        candidates.push(PathBuf::from("/usr/bin/rclone"));
        if let Some(home) = std::env::var_os("HOME") {
            candidates.push(PathBuf::from(home).join(".local/bin/rclone"));
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            candidates.push(PathBuf::from(local).join("Programs/rclone/rclone.exe"));
        }
        if let Some(programs) = std::env::var_os("ProgramFiles") {
            candidates.push(PathBuf::from(programs).join("rclone/rclone.exe"));
        }
    }
    candidates.into_iter().find(|path| path.is_file())
}

fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for directory in std::env::split_paths(&path) {
        let candidate = directory.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
        #[cfg(target_os = "windows")]
        {
            let candidate = directory.join(format!("{name}.exe"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

pub fn version(bin: &Path) -> Option<String> {
    let output = command(bin).arg("version").output().ok()?;
    if !output.status.success() {
        return None;
    }
    parse_version(&String::from_utf8_lossy(&output.stdout))
}

pub fn parse_version(text: &str) -> Option<String> {
    text.split_whitespace()
        .find(|token| {
            token.starts_with('v') && token[1..].starts_with(|c: char| c.is_ascii_digit())
        })
        .map(|token| token.trim_start_matches('v').to_owned())
}

pub fn status() -> CloudStatus {
    let Some(bin) = detect() else {
        return CloudStatus {
            installed: false,
            version: None,
            path: None,
            config_path: None,
            remotes: Vec::new(),
            local_sync: local_sync_folders(),
            error: None,
        };
    };
    let (version, remotes_res, config, local_sync) = std::thread::scope(|scope| {
        let version = scope.spawn(|| version(&bin));
        let remotes = scope.spawn(|| list_remotes(&bin));
        let config = scope.spawn(|| config_path(&bin));
        let local_sync = scope.spawn(local_sync_folders);
        (
            version.join().unwrap_or(None),
            remotes.join().unwrap_or_else(|_| Ok(Vec::new())),
            config.join().unwrap_or(None),
            local_sync.join().unwrap_or_default(),
        )
    });
    let mut error = None;
    let remotes = match remotes_res {
        Ok(remotes) => remotes,
        Err(err) => {
            error = Some(err.to_string());
            Vec::new()
        }
    };
    CloudStatus {
        installed: true,
        version,
        path: Some(bin.display().to_string()),
        config_path: config,
        remotes,
        local_sync,
        error,
    }
}

fn config_path(bin: &Path) -> Option<String> {
    let output = command(bin).arg("config").arg("file").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let line = line.trim();
        if let Some(path) = line.strip_prefix("Configuration file is stored at:") {
            return Some(path.trim().to_owned());
        }
        if line.starts_with('/') || line.starts_with("C:") {
            return Some(line.to_owned());
        }
    }
    None
}

pub fn list_remotes(bin: &Path) -> Result<Vec<CloudRemote>> {
    let output = command(bin)
        .arg("listremotes")
        .arg("--json")
        .output()
        .map_err(|err| Error::Remote(format!("cannot run rclone: {err}")))?;
    if output.status.success() {
        let remotes = parse_remotes_json(&String::from_utf8_lossy(&output.stdout));
        if !remotes.is_empty() {
            return Ok(remotes);
        }
        // A successful empty list is meaningful.
        if String::from_utf8_lossy(&output.stdout).trim() == "[]" {
            return Ok(Vec::new());
        }
    }
    let output = command(bin)
        .arg("listremotes")
        .arg("--long")
        .output()
        .map_err(|err| Error::Remote(format!("cannot run rclone: {err}")))?;
    if output.status.success() {
        return Ok(parse_remotes_long(&String::from_utf8_lossy(&output.stdout)));
    }
    let output = command(bin)
        .arg("listremotes")
        .output()
        .map_err(|err| Error::Remote(format!("cannot run rclone: {err}")))?;
    if output.status.success() {
        return Ok(parse_remotes_plain(&String::from_utf8_lossy(
            &output.stdout,
        )));
    }
    Err(Error::Remote(format!(
        "rclone could not list remotes: {}",
        stderr_tail(&output.stderr)
    )))
}

pub fn remote_exists(bin: &Path, remote: &str) -> Result<bool> {
    Ok(list_remotes(bin)?.iter().any(|entry| entry.name == remote))
}

pub fn parse_remotes_json(text: &str) -> Vec<CloudRemote> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return Vec::new();
    };
    let mut remotes = Vec::new();
    let values = match value {
        serde_json::Value::Array(values) => values,
        serde_json::Value::Object(map) => map.into_values().collect(),
        _ => Vec::new(),
    };
    for value in values {
        let Some(object) = value.as_object() else {
            continue;
        };
        let get = |names: &[&str]| {
            names.iter().find_map(|name| {
                object
                    .iter()
                    .find(|(key, _)| key.eq_ignore_ascii_case(name))
                    .and_then(|(_, value)| value.as_str())
                    .map(str::to_owned)
            })
        };
        let Some(name) = get(&["name"]) else {
            continue;
        };
        let provider = get(&["type"]).unwrap_or_else(|| "rclone".to_owned());
        remotes.push(CloudRemote {
            name,
            provider,
            description: get(&["description"]),
        });
    }
    remotes.sort_by(|a, b| a.name.cmp(&b.name));
    remotes
}

pub fn parse_remotes_long(text: &str) -> Vec<CloudRemote> {
    let mut remotes = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (name, rest) = line
            .split_once(':')
            .or_else(|| line.split_once(char::is_whitespace))
            .unwrap_or((line, ""));
        let mut parts = rest.split_whitespace();
        let provider = parts.next().unwrap_or("rclone");
        let description = {
            let value = parts.collect::<Vec<_>>().join(" ");
            (!value.is_empty()).then_some(value)
        };
        remotes.push(CloudRemote {
            name: name.trim().to_owned(),
            provider: provider.to_owned(),
            description,
        });
    }
    remotes.sort_by(|a, b| a.name.cmp(&b.name));
    remotes
}

pub fn parse_remotes_plain(text: &str) -> Vec<CloudRemote> {
    let mut remotes: Vec<CloudRemote> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| CloudRemote {
            name: line.trim_end_matches(':').to_owned(),
            provider: "rclone".to_owned(),
            description: None,
        })
        .collect();
    remotes.sort_by(|a, b| a.name.cmp(&b.name));
    remotes
}

pub fn browse(bin: &Path, remote: &str, path: &str) -> Result<Vec<CloudDir>> {
    let target = target(remote, path)?;
    let output = command(bin)
        .arg("lsjson")
        .arg(&target)
        .arg("--dirs-only")
        .arg("--max-depth")
        .arg("1")
        .arg("--no-mimetype")
        .arg("--no-modtime")
        .output()
        .map_err(|err| Error::Remote(format!("cannot run rclone: {err}")))?;
    if !output.status.success() {
        return Err(Error::Remote(format!(
            "rclone could not list {target}: {}",
            stderr_tail(&output.stderr)
        )));
    }
    if output.stdout.len() > 8 * 1024 * 1024 {
        return Err(Error::Remote(format!(
            "{target} has too many folders to browse at once"
        )));
    }
    let items = parse_lsjson_array(&output.stdout)?;
    let mut dirs: Vec<CloudDir> = items
        .into_iter()
        .filter(|item| item.is_dir)
        .map(|item| {
            let name = item
                .path
                .rsplit('/')
                .next()
                .unwrap_or(&item.path)
                .to_owned();
            let path = if path.trim_matches('/').is_empty() {
                item.path.trim_matches('/').to_owned()
            } else {
                format!("{}/{}", path.trim_matches('/'), item.path.trim_matches('/'))
            };
            CloudDir {
                name,
                path,
                is_bucket: item.is_bucket,
            }
        })
        .collect();
    dirs.sort_by_key(|a| a.name.to_lowercase());
    Ok(dirs)
}

pub fn target(remote: &str, path: &str) -> Result<String> {
    if remote.starts_with('-') {
        return Err(Error::Remote(format!(
            "rclone remote name {remote:?} cannot start with a dash"
        )));
    }
    let path = path.trim_matches('/');
    Ok(if path.is_empty() {
        format!("{remote}:")
    } else {
        format!("{remote}:{path}")
    })
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudQuota {
    pub total: Option<u64>,
    pub used: Option<u64>,
    pub free: Option<u64>,
    pub trashed: Option<u64>,
}

pub fn supports_fast_list(provider: Option<&str>) -> bool {
    matches!(
        provider.map(|value| value.to_ascii_lowercase()).as_deref(),
        Some(
            "drive"
                | "s3"
                | "b2"
                | "gcs"
                | "google cloud storage"
                | "azureblob"
                | "swift"
                | "dropbox"
                | "onedrive"
                | "box"
                | "pcloud"
                | "mega"
        )
    )
}

pub fn scan_args(remote: &str, path: &str) -> Result<Vec<String>> {
    Ok(vec![
        "lsjson".to_owned(),
        target(remote, path)?,
        "--recursive".to_owned(),
        "--no-mimetype".to_owned(),
    ])
}

pub fn scan_args_for(remote: &str, path: &str, provider: Option<&str>) -> Result<Vec<String>> {
    let mut args = scan_args(remote, path)?;
    if supports_fast_list(provider) {
        args.push("--fast-list".to_owned());
    }
    Ok(args)
}

pub fn about(bin: &Path, remote: &str) -> Option<CloudQuota> {
    let output = command(bin)
        .arg("about")
        .arg(target(remote, "").ok()?)
        .arg("--json")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_about_json(&output.stdout)
}

pub fn parse_about_json(bytes: &[u8]) -> Option<CloudQuota> {
    #[derive(Deserialize)]
    struct RawAbout {
        #[serde(default)]
        total: Option<i64>,
        #[serde(default)]
        used: Option<i64>,
        #[serde(default)]
        free: Option<i64>,
        #[serde(default)]
        trashed: Option<i64>,
    }
    let raw: RawAbout = serde_json::from_slice(bytes).ok()?;
    let to_u64 = |value: Option<i64>| value.and_then(|v| (v >= 0).then_some(v as u64));
    let quota = CloudQuota {
        total: to_u64(raw.total),
        used: to_u64(raw.used),
        free: to_u64(raw.free),
        trashed: to_u64(raw.trashed),
    };
    if quota.total.is_none() && quota.used.is_none() && quota.free.is_none() {
        None
    } else {
        Some(quota)
    }
}

pub fn connect_args(remote: &str, provider: &str) -> Option<Vec<String>> {
    match provider {
        "google_drive" => Some(vec![
            "config".into(),
            "create".into(),
            remote.into(),
            "drive".into(),
            "scope=drive.readonly".into(),
        ]),
        "onedrive" => Some(vec![
            "config".into(),
            "create".into(),
            remote.into(),
            "onedrive".into(),
        ]),
        "dropbox" => Some(vec![
            "config".into(),
            "create".into(),
            remote.into(),
            "dropbox".into(),
        ]),
        _ => None,
    }
}

pub fn provider_name(provider: &str) -> &'static str {
    match provider {
        "drive" => "Google Drive",
        "onedrive" => "OneDrive",
        "dropbox" => "Dropbox",
        "box" => "Box",
        "s3" => "Amazon S3",
        "webdav" => "WebDAV",
        "sftp" => "SFTP",
        "pcloud" => "pCloud",
        "iclouddrive" => "iCloud Drive",
        _ => "rclone remote",
    }
}

pub fn parse_lsjson_line(line: &str) -> Result<Option<RcloneItem>> {
    let line = line.trim();
    if line.is_empty() || matches!(line, "[" | "]" | ",") {
        return Ok(None);
    }
    let line = line.trim_end_matches(',').trim();
    if line.is_empty() || line == "]" {
        return Ok(None);
    }
    let item: RawItem = serde_json::from_str(line)
        .map_err(|err| Error::Remote(format!("rclone returned an unreadable item: {err}")))?;
    Ok(from_raw(item))
}

/// Parse the smaller, non-streamed array returned by a browse command.
pub fn parse_lsjson_array(bytes: &[u8]) -> Result<Vec<RcloneItem>> {
    let items: Vec<RawItem> = serde_json::from_slice(bytes).map_err(|err| {
        Error::Remote(format!("rclone returned an unreadable folder list: {err}"))
    })?;
    Ok(items.into_iter().filter_map(from_raw).collect())
}

fn from_raw(item: RawItem) -> Option<RcloneItem> {
    let path = item.path?;
    if path.is_empty() {
        return None;
    }
    Some(RcloneItem {
        path,
        size: item.size.unwrap_or(0).max(0) as u64,
        mod_time: item.mod_time.unwrap_or_default(),
        is_dir: item.is_dir,
        is_bucket: item.is_bucket,
    })
}

#[derive(Deserialize)]
struct RawItem {
    #[serde(rename = "Path", alias = "path", default)]
    path: Option<String>,
    #[serde(rename = "Size", alias = "size", default)]
    size: Option<i64>,
    #[serde(rename = "ModTime", alias = "modtime", default)]
    mod_time: Option<String>,
    #[serde(rename = "IsDir", alias = "isdir", default)]
    is_dir: bool,
    #[serde(rename = "IsBucket", alias = "isbucket", default)]
    is_bucket: bool,
}

pub fn local_sync_folders() -> Vec<LocalSync> {
    let Some(home) = directories::BaseDirs::new().map(|base| base.home_dir().to_path_buf()) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    #[cfg(target_os = "macos")]
    let roots = [
        home.join("Library/CloudStorage"),
        home.join("Library/Mobile Documents/com~apple~CloudDocs"),
    ];
    #[cfg(target_os = "windows")]
    let roots = [
        home.join("OneDrive"),
        home.join("Google Drive"),
        home.join("Dropbox"),
        home.join("iCloudDrive"),
    ];
    #[cfg(all(unix, not(target_os = "macos")))]
    let roots = [
        home.join("OneDrive"),
        home.join("Google Drive"),
        home.join("Dropbox"),
    ];
    for root in roots {
        if root.is_file() {
            continue;
        }
        if root.is_dir() {
            let raw_name = root
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| root.display().to_string());
            let provider = sync_provider(&raw_name);
            if !provider.is_empty() {
                let name = if provider == "iclouddrive" {
                    "iCloud Drive".to_owned()
                } else {
                    raw_name
                };
                found.push(LocalSync {
                    name,
                    provider: provider.to_owned(),
                    path: root.display().to_string(),
                });
            }
            if root.ends_with("CloudStorage")
                && let Ok(entries) = std::fs::read_dir(&root)
            {
                for entry in entries.flatten() {
                    if !entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                        continue;
                    }
                    let name = entry.file_name().to_string_lossy().into_owned();
                    let provider = sync_provider(&name);
                    if provider.is_empty() {
                        continue;
                    }
                    found.push(LocalSync {
                        name,
                        provider: provider.to_owned(),
                        path: entry.path().display().to_string(),
                    });
                }
            }
        }
    }
    let mut seen = HashSet::new();
    found.retain(|folder| seen.insert(folder.path.clone()));
    found.sort_by_key(|a| a.name.to_lowercase());
    found
}

fn sync_provider(name: &str) -> &'static str {
    let lower = name.to_lowercase();
    if lower.contains("onedrive") {
        "onedrive"
    } else if lower.contains("google") {
        "drive"
    } else if lower.contains("dropbox") {
        "dropbox"
    } else if lower.contains("icloud") || lower.contains("clouddocs") {
        "iclouddrive"
    } else {
        ""
    }
}

pub fn command(bin: &Path) -> Command {
    let mut command = Command::new(bin);
    command.stdin(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}

fn redact(line: &str) -> String {
    let lower = line.to_lowercase();
    if ["token", "pass", "secret", "private", "key_file"]
        .iter()
        .any(|needle| lower.contains(needle))
    {
        "[redacted]".to_owned()
    } else {
        line.trim().to_owned()
    }
}

fn stderr_tail(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<String> = text
        .lines()
        .map(redact)
        .filter(|line| !line.is_empty())
        .rev()
        .take(2)
        .collect();
    if lines.is_empty() {
        "no error output".to_owned()
    } else {
        lines.into_iter().rev().collect::<Vec<_>>().join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rclone_stream_framing() {
        let lines = [
            "[",
            "{\"Path\":\"docs/a.txt\",\"Size\":12,\"ModTime\":\"2024-01-02T03:04:05Z\",\"IsDir\":false}",
            ",",
            "{\"Path\":\"empty\",\"IsDir\":true}",
            "]",
            "",
        ];
        let items: Vec<RcloneItem> = lines
            .iter()
            .filter_map(|line| parse_lsjson_line(line).unwrap())
            .collect();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].size, 12);
        assert_eq!(items[0].mtime_seconds(), 1704164645);
        assert!(items[1].is_dir);
    }

    #[test]
    fn accepts_negative_directory_sizes() {
        let item = parse_lsjson_line("{\"Path\":\"docs\",\"Size\":-1,\"IsDir\":true}")
            .unwrap()
            .unwrap();
        assert!(item.is_dir);
        assert_eq!(item.size, 0);
    }

    #[test]
    fn parses_remotes_json_in_any_case() {
        let remotes = parse_remotes_json(
            "[{\"Name\":\"gdrive\",\"Type\":\"drive\"},{\"name\":\"od\",\"type\":\"onedrive\",\"description\":\"Work\"}]",
        );
        assert_eq!(remotes.len(), 2);
        assert_eq!(remotes[0].name, "gdrive");
        assert_eq!(remotes[0].provider, "drive");
        assert_eq!(remotes[1].description.as_deref(), Some("Work"));
    }

    #[test]
    fn target_does_not_double_slash() {
        assert_eq!(target("gdrive", "").unwrap(), "gdrive:");
        assert_eq!(target("gdrive", "/Media/").unwrap(), "gdrive:Media");
        assert_eq!(
            scan_args("gdrive", "Media").unwrap(),
            vec!["lsjson", "gdrive:Media", "--recursive", "--no-mimetype"]
        );
        assert_eq!(
            scan_args_for("gdrive", "Media", Some("drive")).unwrap(),
            vec![
                "lsjson",
                "gdrive:Media",
                "--recursive",
                "--no-mimetype",
                "--fast-list"
            ]
        );
        assert_eq!(
            scan_args_for("nas", "Media", Some("sftp")).unwrap(),
            vec!["lsjson", "nas:Media", "--recursive", "--no-mimetype"]
        );
    }

    #[test]
    fn a_remote_name_cannot_become_a_flag() {
        assert!(target("-oops", "Media").is_err());
        assert!(scan_args("-oops", "Media").is_err());
        assert!(scan_args_for("-oops", "Media", None).is_err());
    }

    #[test]
    fn parses_about_quota_json() {
        let quota = parse_about_json(
            br#"{"total":107374182400,"used":42949672960,"free":64424509440,"trashed":1024}"#,
        )
        .unwrap();
        assert_eq!(quota.total, Some(107_374_182_400));
        assert_eq!(quota.used, Some(42_949_672_960));
        assert_eq!(quota.free, Some(64_424_509_440));
        assert_eq!(quota.trashed, Some(1024));
        assert!(parse_about_json(b"{}").is_none());
    }
}
