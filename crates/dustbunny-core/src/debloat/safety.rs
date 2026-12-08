//! Safety rules for the debloat catalogs.
//!
//! The lists below are enforced at catalog validation time and again at plan
//! time. A catalog entry that names a security, update, networking, or account
//! mechanism is refused even if someone adds it by mistake.

use super::types::{
    Catalog, LaunchdDomain, LinuxOperation, MacOperation, Operation, PresetTier, RegistryHive,
    Risk, SystemdScope, TargetPlatform, Tweak, WindowsOperation,
};
use crate::{Error, Result};

const PROTECTED_MAC_LABELS: &[&str] = &[
    "com.apple.WindowServer",
    "com.apple.Finder",
    "com.apple.Dock",
    "com.apple.SystemUIServer",
    "com.apple.controlcenter",
    "com.apple.notificationcenterui",
    "com.apple.coreaudiod",
    "com.apple.accountsd",
    "com.apple.syspolicyd",
    "com.apple.securityd",
    "com.apple.trustd",
    "com.apple.softwareupdated",
    "com.apple.swcd",
    "com.apple.XprotectService",
    "com.apple.mDNSResponder",
    "com.apple.configd",
    "com.apple.opendirectoryd",
    "com.apple.loginwindow",
    "com.apple.tccd",
    "com.apple.authd",
    "com.apple.sandboxd",
    "com.apple.diskarbitrationd",
    "com.apple.networkd",
    "com.apple.CommCenter",
    "com.apple.apsd",
    "com.apple.wifid",
    "com.apple.pfctl",
    "com.apple.symptomsd",
    "com.apple.VoiceOver",
    "com.apple.accessibility.LiveTranscriptionAgent",
    "com.apple.DictationIM",
    "com.apple.corespeechd",
    "com.apple.speech.speechsynthesisd.arm64",
    "com.apple.speech.speechsynthesisd.x86_64",
    "com.apple.passd",
    "com.apple.appstored",
    "com.apple.fairplayd",
    "com.apple.fairplaydeviceidentityd",
    "com.apple.bridgeOSUpdateProxy",
    "com.apple.bosreporter",
    "com.apple.boswatcher",
    "com.apple.identityservicesd",
    "com.apple.akd",
    "com.apple.adid",
    "com.apple.cdpd",
    "com.apple.commerce",
    "com.apple.icloudwebd",
];

const PROTECTED_MAC_PREFIXES: &[&str] = &[
    "com.apple.security.",
    "com.apple.security",
    "com.apple.softwareupdate",
    "com.apple.network",
    "com.apple.wifi",
    "com.apple.firewall",
    "com.apple.Xprotect",
    "com.apple.gatekeeper",
    "com.apple.spctl",
    "com.apple.sip",
    "com.apple.accessibility.",
    "com.apple.filesystems.",
    "com.apple.print",
    "com.apple.bridgeOS",
    "com.apple.fairplay",
    "com.apple.icloud.identity",
    "com.apple.CloudKit",
    "com.apple.cloudd",
];

const PROTECTED_WIN_SERVICES: &[&str] = &[
    "WinDefend",
    "MpsSvc",
    "wuauserv",
    "BITS",
    "Sense",
    "SecurityHealthService",
    "wscsvc",
    "EventLog",
    "RpcSs",
    "DcomLaunch",
    "LSM",
    "Power",
    "PlugPlay",
    "Schedule",
    "CryptSvc",
    "TrustedInstaller",
    "smartscreen",
];

const PROTECTED_WIN_PACKAGES: &[&str] = &[
    "Microsoft.WindowsStore",
    "Microsoft.DesktopAppInstaller",
    "Microsoft.WindowsTerminal",
    "Microsoft.SecHealthUI",
    "Microsoft.Windows.SecureAssessmentBrowser",
    "Microsoft.AAD.BrokerPlugin",
    "Microsoft.AccountsControl",
    "Microsoft.LockApp",
    "Microsoft.Windows.ShellExperienceHost",
    "Microsoft.Windows.StartMenuExperienceHost",
    "Microsoft.UI.Xaml",
    "Microsoft.VCLibs",
    "Microsoft.NET.Native",
    "Microsoft.Services.Store.Engagement",
];

const PROTECTED_WIN_KEY_PARTS: &[&str] = &[
    "windows defender",
    "windefend",
    "firewall",
    "sharedaccess",
    "windowsupdate",
    "enablelua",
    "consentpromptbehavior",
    "bitlocker",
    "deviceguard",
    "credential guard",
    "secureboot",
    "smartscreen",
    "securityhealth",
    "windows\\system32\\drivers\\etc",
    "currentversion\\policies\\system",
];

