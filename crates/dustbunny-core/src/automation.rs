//! Scheduled background scans and Hazel-style folder hygiene rules.
//!
//! Hygiene rules are strictly Trash-first (never silent permanent deletion) and
//! validate every matched path through `cleanup::validate_path_for_cleanup_with_protected`.

use crate::cleanup::{
    CleanupCategory, CleanupFailure, CleanupPlan, CleanupPlanItem, SafetyLevel, trash_paths,
    validate_path_for_cleanup_with_protected,
};
use crate::error::{Error, Result};
use crate::store::encode_path;
use globset::{Glob, GlobMatcher};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const SECONDS_PER_DAY: i64 = 24 * 60 * 60;
const SECONDS_PER_HOUR: i64 = 60 * 60;
const MAX_RULE_MATCHES: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScheduledScanConfig {
    pub enabled: bool,
    pub interval_hours: u32,
    pub roots: Vec<String>,
    pub last_run_at: Option<i64>,
}

impl Default for ScheduledScanConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            interval_hours: 168,
            roots: Vec::new(),
            last_run_at: None,
        }
    }
}

impl ScheduledScanConfig {
    pub fn sanitize(&mut self) {
        self.interval_hours = self.interval_hours.clamp(1, 24 * 30);
        let mut seen = std::collections::HashSet::new();
        self.roots.retain(|r| {
            let trimmed = r.trim();
            !trimmed.is_empty() && seen.insert(trimmed.to_owned())
        });
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleAction {
    #[default]
    Trash,
    PreviewOnly,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HygieneRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub folder: String,
    pub min_age_days: u32,
    pub min_size_mb: u64,
    pub extensions: Vec<String>,
    pub name_pattern: Option<String>,
    pub recursive: bool,
    pub action: RuleAction,
    pub last_run_at: Option<i64>,
}

impl Default for HygieneRule {
    fn default() -> Self {
        Self {
            id: uuid::Uuid::now_v7().to_string(),
            name: String::new(),
            enabled: true,
            folder: String::new(),
            min_age_days: 30,
            min_size_mb: 0,
            extensions: Vec::new(),
            name_pattern: None,
            recursive: false,
            action: RuleAction::Trash,
            last_run_at: None,
        }
    }
}

impl HygieneRule {
    pub fn sanitize(&mut self) {
        if self.id.trim().is_empty() {
            self.id = uuid::Uuid::now_v7().to_string();
        }
        self.name = self.name.trim().to_owned();
        self.folder = self.folder.trim().to_owned();
        self.min_age_days = self.min_age_days.clamp(0, 3650);
        self.min_size_mb = self.min_size_mb.min(100_000);
        self.extensions = self
            .extensions
            .iter()
            .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
            .filter(|e| !e.is_empty())
            .collect();
        self.extensions.sort();
        self.extensions.dedup();
        if let Some(pattern) = &self.name_pattern
            && pattern.trim().is_empty()
        {
            self.name_pattern = None;
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HygieneMatch {
    pub path: String,
    #[serde(default)]
    pub path_b64: String,
    pub name: String,
    pub bytes: u64,
    pub mtime: i64,
    pub age_days: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HygieneRulePreview {
    pub rule_id: String,
    pub rule_name: String,
    pub folder: String,
    pub matched_items: Vec<HygieneMatch>,
    pub total_bytes: u64,
    pub truncated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HygieneRuleRunResult {
    pub rule_id: String,
    pub rule_name: String,
    pub trashed: usize,
    pub skipped: usize,
    pub failed: usize,
    pub bytes: u64,
    pub errors: Vec<CleanupFailure>,
    pub ran_at: String,
}

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or_default()
}

pub fn is_scheduled_scan_due(config: &ScheduledScanConfig, now: i64) -> bool {
    if !config.enabled {
        return false;
    }
    let interval_secs = i64::from(config.interval_hours.max(1)) * SECONDS_PER_HOUR;
    config
        .last_run_at
        .is_none_or(|last| now.saturating_sub(last) >= interval_secs)
}

pub fn is_rule_due(rule: &HygieneRule, now: i64) -> bool {
    if !rule.enabled || rule.action == RuleAction::PreviewOnly || rule.folder.trim().is_empty() {
        return false;
    }
    rule.last_run_at
        .is_none_or(|last| now.saturating_sub(last) >= SECONDS_PER_DAY)
}

pub fn evaluate_hygiene_rule(
    rule: &HygieneRule,
    data_dir: &Path,
    user_protected: &[PathBuf],
    now: i64,
) -> Result<HygieneRulePreview> {
    let folder = PathBuf::from(rule.folder.trim());
    if !folder.is_absolute() || !folder.is_dir() {
        return Err(Error::InvalidPath(format!(
            "hygiene rule folder does not exist: {}",
            folder.display()
        )));
    }
    if is_disallowed_rule_root(&folder) {
        return Err(Error::safety(format!(
            "refusing to run hygiene rule on system root: {}",
            folder.display()
        )));
    }

    let glob_matcher: Option<GlobMatcher> = match &rule.name_pattern {
        Some(pattern) if !pattern.trim().is_empty() => Some(
            Glob::new(pattern.trim())
                .map_err(|err| Error::InvalidPath(format!("invalid name pattern: {err}")))?
                .compile_matcher(),
        ),
        _ => None,
    };

    let min_bytes = rule.min_size_mb.saturating_mul(1024 * 1024);
    let scope_roots = vec![folder.clone()];
    let mut matches = Vec::new();
    let mut truncated = false;
    let mut stack = vec![folder.clone()];

    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                if rule.recursive {
                    stack.push(path);
                }
                continue;
            }
            if !meta.is_file() {
                continue;
            }
            if validate_path_for_cleanup_with_protected(
                &path,
                &scope_roots,
                data_dir,
                user_protected,
            )
            .is_err()
            {
                continue;
            }

            let size = meta.len();
            if size < min_bytes {
                continue;
            }

            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(now);
            let age_secs = now.saturating_sub(mtime).max(0);
            let age_days = (age_secs / SECONDS_PER_DAY) as u32;
            if age_days < rule.min_age_days {
                continue;
            }

            let name = entry.file_name().to_string_lossy().into_owned();
            if !rule.extensions.is_empty() {
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_ascii_lowercase())
                    .unwrap_or_default();
                if !rule.extensions.iter().any(|allowed| allowed == &ext) {
                    continue;
                }
            }
            if let Some(matcher) = &glob_matcher
                && !matcher.is_match(&name)
            {
                continue;
            }

            if matches.len() >= MAX_RULE_MATCHES {
                truncated = true;
                break;
            }
            matches.push(HygieneMatch {
                path: path.display().to_string(),
                path_b64: encode_path(&path),
                name,
                bytes: size,
                mtime,
                age_days,
            });
        }
        if truncated {
            break;
        }
    }

    matches.sort_by(|left, right| {
        right
            .bytes
            .cmp(&left.bytes)
            .then_with(|| left.path.cmp(&right.path))
    });
    let total_bytes = matches.iter().map(|m| m.bytes).sum();

    Ok(HygieneRulePreview {
        rule_id: rule.id.clone(),
        rule_name: rule.name.clone(),
        folder: folder.display().to_string(),
        matched_items: matches,
        total_bytes,
        truncated,
    })
}

/// Execute a hygiene rule in Trash-first mode. When `dry_run` is true (or the
/// rule action is `PreviewOnly`), no files are modified.
pub fn execute_hygiene_rule(
    rule: &HygieneRule,
    data_dir: &Path,
    user_protected: &[PathBuf],
    dry_run: bool,
    now: i64,
) -> Result<HygieneRuleRunResult> {
    let preview = evaluate_hygiene_rule(rule, data_dir, user_protected, now)?;
    let folder = PathBuf::from(rule.folder.trim());
    let scope_roots = vec![folder];

    let mut trashed = 0usize;
    let mut skipped = 0usize;
    let mut failed = 0usize;
    let mut bytes = 0u64;
    let mut errors = Vec::new();

    if dry_run || rule.action == RuleAction::PreviewOnly {
        return Ok(HygieneRuleRunResult {
            rule_id: rule.id.clone(),
            rule_name: rule.name.clone(),
            trashed: 0,
            skipped: preview.matched_items.len(),
            failed: 0,
            bytes: 0,
            errors,
            ran_at: crate::now_rfc3339(),
        });
    }

    let mut plan_items = Vec::new();
    for item in &preview.matched_items {
        let path = match crate::store::decode_path(&item.path_b64) {
            Ok(path) => path,
            Err(_) => PathBuf::from(&item.path),
        };
        if let Err(err) =
            validate_path_for_cleanup_with_protected(&path, &scope_roots, data_dir, user_protected)
        {
            skipped += 1;
            errors.push(CleanupFailure {
                path: item.path.clone(),
                message: err.to_string(),
            });
            continue;
        }
        let is_dir = std::fs::symlink_metadata(&path)
            .map(|m| m.is_dir())
            .unwrap_or(false);
        plan_items.push(CleanupPlanItem {
            node_id: 0,
            path: item.path.clone(),
            path_b64: encode_path(&path),
            resolved_b64: String::new(),
            category: CleanupCategory::OldDownloads,
            safety: SafetyLevel::Review,
            allocated: item.bytes,
            is_dir,
        });
    }

    if !plan_items.is_empty() {
        let total_allocated = plan_items
            .iter()
            .fold(0u64, |sum, item| sum.saturating_add(item.allocated));
        let plan = CleanupPlan {
            token: uuid::Uuid::now_v7().to_string(),
            scan_id: String::new(),
            items: plan_items,
            total_allocated,
            warnings: Vec::new(),
            blocked: Vec::new(),
        };
        let batch_res = trash_paths(&plan);
        trashed += batch_res.removed;
        failed += batch_res.failed;
        bytes = bytes.saturating_add(batch_res.bytes);
        errors.extend(batch_res.errors);
    }

    Ok(HygieneRuleRunResult {
        rule_id: rule.id.clone(),
        rule_name: rule.name.clone(),
        trashed,
        skipped,
        failed,
        bytes,
        errors,
        ran_at: crate::now_rfc3339(),
    })
}

const SYSTEM_ROOTS: &[&str] = &[
    "/system",
    "/library",
    "/applications",
    "/usr",
    "/bin",
    "/sbin",
    "/etc",
    "/var",
    "c:\\windows",
    "c:\\program files",
    "c:\\program files (x86)",
];

fn is_disallowed_rule_root(path: &Path) -> bool {
    if path.parent().is_none() {
        return true;
    }
    if let Some(home) = crate::volumes::home_dir()
        && path == home
    {
        return true;
    }
    // A rule may name the folder by another spelling (`/System/../etc`) or
    // through a symlink (`/etc`), so compare what both names resolve to.
    let key = resolved_key(path);
    SYSTEM_ROOTS
        .iter()
        .any(|root| resolved_key(Path::new(root)) == key)
}

fn resolved_key(path: &Path) -> Vec<u8> {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    crate::paths::path_key(&crate::paths::strip_verbatim(&resolved))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_dir(label: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("dustbunny-auto-{label}-{}", uuid::Uuid::now_v7()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn evaluates_rule_by_extension_pattern_size_and_age() {
        let folder = temp_dir("downloads");
        let data_dir = temp_dir("data");

        let old_dmg = folder.join("Installer-2.0.dmg");
        let small_dmg = folder.join("tiny.dmg");
        let pdf = folder.join("report.pdf");
        fs::write(&old_dmg, vec![1u8; 2 * 1024 * 1024]).unwrap();
        fs::write(&small_dmg, vec![1u8; 512]).unwrap();
        fs::write(&pdf, vec![1u8; 2 * 1024 * 1024]).unwrap();

        let future_now = now_unix() + 45 * SECONDS_PER_DAY;
        let rule = HygieneRule {
            id: "r1".to_owned(),
            name: "Old DMG installers".to_owned(),
            enabled: true,
            folder: folder.display().to_string(),
            min_age_days: 30,
            min_size_mb: 1,
            extensions: vec!["dmg".to_owned()],
            name_pattern: Some("Installer-*".to_owned()),
            recursive: false,
            action: RuleAction::PreviewOnly,
            last_run_at: None,
        };

        let preview = evaluate_hygiene_rule(&rule, &data_dir, &[], future_now).unwrap();
        assert_eq!(preview.matched_items.len(), 1);
        assert_eq!(preview.matched_items[0].name, "Installer-2.0.dmg");
        assert_eq!(preview.total_bytes, 2 * 1024 * 1024);

        let dry = execute_hygiene_rule(&rule, &data_dir, &[], false, future_now).unwrap();
        assert_eq!(dry.trashed, 0);
        assert_eq!(dry.skipped, 1);
        assert!(old_dmg.exists());

        let _ = fs::remove_dir_all(folder);
        let _ = fs::remove_dir_all(data_dir);
    }

    #[test]
    fn rejects_a_system_root_reached_by_another_name() {
        assert!(is_disallowed_rule_root(Path::new("/etc")));
        #[cfg(unix)]
        assert!(is_disallowed_rule_root(Path::new("/usr/../etc")));
        #[cfg(windows)]
        assert!(is_disallowed_rule_root(Path::new(
            r"C:\Windows\System32\.."
        )));
        assert!(!is_disallowed_rule_root(Path::new("/usr/./share")));
        assert!(!is_disallowed_rule_root(Path::new("/usrlocal")));
        let folder = temp_dir("not-system");
        assert!(!is_disallowed_rule_root(&folder));
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn respects_protected_paths_and_rejects_system_roots() {
        let data_dir = temp_dir("data-prot");
        let root_rule = HygieneRule {
            folder: "/".to_owned(),
            ..HygieneRule::default()
        };
        assert!(evaluate_hygiene_rule(&root_rule, &data_dir, &[], now_unix()).is_err());

        let folder = temp_dir("prot-folder");
        let protected_file = folder.join("keep.log");
        fs::write(&protected_file, b"important").unwrap();
        let rule = HygieneRule {
            folder: folder.display().to_string(),
            min_age_days: 0,
            min_size_mb: 0,
            extensions: vec!["log".to_owned()],
            ..HygieneRule::default()
        };
        let preview = evaluate_hygiene_rule(
            &rule,
            &data_dir,
            std::slice::from_ref(&protected_file),
            now_unix(),
        )
        .unwrap();
        assert!(preview.matched_items.is_empty());

        let _ = fs::remove_dir_all(folder);
        let _ = fs::remove_dir_all(data_dir);
    }

    #[test]
    fn schedule_due_logic_checks_interval() {
        let mut cfg = ScheduledScanConfig {
            enabled: false,
            interval_hours: 24,
            roots: vec![],
            last_run_at: None,
        };
        assert!(!is_scheduled_scan_due(&cfg, 1_000_000));
        cfg.enabled = true;
        assert!(is_scheduled_scan_due(&cfg, 1_000_000));
        cfg.last_run_at = Some(1_000_000 - 12 * 3600);
        assert!(!is_scheduled_scan_due(&cfg, 1_000_000));
        cfg.last_run_at = Some(1_000_000 - 25 * 3600);
        assert!(is_scheduled_scan_due(&cfg, 1_000_000));
    }
}
