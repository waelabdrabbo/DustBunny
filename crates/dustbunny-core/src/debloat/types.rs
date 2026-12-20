//! Serializable model shared by the debloat catalogs, executors, and UI.
//!
//! Every operation is described by a closed enum with validated constants
//! instead of a command string. Platform modules translate those operations
//! into launchctl, defaults, registry, Appx, service, and scheduled-task calls.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetPlatform {
    MacOs,
    Windows,
    Linux,
    #[default]
    Unsupported,
}

impl TargetPlatform {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MacOs => "macos",
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::Unsupported => "unsupported",
        }
    }

    pub fn from_id(value: &str) -> Self {
        match value {
            "macos" => Self::MacOs,
            "windows" => Self::Windows,
            "linux" => Self::Linux,
            _ => Self::Unsupported,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::MacOs => "macOS",
            Self::Windows => "Windows 11",
            Self::Linux => "Linux",
            Self::Unsupported => "Unsupported system",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    Low,
    Medium,
    High,
}

impl Risk {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Restart {
    None,
    Explorer,
    LogOut,
    Restart,
}

impl Restart {
    pub fn rank(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Explorer => 1,
            Self::LogOut => 2,
            Self::Restart => 3,
        }
    }

    pub fn max(self, other: Self) -> Self {
        if other.rank() > self.rank() {
            other
        } else {
            self
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Explorer => "explorer",
            Self::LogOut => "log_out",
            Self::Restart => "restart",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresetTier {
    Essential,
    Balanced,
    Aggressive,
}

impl PresetTier {
    pub fn id(self) -> &'static str {
        match self {
            Self::Essential => "essential",
            Self::Balanced => "balanced",
            Self::Aggressive => "aggressive",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Essential => "Essential",
            Self::Balanced => "Balanced",
            Self::Aggressive => "Aggressive",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Essential => {
                "Telemetry, diagnostics, and advertising only. Every change is low risk and reversible."
            }
            Self::Balanced => {
                "Adds assistant and AI services, suggestions, and background helpers for a quieter system."
            }
            Self::Aggressive => {
                "Adds optional integrations and startup agents. Review the list before applying."
            }
        }
    }

    pub fn rank(self) -> u8 {
        match self {
            Self::Essential => 1,
            Self::Balanced => 2,
            Self::Aggressive => 3,
        }
    }

    pub const ALL: [Self; 3] = [Self::Essential, Self::Balanced, Self::Aggressive];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegistryHive {
    CurrentUser,
    LocalMachine,
}

impl RegistryHive {
    pub fn short(self) -> &'static str {
        match self {
            Self::CurrentUser => "HKCU",
            Self::LocalMachine => "HKLM",
        }
    }

    pub fn powershell(self) -> &'static str {
        match self {
            Self::CurrentUser => "HKCU:",
            Self::LocalMachine => "HKLM:",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegistryKind {
    Dword,
    String,
    ExpandString,
    Binary,
    MultiString,
}

impl RegistryKind {
    pub fn powershell(self) -> &'static str {
        match self {
            Self::Dword => "DWord",
            Self::String => "String",
            Self::ExpandString => "ExpandString",
            Self::Binary => "Binary",
            Self::MultiString => "MultiString",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dword => "dword",
            Self::String => "string",
            Self::ExpandString => "expand_string",
            Self::Binary => "binary",
            Self::MultiString => "multi_string",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RegistryData {
    Dword { value: u32 },
    String { value: String },
    ExpandString { value: String },
    Binary { value: Vec<u8> },
    MultiString { value: Vec<String> },
}

impl RegistryData {
    pub fn kind(&self) -> RegistryKind {
        match self {
            Self::Dword { .. } => RegistryKind::Dword,
            Self::String { .. } => RegistryKind::String,
            Self::ExpandString { .. } => RegistryKind::ExpandString,
            Self::Binary { .. } => RegistryKind::Binary,
            Self::MultiString { .. } => RegistryKind::MultiString,
        }
    }

    pub fn matches(&self, other: &Self) -> bool {
        self == other
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum RegistryWrite {
    Set { data: RegistryData },
    Delete,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RegistryValueSpec {
    pub hive: RegistryHive,
    pub key: String,
    pub name: String,
    pub write: RegistryWrite,
}

impl RegistryValueSpec {
    pub fn path(&self) -> String {
        format!("{}\\{}", self.hive.short(), self.key)
    }

    /// Windows lets a standard token read the current user's policy keys but
    /// not write them, so those values need the same approval as `HKLM`.
    pub fn requires_admin(&self) -> bool {
        let key = self.key.to_ascii_lowercase();
        self.hive == RegistryHive::LocalMachine
            || key.starts_with("software\\policies\\")
            || key.starts_with("software\\microsoft\\windows\\currentversion\\policies\\")
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RegistryValueState {
    pub hive: RegistryHive,
    pub key: String,
    pub name: String,
    pub exists: bool,
    pub data: Option<RegistryData>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LaunchdDomain {
    System,
    Gui,
    Auto,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LaunchdOp {
    pub label: String,
    pub domain: LaunchdDomain,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum DefaultsValue {
    Bool(bool),
    Int(i64),
    Float(f64),
    String(String),
    Array(Vec<String>),
}

impl DefaultsValue {
    pub fn matches(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Bool(a), Self::Bool(b)) => a == b,
            (Self::Int(a), Self::Int(b)) => a == b,
            (Self::Float(a), Self::Float(b)) => (a - b).abs() < 1e-4,
            (Self::String(a), Self::String(b)) => a == b,
            (Self::Array(a), Self::Array(b)) => a == b,
            (Self::Int(a), Self::Float(b)) | (Self::Float(b), Self::Int(a)) => {
                (*a as f64 - b).abs() < 1e-4
            }
            _ => false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DefaultsOp {
    pub domain: String,
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied_value: Option<DefaultsValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart_process: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MacOperation {
    Launchd(LaunchdOp),
    Defaults(DefaultsOp),
    SpotlightIndex,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppxOp {
    pub package: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub winget_id: Option<String>,
    #[serde(default)]
    pub remove_provisioned: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ServiceOp {
    pub service: String,
    /// Start value written when the tweak is off: 2 automatic, 3 manual, 4 disabled.
    pub applied_start: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScheduledTaskOp {
    pub path: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupKind {
    #[default]
    Registry,
    Folder,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StartupOp {
    pub hive: RegistryHive,
    pub key: String,
    pub value_name: String,
    #[serde(default)]
    pub kind: StartupKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_path: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PowerPlanOp {
    pub scheme_guid: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WindowsOperation {
    Registry { values: Vec<RegistryValueSpec> },
    Appx(AppxOp),
    Service(ServiceOp),
    ScheduledTask(ScheduledTaskOp),
    Startup(StartupOp),
    PowerPlan(PowerPlanOp),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemdScope {
    System,
    User,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SystemdUnitOp {
    pub unit: String,
    pub scope: SystemdScope,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinuxPkgManager {
    Apt,
    Dnf,
    Pacman,
}

impl LinuxPkgManager {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Apt => "apt",
            Self::Dnf => "dnf",
            Self::Pacman => "pacman",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GSettingsOp {
    pub schema: String,
    pub key: String,
    pub applied_value: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KWriteConfigOp {
    pub file: String,
    pub group: String,
    pub key: String,
    pub applied_value: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JournaldDropInOp {
    pub name: String,
    pub max_use: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PackageCacheCleanOp {
    pub manager: LinuxPkgManager,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JournalVacuumOp {
    pub max_size: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LinuxOperation {
    SystemdUnit(SystemdUnitOp),
    GSettings(GSettingsOp),
    KWriteConfig(KWriteConfigOp),
    JournaldDropIn(JournaldDropInOp),
    FlatpakRemoveUnused,
    PackageCacheClean(PackageCacheCleanOp),
    JournalVacuum(JournalVacuumOp),
    ThumbnailCacheClean,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "platform", rename_all = "snake_case")]
pub enum Operation {
    MacOs(MacOperation),
    Windows(WindowsOperation),
    Linux(LinuxOperation),
}

impl Operation {
    pub fn technical_targets(&self) -> Vec<String> {
        match self {
            Self::MacOs(mac) => match mac {
                MacOperation::Launchd(op) => {
                    let domain = match op.domain {
                        LaunchdDomain::Gui => "gui",
                        LaunchdDomain::System => "system",
                        LaunchdDomain::Auto => "auto",
                    };
                    vec![format!("launchd ({domain}): {}", op.label)]
                }
                MacOperation::Defaults(op) => {
                    vec![format!("defaults: {} {}", op.domain, op.key)]
                }
                MacOperation::SpotlightIndex => {
                    vec!["mdutil: Spotlight indexing (/)".to_owned()]
                }
            },
            Self::Windows(win) => match win {
                WindowsOperation::Registry { values } => values
                    .iter()
                    .map(|value| format!("{}\\{} [{}]", value.hive.short(), value.key, value.name))
                    .collect(),
                WindowsOperation::Appx(op) => vec![format!("Appx: {}", op.package)],
                WindowsOperation::Service(op) => vec![format!("Service: {}", op.service)],
                WindowsOperation::ScheduledTask(op) => {
                    vec![format!("Task: {}{}", op.path, op.name)]
                }
                WindowsOperation::Startup(op) => match op.kind {
                    StartupKind::Registry => vec![format!(
                        "Startup: {}\\{} [{}]",
                        op.hive.short(),
                        op.key,
                        op.value_name
                    )],
                    StartupKind::Folder => vec![format!(
                        "Startup folder: {}",
                        op.folder_path.as_deref().unwrap_or(&op.value_name)
                    )],
                },
                WindowsOperation::PowerPlan(op) => {
                    vec![format!("powercfg /setactive {}", op.scheme_guid)]
                }
            },
            Self::Linux(linux) => match linux {
                LinuxOperation::SystemdUnit(op) => {
                    let scope = match op.scope {
                        SystemdScope::System => "system",
                        SystemdScope::User => "user",
                    };
                    vec![format!("systemd ({scope}): {}", op.unit)]
                }
                LinuxOperation::GSettings(op) => {
                    vec![format!(
                        "gsettings: {} {} = {}",
                        op.schema, op.key, op.applied_value
                    )]
                }
                LinuxOperation::KWriteConfig(op) => {
                    vec![format!(
                        "kwriteconfig: {} [{}] {} = {}",
                        op.file, op.group, op.key, op.applied_value
                    )]
                }
                LinuxOperation::JournaldDropIn(op) => {
                    vec![format!(
                        "/etc/systemd/journald.conf.d/{} (SystemMaxUse={})",
                        op.name, op.max_use
                    )]
                }
                LinuxOperation::FlatpakRemoveUnused => {
                    vec!["flatpak uninstall --unused -y".to_owned()]
                }
                LinuxOperation::PackageCacheClean(op) => match op.manager {
                    LinuxPkgManager::Apt => vec!["apt-get clean".to_owned()],
                    LinuxPkgManager::Dnf => vec!["dnf clean all".to_owned()],
                    LinuxPkgManager::Pacman => vec!["paccache -r".to_owned()],
                },
                LinuxOperation::JournalVacuum(op) => {
                    vec![format!("journalctl --vacuum-size={}", op.max_size)]
                }
                LinuxOperation::ThumbnailCacheClean => {
                    vec!["~/.cache/thumbnails".to_owned()]
                }
            },
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tweak {
    pub id: String,
    pub platform: TargetPlatform,
    pub category: String,
    pub name: String,
    pub summary: String,
    pub description: String,
    pub benefit: String,
    pub side_effect: String,
    pub risk: Risk,
    pub preset: Option<PresetTier>,
    pub consent_required: bool,
    pub requires_admin: bool,
    pub restart: Restart,
    pub min_version: Option<u32>,
    pub max_version: Option<u32>,
    #[serde(default)]
    pub apply_enables: bool,
    pub operation: Operation,
}

impl Tweak {
    pub fn is_platform(&self, platform: TargetPlatform) -> bool {
        self.platform == platform
    }

    pub fn applied_enabled(&self) -> bool {
        self.apply_enables
    }

    pub fn technical_targets(&self) -> Vec<String> {
        self.operation.technical_targets()
    }

    pub fn default_enabled(&self) -> bool {
        !self.apply_enables
    }

    pub fn launchd_label(&self) -> Option<&str> {
        match &self.operation {
            Operation::MacOs(MacOperation::Launchd(op)) => Some(&op.label),
            _ => None,
        }
    }

    pub fn registry_values(&self) -> Option<&[RegistryValueSpec]> {
        match &self.operation {
            Operation::Windows(WindowsOperation::Registry { values }) => Some(values),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CategoryDef {
    pub id: String,
    pub label: String,
    pub description: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Catalog {
    pub platform: TargetPlatform,
    pub categories: Vec<CategoryDef>,
    pub tweaks: Vec<Tweak>,
}

impl Catalog {
    pub fn category(&self, id: &str) -> Option<&CategoryDef> {
        self.categories.iter().find(|category| category.id == id)
    }

    pub fn tweak(&self, id: &str) -> Option<&Tweak> {
        self.tweaks.iter().find(|tweak| tweak.id == id)
    }

    pub fn tweak_mut(&mut self, id: &str) -> Option<&mut Tweak> {
        self.tweaks.iter_mut().find(|tweak| tweak.id == id)
    }

    /// Keeps only the requested tweaks so a probe reads just what a plan
    /// needs. Probes still add discovered entries (startup items) afterwards.
    pub fn retain_requested(&mut self, selection: &[ChangeRequest]) {
        self.retain_ids(selection.iter().map(|request| request.id.as_str()));
    }

    pub fn retain_ids<'a>(&mut self, ids: impl IntoIterator<Item = &'a str>) {
        let ids: std::collections::HashSet<&str> = ids.into_iter().collect();
        self.tweaks.retain(|tweak| ids.contains(tweak.id.as_str()));
    }

    pub fn upsert(&mut self, tweak: Tweak) {
        if let Some(existing) = self.tweak_mut(&tweak.id) {
            *existing = tweak;
        } else {
            self.tweaks.push(tweak);
        }
    }

    /// Presets are cumulative: Balanced includes Essential, and Aggressive
    /// includes both. A tweak's own tier is the first preset that contains it.
    pub fn preset(&self, tier: PresetTier) -> Vec<&Tweak> {
        self.tweaks
            .iter()
            .filter(|tweak| {
                tweak
                    .preset
                    .is_some_and(|membership| membership.rank() <= tier.rank())
            })
            .collect()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Capability {
    pub id: String,
    pub label: String,
    pub available: bool,
    pub detail: String,
    /// A protection state shown for context. DustBunny never changes these.
    pub protected: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct OsInfo {
    pub platform: String,
    pub supported: bool,
    pub name: String,
    pub version: String,
    pub build: String,
    pub arch: String,
    pub note: Option<String>,
    pub capabilities: Vec<Capability>,
}

impl OsInfo {
    pub fn unsupported(name: &str, version: &str, arch: &str, note: &str) -> Self {
        Self {
            platform: TargetPlatform::Unsupported.as_str().to_owned(),
            supported: false,
            name: name.to_owned(),
            version: version.to_owned(),
            build: String::new(),
            arch: arch.to_owned(),
            note: Some(note.to_owned()),
            capabilities: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Availability {
    pub available: bool,
    pub reason: Option<String>,
}

impl Availability {
    pub fn yes() -> Self {
        Self {
            available: true,
            reason: None,
        }
    }

    pub fn no(reason: impl Into<String>) -> Self {
        Self {
            available: false,
            reason: Some(reason.into()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LaunchdDomainState {
    pub domain: String,
    pub present: bool,
    pub disabled: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WinAppxState {
    pub installed: bool,
    pub install_location: Option<String>,
    pub package_full_name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum CapturedState {
    MacLaunchd {
        domains: Vec<LaunchdDomainState>,
    },
    MacDefaults {
        exists: bool,
        enabled: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<DefaultsValue>,
    },
    MacSpotlight {
        index_enabled: bool,
    },
    WinRegistry {
        values: Vec<RegistryValueState>,
    },
    WinAppx(WinAppxState),
    WinService {
        start: Option<u32>,
    },
    WinScheduledTask {
        present: bool,
        enabled: bool,
    },
    WinStartup {
        exists: bool,
        value: Option<String>,
        kind: Option<String>,
    },
    WinPowerPlan {
        active_guid: Option<String>,
    },
    LinuxSystemd {
        exists: bool,
        enabled: bool,
        active: bool,
        /// The unit has no install section: `disable` cannot turn it off.
        #[serde(default)]
        static_unit: bool,
        #[serde(default)]
        masked: bool,
    },
    LinuxGSettings {
        value: Option<String>,
    },
    LinuxKWriteConfig {
        exists: bool,
        value: Option<String>,
    },
    LinuxJournaldDropIn {
        exists: bool,
        content: Option<String>,
    },
    LinuxMaintenance {
        available: bool,
        detail: Option<String>,
    },
}

fn registry_value_matches(spec: &RegistryValueSpec, state: &RegistryValueState) -> bool {
    match &spec.write {
        RegistryWrite::Set { data } => {
            state.exists
                && state
                    .data
                    .as_ref()
                    .is_some_and(|current| current.matches(data))
        }
        RegistryWrite::Delete => !state.exists,
    }
}

impl CapturedState {
    pub fn enabled(&self, tweak: &Tweak) -> Option<bool> {
        match self {
            Self::MacLaunchd { domains } => {
                if domains.is_empty() {
                    None
                } else {
                    Some(!domains.iter().all(|domain| domain.disabled))
                }
            }
            Self::MacDefaults {
                exists,
                enabled,
                value,
            } => {
                if let Operation::MacOs(MacOperation::Defaults(op)) = &tweak.operation
                    && let Some(target) = &op.applied_value
                {
                    let matches_applied = *exists
                        && value
                            .as_ref()
                            .is_some_and(|current| current.matches(target));
                    return Some(if tweak.apply_enables {
                        matches_applied
                    } else {
                        !matches_applied
                    });
                }
                Some(enabled.unwrap_or(true))
            }
            Self::MacSpotlight { index_enabled } => Some(*index_enabled),
            Self::WinRegistry { values } => {
                let specs = tweak.registry_values()?;
                if specs.is_empty() {
                    return None;
                }
                let mut matched = 0usize;
                for (spec, state) in specs.iter().zip(values.iter()) {
                    if registry_value_matches(spec, state) {
                        matched += 1;
                    }
                }
                let all_matched = matched == specs.len();
                Some(if tweak.apply_enables {
                    all_matched
                } else {
                    !all_matched
                })
            }
            Self::WinAppx(state) => Some(state.installed),
            Self::WinService { start } => {
                let Operation::Windows(WindowsOperation::Service(op)) = &tweak.operation else {
                    return None;
                };
                // These tweaks move a service from automatic to manual. A
                // service that is already manual or disabled is not "on" and
                // must not be re-enabled just to apply the same change again.
                start.map(|start| start != op.applied_start && start != 4)
            }
            Self::WinScheduledTask { present, enabled } => {
                if *present {
                    Some(*enabled)
                } else {
                    None
                }
            }
            Self::WinStartup { exists, .. } => Some(*exists),
            Self::WinPowerPlan { active_guid } => {
                let Operation::Windows(WindowsOperation::PowerPlan(op)) = &tweak.operation else {
                    return None;
                };
                active_guid
                    .as_deref()
                    .map(|current| current.eq_ignore_ascii_case(&op.scheme_guid))
            }
            Self::LinuxSystemd {
                exists,
                enabled,
                active,
                ..
            } => {
                if !*exists {
                    None
                } else {
                    Some(*enabled || *active)
                }
            }
            Self::LinuxGSettings { value } => {
                let Operation::Linux(LinuxOperation::GSettings(op)) = &tweak.operation else {
                    return None;
                };
                let matches_applied = value
                    .as_deref()
                    .is_some_and(|current| current.trim() == op.applied_value.trim());
                Some(if tweak.apply_enables {
                    matches_applied
                } else {
                    !matches_applied
                })
            }
            Self::LinuxKWriteConfig { exists, value } => {
                let Operation::Linux(LinuxOperation::KWriteConfig(op)) = &tweak.operation else {
                    return None;
                };
                let matches_applied = *exists
                    && value
                        .as_deref()
                        .is_some_and(|current| current.trim() == op.applied_value.trim());
                Some(if tweak.apply_enables {
                    matches_applied
                } else {
                    !matches_applied
                })
            }
            Self::LinuxJournaldDropIn { exists, content } => {
                let Operation::Linux(LinuxOperation::JournaldDropIn(op)) = &tweak.operation else {
                    return None;
                };
                let needle = format!("SystemMaxUse={}", op.max_use);
                let matches_applied = *exists
                    && content
                        .as_deref()
                        .is_some_and(|text| text.lines().any(|line| line.trim() == needle));
                Some(!matches_applied)
            }
            Self::LinuxMaintenance { available, .. } => {
                if *available {
                    Some(true)
                } else {
                    None
                }
            }
        }
    }

    /// A registry tweak with some of its values already set. The UI shows this
    /// as a partial state instead of pretending the tweak is fully enabled.
    pub fn partial(&self, tweak: &Tweak) -> bool {
        let Self::WinRegistry { values } = self else {
            return false;
        };
        let Some(specs) = tweak.registry_values() else {
            return false;
        };
        if specs.is_empty() {
            return false;
        }
        let matched = specs
            .iter()
            .zip(values.iter())
            .filter(|(spec, state)| registry_value_matches(spec, state))
            .count();
        matched > 0 && matched < specs.len()
    }

    pub fn state_label(&self, tweak: &Tweak) -> String {
        match self {
            Self::MacLaunchd { .. } => {
                if self.enabled(tweak) == Some(false) {
                    "Disabled".to_owned()
                } else {
                    "Enabled".to_owned()
                }
            }
            Self::MacDefaults {
                exists,
                enabled,
                value,
            } => {
                if let Operation::MacOs(MacOperation::Defaults(op)) = &tweak.operation
                    && let Some(target) = &op.applied_value
                {
                    if *exists
                        && value
                            .as_ref()
                            .is_some_and(|current| current.matches(target))
                    {
                        return "Applied".to_owned();
                    }
                    return "Default".to_owned();
                }
                if !exists {
                    "Default".to_owned()
                } else if *enabled == Some(false) {
                    "Off".to_owned()
                } else {
                    "On".to_owned()
                }
            }
            Self::MacSpotlight { index_enabled } => {
                if *index_enabled {
                    "Indexing on".to_owned()
                } else {
                    "Indexing off".to_owned()
                }
            }
            Self::WinRegistry { .. } => {
                if self.partial(tweak) {
                    "Partially applied".to_owned()
                } else if self.enabled(tweak) == Some(false) {
                    "Disabled".to_owned()
                } else {
                    "Enabled".to_owned()
                }
            }
            Self::WinAppx(state) => {
                if state.installed {
                    "Installed".to_owned()
                } else {
                    "Removed".to_owned()
                }
            }
            Self::WinService { start } => match start {
                Some(2) => "Automatic".to_owned(),
                Some(3) => "Manual".to_owned(),
                Some(4) => "Disabled".to_owned(),
                Some(other) => format!("Start value {other}"),
                None => "Unknown".to_owned(),
            },
            Self::WinScheduledTask { present, enabled } => {
                if !present {
                    "Not present".to_owned()
                } else if *enabled {
                    "Enabled".to_owned()
                } else {
                    "Disabled".to_owned()
                }
            }
            Self::WinStartup { exists, .. } => {
                if *exists {
                    "Starts with Windows".to_owned()
                } else {
                    "Off".to_owned()
                }
            }
            Self::WinPowerPlan { .. } => {
                if self.enabled(tweak) == Some(true) {
                    "Enabled".to_owned()
                } else {
                    "Default".to_owned()
                }
            }
            Self::LinuxSystemd {
                exists,
                enabled,
                active,
                ..
            } => {
                if !exists {
                    "Not installed".to_owned()
                } else if *enabled || *active {
                    "Enabled".to_owned()
                } else {
                    "Disabled".to_owned()
                }
            }
            Self::LinuxGSettings { value } => {
                if self.enabled(tweak) == Some(false) {
                    "Applied".to_owned()
                } else if let Some(current) = value.as_deref() {
                    format!("Current: {current}")
                } else {
                    "Default".to_owned()
                }
            }
            Self::LinuxKWriteConfig { exists, value } => {
                if self.enabled(tweak) == Some(false) {
                    "Applied".to_owned()
                } else if *exists {
                    value
                        .as_deref()
                        .map(|current| format!("Current: {current}"))
                        .unwrap_or_else(|| "Set".to_owned())
                } else {
                    "Default".to_owned()
                }
            }
            Self::LinuxJournaldDropIn { exists, .. } => {
                if self.enabled(tweak) == Some(false) {
                    "Capped".to_owned()
                } else if *exists {
                    "Custom".to_owned()
                } else {
                    "Default".to_owned()
                }
            }
            Self::LinuxMaintenance { available, detail } => {
                if !*available {
                    "Unavailable".to_owned()
                } else {
                    detail.clone().unwrap_or_else(|| "Ready to run".to_owned())
                }
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ProbeResult {
    pub os: OsInfo,
    pub states: HashMap<String, CapturedState>,
    pub availability: HashMap<String, Availability>,
}

impl ProbeResult {
    pub fn availability_for(&self, id: &str) -> Availability {
        self.availability.get(id).cloned().unwrap_or_else(|| {
            Availability::no("This change could not be verified on this system.")
        })
    }

    pub fn state_for(&self, id: &str) -> Option<&CapturedState> {
        self.states.get(id)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TweakView {
    pub id: String,
    pub category: String,
    pub name: String,
    pub summary: String,
    pub description: String,
    pub benefit: String,
    pub side_effect: String,
    pub risk: Risk,
    pub preset: Option<PresetTier>,
    pub consent_required: bool,
    pub requires_admin: bool,
    pub restart: Restart,
    pub available: bool,
    pub unavailable_reason: Option<String>,
    pub enabled: Option<bool>,
    pub partial: bool,
    pub state_label: String,
    pub can_enable: bool,
    pub can_disable: bool,
    pub enable_blocked_reason: Option<String>,
    pub managed: bool,
    #[serde(default)]
    pub apply_enables: bool,
    #[serde(default)]
    pub drifted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desired_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<String>,
}

pub const DEBLOAT_PROFILE_VERSION: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DebloatProfile {
    pub version: u32,
    pub platform: TargetPlatform,
    pub exported_at: String,
    pub selection: Vec<ChangeRequest>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CategoryView {
    pub id: String,
    pub label: String,
    pub description: String,
    pub total: usize,
    pub available: usize,
    pub disabled: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PresetView {
    pub id: String,
    pub label: String,
    pub description: String,
    pub tweak_ids: Vec<String>,
    pub available_count: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DebloatCounts {
    pub total: usize,
    pub available: usize,
    pub enabled: usize,
    pub disabled: usize,
    pub disabled_managed: usize,
    pub disabled_preexisting: usize,
    pub recommended: usize,
    pub high_risk: usize,
    pub requires_admin: usize,
    pub restart_required: usize,
    pub managed: usize,
    #[serde(default)]
    pub drifted: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BaselineView {
    pub tweak_id: String,
    pub name: String,
    pub captured_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DebloatOverview {
    pub os: OsInfo,
    pub categories: Vec<CategoryView>,
    pub tweaks: Vec<TweakView>,
    pub presets: Vec<PresetView>,
    pub counts: DebloatCounts,
    pub baseline: Vec<BaselineView>,
    pub history: Vec<HistoryRecord>,
    pub generated_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChangeRequest {
    pub id: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlanItem {
    pub tweak: Tweak,
    pub from_enabled: bool,
    pub to_enabled: bool,
    pub before_label: String,
    pub after_label: String,
    pub skipped: bool,
    pub blocked_reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DebloatPlan {
    pub token: String,
    pub platform: TargetPlatform,
    pub os_name: String,
    pub changes: Vec<PlanItem>,
    pub skipped: Vec<PlanItem>,
    pub requires_admin: bool,
    pub requires_consent: bool,
    pub restart: Restart,
    pub warnings: Vec<String>,
    pub dry_run: bool,
    pub generated_at: String,
    #[serde(skip)]
    pub selection: Vec<ChangeRequest>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryKind {
    Apply,
    Restore,
    RestoreAll,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordStatus {
    Completed,
    Partial,
    Failed,
    Preview,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemStatus {
    Changed,
    Already,
    Failed,
    Skipped,
    Preview,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryItem {
    pub tweak_id: String,
    pub name: String,
    pub category: String,
    pub risk: Risk,
    pub before_label: String,
    pub after_label: String,
    pub status: ItemStatus,
    pub message: String,
    pub tweak: Tweak,
    pub before_state: CapturedState,
    pub after_state: Option<CapturedState>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryRecord {
    pub id: String,
    pub kind: HistoryKind,
    pub started_at: String,
    pub finished_at: String,
    pub platform: TargetPlatform,
    pub os_name: String,
    pub dry_run: bool,
    pub status: RecordStatus,
    pub items: Vec<HistoryItem>,
    pub warnings: Vec<String>,
    pub requires_restart: Restart,
    pub requested: usize,
}

impl HistoryRecord {
    pub fn changed(&self) -> usize {
        self.items
            .iter()
            .filter(|item| item.status == ItemStatus::Changed)
            .count()
    }

    pub fn failed(&self) -> usize {
        self.items
            .iter()
            .filter(|item| item.status == ItemStatus::Failed)
            .count()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BaselineEntry {
    pub tweak_id: String,
    pub name: String,
    pub captured_at: String,
    pub state: CapturedState,
    pub tweak: Tweak,
}

pub type BaselineMap = BTreeMap<String, BaselineEntry>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesiredEntry {
    pub tweak_id: String,
    pub desired_enabled: bool,
    pub applied_at: String,
}

pub type DesiredMap = BTreeMap<String, DesiredEntry>;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProgressUpdate {
    pub run_id: String,
    pub kind: HistoryKind,
    pub index: usize,
    pub total: usize,
    pub tweak_id: String,
    pub name: String,
    pub status: String,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct ExecutionItem {
    pub tweak: Tweak,
    /// The live state observed before this run. Used for history and, on a
    /// disable, as the state to fall back to.
    pub before_state: CapturedState,
    /// The state to write when enabling or restoring. For a first-time enable
    /// this is the captured original state, never the current disabled state.
    pub restore_state: CapturedState,
    pub desired_enabled: bool,
    pub restore: bool,
}

#[derive(Clone, Debug)]
pub struct StepResult {
    pub tweak_id: String,
    pub status: ItemStatus,
    pub message: String,
    pub after_state: Option<CapturedState>,
}

impl StepResult {
    pub fn failed(tweak: &Tweak, message: impl Into<String>) -> Self {
        Self {
            tweak_id: tweak.id.clone(),
            status: ItemStatus::Failed,
            message: message.into(),
            after_state: None,
        }
    }
}

/// Compare a catalog gate against the platform version number: a macOS major
/// version, or a Windows build number.
pub fn version_supported(tweak: &Tweak, version: u32) -> Availability {
    if let Some(min) = tweak.min_version
        && version < min
    {
        let system = tweak.platform.display_name();
        return Availability::no(format!(
            "Needs {system} version {min} or later. This system is version {version}."
        ));
    }
    if let Some(max) = tweak.max_version
        && version > max
    {
        let system = tweak.platform.display_name();
        return Availability::no(format!(
            "Built for {system} version {max} or earlier. This system is version {version}."
        ));
    }
    Availability::yes()
}

pub fn risk_rank(risk: Risk) -> u8 {
    match risk {
        Risk::Low => 1,
        Risk::Medium => 2,
        Risk::High => 3,
    }
}

pub fn now_rfc3339() -> String {
    crate::now_rfc3339()
}

#[derive(Clone, Debug)]
pub struct PlatformProgress {
    pub index: usize,
    pub total: usize,
    pub tweak: Tweak,
    pub status: String,
    pub message: String,
}
