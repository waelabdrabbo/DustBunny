//! Catalog construction helpers and the platform catalog lookup.

use super::catalog_linux;
use super::catalog_macos;
use super::catalog_windows;
use super::safety::{expected_admin, validate_catalog};
use super::types::{
    AppxOp, Catalog, CategoryDef, DefaultsOp, DefaultsValue, GSettingsOp, JournalVacuumOp,
    JournaldDropInOp, KWriteConfigOp, LaunchdDomain, LaunchdOp, LinuxOperation, LinuxPkgManager,
    MacOperation, Operation, PackageCacheCleanOp, PowerPlanOp, RegistryData, RegistryHive,
    RegistryValueSpec, RegistryWrite, ScheduledTaskOp, ServiceOp, SystemdScope, SystemdUnitOp,
    TargetPlatform, Tweak, WindowsOperation,
};

pub(crate) fn launchd(label: &str) -> Operation {
    Operation::MacOs(MacOperation::Launchd(LaunchdOp {
        label: label.to_owned(),
        domain: LaunchdDomain::Auto,
    }))
}

pub(crate) fn defaults(domain: &str, key: &str) -> Operation {
    Operation::MacOs(MacOperation::Defaults(DefaultsOp {
        domain: domain.to_owned(),
        key: key.to_owned(),
        applied_value: None,
        restart_process: None,
    }))
}

pub(crate) fn defaults_typed(
    domain: &str,
    key: &str,
    applied_value: DefaultsValue,
    restart_process: Option<&str>,
) -> Operation {
    Operation::MacOs(MacOperation::Defaults(DefaultsOp {
        domain: domain.to_owned(),
        key: key.to_owned(),
        applied_value: Some(applied_value),
        restart_process: restart_process.map(str::to_owned),
    }))
}

pub(crate) fn systemd_unit(unit: &str, scope: SystemdScope) -> Operation {
    Operation::Linux(LinuxOperation::SystemdUnit(SystemdUnitOp {
        unit: unit.to_owned(),
        scope,
    }))
}

pub(crate) fn gsettings(schema: &str, key: &str, applied_value: &str) -> Operation {
    Operation::Linux(LinuxOperation::GSettings(GSettingsOp {
        schema: schema.to_owned(),
        key: key.to_owned(),
        applied_value: applied_value.to_owned(),
    }))
}

pub(crate) fn kwriteconfig(file: &str, group: &str, key: &str, applied_value: &str) -> Operation {
    Operation::Linux(LinuxOperation::KWriteConfig(KWriteConfigOp {
        file: file.to_owned(),
        group: group.to_owned(),
        key: key.to_owned(),
        applied_value: applied_value.to_owned(),
    }))
}

pub(crate) fn journald_dropin(name: &str, max_use: &str) -> Operation {
    Operation::Linux(LinuxOperation::JournaldDropIn(JournaldDropInOp {
        name: name.to_owned(),
        max_use: max_use.to_owned(),
    }))
}

pub(crate) fn flatpak_remove_unused() -> Operation {
    Operation::Linux(LinuxOperation::FlatpakRemoveUnused)
}

pub(crate) fn package_cache_clean(manager: LinuxPkgManager) -> Operation {
    Operation::Linux(LinuxOperation::PackageCacheClean(PackageCacheCleanOp {
        manager,
    }))
}

pub(crate) fn journal_vacuum(max_size: &str) -> Operation {
    Operation::Linux(LinuxOperation::JournalVacuum(JournalVacuumOp {
        max_size: max_size.to_owned(),
    }))
}

pub(crate) fn thumbnail_cache_clean() -> Operation {
    Operation::Linux(LinuxOperation::ThumbnailCacheClean)
}

pub(crate) fn spotlight_index() -> Operation {
    Operation::MacOs(MacOperation::SpotlightIndex)
}

pub(crate) fn registry(values: Vec<RegistryValueSpec>) -> Operation {
    Operation::Windows(WindowsOperation::Registry { values })
}

pub(crate) fn appx(package: &str, winget_id: Option<&str>) -> Operation {
    Operation::Windows(WindowsOperation::Appx(AppxOp {
        package: package.to_owned(),
        winget_id: winget_id.map(str::to_owned),
        remove_provisioned: false,
    }))
}

