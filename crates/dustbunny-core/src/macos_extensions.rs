//! macOS orphaned application leftover discovery plus Login Items, third-party
//! LaunchAgents/LaunchDaemons, and App Extensions management.

use crate::apps::{
    AppEnvironment, InstalledAppRecord, discover_apps_fast_with, read_bundle_identity,
};
use crate::cleanup::{
    CleanupCategory, CleanupPlan, CleanupPlanItem, CleanupResult, SafetyLevel,
    delete_paths_permanently, trash_paths, validate_app_uninstall_path_with_protected,
};
use crate::cleanup_env::KnownDirs;
use crate::paths::OsBytes;
use crate::settings::DeleteMode;
use crate::{Error, Result};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OrphanedLeftoverItem {
    pub path: String,
    pub path_b64: String,
    pub location: String,
    pub allocated: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OrphanedLeftoverGroup {
    pub id: String,
    pub name: String,
    pub total_bytes: u64,
    pub items: Vec<OrphanedLeftoverItem>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemExtensionKind {
    LoginItem,
    LaunchAgent,
    LaunchDaemon,
    SafariExtension,
    QuickLookExtension,
    FinderExtension,
    SpotlightExtension,
    AudioPlugin,
    PreferencePane,
    AppExtension,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SystemExtensionItem {
    pub id: String,
    pub name: String,
    pub kind: SystemExtensionKind,
    pub scope: String,
    pub enabled: bool,
    pub toggleable: bool,
    pub removable: bool,
    pub path: Option<String>,
    pub detail: Option<String>,
    pub bundle_id: Option<String>,
}

const ORPHAN_USER_SUBDIRS: &[(&str, &str)] = &[
    ("Application Support", "Application Support"),
    ("Caches", "Caches"),
    ("Containers", "Containers"),
    ("Group Containers", "Group Containers"),
    ("Preferences", "Preferences"),
    ("Saved Application State", "Saved Application State"),
    ("Logs", "Logs"),
    ("HTTPStorages", "HTTPStorages"),
    ("WebKit", "WebKit"),
];

const IGNORED_LIBRARY_ENTRIES: &[&str] = &[
    "apple",
    "icloud",
    "cloudkit",
    "clouddocs",
    "addressbook",
    "calendars",
    "contacts",
    "dock",
    "finder",
    "mail",
    "messages",
    "mobilebackup",
    "mobilesync",
    "mobilesync_backup",
    "mozilla",
    "safari",
    "siri",
    "spotlight",
    "syncservices",
    "ubiquity",
    "crashreporter",
    "diagnosticreports",
    "com.apple",
    "knowledge",
    "accounts",
    "assistant",
    "callhistorydb",
    "callhistorytransactions",
    "coredata",
    "coreduet",
    "fileprovider",
    "homekit",
    "passkit",
    "sharedfilelist",
    "suggestions",
    "system",
    "metadata",
    "network",
    "preferences",
    "byhost",
    "globalpreferences",
    "loginwindow",
    "pbs",
    "windowserver",
    "dustbunny",
    "com.dustbunny.app",
];

fn encode_path(path: &Path) -> String {
    base64::engine::general_purpose::STANDARD.encode(OsBytes::from_path(path).0)
}

fn allocated_size(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if !meta.is_dir() {
        return crate::platform::sized_meta(&meta, path).allocated;
    }
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let child = entry.path();
            let Ok(cmeta) = std::fs::symlink_metadata(&child) else {
                continue;
            };
            if cmeta.file_type().is_symlink() {
                continue;
            }
            if cmeta.is_dir() {
                stack.push(child);
            } else {
                total = total.saturating_add(crate::platform::sized_meta(&cmeta, &child).allocated);
            }
        }
    }
    total
}

/// Discover third-party Library entries whose owning application is no longer
/// installed. Never matches Apple/system entries or currently installed apps.
pub fn discover_orphaned_leftovers(environment: &AppEnvironment) -> Vec<OrphanedLeftoverGroup> {
    let cache = crate::apps::AppSizeCache::default();
    let fast = discover_apps_fast_with(environment, &cache, false);
    discover_orphaned_leftovers_for(environment, &fast.records)
}

/// [`discover_orphaned_leftovers`] against an inventory the caller already
/// has, so a cached app list skips discovering every app again.
pub fn discover_orphaned_leftovers_for(
    environment: &AppEnvironment,
    apps: &[InstalledAppRecord],
) -> Vec<OrphanedLeftoverGroup> {
    let mut owned_paths: HashSet<String> = HashSet::new();
    let mut installed_tokens: HashSet<String> = HashSet::new();
    for app in apps {
        installed_tokens.insert(app.id.to_ascii_lowercase());
        installed_tokens.insert(app.name.to_ascii_lowercase());
        let compact: String = app
            .name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        if compact.len() >= 3 {
            installed_tokens.insert(compact);
        }
        for part in app.id.split('.') {
            let lower = part.to_ascii_lowercase();
            if lower.len() >= 4
                && !matches!(
                    lower.as_str(),
                    "com" | "org" | "net" | "app" | "mac" | "macos" | "desktop" | "client"
                )
            {
                installed_tokens.insert(lower);
            }
        }
        for artifact in &app.artifacts {
            owned_paths.insert(artifact.path.clone());
        }
    }

    let mut groups: BTreeMap<String, OrphanedLeftoverGroup> = BTreeMap::new();
    let Some(library) = environment.user_library() else {
        return Vec::new();
    };
    for (subdir, label) in ORPHAN_USER_SUBDIRS {
        let root = library.join(subdir);
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let display = path.display().to_string();
            if owned_paths.contains(&display) {
                continue;
            }
            let Some(raw_name) = path.file_name().and_then(OsStr::to_str) else {
                continue;
            };
            if raw_name.starts_with('.') {
                continue;
            }
            let Some((group_id, group_name)) =
                classify_orphan_candidate(raw_name, &installed_tokens)
            else {
                continue;
            };
            let bytes = allocated_size(&path);
            let group = groups
                .entry(group_id.clone())
                .or_insert_with(|| OrphanedLeftoverGroup {
                    id: group_id,
                    name: group_name,
                    total_bytes: 0,
                    items: Vec::new(),
                });
            group.total_bytes = group.total_bytes.saturating_add(bytes);
            group.items.push(OrphanedLeftoverItem {
                path: display,
                path_b64: encode_path(&path),
                location: (*label).to_owned(),
                allocated: bytes,
            });
        }
    }

    let mut out: Vec<OrphanedLeftoverGroup> = groups
        .into_values()
        .filter(|group| group.total_bytes > 0 || !group.items.is_empty())
        .collect();
    for group in &mut out {
        group.items.sort_by_key(|a| std::cmp::Reverse(a.allocated));
    }
    out.sort_by(|a, b| {
        b.total_bytes
            .cmp(&a.total_bytes)
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

fn classify_orphan_candidate(
    raw_name: &str,
    installed_tokens: &HashSet<String>,
) -> Option<(String, String)> {
    let stripped = raw_name
        .strip_suffix(".plist")
        .or_else(|| raw_name.strip_suffix(".savedState"))
        .or_else(|| raw_name.strip_suffix(".binarycookies"))
        .unwrap_or(raw_name);
    let lower = stripped.to_ascii_lowercase();
    if lower.len() < 4
        || lower.starts_with("com.apple.")
        || lower.starts_with("group.com.apple.")
        || lower.starts_with("apple.")
        || IGNORED_LIBRARY_ENTRIES
            .iter()
            .any(|ignored| lower == *ignored || lower.starts_with(&format!("{ignored}.")))
    {
        return None;
    }

    // Only flag strong reverse-DNS bundle identifiers (e.g. `com.vendor.app`,
    // `org.vendor.app`, `io.vendor.app`, `TEAMID.com.vendor.app`) so generic
    // shared folders are never misclassified as leftovers.
    let normalized = strip_team_or_group_prefix(&lower);
    let parts: Vec<&str> = normalized.split('.').collect();
    if parts.len() < 3 {
        return None;
    }
    if !matches!(
        parts[0],
        "com" | "org" | "net" | "io" | "dev" | "app" | "co" | "me" | "ai"
    ) {
        return None;
    }
    if parts[1] == "apple" || parts[1] == "dustbunny" {
        return None;
    }

    if installed_tokens.contains(normalized)
        || installed_tokens.contains(&lower)
        || parts.iter().skip(1).any(|part| {
            let p = *part;
            p.len() >= 4 && installed_tokens.contains(p)
        })
    {
        return None;
    }

    let group_id = format!("{}.{}.{}", parts[0], parts[1], parts[2]);
    let display = title_case_token(parts[2]);
    Some((group_id, display))
}

fn strip_team_or_group_prefix(lower: &str) -> &str {
    let rest = lower.strip_prefix("group.").unwrap_or(lower);
    if let Some((first, tail)) = rest.split_once('.')
        && first.len() == 10
        && first.bytes().all(|b| b.is_ascii_alphanumeric())
        && tail.contains('.')
    {
        return tail;
    }
    rest
}

fn title_case_token(token: &str) -> String {
    let mut chars = token.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::new();
    out.extend(first.to_uppercase());
    out.push_str(chars.as_str());
    out
}

pub fn clean_orphaned_leftovers(
    environment: &AppEnvironment,
    paths: &[String],
    mode: DeleteMode,
    confirmed: bool,
    data_dir: &Path,
    user_protected: &[PathBuf],
) -> Result<CleanupResult> {
    if mode == DeleteMode::Permanent && !confirmed {
        return Err(Error::safety("permanent deletion was not confirmed"));
    }
    let Some(library) = environment.user_library() else {
        return Err(Error::safety("user Library root is unavailable"));
    };
    let roots: Vec<PathBuf> = ORPHAN_USER_SUBDIRS
        .iter()
        .map(|(sub, _)| library.join(sub))
        .collect();
    let mut items = Vec::with_capacity(paths.len());
    for raw in paths {
        let path = PathBuf::from(raw);
        validate_app_uninstall_path_with_protected(&path, &roots, data_dir, user_protected)?;
        if !path.exists() {
            continue;
        }
        let meta = std::fs::symlink_metadata(&path).ok();
        items.push(CleanupPlanItem {
            node_id: 0,
            path: raw.clone(),
            path_b64: encode_path(&path),
            resolved_b64: String::new(),
            category: CleanupCategory::AppLeftovers,
            safety: SafetyLevel::Review,
            allocated: allocated_size(&path),
            is_dir: meta.is_none_or(|m| m.is_dir()),
        });
    }
    let plan = CleanupPlan {
        token: uuid::Uuid::now_v7().to_string(),
        scan_id: String::new(),
        total_allocated: items
            .iter()
            .fold(0u64, |sum, item| sum.saturating_add(item.allocated)),
        items,
        warnings: Vec::new(),
        blocked: Vec::new(),
    };
    Ok(match mode {
        DeleteMode::Trash => trash_paths(&plan),
        DeleteMode::Permanent => delete_paths_permanently(&plan),
    })
}

/// Discover third-party macOS LaunchAgents, LaunchDaemons, PlugInKit
/// extensions (Safari, QuickLook, Finder, Spotlight), and Library plugins
/// (Audio, QuickLook, PreferencePanes). Login items are
/// [`list_login_items`], which can wait for the user.
pub fn list_system_extensions() -> Vec<SystemExtensionItem> {
    #[cfg(target_os = "macos")]
    {
        let mut items = Vec::new();
        let known = KnownDirs::discover();
        let disabled_gui = read_disabled_launchd_labels("gui");
        let disabled_sys = read_disabled_launchd_labels("system");

        if let Some(home) = known.home.as_deref() {
            let user_lib = home.join("Library");
            collect_launchd_dir(
                &user_lib.join("LaunchAgents"),
                SystemExtensionKind::LaunchAgent,
                "user",
                &disabled_gui,
                &mut items,
            );
            collect_library_plugins(&user_lib, "user", &mut items);
        }
        let sys_lib = Path::new("/Library");
        collect_launchd_dir(
            &sys_lib.join("LaunchAgents"),
            SystemExtensionKind::LaunchAgent,
            "system",
            &disabled_gui,
            &mut items,
        );
        collect_launchd_dir(
            &sys_lib.join("LaunchDaemons"),
            SystemExtensionKind::LaunchDaemon,
            "system",
            &disabled_sys,
            &mut items,
        );
        collect_library_plugins(sys_lib, "system", &mut items);

        if let Ok(out) = crate::process::command("/usr/bin/pluginkit")
            .args(["-m", "-v", "-D"])
            .output()
            && out.status.success()
        {
            items.extend(parse_pluginkit_output(&String::from_utf8_lossy(
                &out.stdout,
            )));
        }
        items.sort_by(|a, b| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        });
        items
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = KnownDirs::discover();
        Vec::new()
    }
}

/// Third-party macOS Login Items (`SMAppService` / BTM). macOS asks for an
/// administrator password before `sfltool` answers, so this blocks until the
/// user responds; call it only when the user asks for login items.
pub fn list_login_items() -> Result<Vec<SystemExtensionItem>> {
    #[cfg(target_os = "macos")]
    {
        let out = crate::process::command("/usr/bin/sfltool")
            .arg("dumpbtm")
            .output()?;
        if !out.status.success() {
            return Err(Error::Permission(
                "macOS did not allow reading login items".to_owned(),
            ));
        }
        Ok(parse_btm_dump(&String::from_utf8_lossy(&out.stdout)))
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(Vec::new())
    }
}

#[cfg(target_os = "macos")]
fn read_disabled_launchd_labels(domain: &str) -> HashMap<String, bool> {
    let target = if domain == "gui" {
        format!("gui/{}", unsafe { libc::geteuid() })
    } else {
        "system".to_owned()
    };
    let Ok(out) = crate::process::command("/bin/launchctl")
        .args(["print-disabled", &target])
        .output()
    else {
        return HashMap::new();
    };
    if !out.status.success() {
        return HashMap::new();
    }
    parse_launchctl_disabled(&String::from_utf8_lossy(&out.stdout))
}

pub fn parse_launchctl_disabled(output: &str) -> HashMap<String, bool> {
    let mut map = HashMap::new();
    for line in output.lines() {
        let trimmed = line.trim();
        let Some((lhs, rhs)) = trimmed.split_once("=>") else {
            continue;
        };
        let label = lhs.trim().trim_matches('"');
        if label.is_empty() {
            continue;
        }
        let val = rhs.trim().trim_end_matches(';');
        let disabled = val == "disabled" || val == "true";
        map.insert(label.to_owned(), disabled);
    }
    map
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn collect_launchd_dir(
    dir: &Path,
    kind: SystemExtensionKind,
    scope: &str,
    disabled_map: &HashMap<String, bool>,
    out: &mut Vec<SystemExtensionItem>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(OsStr::to_str) != Some("plist") {
            continue;
        }
        let Some(parsed) = parse_launchd_plist(&path) else {
            continue;
        };
        if parsed.label.to_ascii_lowercase().starts_with("com.apple.") {
            continue;
        }
        let disabled = disabled_map
            .get(&parsed.label)
            .copied()
            .unwrap_or(parsed.disabled_in_plist);
        out.push(SystemExtensionItem {
            id: format!("launchd:{scope}:{}", parsed.label),
            name: parsed.label.clone(),
            kind,
            scope: scope.to_owned(),
            enabled: !disabled,
            toggleable: scope == "user",
            removable: scope == "user",
            path: Some(path.display().to_string()),
            detail: parsed.program,
            bundle_id: Some(parsed.label),
        });
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedLaunchdPlist {
    pub label: String,
    pub program: Option<String>,
    pub disabled_in_plist: bool,
}

pub fn parse_launchd_plist(path: &Path) -> Option<ParsedLaunchdPlist> {
    let value = plist::Value::from_file(path).ok()?;
    let dict = value.as_dictionary()?;
    let label = dict
        .get("Label")
        .and_then(plist::Value::as_string)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| path.file_stem().and_then(OsStr::to_str).map(str::to_owned))?;
    let program = dict
        .get("Program")
        .and_then(plist::Value::as_string)
        .map(str::to_owned)
        .or_else(|| {
            dict.get("ProgramArguments")
                .and_then(plist::Value::as_array)
                .and_then(|arr| arr.first())
                .and_then(plist::Value::as_string)
                .map(str::to_owned)
        });
    let disabled_in_plist = dict
        .get("Disabled")
        .and_then(plist::Value::as_boolean)
        .unwrap_or(false);
    Some(ParsedLaunchdPlist {
        label,
        program,
        disabled_in_plist,
    })
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn collect_library_plugins(library: &Path, scope: &str, out: &mut Vec<SystemExtensionItem>) {
    let dirs: &[(&[&str], SystemExtensionKind)] = &[
        (
            &["Audio", "Plug-Ins", "Components"],
            SystemExtensionKind::AudioPlugin,
        ),
        (
            &["Audio", "Plug-Ins", "VST"],
            SystemExtensionKind::AudioPlugin,
        ),
        (
            &["Audio", "Plug-Ins", "VST3"],
            SystemExtensionKind::AudioPlugin,
        ),
        (
            &["Audio", "Plug-Ins", "HAL"],
            SystemExtensionKind::AudioPlugin,
        ),
        (&["QuickLook"], SystemExtensionKind::QuickLookExtension),
        (&["PreferencePanes"], SystemExtensionKind::PreferencePane),
        (&["Spotlight"], SystemExtensionKind::SpotlightExtension),
    ];
    for (parts, kind) in dirs {
        let mut dir = library.to_path_buf();
        for part in *parts {
            dir.push(part);
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(OsStr::to_str) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            let identity = read_bundle_identity(&path);
            let bundle_id = identity.as_ref().map(|(id, _)| id.clone());
            if bundle_id
                .as_deref()
                .is_some_and(|id| id.to_ascii_lowercase().starts_with("com.apple."))
            {
                continue;
            }
            let display_name = identity
                .as_ref()
                .map(|(_, n)| n.clone())
                .unwrap_or_else(|| name.to_owned());
            out.push(SystemExtensionItem {
                id: format!("plugin:{scope}:{}", path.display()),
                name: display_name,
                kind: *kind,
                scope: scope.to_owned(),
                enabled: true,
                toggleable: false,
                removable: scope == "user",
                path: Some(path.display().to_string()),
                detail: Some(dir.display().to_string()),
                bundle_id,
            });
        }
    }
}

/// Parse `pluginkit -m -v -D` output into third-party macOS App Extensions.
pub fn parse_pluginkit_output(output: &str) -> Vec<SystemExtensionItem> {
    let mut items = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.len() < 5 {
            continue;
        }
        let (enabled, rest) = match trimmed.as_bytes()[0] {
            b'+' => (true, trimmed[1..].trim_start()),
            b'-' => (false, trimmed[1..].trim_start()),
            b'!' => (true, trimmed[1..].trim_start()),
            _ => (true, trimmed),
        };
        let mut fields = rest.split('\t').map(str::trim).filter(|s| !s.is_empty());
        let Some(head) = fields.next() else {
            continue;
        };
        let id = head.split('(').next().unwrap_or(head).trim();
        if id.is_empty() || !id.contains('.') || id.to_ascii_lowercase().starts_with("com.apple.") {
            continue;
        }
        let path = fields
            .find(|field| field.starts_with('/'))
            .map(str::to_owned);
        let lower = id.to_ascii_lowercase();
        let kind = if lower.contains("safari") {
            SystemExtensionKind::SafariExtension
        } else if lower.contains("quicklook") || lower.contains("ql") {
            SystemExtensionKind::QuickLookExtension
        } else if lower.contains("finder") {
            SystemExtensionKind::FinderExtension
        } else if lower.contains("spotlight") {
            SystemExtensionKind::SpotlightExtension
        } else {
            SystemExtensionKind::AppExtension
        };
        let short_name = id.rsplit('.').next().unwrap_or(id).to_owned();
        items.push(SystemExtensionItem {
            id: format!("pluginkit:{id}"),
            name: short_name,
            kind,
            scope: "user".to_owned(),
            enabled,
            toggleable: true,
            removable: false,
            path,
            detail: Some(id.to_owned()),
            bundle_id: Some(id.to_owned()),
        });
    }
    items
}

/// Parse `sfltool dumpbtm` output for macOS 13+ `SMAppService` Login Items.
pub fn parse_btm_dump(output: &str) -> Vec<SystemExtensionItem> {
    let mut items = Vec::new();
    let mut current_name: Option<String> = None;
    let mut current_id: Option<String> = None;
    let mut current_url: Option<String> = None;
    let mut current_type: Option<String> = None;
    let mut current_enabled = true;

    let flush = |items: &mut Vec<SystemExtensionItem>,
                 name: &mut Option<String>,
                 id: &mut Option<String>,
                 url: &mut Option<String>,
                 kind: &mut Option<String>,
                 enabled: &mut bool| {
        let Some(item_name) = name.take() else {
            *id = None;
            *url = None;
            *kind = None;
            *enabled = true;
            return;
        };
        let is_login = kind.as_deref().is_some_and(|k| {
            k.to_ascii_lowercase().contains("login item") || k.to_ascii_lowercase().contains("app")
        });
        let identifier = id.take().unwrap_or_else(|| item_name.clone());
        let path = url.take();
        *kind = None;
        let is_enabled = *enabled;
        *enabled = true;
        if !is_login || identifier.to_ascii_lowercase().starts_with("com.apple.") {
            return;
        }
        items.push(SystemExtensionItem {
            id: format!("btm:{identifier}"),
            name: item_name,
            kind: SystemExtensionKind::LoginItem,
            scope: "user".to_owned(),
            enabled: is_enabled,
            toggleable: false,
            removable: false,
            path,
            detail: Some(identifier.clone()),
            bundle_id: Some(identifier),
        });
    };

    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') && trimmed.contains(':') {
            flush(
                &mut items,
                &mut current_name,
                &mut current_id,
                &mut current_url,
                &mut current_type,
                &mut current_enabled,
            );
            continue;
        }
        if let Some((key, val)) = trimmed.split_once(':') {
            let k = key.trim();
            let v = val.trim().trim_matches('"');
            match k {
                "Name" if !v.is_empty() && v != "(null)" => current_name = Some(v.to_owned()),
                "Identifier" | "Developer Name" if !v.is_empty() && v != "(null)" => {
                    if current_id.is_none() || k == "Identifier" {
                        current_id = Some(v.to_owned());
                    }
                }
                "URL" if !v.is_empty() && v != "(null)" => {
                    current_url = Some(v.strip_prefix("file://").unwrap_or(v).to_owned());
                }
                "Type" => current_type = Some(v.to_owned()),
                "Disposition" => {
                    let lower = v.to_ascii_lowercase();
                    current_enabled = lower.contains("enabled") && !lower.contains("disabled");
                }
                _ => {}
            }
        }
    }
    flush(
        &mut items,
        &mut current_name,
        &mut current_id,
        &mut current_url,
        &mut current_type,
        &mut current_enabled,
    );
    items
}

pub fn toggle_system_extension(id: &str, enabled: bool) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        if let Some(plugin_id) = id.strip_prefix("pluginkit:") {
            if plugin_id.is_empty()
                || !plugin_id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
            {
                return Err(Error::safety("invalid extension identifier"));
            }
            let action = if enabled { "use" } else { "ignore" };
            let out = crate::process::command("/usr/bin/pluginkit")
                .args(["-e", action, "-i", plugin_id])
                .output()?;
            if !out.status.success() {
                return Err(Error::internal(
                    String::from_utf8_lossy(&out.stderr).trim().to_owned(),
                ));
            }
            return Ok(());
        }
        if let Some(label) = id.strip_prefix("launchd:user:") {
            if label.is_empty()
                || label.to_ascii_lowercase().starts_with("com.apple.")
                || !label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
            {
                return Err(Error::safety("invalid or protected LaunchAgent label"));
            }
            let uid = unsafe { libc::geteuid() };
            let target = format!("gui/{uid}/{label}");
            let verb = if enabled { "enable" } else { "disable" };
            let out = crate::process::command("/bin/launchctl")
                .args([verb, &target])
                .output()?;
            if !out.status.success() {
                return Err(Error::internal(
                    String::from_utf8_lossy(&out.stderr).trim().to_owned(),
                ));
            }
            return Ok(());
        }
        Err(Error::safety(
            "this extension cannot be toggled directly by DustBunny",
        ))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (id, enabled);
        Err(Error::UnsupportedFormat(
            "system extensions manager is only available on macOS".to_owned(),
        ))
    }
}