const PROTECTED_WIN_VALUE_NAMES: &[&str] = &[
    "disableantispyware",
    "disableantivirus",
    "disablerealtimemonitoring",
    "enablefirewall",
    "enablelua",
    "consentpromptbehavioradmin",
    "consentpromptbehavioruser",
    "enablesmartscreen",
    "disablesmartscreen",
    "disablewindowsupdate",
    "start",
];

const PROTECTED_WIN_TASK_PARTS: &[&str] = &[
    "windowsupdate",
    "defrag",
    "systemrestore",
    "servicing",
    "securityhealth",
    "defender",
    "appidcertstorecheck",
];

const PROTECTED_LINUX_UNITS: &[&str] = &[
    "NetworkManager.service",
    "systemd-networkd.service",
    "systemd-resolved.service",
    "systemd-journald.service",
    "systemd-logind.service",
    "systemd-udevd.service",
    "dbus.service",
    "dbus-broker.service",
    "sshd.service",
    "ssh.service",
    "ufw.service",
    "firewalld.service",
    "nftables.service",
    "iptables.service",
    "apparmor.service",
    "polkit.service",
    "gdm.service",
    "gdm3.service",
    "sddm.service",
    "lightdm.service",
    "display-manager.service",
    "apt-daily-upgrade.timer",
    "unattended-upgrades.service",
    "dnf-automatic.timer",
];

const PROTECTED_LINUX_PREFIXES: &[&str] = &[
    "systemd-network",
    "systemd-resolved",
    "systemd-journal",
    "systemd-logind",
    "systemd-udev",
    "network",
    "firewall",
    "apparmor",
    "selinux",
    "auditd",
    "polkit",
    "ssh",
    "ufw",
];

const ALLOWED_MAC_RESTART_PROCESSES: &[&str] = &["Finder", "Dock", "SystemUIServer"];

pub fn protected_linux_unit(unit: &str) -> Option<String> {
    if PROTECTED_LINUX_UNITS
        .iter()
        .any(|protected| protected.eq_ignore_ascii_case(unit))
    {
        return Some(format!("{unit} is a protected Linux system unit."));
    }
    let lowered = lower(unit);
    for prefix in PROTECTED_LINUX_PREFIXES {
        if lowered.starts_with(&lower(prefix)) {
            return Some(format!("{unit} belongs to a protected Linux subsystem."));
        }
    }
    None
}

fn valid_systemd_unit(unit: &str) -> bool {
    !unit.is_empty()
        && unit.len() <= 160
        && unit
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-' | '@'))
        && (unit.ends_with(".service")
            || unit.ends_with(".timer")
            || unit.ends_with(".socket")
            || unit.ends_with(".path"))
}

const ALLOWED_GSETTINGS_SCHEMAS: &[&str] = &[
    "org.gnome.desktop.privacy",
    "org.gnome.desktop.interface",
    "org.gnome.desktop.search-providers",
];

fn valid_gsettings(schema: &str, key: &str, value: &str) -> Option<String> {
    if !ALLOWED_GSETTINGS_SCHEMAS.contains(&schema) {
        return Some(format!(
            "gsettings schema {schema} is outside the allowlisted desktop schemas."
        ));
    }
    if key.is_empty()
        || !key
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
    {
        return Some(format!("Invalid gsettings key: {key}"));
    }
    if value.is_empty() || value.len() > 64 || value.contains('\n') || value.contains('\0') {
        return Some("Invalid gsettings value.".to_owned());
    }
    None
}

fn valid_kwriteconfig(file: &str, group: &str, key: &str, value: &str) -> Option<String> {
    let safe_name = |s: &str| {
        !s.is_empty()
            && s.len() <= 128
            && !s.contains("..")
            && !s.contains('/')
            && !s.contains('\\')
            && s.chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
    };
    if !safe_name(file) {
        return Some(format!("Invalid kwriteconfig file name: {file}"));
    }
    if !safe_name(group) || !safe_name(key) {
        return Some(format!("Invalid kwriteconfig group/key: {group}/{key}"));
    }
    if value.is_empty() || value.len() > 64 || value.contains('\n') || value.contains('\0') {
        return Some("Invalid kwriteconfig value.".to_owned());
    }
    None
}