pub(crate) fn power_plan(scheme_guid: &str) -> Operation {
    Operation::Windows(WindowsOperation::PowerPlan(PowerPlanOp {
        scheme_guid: scheme_guid.to_owned(),
    }))
}

pub(crate) fn service(name: &str, applied_start: u32) -> Operation {
    Operation::Windows(WindowsOperation::Service(ServiceOp {
        service: name.to_owned(),
        applied_start,
    }))
}

pub(crate) fn scheduled_task(path: &str, name: &str) -> Operation {
    Operation::Windows(WindowsOperation::ScheduledTask(ScheduledTaskOp {
        path: path.to_owned(),
        name: name.to_owned(),
    }))
}

pub(crate) fn set_dword(
    hive: RegistryHive,
    key: &str,
    name: &str,
    value: u32,
) -> RegistryValueSpec {
    RegistryValueSpec {
        hive,
        key: key.to_owned(),
        name: name.to_owned(),
        write: RegistryWrite::Set {
            data: RegistryData::Dword { value },
        },
    }
}

pub(crate) fn set_string(
    hive: RegistryHive,
    key: &str,
    name: &str,
    value: &str,
) -> RegistryValueSpec {
    RegistryValueSpec {
        hive,
        key: key.to_owned(),
        name: name.to_owned(),
        write: RegistryWrite::Set {
            data: RegistryData::String {
                value: value.to_owned(),
            },
        },
    }
}

pub(crate) fn set_binary(
    hive: RegistryHive,
    key: &str,
    name: &str,
    value: Vec<u8>,
) -> RegistryValueSpec {
    RegistryValueSpec {
        hive,
        key: key.to_owned(),
        name: name.to_owned(),
        write: RegistryWrite::Set {
            data: RegistryData::Binary { value },
        },
    }
}

pub(crate) fn delete_value(hive: RegistryHive, key: &str, name: &str) -> RegistryValueSpec {
    RegistryValueSpec {
        hive,
        key: key.to_owned(),
        name: name.to_owned(),
        write: RegistryWrite::Delete,
    }
}

macro_rules! tweak {
    (
        $id:expr, $category:expr, $name:expr, $summary:expr, $description:expr,
        $benefit:expr, $side_effect:expr, $risk:expr, $preset:expr, $restart:expr, $op:expr
    ) => {
        $crate::debloat::types::Tweak {
            id: $id.to_owned(),
            platform: TargetPlatform::Unsupported,
            category: $category.to_owned(),
            name: $name.to_owned(),
            summary: $summary.to_owned(),
            description: $description.to_owned(),
            benefit: $benefit.to_owned(),
            side_effect: $side_effect.to_owned(),
            risk: $risk,
            preset: $preset,
            consent_required: false,
            requires_admin: false,
            restart: $restart,
            min_version: None,
            max_version: None,
            apply_enables: false,
            operation: $op,
        }
    };
}
pub(crate) use tweak;

pub(crate) fn category(id: &str, label: &str, description: &str) -> CategoryDef {
    CategoryDef {
        id: id.to_owned(),
        label: label.to_owned(),
        description: description.to_owned(),
    }
}

pub(crate) fn finalize(
    platform: TargetPlatform,
    categories: Vec<CategoryDef>,
    mut tweaks: Vec<Tweak>,
) -> Catalog {
    for tweak in &mut tweaks {
        tweak.platform = platform;
        tweak.requires_admin = expected_admin(tweak);
    }
    Catalog {
        platform,
        categories,
        tweaks,
    }
}

pub fn catalog_for(platform: TargetPlatform) -> Catalog {
    match platform {
        TargetPlatform::MacOs => catalog_macos::catalog(),
        TargetPlatform::Windows => catalog_windows::catalog(),
        TargetPlatform::Linux => catalog_linux::catalog(),
        TargetPlatform::Unsupported => Catalog {
            platform,
            ..Catalog::default()
        },
    }
}

pub fn validate(catalog: &Catalog) -> crate::Result<()> {
    validate_catalog(catalog)
}
