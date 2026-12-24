//! Cross-platform startup items, login agents, and orphaned background service
//! discovery, toggling, and safe orphan cleanup.

use crate::apps::shell_single_quote;
use crate::cleanup::{
    CleanupCategory, CleanupFailure, CleanupPlan, CleanupPlanItem, CleanupResult, SafetyLevel,
    trash_paths, validate_path_for_cleanup_with_protected,
};
use crate::debloat::safety::is_protected_startup_item;
use crate::debloat::types::{
    CapturedState, HistoryItem, HistoryKind, HistoryRecord, ItemStatus, LaunchdDomain, LaunchdOp,
    LinuxOperation, MacOperation, Operation, RecordStatus, Restart, Risk, SystemdScope,
    SystemdUnitOp, TargetPlatform, Tweak,
};
use crate::paths::OsBytes;
use crate::{Error, Result, now_rfc3339};
use base64::Engine as _;
use plist::Value as PlistValue;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupKind {
    MacLaunchAgent,
    MacLaunchDaemon,
    MacLoginItem,
    WindowsRunKey,
    WindowsStartupFolder,
    WindowsScheduledTask,
    WindowsPackagedApp,
    LinuxAutostart,
    LinuxUserSystemd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupScope {
    User,
    System,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartupItem {
    pub id: String,
    pub label: String,
    pub app_name: Option<String>,
    pub kind: StartupKind,
    pub scope: StartupScope,
    pub enabled: bool,
    pub orphaned: bool,
    pub requires_admin: bool,
    pub definition_path: String,
    pub executable_path: Option<String>,
    pub run_at_load: bool,
    pub keep_alive: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartupChangeRequest {
    pub id: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartupPlanItem {
    pub id: String,
    pub label: String,
    pub app_name: Option<String>,
    pub kind: StartupKind,
    pub scope: StartupScope,
    pub current_enabled: bool,
    pub desired_enabled: bool,
    pub requires_admin: bool,
    pub definition_path: String,
    pub action_summary: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartupPlan {
    pub token: String,
    pub items: Vec<StartupPlanItem>,
    pub requires_admin: bool,
}

/// Discover all non-protected third-party startup items for the current OS.
pub fn discover_startup_items() -> Vec<StartupItem> {
    #[cfg(target_os = "macos")]
    let raw = discover_macos_startup_items();

    #[cfg(target_os = "windows")]
    let raw = discover_windows_startup_items();

    #[cfg(target_os = "linux")]
    let raw = discover_linux_startup_items();

    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    let raw: Vec<StartupItem> = Vec::new();

    let mut items: Vec<StartupItem> = raw
        .into_iter()
        .filter(|item| !is_protected_startup_item(item))
        .collect();
    items.sort_by(|a, b| {
        a.app_name
            .as_deref()
            .unwrap_or(&a.label)
            .to_ascii_lowercase()
            .cmp(
                &b.app_name
                    .as_deref()
                    .unwrap_or(&b.label)
                    .to_ascii_lowercase(),
            )
            .then_with(|| {
                a.label
                    .to_ascii_lowercase()
                    .cmp(&b.label.to_ascii_lowercase())
            })
    });
    items
}

pub fn build_startup_plan(
    discovered: &[StartupItem],
    requests: &[StartupChangeRequest],
    token: impl Into<String>,
) -> Result<StartupPlan> {
    let by_id: HashMap<&str, &StartupItem> = discovered
        .iter()
        .map(|item| (item.id.as_str(), item))
        .collect();
    let mut plan_items = Vec::new();
    let mut seen = HashSet::new();
    for req in requests {
        if !seen.insert(req.id.as_str()) {
            continue;
        }
        let Some(item) = by_id.get(req.id.as_str()) else {
            return Err(Error::internal(format!(
                "Startup item not found: {}",
                req.id
            )));
        };
        if is_protected_startup_item(item) {
            return Err(Error::safety(format!(
                "Startup item {} is protected and cannot be modified.",
                item.label
            )));
        }
        if item.enabled == req.enabled {
            continue;
        }
        let action_summary = if req.enabled {
            format!("Enable {}", item.label)
        } else {
            format!("Disable {}", item.label)
        };
        plan_items.push(StartupPlanItem {
            id: item.id.clone(),
            label: item.label.clone(),
            app_name: item.app_name.clone(),
            kind: item.kind,
            scope: item.scope,
            current_enabled: item.enabled,
            desired_enabled: req.enabled,
            requires_admin: item.requires_admin,
            definition_path: item.definition_path.clone(),
            action_summary,
        });
    }
    let requires_admin = plan_items.iter().any(|item| item.requires_admin);
    Ok(StartupPlan {
        token: token.into(),
        items: plan_items,
        requires_admin,
    })
}

fn current_target_platform() -> TargetPlatform {
    if cfg!(target_os = "macos") {
        TargetPlatform::MacOs
    } else if cfg!(target_os = "windows") {
        TargetPlatform::Windows
    } else if cfg!(target_os = "linux") {
        TargetPlatform::Linux
    } else {
        TargetPlatform::Unsupported
    }
}

fn synthetic_startup_tweak(step: &StartupPlanItem) -> Tweak {
    let platform = current_target_platform();
    let operation = match step.kind {
        StartupKind::MacLaunchAgent | StartupKind::MacLaunchDaemon | StartupKind::MacLoginItem => {
            Operation::MacOs(MacOperation::Launchd(LaunchdOp {
                label: step.label.clone(),
                domain: if step.scope == StartupScope::User {
                    LaunchdDomain::Gui
                } else {
                    LaunchdDomain::System
                },
            }))
        }
        StartupKind::LinuxAutostart | StartupKind::LinuxUserSystemd => {
            Operation::Linux(LinuxOperation::SystemdUnit(SystemdUnitOp {
                unit: step.label.clone(),
                scope: SystemdScope::User,
            }))
        }
        StartupKind::WindowsRunKey
        | StartupKind::WindowsStartupFolder
        | StartupKind::WindowsScheduledTask
        | StartupKind::WindowsPackagedApp => Operation::Windows(
            crate::debloat::types::WindowsOperation::Startup(crate::debloat::types::StartupOp {
                hive: if step.scope == StartupScope::User {
                    crate::debloat::types::RegistryHive::CurrentUser
                } else {
                    crate::debloat::types::RegistryHive::LocalMachine
                },
                key: "Software\\Microsoft\\Windows\\CurrentVersion\\Run".to_owned(),
                value_name: step.label.clone(),
                kind: if step.kind == StartupKind::WindowsStartupFolder {
                    crate::debloat::types::StartupKind::Folder
                } else {
                    crate::debloat::types::StartupKind::Registry
                },
                folder_path: (step.kind == StartupKind::WindowsStartupFolder)
                    .then(|| step.definition_path.clone()),
            }),
        ),
    };
    Tweak {
        id: step.id.clone(),
        platform,
        category: "third_party_startup".to_owned(),
        name: step.app_name.clone().unwrap_or_else(|| step.label.clone()),
        summary: step.action_summary.clone(),
        description: step.definition_path.clone(),
        benefit: String::new(),
        side_effect: String::new(),
        risk: Risk::Low,
        preset: None,
        restart: Restart::None,
        requires_admin: step.requires_admin,
        apply_enables: false,
        consent_required: false,
        min_version: None,
        max_version: None,
        operation,
    }
}

pub fn apply_startup_plan(discovered: &[StartupItem], plan: &StartupPlan) -> Result<HistoryRecord> {
    let started_at = now_rfc3339();
    let by_id: HashMap<&str, &StartupItem> = discovered
        .iter()
        .map(|item| (item.id.as_str(), item))
        .collect();
    let mut history_items = Vec::with_capacity(plan.items.len());
    let mut changed = 0usize;
    let mut failed = 0usize;

    for step in &plan.items {
        let tweak = synthetic_startup_tweak(step);
        let before_label = if step.current_enabled {
            "Enabled"
        } else {
            "Disabled"
        }
        .to_owned();
        let after_label = if step.desired_enabled {
            "Enabled"
        } else {
            "Disabled"
        }
        .to_owned();
        let Some(item) = by_id.get(step.id.as_str()) else {
            failed += 1;
            history_items.push(HistoryItem {
                tweak_id: step.id.clone(),
                name: step.app_name.clone().unwrap_or_else(|| step.label.clone()),
                category: "third_party_startup".to_owned(),
                risk: Risk::Low,
                before_label,
                after_label,
                status: ItemStatus::Failed,
                message: "Startup item is no longer present.".to_owned(),
                tweak,
                before_state: CapturedState::WinStartup {
                    exists: step.current_enabled,
                    value: Some(step.definition_path.clone()),
                    kind: Some(format!("{:?}", step.kind)),
                },
                after_state: None,
            });
            continue;
        };

        if is_protected_startup_item(item) {
            failed += 1;
            history_items.push(HistoryItem {
                tweak_id: item.id.clone(),
                name: item.app_name.clone().unwrap_or_else(|| item.label.clone()),
                category: "third_party_startup".to_owned(),
                risk: Risk::Low,
                before_label,
                after_label,
                status: ItemStatus::Failed,
                message: "Blocked by safety policy.".to_owned(),
                tweak,
                before_state: CapturedState::WinStartup {
                    exists: item.enabled,
                    value: Some(item.definition_path.clone()),
                    kind: Some(format!("{:?}", item.kind)),
                },
                after_state: None,
            });
            continue;
        }

        let res = set_startup_item_enabled(item, step.desired_enabled);
        let before = CapturedState::WinStartup {
            exists: item.enabled,
            value: Some(item.definition_path.clone()),
            kind: Some(format!("{:?}", item.kind)),
        };
        match res {
            Ok(()) => {
                changed += 1;
                history_items.push(HistoryItem {
                    tweak_id: item.id.clone(),
                    name: item.app_name.clone().unwrap_or_else(|| item.label.clone()),
                    category: "third_party_startup".to_owned(),
                    risk: Risk::Low,
                    before_label,
                    after_label,
                    status: ItemStatus::Changed,
                    message: if step.desired_enabled {
                        "Startup item enabled.".to_owned()
                    } else {
                        "Startup item disabled.".to_owned()
                    },
                    tweak,
                    before_state: before,
                    after_state: Some(CapturedState::WinStartup {
                        exists: step.desired_enabled,
                        value: Some(item.definition_path.clone()),
                        kind: Some(format!("{:?}", item.kind)),
                    }),
                });
            }
            Err(err) => {
                failed += 1;
                history_items.push(HistoryItem {
                    tweak_id: item.id.clone(),
                    name: item.app_name.clone().unwrap_or_else(|| item.label.clone()),
                    category: "third_party_startup".to_owned(),
                    risk: Risk::Low,
                    before_label,
                    after_label,
                    status: ItemStatus::Failed,
                    message: err.to_string(),
                    tweak,
                    before_state: before,
                    after_state: None,
                });
            }
        }
    }

    let status = if failed == 0 {
        RecordStatus::Completed
    } else if changed > 0 {
        RecordStatus::Partial
    } else {
        RecordStatus::Failed
    };

    Ok(HistoryRecord {
        id: uuid::Uuid::now_v7().to_string(),
        kind: HistoryKind::Apply,
        started_at,
        finished_at: now_rfc3339(),
        platform: current_target_platform(),
        os_name: std::env::consts::OS.to_owned(),
        dry_run: false,
        status,
        items: history_items,
        warnings: Vec::new(),
        requires_restart: Restart::None,
        requested: plan.items.len(),
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StartupOrphanCleanup {
    #[serde(flatten)]
    pub result: CleanupResult,
    /// How many removed entries were files moved to the Trash; the rest were
    /// registry values.
    pub trashed: usize,
    /// The `.reg` file that restores the removed registry values.
    pub backup_path: Option<String>,
}

/// Remove verified user-scope orphaned startup entries: definition files go to
/// the Trash, Windows Run values are saved to a `.reg` file and then deleted.
/// Refuses any item whose executable exists, is system-scoped, or is protected.
pub fn trash_orphaned_startup_items(
    discovered: &[StartupItem],
    ids: &[String],
    data_dir: &Path,
    user_protected: &[PathBuf],
) -> Result<StartupOrphanCleanup> {
    let by_id: HashMap<&str, &StartupItem> = discovered
        .iter()
        .map(|item| (item.id.as_str(), item))
        .collect();
    let mut plan_items = Vec::new();
    let mut run_values = Vec::new();
    let mut errors = Vec::new();
    let mut total_allocated = 0u64;

    for id in ids {
        let Some(item) = by_id.get(id.as_str()) else {
            return Err(Error::internal(format!("Startup item not found: {id}")));
        };
        if is_protected_startup_item(item) {
            return Err(Error::safety(format!(
                "{} is protected and cannot be removed.",
                item.label
            )));
        }
        if item.scope != StartupScope::User {
            return Err(Error::safety(format!(
                "{} is system-scoped; only user-scope orphaned definitions can be trashed.",
                item.label
            )));
        }
        if !item.orphaned {
            return Err(Error::safety(format!(
                "{} is not orphaned — its target executable still exists.",
                item.label
            )));
        }
        if let Some(exec) = &item.executable_path
            && Path::new(exec).exists()
        {
            return Err(Error::safety(format!(
                "{} target executable exists on disk; refusing removal.",
                item.label
            )));
        }
        if item.kind == StartupKind::WindowsRunKey {
            if item
                .executable_path
                .as_deref()
                .is_some_and(on_missing_drive)
            {
                errors.push(CleanupFailure {
                    path: item.definition_path.clone(),
                    message: "The drive this entry starts from is not connected.".to_owned(),
                });
                continue;
            }
            let Some(name) = item.id.strip_prefix("win:run:HKCU:") else {
                return Err(Error::internal(format!(
                    "Unrecognised Windows startup item: {}",
                    item.id
                )));
            };
            run_values.push(name.to_owned());
            continue;
        }
        let path = PathBuf::from(&item.definition_path);
        if path.symlink_metadata().is_err() {
            errors.push(CleanupFailure {
                path: item.definition_path.clone(),
                message: "This startup entry no longer exists.".to_owned(),
            });
            continue;
        }
        let Some(parent) = path.parent() else {
            return Err(Error::safety("Invalid startup definition path."));
        };
        validate_path_for_cleanup_with_protected(
            &path,
            &[parent.to_path_buf()],
            data_dir,
            user_protected,
        )?;
        let size = path.symlink_metadata().map(|m| m.len()).unwrap_or(0);
        total_allocated = total_allocated.saturating_add(size);
        let b64 = base64::engine::general_purpose::STANDARD.encode(OsBytes::from_path(&path).0);
        plan_items.push(CleanupPlanItem {
            node_id: 0,
            path: path.display().to_string(),
            path_b64: b64,
            resolved_b64: String::new(),
            category: CleanupCategory::AppLeftovers,
            allocated: size,
            safety: SafetyLevel::Safe,
            is_dir: false,
        });
    }

    let token = uuid::Uuid::now_v7().to_string();
    let mut result = CleanupResult {
        token: token.clone(),
        removed: 0,
        failed: errors.len(),
        bytes: 0,
        errors,
        finished_at: String::new(),
    };
    let mut backup_path = None;
    if !run_values.is_empty() {
        let stamp = now_rfc3339().replace(':', "-");
        let backup = data_dir
            .join("startup-backups")
            .join(format!("startup-{stamp}.reg"));
        let (removed, failures) = remove_run_values(WIN_RUN_KEY, &run_values, &backup)?;
        result.removed += removed;
        result.failed += failures.len();
        result.errors.extend(failures);
        backup_path = (removed > 0).then(|| backup.display().to_string());
    }
    let mut trashed = 0;
    if !plan_items.is_empty() {
        let files = trash_paths(&CleanupPlan {
            token,
            scan_id: "startup_orphans".to_owned(),
            items: plan_items,
            total_allocated,
            warnings: Vec::new(),
            blocked: Vec::new(),
        });
        trashed = files.removed;
        result.removed += files.removed;
        result.failed += files.failed;
        result.bytes += files.bytes;
        result.errors.extend(files.errors);
    }
    result.finished_at = now_rfc3339();
    Ok(StartupOrphanCleanup {
        result,
        trashed,
        backup_path,
    })
}

/// An absent drive makes every program on it look deleted.
fn on_missing_drive(program: &str) -> bool {
    let bytes = program.as_bytes();
    bytes.get(1) == Some(&b':') && !Path::new(&format!("{}:\\", bytes[0] as char)).exists()
        || program.starts_with("\\\\")
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
struct RegistryValueCopy {
    name: String,
    kind: u32,
    data: Vec<u8>,
}

/// A `.reg` file that puts `values` back under `HKEY_CURRENT_USER\key`. Data is
/// written as raw bytes, so every value type survives unchanged.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn registry_backup(key: &str, values: &[RegistryValueCopy]) -> Vec<u8> {
    let mut text =
        format!("Windows Registry Editor Version 5.00\r\n\r\n[HKEY_CURRENT_USER\\{key}]\r\n");
    for value in values {
        let name = value.name.replace('\\', "\\\\").replace('"', "\\\"");
        let data = value
            .data
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<Vec<_>>()
            .join(",");
        text.push_str(&format!("\"{name}\"=hex({:x}):{data}\r\n", value.kind));
    }
    std::iter::once(0xfeff)
        .chain(text.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// Delete values of a `HKEY_CURRENT_USER` key once a copy of them is on disk.
#[cfg(target_os = "windows")]
fn remove_run_values(
    key_path: &str,
    names: &[String],
    backup: &Path,
) -> Result<(usize, Vec<CleanupFailure>)> {
    use crate::win_registry::{Hive, Key, View};
    use std::io::Write as _;

    let failure = |name: &str, message: String| CleanupFailure {
        path: format!("HKCU\\{key_path}\\{name}"),
        message,
    };
    let key = Key::open(Hive::CurrentUser, key_path, View::Native);
    let mut failures = Vec::new();
    let mut values = Vec::new();
    for name in names {
        match key.as_ref().and_then(|key| key.raw_value(name)) {
            Some(_) if name.contains(char::is_control) => failures.push(failure(
                name,
                "This entry's name cannot be saved, so it was left in place.".to_owned(),
            )),
            Some((kind, data)) => values.push(RegistryValueCopy {
                name: name.clone(),
                kind,
                data,
            }),
            None => failures.push(failure(
                name,
                "This startup entry no longer exists.".to_owned(),
            )),
        }
    }
    if values.is_empty() {
        return Ok((0, failures));
    }

    if let Some(parent) = backup.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = std::fs::File::create_new(backup)?;
    file.write_all(&registry_backup(key_path, &values))?;
    file.sync_all()?;

    let writer = Key::create_for_write(Hive::CurrentUser, key_path)?;
    let mut removed = 0;
    for value in &values {
        match writer.delete_value(&value.name) {
            Ok(()) => removed += 1,
            Err(err) => failures.push(failure(&value.name, err.to_string())),
        }
    }
    Ok((removed, failures))
}

#[cfg(not(target_os = "windows"))]
fn remove_run_values(
    _key_path: &str,
    _names: &[String],
    _backup: &Path,
) -> Result<(usize, Vec<CleanupFailure>)> {
    Err(Error::Internal(
        "Windows startup items are only available on Windows.".to_owned(),
    ))
}

// ---------------------------------------------------------------------------
// Pure parsers (tested across all platforms)
// ---------------------------------------------------------------------------

/// Parse `launchctl print-disabled <domain>` output into `label -> disabled`.
pub fn parse_launchctl_disabled_map(output: &str) -> HashMap<String, bool> {
    let mut map = HashMap::new();
    for raw in output.lines() {
        let line = raw.trim();
        let Some((lhs, rhs)) = line.split_once("=>") else {
            continue;
        };
        let label = lhs.trim().trim_matches('"');
        if label.is_empty() {
            continue;
        }
        let val = rhs.trim().trim_end_matches(';').trim().to_ascii_lowercase();
        match val.as_str() {
            "disabled" | "true" => {
                map.insert(label.to_owned(), true);
            }
            "enabled" | "false" => {
                map.insert(label.to_owned(), false);
            }
            _ => {}
        }
    }
    map
}

pub fn infer_app_name_from_label_or_exec(label: &str, executable: Option<&str>) -> Option<String> {
    if let Some(exec) = executable {
        for part in exec.split('/') {
            if let Some(stem) = part.strip_suffix(".app")
                && !stem.is_empty()
            {
                return Some(stem.to_owned());
            }
        }
    }
    let parts: Vec<&str> = label.split('.').filter(|s| !s.is_empty()).collect();
    if parts.len() >= 2
        && matches!(
            parts[0],
            "com" | "org" | "net" | "io" | "dev" | "app" | "co"
        )
    {
        let vendor = parts[1];
        if !vendor.is_empty() {
            let mut chars = vendor.chars();
            if let Some(first) = chars.next() {
                return Some(format!("{}{}", first.to_ascii_uppercase(), chars.as_str()));
            }
        }
    }
    None
}

fn is_shell_wrapper(exec: &str) -> bool {
    matches!(
        exec,
        "/bin/sh" | "/bin/bash" | "/bin/zsh" | "/usr/bin/env" | "/usr/bin/open" | "sh" | "bash"
    )
}

/// Extract the meaningful executable path from a launchd plist dictionary.
fn extract_launchd_executable(dict: &plist::Dictionary) -> Option<String> {
    if let Some(prog) = dict.get("Program").and_then(PlistValue::as_string)
        && !prog.trim().is_empty()
    {
        return Some(prog.trim().to_owned());
    }
    let args = dict
        .get("ProgramArguments")
        .and_then(PlistValue::as_array)?;
    let first = args.first().and_then(PlistValue::as_string)?.trim();
    if first.is_empty() {
        return None;
    }
    if is_shell_wrapper(first) {
        for arg in args.iter().skip(1) {
            if let Some(s) = arg.as_string() {
                let trimmed = s.trim();
                if trimmed.starts_with('/') && !trimmed.starts_with("-/") {
                    return Some(trimmed.to_owned());
                }
            }
        }
    }
    Some(first.to_owned())
}

/// Parse a macOS launchd `.plist` file into a `StartupItem`.
pub fn parse_launchd_plist(
    path: &Path,
    bytes: &[u8],
    kind: StartupKind,
    scope: StartupScope,
    disabled_overrides: &HashMap<String, bool>,
    exists_fn: impl Fn(&str) -> bool,
) -> Option<StartupItem> {
    let PlistValue::Dictionary(dict) = PlistValue::from_reader(std::io::Cursor::new(bytes)).ok()?
    else {
        return None;
    };
    let label = dict
        .get("Label")
        .and_then(PlistValue::as_string)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| path.file_stem().map(|s| s.to_string_lossy().into_owned()))?;

    let plist_disabled = dict
        .get("Disabled")
        .and_then(PlistValue::as_boolean)
        .unwrap_or(false);
    let disabled = disabled_overrides
        .get(&label)
        .copied()
        .unwrap_or(plist_disabled);
    let run_at_load = dict
        .get("RunAtLoad")
        .and_then(PlistValue::as_boolean)
        .unwrap_or(false);
    let keep_alive = match dict.get("KeepAlive") {
        Some(PlistValue::Boolean(b)) => *b,
        Some(PlistValue::Dictionary(_)) => true,
        _ => false,
    };
    let executable_path = extract_launchd_executable(&dict);
    let orphaned = match executable_path.as_deref() {
        Some(exec) if exec.starts_with('/') && !is_shell_wrapper(exec) => !exists_fn(exec),
        _ => false,
    };
    let app_name = infer_app_name_from_label_or_exec(&label, executable_path.as_deref());
    let scope_tag = match scope {
        StartupScope::User => "user",
        StartupScope::System => "system",
    };

    Some(StartupItem {
        id: format!("macos:{scope_tag}:{label}"),
        label,
        app_name,
        kind,
        scope,
        enabled: !disabled,
        orphaned,
        requires_admin: scope == StartupScope::System,
        definition_path: path.display().to_string(),
        executable_path,
        run_at_load,
        keep_alive,
    })
}

/// Parse an XDG `.desktop` autostart entry into a `StartupItem`.
pub fn parse_xdg_desktop_entry(
    path: &Path,
    content: &str,
    exists_fn: impl Fn(&str) -> bool,
) -> Option<StartupItem> {
    let mut in_desktop_entry = false;
    let mut name: Option<String> = None;
    let mut exec_raw: Option<String> = None;
    let mut hidden = false;
    let mut gnome_enabled = true;

    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_desktop_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_desktop_entry {
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let val = val.trim();
        match key {
            "Name" if name.is_none() => name = Some(val.to_owned()),
            "Exec" if exec_raw.is_none() => exec_raw = Some(val.to_owned()),
            "Hidden" => hidden = val.eq_ignore_ascii_case("true"),
            "X-GNOME-Autostart-enabled" => gnome_enabled = !val.eq_ignore_ascii_case("false"),
            _ => {}
        }
    }

    let file_stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "autostart".to_owned());
    let executable_path = exec_raw.as_deref().and_then(first_command_token);
    let orphaned = match executable_path.as_deref() {
        Some(exec) if exec.starts_with('/') => !exists_fn(exec),
        _ => false,
    };

    Some(StartupItem {
        id: format!("linux:autostart:{file_stem}"),
        label: file_stem,
        app_name: name,
        kind: StartupKind::LinuxAutostart,
        scope: StartupScope::User,
        enabled: !hidden && gnome_enabled,
        orphaned,
        requires_admin: false,
        definition_path: path.display().to_string(),
        executable_path,
        run_at_load: true,
        keep_alive: false,
    })
}

/// Update `Hidden=` and `X-GNOME-Autostart-enabled=` in an XDG `.desktop` file.
pub fn rewrite_xdg_desktop_enabled(content: &str, enabled: bool) -> String {
    let mut out = Vec::new();
    let mut saw_hidden = false;
    let mut saw_gnome = false;
    let mut in_entry = false;
    let hidden_line = format!("Hidden={}", if enabled { "false" } else { "true" });
    let gnome_line = format!(
        "X-GNOME-Autostart-enabled={}",
        if enabled { "true" } else { "false" }
    );

    for raw in content.lines() {
        let trimmed = raw.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_entry {
                if !saw_hidden {
                    out.push(hidden_line.clone());
                    saw_hidden = true;
                }
                if !saw_gnome {
                    out.push(gnome_line.clone());
                    saw_gnome = true;
                }
            }
            in_entry = trimmed == "[Desktop Entry]";
            out.push(raw.to_owned());
            continue;
        }
        if in_entry {
            if trimmed.starts_with("Hidden=") {
                out.push(hidden_line.clone());
                saw_hidden = true;
                continue;
            }
            if trimmed.starts_with("X-GNOME-Autostart-enabled=") {
                out.push(gnome_line.clone());
                saw_gnome = true;
                continue;
            }
        }
        out.push(raw.to_owned());
    }
    if !saw_hidden {
        out.push(hidden_line);
    }
    if !saw_gnome {
        out.push(gnome_line);
    }
    let mut joined = out.join("\n");
    joined.push('\n');
    joined
}

/// Parse a user systemd `.service` unit file into a `StartupItem`.
pub fn parse_linux_user_systemd_service(
    path: &Path,
    content: &str,
    enabled: bool,
    exists_fn: impl Fn(&str) -> bool,
) -> Option<StartupItem> {
    let file_name = path.file_name().map(|s| s.to_string_lossy().into_owned())?;
    let mut description: Option<String> = None;
    let mut exec_start: Option<String> = None;
    let mut keep_alive = false;

    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            "Description" if description.is_none() => description = Some(val.trim().to_owned()),
            "ExecStart" if exec_start.is_none() => {
                let cleaned = val.trim().trim_start_matches(['-', '@', '+', '!']);
                exec_start = first_command_token(cleaned);
            }
            "Restart" => {
                let v = val.trim().to_ascii_lowercase();
                keep_alive = matches!(v.as_str(), "always" | "on-failure" | "on-abnormal");
            }
            _ => {}
        }
    }

    let orphaned = match exec_start.as_deref() {
        Some(exec) if exec.starts_with('/') => !exists_fn(exec),
        _ => false,
    };

    Some(StartupItem {
        id: format!("linux:systemd-user:{file_name}"),
        label: file_name,
        app_name: description,
        kind: StartupKind::LinuxUserSystemd,
        scope: StartupScope::User,
        enabled,
        orphaned,
        requires_admin: false,
        definition_path: path.display().to_string(),
        executable_path: exec_start,
        run_at_load: true,
        keep_alive,
    })
}

const WIN_RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const WIN_RUN32_KEY: &str = "Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Run";
const WIN_APPROVED_ROOT: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved";
const WIN_APPX_STATE_ROOT: &str = "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\SystemAppData";

fn windows_hive_name(scope: StartupScope) -> &'static str {
    match scope {
        StartupScope::User => "HKCU",
        StartupScope::System => "HKLM",
    }
}

/// Environment lookups and file checks a Windows startup parser needs.
pub struct WindowsEnv<'a> {
    pub lookup: &'a dyn Fn(&str) -> Option<String>,
    pub exists: &'a dyn Fn(&str) -> bool,
}

impl WindowsEnv<'_> {
    fn program(&self, command_line: &str) -> Option<String> {
        windows_command_program(command_line, self.lookup)
    }

    fn missing(&self, program: Option<&str>) -> bool {
        program
            .filter(|path| windows_path_is_absolute(path))
            .is_some_and(|path| !(self.exists)(path))
    }
}

/// Expands `%NAME%` references, leaving unknown ones as written.
pub fn expand_windows_env(raw: &str, lookup: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) if end > 0 => {
                let name = &after[..end];
                match lookup(name) {
                    Some(value) => out.push_str(&value),
                    None => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &after[end + 1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The program a Windows command line starts: quotes removed, variables
/// expanded, and an unquoted path with spaces kept whole up to its extension.
pub fn windows_command_program(
    command_line: &str,
    lookup: &dyn Fn(&str) -> Option<String>,
) -> Option<String> {
    let expanded = expand_windows_env(command_line.trim(), lookup);
    let text = expanded.trim();
    let program = if let Some(rest) = text.strip_prefix('"') {
        rest.split('"').next().unwrap_or("")
    } else {
        let lower = text.to_ascii_lowercase();
        let end = text
            .char_indices()
            .map(|(index, ch)| (index, ch.is_whitespace()))
            .chain(std::iter::once((text.len(), true)))
            .find(|&(index, boundary)| {
                boundary
                    && [".exe", ".com", ".bat", ".cmd"]
                        .iter()
                        .any(|ext| lower[..index].ends_with(ext))
            })
            .map(|(index, _)| index)
            .unwrap_or_else(|| text.find(char::is_whitespace).unwrap_or(text.len()));
        &text[..end]
    };
    let program = program.trim().replace('/', "\\");
    (!program.is_empty()).then_some(program)
}

pub fn windows_path_is_absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    (bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\')
        || path.starts_with("\\\\")
}

/// Parse a Windows `StartupApproved` binary value: an even first byte means
/// enabled, an odd one (`0x03`, `0x07`) disabled.
pub fn windows_startup_approved_enabled(bytes: &[u8]) -> bool {
    match bytes.first().copied() {
        None => true,
        Some(b) => b % 2 == 0,
    }
}

/// Parse a Windows Run registry value with its optional `StartupApproved`
/// bytes. `wow64` marks the 32-bit view (`WOW6432Node`, approved under `Run32`).
pub fn parse_windows_run_entry(
    scope: StartupScope,
    wow64: bool,
    value_name: &str,
    command_line: &str,
    approved_bytes: Option<&[u8]>,
    env: &WindowsEnv<'_>,
) -> StartupItem {
    let enabled = approved_bytes
        .map(windows_startup_approved_enabled)
        .unwrap_or(true);
    let executable_path = env.program(command_line);
    let orphaned = env.missing(executable_path.as_deref());
    let hive = windows_hive_name(scope);
    let (tag, key) = if wow64 {
        ("run32", WIN_RUN32_KEY)
    } else {
        ("run", WIN_RUN_KEY)
    };
    StartupItem {
        id: format!("win:{tag}:{hive}:{value_name}"),
        label: value_name.to_owned(),
        app_name: Some(value_name.to_owned()),
        kind: StartupKind::WindowsRunKey,
        scope,
        enabled,
        orphaned,
        requires_admin: scope == StartupScope::System,
        definition_path: format!("{hive}\\{key}\\{value_name}"),
        executable_path,
        run_at_load: true,
        keep_alive: false,
    }
}

/// Parse one file of a Startup folder with its `StartupApproved\StartupFolder`
/// bytes, which are keyed by file name.
pub fn parse_windows_startup_folder_entry(
    scope: StartupScope,
    path: &Path,
    approved_bytes: Option<&[u8]>,
) -> Option<StartupItem> {
    let file_name = path.file_name()?.to_string_lossy().into_owned();
    if file_name.eq_ignore_ascii_case("desktop.ini") {
        return None;
    }
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())?;
    let hive = windows_hive_name(scope);
    Some(StartupItem {
        id: format!("win:startup-folder:{hive}:{file_name}"),
        label: name.clone(),
        app_name: Some(name),
        kind: StartupKind::WindowsStartupFolder,
        scope,
        enabled: approved_bytes
            .map(windows_startup_approved_enabled)
            .unwrap_or(true),
        orphaned: false,
        requires_admin: scope == StartupScope::System,
        definition_path: path.display().to_string(),
        executable_path: None,
        run_at_load: true,
        keep_alive: false,
    })
}

/// Parse Windows Scheduled Tasks from PowerShell JSON output, keeping the
/// non-Microsoft ones that run at logon or boot.
pub fn parse_windows_scheduled_tasks_json(raw: &str, env: &WindowsEnv<'_>) -> Vec<StartupItem> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw.trim()) else {
        return Vec::new();
    };
    let entries = match value {
        serde_json::Value::Array(arr) => arr,
        serde_json::Value::Object(_) => vec![value],
        _ => return Vec::new(),
    };
    let mut out = Vec::new();
    for entry in entries {
        let task_path = entry
            .get("TaskPath")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("\\");
        let task_name = entry
            .get("TaskName")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .trim();
        if task_name.is_empty()
            || task_path
                .to_ascii_lowercase()
                .starts_with("\\microsoft\\windows\\")
            || entry.get("AtStartup").and_then(serde_json::Value::as_bool) == Some(false)
        {
            continue;
        }
        let state = entry
            .get("State")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("Ready");
        let enabled = !state.eq_ignore_ascii_case("disabled");
        let exec = entry
            .get("Execute")
            .and_then(serde_json::Value::as_str)
            .and_then(|raw| env.program(raw));
        let orphaned = env.missing(exec.as_deref());
        let full = format!("{task_path}{task_name}");
        out.push(StartupItem {
            id: format!("win:task:{full}"),
            label: task_name.to_owned(),
            app_name: Some(task_name.to_owned()),
            kind: StartupKind::WindowsScheduledTask,
            scope: StartupScope::System,
            enabled,
            orphaned,
            requires_admin: true,
            definition_path: full,
            executable_path: exec,
            run_at_load: true,
            keep_alive: false,
        });
    }
    out
}

/// A `StartupTask` extension declared in a packaged app's manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppxStartupTask {
    pub task_id: String,
    pub enabled: bool,
    pub display_name: Option<String>,
    pub executable: Option<String>,
}

fn xml_attr(tag: &str, name: &str) -> Option<String> {
    let mut search = 0;
    while let Some(rel) = tag[search..].find(name) {
        let at = search + rel;
        search = at + name.len();
        let preceded = tag[..at].ends_with(char::is_whitespace);
        let rest = tag[search..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else {
            continue;
        };
        let rest = rest.trim_start();
        let quote = rest.chars().next()?;
        if !preceded || (quote != '"' && quote != '\'') {
            continue;
        }
        let body = &rest[1..];
        let end = body.find(quote)?;
        return Some(
            body[..end]
                .replace("&quot;", "\"")
                .replace("&apos;", "'")
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&amp;", "&"),
        );
    }
    None
}

pub fn parse_appx_startup_tasks(manifest: &str) -> Vec<AppxStartupTask> {
    let mut out = Vec::new();
    let mut search = 0;
    while let Some(rel) = manifest[search..].find(":StartupTask") {
        let at = search + rel;
        search = at + ":StartupTask".len();
        let Some(tag_start) = manifest[..at].rfind('<') else {
            continue;
        };
        let prefix = &manifest[tag_start + 1..at];
        if prefix.is_empty() || !prefix.chars().all(|c| c.is_ascii_alphanumeric()) {
            continue;
        }
        let Some(tag_len) = manifest[at..].find('>') else {
            break;
        };
        let tag = &manifest[tag_start..at + tag_len];
        let Some(task_id) = xml_attr(tag, "TaskId") else {
            continue;
        };
        let executable = manifest[..tag_start]
            .rmatch_indices("Executable=")
            .find_map(|(pos, _)| {
                let start = manifest[..pos].char_indices().next_back()?.0;
                xml_attr(&manifest[start..tag_start], "Executable")
            });
        out.push(AppxStartupTask {
            task_id,
            enabled: xml_attr(tag, "Enabled").is_some_and(|v| v.eq_ignore_ascii_case("true")),
            display_name: xml_attr(tag, "DisplayName").filter(|v| !v.trim().is_empty()),
            executable,
        });
    }
    out
}

/// Splits a package full name (`Name_Version_Arch_Resource_Publisher`) into
/// its name and family name (`Name_Publisher`).
pub fn appx_package_names(full_name: &str) -> Option<(String, String)> {
    let parts: Vec<&str> = full_name.split('_').collect();
    if parts.len() < 5 || parts[0].is_empty() {
        return None;
    }
    let name = parts[0].to_owned();
    let family = format!("{name}_{}", parts[parts.len() - 1]);
    Some((name, family))
}

/// The `@{FullName?ms-resource://…}` form of a manifest `ms-resource:` string.
pub fn appx_indirect_resource(full_name: &str, package_name: &str, value: &str) -> Option<String> {
    let rest = value.strip_prefix("ms-resource:")?;
    let uri = if let Some(path) = rest.strip_prefix("///") {
        format!("ms-resource://{package_name}/{path}")
    } else if rest.starts_with("//") {
        format!("ms-resource:{rest}")
    } else if let Some(path) = rest.strip_prefix('/') {
        format!("ms-resource://{package_name}/{path}")
    } else if rest.contains('/') {
        format!("ms-resource://{package_name}/{rest}")
    } else {
        format!("ms-resource://{package_name}/Resources/{rest}")
    };
    Some(format!("@{{{full_name}?{uri}}}"))
}

/// A packaged app's startup task state (`SystemAppData\…\State`): 2 enabled,
/// 4 enabled by policy, anything else disabled; absent means the manifest default.
pub fn appx_startup_task_enabled(state: Option<u32>, manifest_default: bool) -> bool {
    match state {
        Some(2 | 4) => true,
        Some(_) => false,
        None => manifest_default,
    }
}

pub fn windows_packaged_startup_item(
    family: &str,
    app_name: &str,
    task_name: Option<&str>,
    root: &str,
    task: &AppxStartupTask,
    state: Option<u32>,
) -> StartupItem {
    StartupItem {
        id: format!("win:appx:{family}:{}", task.task_id),
        label: task_name.unwrap_or(&task.task_id).to_owned(),
        app_name: Some(app_name.to_owned()),
        kind: StartupKind::WindowsPackagedApp,
        scope: StartupScope::User,
        enabled: appx_startup_task_enabled(state, task.enabled),
        orphaned: false,
        requires_admin: false,
        definition_path: format!("HKCU\\{WIN_APPX_STATE_ROOT}\\{family}\\{}", task.task_id),
        executable_path: task
            .executable
            .as_deref()
            .map(|exe| format!("{}\\{}", root.trim_end_matches('\\'), exe)),
        run_at_load: true,
        keep_alive: false,
    }
}

/// The registry value that turns a Windows startup item on or off, the same
/// one Task Manager writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowsStartupToggle {
    pub scope: StartupScope,
    pub key: String,
    pub value_name: String,
    pub value: WindowsToggleValue,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WindowsToggleValue {
    Binary(Vec<u8>),
    Dword(u32),
}

pub fn windows_startup_toggle(item: &StartupItem, enabled: bool) -> Option<WindowsStartupToggle> {
    let mut parts = item.id.splitn(4, ':');
    if parts.next()? != "win" {
        return None;
    }
    let tag = parts.next()?;
    let first = parts.next()?;
    let second = parts.next()?;
    let approved = |folder: &str| {
        let mut bytes = vec![0u8; 12];
        bytes[0] = if enabled { 2 } else { 3 };
        let scope = match first {
            "HKLM" => StartupScope::System,
            _ => StartupScope::User,
        };
        WindowsStartupToggle {
            scope,
            key: format!("{WIN_APPROVED_ROOT}\\{folder}"),
            value_name: second.to_owned(),
            value: WindowsToggleValue::Binary(bytes),
        }
    };
    match tag {
        "run" => Some(approved("Run")),
        "run32" => Some(approved("Run32")),
        "startup-folder" => Some(approved("StartupFolder")),
        "appx" => Some(WindowsStartupToggle {
            scope: StartupScope::User,
            key: format!("{WIN_APPX_STATE_ROOT}\\{first}\\{second}"),
            value_name: "State".to_owned(),
            value: WindowsToggleValue::Dword(if enabled { 2 } else { 1 }),
        }),
        _ => None,
    }
}

fn first_command_token(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('"') {
        let end = rest.find('"').unwrap_or(rest.len());
        let token = rest[..end].trim();
        return (!token.is_empty()).then(|| token.to_owned());
    }
    if let Some(rest) = trimmed.strip_prefix('\'') {
        let end = rest.find('\'').unwrap_or(rest.len());
        let token = rest[..end].trim();
        return (!token.is_empty()).then(|| token.to_owned());
    }
    trimmed
        .split_whitespace()
        .next()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

// ---------------------------------------------------------------------------
// Platform discovery & toggle executors
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
fn macos_uid() -> u32 {
    unsafe { libc::getuid() }
}

#[cfg(target_os = "macos")]
fn read_launchctl_disabled(domain: &str) -> HashMap<String, bool> {
    crate::process::command("/bin/launchctl")
        .args(["print-disabled", domain])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| parse_launchctl_disabled_map(&String::from_utf8_lossy(&out.stdout)))
        .unwrap_or_default()
}

#[cfg(target_os = "macos")]
fn scan_plist_dir(
    dir: &Path,
    kind: StartupKind,
    scope: StartupScope,
    overrides: &HashMap<String, bool>,
) -> Vec<StartupItem> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("plist") {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        if let Some(item) = parse_launchd_plist(&path, &bytes, kind, scope, overrides, |p| {
            Path::new(p).exists()
        }) {
            out.push(item);
        }
    }
    out
}

#[cfg(target_os = "macos")]
fn discover_macos_startup_items() -> Vec<StartupItem> {
    let uid = macos_uid();
    let gui_domain = format!("gui/{uid}");
    let home_agents =
        directories::BaseDirs::new().map(|b| b.home_dir().join("Library/LaunchAgents"));

    std::thread::scope(|scope| {
        let h_user = scope.spawn(|| {
            let overrides = read_launchctl_disabled(&gui_domain);
            home_agents
                .as_deref()
                .map(|dir| {
                    scan_plist_dir(
                        dir,
                        StartupKind::MacLaunchAgent,
                        StartupScope::User,
                        &overrides,
                    )
                })
                .unwrap_or_default()
        });
        let h_sys_agents = scope.spawn(|| {
            let overrides = read_launchctl_disabled(&gui_domain);
            scan_plist_dir(
                Path::new("/Library/LaunchAgents"),
                StartupKind::MacLaunchAgent,
                StartupScope::System,
                &overrides,
            )
        });
        let h_sys_daemons = scope.spawn(|| {
            let overrides = read_launchctl_disabled("system");
            scan_plist_dir(
                Path::new("/Library/LaunchDaemons"),
                StartupKind::MacLaunchDaemon,
                StartupScope::System,
                &overrides,
            )
        });
        let mut all = Vec::new();
        if let Ok(mut items) = h_user.join() {
            all.append(&mut items);
        }
        if let Ok(mut items) = h_sys_agents.join() {
            all.append(&mut items);
        }
        if let Ok(mut items) = h_sys_daemons.join() {
            all.append(&mut items);
        }
        all
    })
}

#[cfg(target_os = "windows")]
fn with_windows_env<T>(run: impl FnOnce(&WindowsEnv<'_>) -> T) -> T {
    let lookup = |name: &str| std::env::var(name).ok();
    let exists = |path: &str| Path::new(path).exists();
    run(&WindowsEnv {
        lookup: &lookup,
        exists: &exists,
    })
}

#[cfg(target_os = "windows")]
fn discover_windows_startup_items() -> Vec<StartupItem> {
    std::thread::scope(|scope| {
        let h_run = scope.spawn(probe_windows_run_keys);
        let h_folder = scope.spawn(probe_windows_startup_folders);
        let h_appx = scope.spawn(probe_windows_packaged_apps);
        let h_tasks = scope.spawn(probe_windows_scheduled_tasks);
        let mut all = Vec::new();
        for handle in [h_run, h_folder, h_appx, h_tasks] {
            if let Ok(mut items) = handle.join() {
                all.append(&mut items);
            }
        }
        all
    })
}

#[cfg(target_os = "windows")]
fn windows_approved_map(hive: crate::win_registry::Hive, folder: &str) -> HashMap<String, Vec<u8>> {
    use crate::win_registry::{Key, Value, View};
    Key::open(
        hive,
        &format!("{WIN_APPROVED_ROOT}\\{folder}"),
        View::Native,
    )
    .map(|key| {
        key.values()
            .into_iter()
            .filter_map(|(name, value)| match value {
                Value::Binary(bytes) => Some((name.to_lowercase(), bytes)),
                _ => None,
            })
            .collect()
    })
    .unwrap_or_default()
}

#[cfg(target_os = "windows")]
fn probe_windows_run_keys() -> Vec<StartupItem> {
    use crate::win_registry::{Hive, Key, Value, View};
    with_windows_env(|env| {
        let mut out = Vec::new();
        for (scope, hive, wow64) in [
            (StartupScope::User, Hive::CurrentUser, false),
            (StartupScope::System, Hive::LocalMachine, false),
            (StartupScope::System, Hive::LocalMachine, true),
        ] {
            let (view, folder) = if wow64 {
                (View::Wow32, "Run32")
            } else {
                (View::Native, "Run")
            };
            let Some(run) = Key::open(hive, WIN_RUN_KEY, view) else {
                continue;
            };
            let approved = windows_approved_map(hive, folder);
            for (name, value) in run.values() {
                let Value::String(command) = value else {
                    continue;
                };
                if name.is_empty() || command.trim().is_empty() {
                    continue;
                }
                out.push(parse_windows_run_entry(
                    scope,
                    wow64,
                    &name,
                    &command,
                    approved.get(&name.to_lowercase()).map(Vec::as_slice),
                    env,
                ));
            }
        }
        out
    })
}

#[cfg(target_os = "windows")]
fn probe_windows_startup_folders() -> Vec<StartupItem> {
    use crate::win_registry::Hive;
    const STARTUP: &str = "Microsoft\\Windows\\Start Menu\\Programs\\Startup";
    let mut out = Vec::new();
    for (scope, hive, base) in [
        (StartupScope::User, Hive::CurrentUser, "APPDATA"),
        (StartupScope::System, Hive::LocalMachine, "ProgramData"),
    ] {
        let Some(base) = std::env::var_os(base) else {
            continue;
        };
        let Ok(entries) = std::fs::read_dir(PathBuf::from(base).join(STARTUP)) else {
            continue;
        };
        let approved = windows_approved_map(hive, "StartupFolder");
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let key = entry.file_name().to_string_lossy().to_lowercase();
            if let Some(item) = parse_windows_startup_folder_entry(
                scope,
                &path,
                approved.get(&key).map(Vec::as_slice),
            ) {
                out.push(item);
            }
        }
    }
    out
}

#[cfg(target_os = "windows")]
fn probe_windows_packaged_apps() -> Vec<StartupItem> {
    use crate::win_registry::{Hive, Key, Value, View, load_indirect_string};
    const REPOSITORY: &str = "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\Repository\\Packages";
    let Some(repository) = Key::open(Hive::CurrentUser, REPOSITORY, View::Native) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for full_name in repository.subkeys() {
        let Some((package_name, family)) = appx_package_names(&full_name) else {
            continue;
        };
        let Some(package) = Key::open(
            Hive::CurrentUser,
            &format!("{REPOSITORY}\\{full_name}"),
            View::Native,
        ) else {
            continue;
        };
        let Some(root) = package.string("PackageRootFolder") else {
            continue;
        };
        let Ok(manifest) = std::fs::read_to_string(Path::new(&root).join("AppxManifest.xml"))
        else {
            continue;
        };
        if !manifest.contains("StartupTask") {
            continue;
        }
        let resolve = |text: &str| {
            if text.starts_with("ms-resource:") {
                appx_indirect_resource(&full_name, &package_name, text)
                    .and_then(|source| load_indirect_string(&source))
            } else if text.starts_with('@') {
                load_indirect_string(text)
            } else {
                Some(text.to_owned())
            }
        };
        let package_display = package
            .string("DisplayName")
            .and_then(|text| resolve(&text));
        for task in parse_appx_startup_tasks(&manifest) {
            let task_name = task.display_name.as_deref().and_then(resolve);
            let app_name = package_display
                .clone()
                .or_else(|| task_name.clone())
                .unwrap_or_else(|| package_name.clone());
            let state = Key::open(
                Hive::CurrentUser,
                &format!("{WIN_APPX_STATE_ROOT}\\{family}\\{}", task.task_id),
                View::Native,
            )
            .and_then(|key| match key.value("State") {
                Some(Value::Dword(state)) => Some(state),
                _ => None,
            });
            let item = windows_packaged_startup_item(
                &family,
                &app_name,
                task_name.as_deref(),
                &root,
                &task,
                state,
            );
            if seen.insert(item.id.clone()) {
                out.push(item);
            }
        }
    }
    out
}

#[cfg(target_os = "windows")]
fn probe_windows_scheduled_tasks() -> Vec<StartupItem> {
    let script = "Get-ScheduledTask | Where-Object { $_.TaskPath -notlike '\\Microsoft\\Windows\\*' } | ForEach-Object { $a = $_.Actions | Select-Object -First 1; $startup = @($_.Triggers | Where-Object { $_.CimClass.CimClassName -in @('MSFT_TaskLogonTrigger', 'MSFT_TaskBootTrigger') }).Count -gt 0; [PSCustomObject]@{ TaskPath = $_.TaskPath; TaskName = $_.TaskName; State = [string]$_.State; Execute = if ($a) { [string]$a.Execute } else { '' }; AtStartup = $startup } } | ConvertTo-Json -Compress";
    let Ok(output) = crate::process::command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    with_windows_env(|env| {
        parse_windows_scheduled_tasks_json(&String::from_utf8_lossy(&output.stdout), env)
    })
}

#[cfg(target_os = "linux")]
fn discover_linux_startup_items() -> Vec<StartupItem> {
    let Some(base) = directories::BaseDirs::new() else {
        return Vec::new();
    };
    let autostart_dir = base.config_dir().join("autostart");
    let systemd_dir = base.config_dir().join("systemd/user");

    std::thread::scope(|scope| {
        let h_xdg = scope.spawn(|| {
            let Ok(entries) = std::fs::read_dir(&autostart_dir) else {
                return Vec::new();
            };
            let mut out = Vec::new();
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                    continue;
                }
                if let Ok(content) = std::fs::read_to_string(&path)
                    && let Some(item) =
                        parse_xdg_desktop_entry(&path, &content, |p| Path::new(p).exists())
                {
                    out.push(item);
                }
            }
            out
        });
        let h_systemd = scope.spawn(|| {
            let Ok(entries) = std::fs::read_dir(&systemd_dir) else {
                return Vec::new();
            };
            let mut out = Vec::new();
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("service") {
                    continue;
                }
                let Ok(content) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let unit = entry.file_name().to_string_lossy().into_owned();
                let enabled = crate::process::command("systemctl")
                    .args(["--user", "is-enabled", &unit])
                    .output()
                    .ok()
                    .is_some_and(|o| o.status.success());
                if let Some(item) =
                    parse_linux_user_systemd_service(&path, &content, enabled, |p| {
                        Path::new(p).exists()
                    })
                {
                    out.push(item);
                }
            }
            out
        });
        let mut all = Vec::new();
        if let Ok(mut items) = h_xdg.join() {
            all.append(&mut items);
        }
        if let Ok(mut items) = h_systemd.join() {
            all.append(&mut items);
        }
        all
    })
}