fn valid_size_token(size: &str) -> bool {
    let bytes = size.as_bytes();
    if bytes.len() < 2 || bytes.len() > 16 {
        return false;
    }
    let unit = *bytes.last().unwrap();
    matches!(unit, b'K' | b'M' | b'G')
        && bytes[..bytes.len() - 1].iter().all(|b| b.is_ascii_digit())
}

fn valid_journald_dropin(name: &str, max_use: &str) -> Option<String> {
    if !name.ends_with(".conf")
        || name.len() > 80
        || name.contains("..")
        || name.contains('/')
        || name.contains('\\')
        || !name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
    {
        return Some(format!("Invalid journald drop-in file name: {name}"));
    }
    if !valid_size_token(max_use) {
        return Some(format!("Invalid journald size token: {max_use}"));
    }
    None
}

fn lower(value: &str) -> String {
    value.to_ascii_lowercase()
}

pub fn protected_mac_label(label: &str) -> Option<String> {
    if PROTECTED_MAC_LABELS.contains(&label) {
        return Some(format!("{label} is a protected macOS service."));
    }
    let lowered = lower(label);
    for prefix in PROTECTED_MAC_PREFIXES {
        if lowered.starts_with(&lower(prefix)) {
            return Some(format!("{label} belongs to a protected macOS subsystem."));
        }
    }
    None
}

pub fn protected_windows_registry(hive: RegistryHive, key: &str, name: &str) -> Option<String> {
    let key_lower = lower(key);
    let name_lower = lower(name);
    for part in PROTECTED_WIN_KEY_PARTS {
        if key_lower.contains(part) {
            return Some(format!(
                "{}\\{} is protected by DustBunny and cannot be changed.",
                hive.short(),
                key
            ));
        }
    }
    for value in PROTECTED_WIN_VALUE_NAMES {
        if name_lower == *value {
            return Some(format!(
                "The registry value {name} is protected by DustBunny."
            ));
        }
    }
    None
}

pub fn protected_windows_service(service: &str) -> Option<String> {
    if PROTECTED_WIN_SERVICES
        .iter()
        .any(|protected| protected.eq_ignore_ascii_case(service))
    {
        return Some(format!("{service} is a protected Windows service."));
    }
    None
}

pub fn protected_windows_package(package: &str) -> Option<String> {
    if PROTECTED_WIN_PACKAGES
        .iter()
        .any(|protected| protected.eq_ignore_ascii_case(package))
    {
        return Some(format!("{package} is a protected Windows package."));
    }
    None
}

pub fn protected_windows_task(path: &str, name: &str) -> Option<String> {
    let combined = lower(&format!("{path}{name}"));
    for part in PROTECTED_WIN_TASK_PARTS {
        if combined.contains(part) {
            return Some(format!(
                "The scheduled task {path}{name} belongs to a protected subsystem."
            ));
        }
    }
    None
}

fn valid_label(label: &str) -> bool {
    if label.is_empty() || label.len() > 160 {
        return false;
    }
    let mut chars = label.chars();
    let first = chars.next().unwrap_or_default();
    if !(first.is_ascii_alphanumeric()) {
        return false;
    }
    label
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
}

fn valid_defaults_component(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 160
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-' | ' ' | ':' | '/'))
}

fn valid_registry_component(value: &str) -> bool {
    !value.is_empty() && value.len() <= 512 && !value.chars().any(char::is_control)
}

fn valid_service(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 160
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
}