pub fn remove_system_extension(
    path: &str,
    mode: DeleteMode,
    confirmed: bool,
    data_dir: &Path,
    user_protected: &[PathBuf],
) -> Result<CleanupResult> {
    if mode == DeleteMode::Permanent && !confirmed {
        return Err(Error::safety("permanent deletion was not confirmed"));
    }
    let known = KnownDirs::discover();
    let Some(home) = known.home else {
        return Err(Error::safety("home directory unavailable"));
    };
    let user_lib = home.join("Library");
    let roots = vec![
        user_lib.join("LaunchAgents"),
        user_lib.join("Audio").join("Plug-Ins"),
        user_lib.join("QuickLook"),
        user_lib.join("PreferencePanes"),
        user_lib.join("Spotlight"),
    ];
    let target = PathBuf::from(path);
    validate_app_uninstall_path_with_protected(&target, &roots, data_dir, user_protected)?;
    #[cfg(target_os = "macos")]
    if target.starts_with(user_lib.join("LaunchAgents"))
        && target.extension().and_then(OsStr::to_str) == Some("plist")
    {
        let uid = unsafe { libc::geteuid() };
        let _ = crate::process::command("/bin/launchctl")
            .args(["bootout", &format!("gui/{uid}")])
            .arg(&target)
            .status();
    }
    let bytes = allocated_size(&target);
    let is_dir = std::fs::symlink_metadata(&target)
        .map(|m| m.is_dir())
        .unwrap_or(false);
    let plan = CleanupPlan {
        token: uuid::Uuid::now_v7().to_string(),
        scan_id: String::new(),
        total_allocated: bytes,
        items: vec![CleanupPlanItem {
            node_id: 0,
            path: path.to_owned(),
            path_b64: encode_path(&target),
            resolved_b64: String::new(),
            category: CleanupCategory::AppLeftovers,
            safety: SafetyLevel::Review,
            allocated: bytes,
            is_dir,
        }],
        warnings: Vec::new(),
        blocked: Vec::new(),
    };
    Ok(match mode {
        DeleteMode::Trash => trash_paths(&plan),
        DeleteMode::Permanent => delete_paths_permanently(&plan),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pluginkit_and_btm_and_launchctl_outputs() {
        let pk = "\
+    com.apple.Safari.Core (1.0)\t1111\t2026-01-01\t/System/Library/Core.appex\n\
+    com.acme.Browser.SafariExt (2.1)\t2222\t2026-01-01\t/Applications/Acme.app/Contents/PlugIns/SafariExt.appex\n\
-    org.acme.QuickLookPreview (1.0)\t3333\t2026-01-01\t/Applications/Acme.app/Contents/PlugIns/QL.appex\n";
        let plugins = parse_pluginkit_output(pk);
        assert_eq!(plugins.len(), 2);
        assert_eq!(plugins[0].kind, SystemExtensionKind::SafariExtension);
        assert!(plugins[0].enabled);
        assert_eq!(plugins[1].kind, SystemExtensionKind::QuickLookExtension);
        assert!(!plugins[1].enabled);

        let btm = "\
#1:\n\
    Name: Acme Helper\n\
    Identifier: com.acme.helper\n\
    Type: login item (0x4)\n\
    Disposition: [enabled, allowed, visible, notified]\n\
    URL: file:///Applications/Acme.app\n\
#2:\n\
    Name: Apple Agent\n\
    Identifier: com.apple.something\n\
    Type: login item (0x4)\n\
    Disposition: [enabled]\n";
        let logins = parse_btm_dump(btm);
        assert_eq!(logins.len(), 1);
        assert_eq!(logins[0].name, "Acme Helper");
        assert_eq!(logins[0].kind, SystemExtensionKind::LoginItem);
        assert!(logins[0].enabled);

        let disabled = parse_launchctl_disabled(
            "disabled services = {\n\t\"com.acme.agent\" => disabled\n\t\"com.acme.live\" => enabled\n}",
        );
        assert_eq!(disabled.get("com.acme.agent"), Some(&true));
        assert_eq!(disabled.get("com.acme.live"), Some(&false));
    }

    #[test]
    fn orphaned_leftover_removal_respects_the_user_protect_list() {
        let home =
            std::env::temp_dir().join(format!("dustbunny-ext-protected-{}", uuid::Uuid::now_v7()));
        let library = home.join("Library");
        let launch_agents = library.join("LaunchAgents");
        std::fs::create_dir_all(&launch_agents).unwrap();
        let target = launch_agents.join("com.acme.agent.plist");
        std::fs::write(&target, b"plist").unwrap();
        let data_dir = home.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let env = crate::apps::test_environment(&home, &library);

        let refused = clean_orphaned_leftovers(
            &env,
            &[target.display().to_string()],
            DeleteMode::Trash,
            false,
            &data_dir,
            std::slice::from_ref(&target),
        );
        assert!(matches!(refused, Err(Error::Safety(_))), "{refused:?}");
        assert!(target.exists());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn classifies_only_unowned_third_party_orphans() {
        let mut installed = HashSet::new();
        installed.insert("com.installed.editor".to_owned());
        installed.insert("installed".to_owned());
        installed.insert("editor".to_owned());

        assert!(classify_orphan_candidate("com.apple.Safari.plist", &installed).is_none());
        assert!(classify_orphan_candidate("com.installed.editor.plist", &installed).is_none());
        assert!(classify_orphan_candidate("GenericFolder", &installed).is_none());

        let found = classify_orphan_candidate("com.removed.widget.plist", &installed)
            .expect("orphan group");
        assert_eq!(found.0, "com.removed.widget");
        assert_eq!(found.1, "Widget");
    }
}