/// The `launchctl` command an administrator script runs for `target`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn launchctl_command(verb: &str, target: &str) -> String {
    format!("/bin/launchctl {verb} {}", shell_single_quote(target))
}

/// Escape text for the body of a double-quoted AppleScript string.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn escape_apple_script_string(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Quote a shell command for an administrator `do shell script` line.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn administrator_shell_script(command: &str) -> String {
    format!(
        "do shell script \"{}\" with administrator privileges",
        escape_apple_script_string(command)
    )
}

fn set_startup_item_enabled(item: &StartupItem, enabled: bool) -> Result<()> {
    match item.kind {
        StartupKind::MacLaunchAgent | StartupKind::MacLaunchDaemon => {
            #[cfg(target_os = "macos")]
            {
                let domain = match item.scope {
                    StartupScope::User => format!("gui/{}", macos_uid()),
                    StartupScope::System if item.kind == StartupKind::MacLaunchDaemon => {
                        "system".to_owned()
                    }
                    StartupScope::System => format!("gui/{}", macos_uid()),
                };
                let target = format!("{domain}/{}", item.label);
                let verb = if enabled { "enable" } else { "disable" };
                if item.requires_admin {
                    let command = launchctl_command(verb, &target);
                    let script = administrator_shell_script(&command);
                    let out = crate::process::command("/usr/bin/osascript")
                        .args(["-e", &script])
                        .output()?;
                    if !out.status.success() {
                        return Err(Error::Internal(
                            String::from_utf8_lossy(&out.stderr).trim().to_owned(),
                        ));
                    }
                } else {
                    let out = crate::process::command("/bin/launchctl")
                        .args([verb, &target])
                        .output()?;
                    if !out.status.success() {
                        return Err(Error::Internal(
                            String::from_utf8_lossy(&out.stderr).trim().to_owned(),
                        ));
                    }
                    if !enabled {
                        let _ = crate::process::command("/bin/launchctl")
                            .args(["bootout", &domain, &item.definition_path])
                            .output();
                    } else {
                        let _ = crate::process::command("/bin/launchctl")
                            .args(["bootstrap", &domain, &item.definition_path])
                            .output();
                    }
                }
                Ok(())
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = enabled;
                Err(Error::Internal(
                    "launchctl is only available on macOS.".to_owned(),
                ))
            }
        }
        StartupKind::LinuxAutostart => {
            let path = Path::new(&item.definition_path);
            let content = std::fs::read_to_string(path)?;
            let updated = rewrite_xdg_desktop_enabled(&content, enabled);
            std::fs::write(path, updated)?;
            Ok(())
        }
        StartupKind::LinuxUserSystemd => {
            let action = if enabled { "enable" } else { "disable" };
            let out = crate::process::command("systemctl")
                .args(["--user", action, "--now", &item.label])
                .output()?;
            if !out.status.success() {
                return Err(Error::Internal(
                    String::from_utf8_lossy(&out.stderr).trim().to_owned(),
                ));
            }
            Ok(())
        }
        StartupKind::WindowsRunKey
        | StartupKind::WindowsStartupFolder
        | StartupKind::WindowsPackagedApp => {
            let Some(toggle) = windows_startup_toggle(item, enabled) else {
                return Err(Error::internal(format!(
                    "Unrecognised Windows startup item: {}",
                    item.id
                )));
            };
            #[cfg(target_os = "windows")]
            {
                use crate::win_registry::{Hive, Key, Value};
                let hive = match toggle.scope {
                    StartupScope::User => Hive::CurrentUser,
                    StartupScope::System => Hive::LocalMachine,
                };
                let value = match toggle.value {
                    WindowsToggleValue::Binary(bytes) => Value::Binary(bytes),
                    WindowsToggleValue::Dword(number) => Value::Dword(number),
                };
                Key::create_for_write(hive, &toggle.key)?.set(&toggle.value_name, &value)?;
                Ok(())
            }
            #[cfg(not(target_os = "windows"))]
            {
                let _ = toggle;
                Err(Error::Internal(
                    "Windows startup items are only available on Windows.".to_owned(),
                ))
            }
        }
        StartupKind::WindowsScheduledTask => {
            #[cfg(target_os = "windows")]
            {
                let cmd = if enabled {
                    "Enable-ScheduledTask"
                } else {
                    "Disable-ScheduledTask"
                };
                let task_path = item
                    .definition_path
                    .strip_suffix(item.label.as_str())
                    .filter(|path| !path.is_empty())
                    .unwrap_or("\\")
                    .replace('\'', "''");
                let escaped = item.label.replace('\'', "''");
                let out = crate::process::command("powershell")
                    .args([
                        "-NoProfile",
                        "-NonInteractive",
                        "-Command",
                        &format!("{cmd} -TaskPath '{task_path}' -TaskName '{escaped}' | Out-Null"),
                    ])
                    .output()?;
                if !out.status.success() {
                    return Err(Error::Internal(
                        String::from_utf8_lossy(&out.stderr).trim().to_owned(),
                    ));
                }
                Ok(())
            }
            #[cfg(not(target_os = "windows"))]
            {
                let _ = enabled;
                Err(Error::Internal(
                    "Windows Scheduled Tasks are only available on Windows.".to_owned(),
                ))
            }
        }
        StartupKind::MacLoginItem => Err(Error::internal(
            "Toggle is not supported directly for this startup item kind.",
        )),
    }
}