pub fn operation_problem(tweak: &Tweak) -> Option<String> {
    match (&tweak.operation, tweak.platform) {
        (Operation::MacOs(op), TargetPlatform::MacOs) => match op {
            MacOperation::Launchd(launchd) => {
                if !valid_label(&launchd.label) {
                    return Some(format!("Invalid launchd label: {}", launchd.label));
                }
                if launchd.domain == LaunchdDomain::Auto {
                    // Resolved from the plist directories at probe time.
                }
                protected_mac_label(&launchd.label)
            }
            MacOperation::Defaults(defaults) => {
                if !valid_defaults_component(&defaults.domain)
                    || !valid_defaults_component(&defaults.key)
                {
                    return Some("Invalid defaults domain or key.".to_owned());
                }
                if let Some(proc_name) = defaults.restart_process.as_deref()
                    && !ALLOWED_MAC_RESTART_PROCESSES.contains(&proc_name)
                {
                    return Some(format!("Unsupported process restart target: {proc_name}."));
                }
                None
            }
            MacOperation::SpotlightIndex => None,
        },
        (Operation::Windows(op), TargetPlatform::Windows) => match op {
            WindowsOperation::Registry { values } => {
                for spec in values {
                    if !valid_registry_component(&spec.key) || !valid_registry_component(&spec.name)
                    {
                        return Some("Invalid registry path or value name.".to_owned());
                    }
                    if let Some(problem) =
                        protected_windows_registry(spec.hive, &spec.key, &spec.name)
                    {
                        return Some(problem);
                    }
                }
                None
            }
            WindowsOperation::Appx(op) => {
                if op.package.is_empty()
                    || op.package.len() > 200
                    || !op
                        .package
                        .chars()
                        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
                {
                    return Some("Invalid package name.".to_owned());
                }
                if tweak.preset.is_some() {
                    return Some(
                        "App removal never belongs to a preset; it needs an explicit choice."
                            .to_owned(),
                    );
                }
                if !tweak.consent_required {
                    return Some("App removal must require explicit consent.".to_owned());
                }
                protected_windows_package(&op.package)
            }
            WindowsOperation::Service(op) => {
                if !valid_service(&op.service) {
                    return Some("Invalid service name.".to_owned());
                }
                if op.applied_start == 4 {
                    return Some(
                        "DustBunny never disables a service outright; it uses manual start."
                            .to_owned(),
                    );
                }
                protected_windows_service(&op.service)
            }
            WindowsOperation::ScheduledTask(op) => {
                if !op.path.starts_with('\\')
                    || op.name.is_empty()
                    || op.path.chars().any(char::is_control)
                    || op.name.chars().any(char::is_control)
                {
                    return Some("Invalid scheduled task path or name.".to_owned());
                }
                protected_windows_task(&op.path, &op.name)
            }
            WindowsOperation::Startup(op) => {
                if tweak.preset.is_some() {
                    return Some("Startup entries are never part of a preset.".to_owned());
                }
                match op.kind {
                    super::types::StartupKind::Registry => {
                        if !valid_registry_component(&op.key) || op.value_name.is_empty() {
                            return Some("Invalid startup entry.".to_owned());
                        }
                        protected_windows_registry(op.hive, &op.key, &op.value_name)
                    }
                    super::types::StartupKind::Folder => {
                        let Some(folder_path) = op.folder_path.as_deref() else {
                            return Some("Missing startup folder item path.".to_owned());
                        };
                        if folder_path.is_empty()
                            || folder_path.contains("..")
                            || folder_path.chars().any(char::is_control)
                            || !folder_path.to_ascii_lowercase().contains("\\startup\\")
                        {
                            return Some("Invalid startup folder path.".to_owned());
                        }
                        None
                    }
                }
            }
            WindowsOperation::PowerPlan(op) => {
                let valid = op.scheme_guid.len() == 36
                    && op.scheme_guid.bytes().enumerate().all(|(i, b)| match i {
                        8 | 13 | 18 | 23 => b == b'-',
                        _ => b.is_ascii_hexdigit(),
                    });
                if !valid {
                    return Some("Invalid Windows power plan GUID.".to_owned());
                }
                None
            }
        },
        (Operation::Linux(op), TargetPlatform::Linux) => match op {
            LinuxOperation::SystemdUnit(unit_op) => {
                if !valid_systemd_unit(&unit_op.unit) {
                    return Some(format!("Invalid systemd unit name: {}", unit_op.unit));
                }
                protected_linux_unit(&unit_op.unit)
            }
            LinuxOperation::GSettings(gs) => {
                valid_gsettings(&gs.schema, &gs.key, &gs.applied_value)
            }
            LinuxOperation::KWriteConfig(kw) => {
                valid_kwriteconfig(&kw.file, &kw.group, &kw.key, &kw.applied_value)
            }
            LinuxOperation::JournaldDropIn(jd) => valid_journald_dropin(&jd.name, &jd.max_use),
            LinuxOperation::JournalVacuum(jv) => {
                if !valid_size_token(&jv.max_size) {
                    Some(format!("Invalid journal vacuum size: {}", jv.max_size))
                } else {
                    None
                }
            }
            LinuxOperation::FlatpakRemoveUnused
            | LinuxOperation::PackageCacheClean(_)
            | LinuxOperation::ThumbnailCacheClean => None,
        },
        (Operation::MacOs(_), _) => Some("macOS operation in a non-macOS catalog.".to_owned()),
        (Operation::Windows(_), _) => {
            Some("Windows operation in a non-Windows catalog.".to_owned())
        }
        (Operation::Linux(_), _) => Some("Linux operation in a non-Linux catalog.".to_owned()),
    }
}

pub fn expected_admin(tweak: &Tweak) -> bool {
    match &tweak.operation {
        Operation::MacOs(MacOperation::Launchd(op)) => op.domain != LaunchdDomain::Gui,
        Operation::MacOs(MacOperation::SpotlightIndex) => true,
        Operation::MacOs(MacOperation::Defaults(_)) => false,
        Operation::Windows(WindowsOperation::Registry { values }) => values
            .iter()
            .any(|spec| spec.hive == RegistryHive::LocalMachine),
        Operation::Windows(WindowsOperation::Appx(op)) => op.remove_provisioned,
        Operation::Windows(WindowsOperation::Service(_)) => true,
        Operation::Windows(WindowsOperation::ScheduledTask(_)) => true,
        Operation::Windows(WindowsOperation::Startup(op)) => op.hive == RegistryHive::LocalMachine,
        Operation::Windows(WindowsOperation::PowerPlan(_)) => false,
        Operation::Linux(LinuxOperation::SystemdUnit(op)) => op.scope == SystemdScope::System,
        Operation::Linux(
            LinuxOperation::GSettings(_)
            | LinuxOperation::KWriteConfig(_)
            | LinuxOperation::FlatpakRemoveUnused
            | LinuxOperation::ThumbnailCacheClean,
        ) => false,
        Operation::Linux(
            LinuxOperation::JournaldDropIn(_)
            | LinuxOperation::PackageCacheClean(_)
            | LinuxOperation::JournalVacuum(_),
        ) => true,
    }
}

pub fn validate_tweak(tweak: &Tweak) -> Result<()> {
    if let Some(problem) = operation_problem(tweak) {
        return Err(Error::safety(format!("{}: {problem}", tweak.id)));
    }
    if expected_admin(tweak) != tweak.requires_admin {
        return Err(Error::internal(format!(
            "tweak {} has the wrong administrator flag",
            tweak.id
        )));
    }
    Ok(())
}

pub fn validate_catalog(catalog: &Catalog) -> Result<()> {
    let mut ids = std::collections::HashSet::new();
    let mut categories = std::collections::HashSet::new();
    for category in &catalog.categories {
        if category.id.is_empty() {
            return Err(Error::internal("debloat catalog has an empty category id"));
        }
        if !categories.insert(category.id.clone()) {
            return Err(Error::internal(format!(
                "duplicate debloat category id: {}",
                category.id
            )));
        }
    }
    for tweak in &catalog.tweaks {
        if !ids.insert(tweak.id.clone()) {
            return Err(Error::internal(format!(
                "duplicate debloat tweak id: {}",
                tweak.id
            )));
        }
        if tweak.platform != catalog.platform {
            return Err(Error::internal(format!(
                "tweak {} does not match its catalog platform",
                tweak.id
            )));
        }
        if !categories.contains(&tweak.category) {
            return Err(Error::internal(format!(
                "tweak {} names an unknown category {}",
                tweak.id, tweak.category
            )));
        }
        if tweak.name.is_empty() || tweak.description.is_empty() || tweak.side_effect.is_empty() {
            return Err(Error::internal(format!(
                "tweak {} is missing user-facing copy",
                tweak.id
            )));
        }
        if let (Some(min), Some(max)) = (tweak.min_version, tweak.max_version)
            && min > max
        {
            return Err(Error::internal(format!(
                "tweak {} has an inverted version gate",
                tweak.id
            )));
        }
        validate_tweak(tweak)?;
        if tweak.risk == Risk::High && !tweak.consent_required {
            return Err(Error::internal(format!(
                "high-risk tweak {} must require explicit consent",
                tweak.id
            )));
        }
        match tweak.preset {
            None => {}
            Some(PresetTier::Essential) => {
                if tweak.risk != Risk::Low || tweak.consent_required {
                    return Err(Error::internal(format!(
                        "tweak {} is too risky for the Essential preset",
                        tweak.id
                    )));
                }
            }
            Some(PresetTier::Balanced | PresetTier::Aggressive)
                if tweak.risk == Risk::High || tweak.consent_required =>
            {
                return Err(Error::internal(format!(
                    "tweak {} is too risky for a preset",
                    tweak.id
                )));
            }
            Some(PresetTier::Balanced | PresetTier::Aggressive) => {}
        }
    }
    Ok(())
}