/// Group startup items by `app_name` (or label) for UI or CLI inspection.
pub fn group_startup_items(items: &[StartupItem]) -> BTreeMap<String, Vec<StartupItem>> {
    let mut grouped: BTreeMap<String, Vec<StartupItem>> = BTreeMap::new();
    for item in items {
        let key = item.app_name.clone().unwrap_or_else(|| item.label.clone());
        grouped.entry(key).or_default().push(item.clone());
    }
    grouped
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_PLIST: &[u8] = br#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>com.adobe.GC.Invoker-1.0</string>
    <key>ProgramArguments</key>
    <array>
        <string>/Applications/Adobe Creative Cloud/Utilities/GCInvoker</string>
        <string>-mode=scheduled</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <false/>
</dict>
</plist>"#;

    #[test]
    fn reconciles_launchctl_disabled_overrides_and_orphaned_detection() {
        let disabled_output = r#"disabled services = {
    "com.adobe.GC.Invoker-1.0" => disabled
    "com.spotify.client.startuphelper" => enabled
}"#;
        let map = parse_launchctl_disabled_map(disabled_output);
        assert_eq!(map.get("com.adobe.GC.Invoker-1.0"), Some(&true));
        assert_eq!(map.get("com.spotify.client.startuphelper"), Some(&false));

        let item = parse_launchd_plist(
            Path::new("/Users/me/Library/LaunchAgents/com.adobe.GC.Invoker-1.0.plist"),
            SAMPLE_PLIST,
            StartupKind::MacLaunchAgent,
            StartupScope::User,
            &map,
            |_| false,
        )
        .unwrap();
        assert!(!item.enabled);
        assert!(item.orphaned);
        assert_eq!(item.app_name.as_deref(), Some("Adobe"));
        assert!(!item.requires_admin);
        assert!(item.run_at_load);
        assert!(!item.keep_alive);
    }

    #[test]
    fn parses_and_rewrites_linux_desktop_autostart_entries() {
        let desktop = "[Desktop Entry]\nType=Application\nName=Dropbox\nExec=/opt/dropbox/dropboxd --minimized\nX-GNOME-Autostart-enabled=true\n";
        let item = parse_xdg_desktop_entry(
            Path::new("/home/me/.config/autostart/dropbox.desktop"),
            desktop,
            |_| false,
        )
        .unwrap();
        assert!(item.enabled);
        assert!(item.orphaned);
        assert_eq!(item.app_name.as_deref(), Some("Dropbox"));
        assert_eq!(
            item.executable_path.as_deref(),
            Some("/opt/dropbox/dropboxd")
        );

        let disabled = rewrite_xdg_desktop_enabled(desktop, false);
        let reparsed = parse_xdg_desktop_entry(
            Path::new("/home/me/.config/autostart/dropbox.desktop"),
            &disabled,
            |_| true,
        )
        .unwrap();
        assert!(!reparsed.enabled);
        assert!(!reparsed.orphaned);
    }

    fn test_env<'a>(
        lookup: &'a dyn Fn(&str) -> Option<String>,
        exists: &'a dyn Fn(&str) -> bool,
    ) -> WindowsEnv<'a> {
        WindowsEnv { lookup, exists }
    }

    fn windir(name: &str) -> Option<String> {
        name.eq_ignore_ascii_case("windir")
            .then(|| "C:\\Windows".to_owned())
    }

    #[test]
    fn parses_windows_run_keys_startup_approved_and_tasks() {
        let present = |_: &str| true;
        let absent = |_: &str| false;
        let env = test_env(&windir, &present);
        let enabled = parse_windows_run_entry(
            StartupScope::User,
            false,
            "Discord",
            "\"C:\\Users\\Me\\AppData\\Local\\Discord\\Update.exe\" --processStart Discord.exe",
            Some(&[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            &env,
        );
        assert!(enabled.enabled);
        assert!(!enabled.orphaned);
        assert!(!enabled.requires_admin);
        assert_eq!(
            enabled.executable_path.as_deref(),
            Some("C:\\Users\\Me\\AppData\\Local\\Discord\\Update.exe")
        );
        assert!(!is_protected_startup_item(&enabled));

        let gone = test_env(&windir, &absent);
        let disabled_orphan = parse_windows_run_entry(
            StartupScope::System,
            true,
            "OldUpdater",
            "C:\\Program Files\\OldApp\\updater.exe /silent",
            Some(&[3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            &gone,
        );
        assert!(!disabled_orphan.enabled);
        assert!(disabled_orphan.orphaned);
        assert!(disabled_orphan.requires_admin);
        assert_eq!(disabled_orphan.id, "win:run32:HKLM:OldUpdater");
        assert_eq!(
            disabled_orphan.executable_path.as_deref(),
            Some("C:\\Program Files\\OldApp\\updater.exe")
        );

        let tasks_json = r#"[
            {"TaskPath":"\\Microsoft\\Windows\\Defrag\\","TaskName":"ScheduledDefrag","State":"Ready","Execute":"defrag.exe"},
            {"TaskPath":"\\","TaskName":"AdobeGCInvoker","State":"Disabled","Execute":"C:\\Program Files\\Adobe\\GC.exe","AtStartup":true},
            {"TaskPath":"\\","TaskName":"DailyReport","State":"Ready","Execute":"C:\\Tools\\report.exe","AtStartup":false}
        ]"#;
        let tasks = parse_windows_scheduled_tasks_json(tasks_json, &gone);
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].label, "AdobeGCInvoker");
        assert!(!tasks[0].enabled);
        assert!(tasks[0].orphaned);
    }

    #[test]
    fn windows_task_programs_resolve_quotes_variables_and_slashes() {
        let seen = std::cell::RefCell::new(Vec::new());
        let exists = |path: &str| {
            seen.borrow_mut().push(path.to_owned());
            true
        };
        let env = test_env(&windir, &exists);
        let json = r#"[
            {"TaskPath":"\\","TaskName":"NvTask","State":"Ready","Execute":"\"C:\\Program Files\\NVIDIA Corporation\\nvtm.exe\""},
            {"TaskPath":"\\","TaskName":"XblGameSaveTask","State":"Ready","Execute":"%windir%\\System32\\XblGameSaveTask.exe"},
            {"TaskPath":"\\","TaskName":"Helper","State":"Ready","Execute":"C:/Program Files/App/platform_experience_helper.exe"},
            {"TaskPath":"\\","TaskName":"Bare","State":"Ready","Execute":"rundll32.exe"}
        ]"#;
        let tasks = parse_windows_scheduled_tasks_json(json, &env);
        assert!(tasks.iter().all(|task| !task.orphaned));
        assert_eq!(
            *seen.borrow(),
            vec![
                "C:\\Program Files\\NVIDIA Corporation\\nvtm.exe".to_owned(),
                "C:\\Windows\\System32\\XblGameSaveTask.exe".to_owned(),
                "C:\\Program Files\\App\\platform_experience_helper.exe".to_owned(),
            ]
        );
        assert_eq!(
            expand_windows_env("%UNKNOWN%\\a %% b", &windir),
            "%UNKNOWN%\\a %% b"
        );
    }

    #[test]
    fn windows_startup_folder_entries_follow_startup_approved() {
        let path = PathBuf::from("Startup").join("Riot.lnk");
        let item = parse_windows_startup_folder_entry(
            StartupScope::User,
            &path,
            Some(&[3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
        )
        .unwrap();
        assert!(!item.enabled);
        assert_eq!(item.id, "win:startup-folder:HKCU:Riot.lnk");
        assert!(!is_protected_startup_item(&item));
        assert!(
            parse_windows_startup_folder_entry(StartupScope::User, Path::new("desktop.ini"), None)
                .is_none()
        );

        let toggle = windows_startup_toggle(&item, true).unwrap();
        assert_eq!(toggle.scope, StartupScope::User);
        assert!(toggle.key.ends_with("StartupApproved\\StartupFolder"));
        assert_eq!(toggle.value_name, "Riot.lnk");
        assert_eq!(
            toggle.value,
            WindowsToggleValue::Binary(vec![2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])
        );
    }

    #[test]
    fn packaged_app_startup_tasks_parse_from_manifests() {
        let manifest = r#"<Package>
  <Applications>
    <Application Id="App" Executable="WhatsApp.exe" EntryPoint="Windows.FullTrustApplication">
      <Extensions>
        <uap5:Extension Category="windows.startupTask" Executable="WhatsApp.exe" EntryPoint="Windows.FullTrustApplication">
          <uap5:StartupTask TaskId="WhatsAppStartupTask" Enabled="false" DisplayName="ms-resource:StartupName" />
        </uap5:Extension>
      </Extensions>
    </Application>
  </Applications>
</Package>"#;
        let tasks = parse_appx_startup_tasks(manifest);
        assert_eq!(
            tasks,
            vec![AppxStartupTask {
                task_id: "WhatsAppStartupTask".to_owned(),
                enabled: false,
                display_name: Some("ms-resource:StartupName".to_owned()),
                executable: Some("WhatsApp.exe".to_owned()),
            }]
        );

        let full = "5319275A.WhatsAppDesktop_2.2450.6.0_x64__cv1g1gvanyjgm";
        let (name, family) = appx_package_names(full).unwrap();
        assert_eq!(name, "5319275A.WhatsAppDesktop");
        assert_eq!(family, "5319275A.WhatsAppDesktop_cv1g1gvanyjgm");
        assert_eq!(
            appx_indirect_resource(full, &name, "ms-resource:StartupName").unwrap(),
            format!("@{{{full}?ms-resource://{name}/Resources/StartupName}}")
        );
        assert_eq!(
            appx_indirect_resource(full, &name, "ms-resource:///Resources/AppName").unwrap(),
            format!("@{{{full}?ms-resource://{name}/Resources/AppName}}")
        );

        let item = windows_packaged_startup_item(
            &family,
            "WhatsApp",
            None,
            "C:\\Program Files\\WindowsApps\\pkg\\",
            &tasks[0],
            Some(2),
        );
        assert!(item.enabled);
        assert_eq!(item.kind, StartupKind::WindowsPackagedApp);
        assert_eq!(
            item.executable_path.as_deref(),
            Some("C:\\Program Files\\WindowsApps\\pkg\\WhatsApp.exe")
        );
        assert!(!appx_startup_task_enabled(Some(1), true));
        assert!(appx_startup_task_enabled(None, true));

        let toggle = windows_startup_toggle(&item, false).unwrap();
        assert_eq!(toggle.value_name, "State");
        assert_eq!(toggle.value, WindowsToggleValue::Dword(1));
        assert!(
            toggle
                .key
                .ends_with(&format!("{family}\\WhatsAppStartupTask"))
        );
    }

    #[test]
    fn safety_blocks_protected_startup_items_and_trash_refuses_live_or_system_items() {
        let apple = StartupItem {
            id: "macos:system:com.apple.Spotlight".to_owned(),
            label: "com.apple.Spotlight".to_owned(),
            app_name: Some("Apple".to_owned()),
            kind: StartupKind::MacLaunchAgent,
            scope: StartupScope::System,
            enabled: true,
            orphaned: false,
            requires_admin: true,
            definition_path: "/System/Library/LaunchAgents/com.apple.Spotlight.plist".to_owned(),
            executable_path: Some("/System/Library/CoreServices/Spotlight.app".to_owned()),
            run_at_load: true,
            keep_alive: false,
        };
        assert!(is_protected_startup_item(&apple));

        let edr = StartupItem {
            id: "macos:system:com.crowdstrike.falcon.Agent".to_owned(),
            label: "com.crowdstrike.falcon.Agent".to_owned(),
            app_name: Some("CrowdStrike".to_owned()),
            kind: StartupKind::MacLaunchDaemon,
            scope: StartupScope::System,
            enabled: true,
            orphaned: false,
            requires_admin: true,
            definition_path: "/Library/LaunchDaemons/com.crowdstrike.falcon.Agent.plist".to_owned(),
            executable_path: None,
            run_at_load: true,
            keep_alive: true,
        };
        assert!(is_protected_startup_item(&edr));

        let live_user_item = StartupItem {
            id: "macos:user:com.acme.helper".to_owned(),
            label: "com.acme.helper".to_owned(),
            app_name: Some("Acme".to_owned()),
            kind: StartupKind::MacLaunchAgent,
            scope: StartupScope::User,
            enabled: true,
            orphaned: false,
            requires_admin: false,
            definition_path: "/tmp/com.acme.helper.plist".to_owned(),
            executable_path: Some("/bin/sh".to_owned()),
            run_at_load: true,
            keep_alive: false,
        };
        assert!(!is_protected_startup_item(&live_user_item));
        let data_dir = std::env::temp_dir().join("dustbunny-startup-test-data");
        assert!(
            trash_orphaned_startup_items(
                &[live_user_item],
                &["macos:user:com.acme.helper".to_owned()],
                &data_dir,
                &[],
            )
            .is_err()
        );

        let system_orphan = StartupItem {
            id: "macos:system:com.acme.daemon".to_owned(),
            label: "com.acme.daemon".to_owned(),
            app_name: Some("Acme".to_owned()),
            kind: StartupKind::MacLaunchDaemon,
            scope: StartupScope::System,
            enabled: true,
            orphaned: true,
            requires_admin: true,
            definition_path: "/Library/LaunchDaemons/com.acme.daemon.plist".to_owned(),
            executable_path: Some("/nonexistent/acme".to_owned()),
            run_at_load: true,
            keep_alive: false,
        };
        assert!(
            trash_orphaned_startup_items(
                &[system_orphan],
                &["macos:system:com.acme.daemon".to_owned()],
                &data_dir,
                &[],
            )
            .is_err()
        );
    }

    fn orphan(id: &str, kind: StartupKind, definition: &Path, program: &str) -> StartupItem {
        StartupItem {
            id: id.to_owned(),
            label: "Acme".to_owned(),
            app_name: Some("Acme".to_owned()),
            kind,
            scope: StartupScope::User,
            enabled: true,
            orphaned: true,
            requires_admin: false,
            definition_path: definition.display().to_string(),
            executable_path: Some(program.to_owned()),
            run_at_load: true,
            keep_alive: false,
        }
    }

    #[test]
    fn an_orphan_that_is_already_gone_is_reported_not_counted_as_removed() {
        let dir = std::env::temp_dir().join("dustbunny-startup-orphan-gone");
        let gone = dir.join("com.acme.gone.plist");
        let item = orphan(
            "macos:user:com.acme.gone",
            StartupKind::MacLaunchAgent,
            &gone,
            "/nonexistent/acme",
        );
        let outcome = trash_orphaned_startup_items(
            &[item],
            &["macos:user:com.acme.gone".to_owned()],
            &dir,
            &[],
        )
        .unwrap();
        assert_eq!((outcome.result.removed, outcome.result.failed), (0, 1));
        assert_eq!(outcome.result.errors[0].path, gone.display().to_string());
        assert_eq!((outcome.trashed, outcome.backup_path), (0, None));
    }

    #[test]
    fn a_program_on_a_network_share_is_not_treated_as_deleted() {
        let item = orphan(
            "win:run:HKCU:Acme",
            StartupKind::WindowsRunKey,
            Path::new("HKCU\\Run\\Acme"),
            "\\\\server\\share\\acme.exe",
        );
        let outcome = trash_orphaned_startup_items(
            &[item],
            &["win:run:HKCU:Acme".to_owned()],
            &std::env::temp_dir(),
            &[],
        )
        .unwrap();
        assert_eq!((outcome.result.removed, outcome.result.failed), (0, 1));
        assert_eq!(outcome.backup_path, None);
    }

    #[test]
    fn registry_backups_escape_names_and_keep_raw_bytes() {
        let bytes = registry_backup(
            "Software\\Acme",
            &[RegistryValueCopy {
                name: "A \"b\" \\c".to_owned(),
                kind: 2,
                data: vec![0x25, 0x00, 0xff],
            }],
        );
        assert_eq!(&bytes[..2], &[0xff, 0xfe]);
        let units: Vec<u16> = bytes[2..]
            .chunks(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        assert_eq!(
            String::from_utf16(&units).unwrap(),
            "Windows Registry Editor Version 5.00\r\n\r\n[HKEY_CURRENT_USER\\Software\\Acme]\r\n\"A \\\"b\\\" \\\\c\"=hex(2):25,00,ff\r\n"
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn run_values_are_saved_removed_and_restored_by_the_saved_file() {
        use crate::win_registry::{Hive, Key, Value, View};

        struct Scratch(String, PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = crate::process::command("reg")
                    .args(["delete", &format!("HKCU\\{}", self.0), "/f"])
                    .output();
                let _ = std::fs::remove_dir_all(&self.1);
            }
        }

        let unique = format!("DustBunnyTest-{}", uuid::Uuid::now_v7());
        let scratch = Scratch(
            format!("Software\\{unique}"),
            std::env::temp_dir().join(&unique),
        );
        let (key_path, backup) = (&scratch.0, scratch.1.join("saved.reg"));
        let name = "Acme \"Tray\" \\ بدء";
        let writer = Key::create_for_write(Hive::CurrentUser, key_path).unwrap();
        writer
            .set(
                name,
                &Value::String("\"C:\\Gone\\acme.exe\" --tray".to_owned()),
            )
            .unwrap();
        writer.set("Keep", &Value::Dword(7)).unwrap();
        let key = Key::open(Hive::CurrentUser, key_path, View::Native).unwrap();
        let before = key.raw_value(name).unwrap();

        let (removed, failures) =
            remove_run_values(key_path, &[name.to_owned(), "Missing".to_owned()], &backup).unwrap();
        assert_eq!((removed, failures.len()), (1, 1));
        assert!(failures[0].path.ends_with("\\Missing"));
        assert_eq!(key.raw_value(name), None);
        assert_eq!(key.value("Keep"), Some(Value::Dword(7)));

        assert!(
            remove_run_values(key_path, &["Keep".to_owned()], &backup).is_err(),
            "an existing saved copy is never overwritten"
        );
        assert_eq!(key.value("Keep"), Some(Value::Dword(7)));

        let import = crate::process::command("reg")
            .arg("import")
            .arg(&backup)
            .output()
            .unwrap();
        assert!(import.status.success(), "{import:?}");
        assert_eq!(key.raw_value(name), Some(before));
    }

    fn administrator_script_body(script: &str) -> &str {
        script
            .strip_prefix("do shell script \"")
            .and_then(|rest| rest.strip_suffix("\" with administrator privileges"))
            .expect("an administrator do shell script line")
    }

    fn decode_apple_script_body(body: &str) -> String {
        let mut decoded = String::with_capacity(body.len());
        let mut chars = body.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                if let Some(next) = chars.next() {
                    decoded.push(next);
                }
            } else {
                decoded.push(ch);
            }
        }
        decoded
    }

    fn assert_single_apple_script_string(body: &str) {
        let mut backslashes = 0usize;
        for ch in body.chars() {
            match ch {
                '\\' => backslashes += 1,
                '"' => {
                    assert_eq!(
                        backslashes % 2,
                        1,
                        "an unescaped double quote ends the AppleScript string: {body}"
                    );
                    backslashes = 0;
                }
                _ => backslashes = 0,
            }
        }
    }

    #[test]
    fn administrator_script_keeps_an_apple_script_label_inside_the_string() {
        let label = "evil\" & (do shell script \"touch /tmp/pwn\") & \"";
        let target = format!("gui/501/{label}");
        let command = launchctl_command("enable", &target);
        let script = administrator_shell_script(&command);
        let body = administrator_script_body(&script);
        assert_single_apple_script_string(body);
        assert_eq!(decode_apple_script_body(body), command);
    }

    #[test]
    fn administrator_script_doubles_backslashes_in_a_target() {
        let target = "gui/501/com.example\\helper";
        let command = launchctl_command("enable", target);
        let script = administrator_shell_script(&command);
        let body = administrator_script_body(&script);
        assert!(
            body.contains(r"com.example\\helper"),
            "backslash not doubled in the AppleScript string: {body}"
        );
        assert_eq!(decode_apple_script_body(body), command);
    }

    #[test]
    fn administrator_script_quotes_a_launchctl_target() {
        let target = "gui/501/com.example.helper";
        let command = launchctl_command("enable", target);
        let script = administrator_shell_script(&command);
        assert_eq!(
            script,
            "do shell script \"/bin/launchctl enable 'gui/501/com.example.helper'\" \
             with administrator privileges"
        );
    }

    #[test]
    fn shell_quoting_handles_a_single_quote_in_the_target() {
        assert_eq!(shell_single_quote("gui/501/it's"), r"'gui/501/it'\''s'");
        let target = "gui/501/it's";
        let command = launchctl_command("disable", target);
        let script = administrator_shell_script(&command);
        let body = administrator_script_body(&script);
        assert!(
            body.contains(r"'gui/501/it'\\''s'"),
            "the embedded single quote is not shell-quoted for the AppleScript string: {body}"
        );
        assert_eq!(decode_apple_script_body(body), command);
    }
}