const PROTECTED_STARTUP_VENDORS: &[&str] = &[
    "crowdstrike",
    "sentinelone",
    "carbonblack",
    "sophos",
    "malwarebytes",
    "norton",
    "symantec",
    "mcafee",
    "kaspersky",
    "bitdefender",
    "eset",
    "littlesnitch",
    "obdev.littlesnitch",
    "tailscale",
    "wireguard",
    "mullvad",
    "openvpn",
    "cisco.anyconnect",
    "paloaltonetworks",
    "fortinet",
    "defender",
    "securityhealth",
    "windowsdefender",
    "bitlocker",
];

pub fn is_protected_startup_item(item: &crate::startup::StartupItem) -> bool {
    let label_lower = lower(&item.label);
    let path_lower = lower(&item.definition_path);
    let exec_lower = item
        .executable_path
        .as_deref()
        .map(lower)
        .unwrap_or_default();

    if label_lower.starts_with("com.apple.")
        || path_lower.starts_with("/system/library/")
        || path_lower.starts_with("/system/cryptexes/")
        || (item.kind == crate::startup::StartupKind::WindowsScheduledTask
            && path_lower.starts_with("\\microsoft\\windows\\"))
    {
        return true;
    }

    if protected_mac_label(&item.label).is_some()
        || protected_linux_unit(&item.label).is_some()
        || protected_windows_service(&item.label).is_some()
    {
        return true;
    }

    for token in PROTECTED_STARTUP_VENDORS {
        if label_lower.contains(token) || path_lower.contains(token) || exec_lower.contains(token) {
            return true;
        }
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debloat::catalog::catalog_for;
    use crate::debloat::safety::validate_catalog;
    use crate::debloat::types::{MacOperation, Operation, TargetPlatform};

    #[test]
    fn both_shipped_catalogs_are_safe() {
        for platform in [TargetPlatform::MacOs, TargetPlatform::Windows] {
            let catalog = catalog_for(platform);
            validate_catalog(&catalog).expect("catalog validates");
        }
    }

    #[test]
    fn protected_macos_services_are_refused() {
        for label in [
            "com.apple.softwareupdated",
            "com.apple.securityd",
            "com.apple.mDNSResponder",
            "com.apple.WindowServer",
            "com.apple.XprotectService",
        ] {
            assert!(protected_mac_label(label).is_some(), "{label}");
        }
        assert!(protected_mac_label("com.apple.diagnosticd").is_none());
    }

    #[test]
    fn security_registry_keys_and_values_are_refused() {
        assert!(
            protected_windows_registry(
                RegistryHive::LocalMachine,
                "SOFTWARE\\Policies\\Microsoft\\Windows Defender",
                "DisableAntiSpyware",
            )
            .is_some()
        );
        assert!(
            protected_windows_registry(
                RegistryHive::LocalMachine,
                "SYSTEM\\CurrentControlSet\\Services\\SharedAccess\\Parameters\\FirewallPolicy\\StandardProfile",
                "EnableFirewall",
            )
            .is_some()
        );
        assert!(
            protected_windows_registry(
                RegistryHive::LocalMachine,
                "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\System",
                "EnableLUA",
            )
            .is_some()
        );
        assert!(
            protected_windows_registry(
                RegistryHive::CurrentUser,
                "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced",
                "ShowTaskViewButton",
            )
            .is_none()
        );
    }

    #[test]
    fn protected_services_and_packages_are_refused() {
        assert!(protected_windows_service("WinDefend").is_some());
        assert!(protected_windows_service("MpsSvc").is_some());
        assert!(protected_windows_service("WSAIFabricSvc").is_none());
        assert!(protected_windows_package("Microsoft.WindowsStore").is_some());
        assert!(protected_windows_package("Clipchamp.Clipchamp").is_none());
    }

    #[test]
    fn rejects_launchd_labels_with_unsafe_characters() {
        for label in ["com.apple.foo; rm -rf /", "com.apple.foo bar", "$(whoami)"] {
            let mut catalog = catalog_for(TargetPlatform::MacOs);
            let tweak = catalog.tweaks[0].clone();
            let mut changed = tweak;
            changed.id = "unsafe".to_owned();
            changed.operation =
                Operation::MacOs(MacOperation::Launchd(crate::debloat::types::LaunchdOp {
                    label: label.to_owned(),
                    domain: LaunchdDomain::Auto,
                }));
            catalog.tweaks.push(changed);
            assert!(validate_catalog(&catalog).is_err(), "{label}");
        }
    }
}
