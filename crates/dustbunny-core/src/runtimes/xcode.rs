//! Xcode granularity: per-project `DerivedData`, per-OS-version `DeviceSupport`
//! (with "Keep latest" selection), per-app/build `Archives`, Xcode Previews,
//! per-simulator erase/delete, SwiftPM, CocoaPods, Carthage, DocumentationCache,
//! iOS Device Logs, Products, and `.xcresult` bundles.

use super::{
    CommandOp, ProbeOutput, RuntimeEnvironment, RuntimeGroup, RuntimeItem, RuntimeItemKind,
    RuntimeKind, RuntimeOp, RuntimeStatus, Tool, XCRUN_PROBE_TIMEOUT, child_dirs, display,
    file_name, mtime_secs,
};
use crate::cleanup::SafetyLevel;
use crate::cleanup_env::PlatformKind;
use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
struct DeviceList {
    #[serde(default)]
    devices: BTreeMap<String, Vec<Device>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Device {
    #[serde(default)]
    udid: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    is_available: bool,
    #[serde(default)]
    data_path: Option<String>,
    #[serde(default)]
    data_path_size: Option<u64>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SimRuntime {
    pub identifier: String,
    #[serde(default)]
    pub runtime_identifier: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub build: String,
    #[serde(default)]
    pub platform_identifier: String,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub deletable: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct AvailableSimulator {
    pub udid: String,
    pub name: String,
    pub runtime: String,
    pub booted: bool,
    pub bytes: u64,
    pub data_path: Option<String>,
}

pub(crate) struct Devices {
    pub unavailable: u64,
    pub unavailable_bytes: u64,
    pub runtimes_in_use: HashSet<String>,
    pub available_devices: Vec<AvailableSimulator>,
}

pub(crate) fn parse_devices(text: &str) -> Option<Devices> {
    let list: DeviceList = serde_json::from_str(text).ok()?;
    let mut devices = Devices {
        unavailable: 0,
        unavailable_bytes: 0,
        runtimes_in_use: HashSet::new(),
        available_devices: Vec::new(),
    };
    for (runtime, entries) in &list.devices {
        for device in entries {
            let bytes = device.data_path_size.unwrap_or_else(|| {
                device
                    .data_path
                    .as_deref()
                    .map(|path| super::tree_allocated(Path::new(path)))
                    .unwrap_or(0)
            });
            if device.is_available {
                devices.runtimes_in_use.insert(runtime.clone());
                if is_uuid(&device.udid) && bytes > 0 {
                    devices.available_devices.push(AvailableSimulator {
                        udid: device.udid.clone(),
                        name: device.name.clone(),
                        runtime: short_runtime_label(runtime),
                        booted: device.state.eq_ignore_ascii_case("Booted"),
                        bytes,
                        data_path: device.data_path.clone(),
                    });
                }
                continue;
            }
            devices.unavailable += 1;
            devices.unavailable_bytes = devices.unavailable_bytes.saturating_add(bytes);
        }
    }
    Some(devices)
}

fn short_runtime_label(runtime_id: &str) -> String {
    runtime_id
        .rsplit('.')
        .next()
        .unwrap_or(runtime_id)
        .replace('-', " ")
}

pub(crate) fn parse_runtimes(text: &str) -> Option<Vec<SimRuntime>> {
    let map: BTreeMap<String, SimRuntime> = serde_json::from_str(text).ok()?;
    Some(
        map.into_values()
            .filter(|runtime| is_uuid(&runtime.identifier))
            .collect(),
    )
}

fn is_uuid(value: &str) -> bool {
    let groups: Vec<&str> = value.split('-').collect();
    groups.len() == 5
        && groups
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(group, len)| group.len() == len && group.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn platform_name(identifier: &str) -> &'static str {
    match identifier.rsplit('.').next().unwrap_or_default() {
        "iphonesimulator" => "iOS",
        "watchsimulator" => "watchOS",
        "appletvsimulator" => "tvOS",
        "xrsimulator" => "visionOS",
        _ => "Simulator",
    }
}

fn version_sort_key(label: &str) -> Vec<u32> {
    let first = label.split_whitespace().next().unwrap_or(label);
    first
        .split('.')
        .filter_map(|part| part.parse::<u32>().ok())
        .collect()
}

fn clean_derived_project_name(dir_name: &str) -> String {
    if let Some((prefix, suffix)) = dir_name.rsplit_once('-')
        && suffix.len() >= 10
        && suffix.bytes().all(|b| b.is_ascii_lowercase())
    {
        return prefix.to_owned();
    }
    dir_name.to_owned()
}

fn archive_detail(xcarchive: &Path, date_dir: &str) -> String {
    let info_plist = xcarchive.join("Info.plist");
    if let Ok(value) = plist::Value::from_file(&info_plist)
        && let Some(dict) = value.as_dictionary()
        && let Some(app_props) = dict
            .get("ApplicationProperties")
            .and_then(|v| v.as_dictionary())
    {
        let version = app_props
            .get("CFBundleShortVersionString")
            .and_then(|v| v.as_string());
        let build = app_props.get("CFBundleVersion").and_then(|v| v.as_string());
        match (version, build) {
            (Some(v), Some(b)) => return format!("v{v} ({b}) · {date_dir}"),
            (Some(v), None) => return format!("v{v} · {date_dir}"),
            _ => {}
        }
    }
    date_dir.to_owned()
}

#[allow(clippy::too_many_arguments)]
fn folder_item(
    id: &str,
    kind: RuntimeItemKind,
    name: &str,
    detail: Option<String>,
    path: &Path,
    bytes: u64,
    measuring: bool,
    safety: SafetyLevel,
) -> RuntimeItem {
    RuntimeItem {
        id: id.to_owned(),
        runtime: RuntimeKind::Xcode,
        kind,
        name: name.to_owned(),
        detail,
        bytes,
        measuring,
        shared_bytes: 0,
        count: None,
        mtime: mtime_secs(path),
        safety,
        default_selected: safety == SafetyLevel::Safe,
        command: None,
        path: Some(display(path)),
        requires_daemon: false,
        in_use: false,
    }
}

struct FolderSpec {
    id: String,
    kind: RuntimeItemKind,
    name: String,
    detail: Option<String>,
    root: PathBuf,
    path: PathBuf,
    safety: SafetyLevel,
    default_selected_override: Option<bool>,
}

pub(crate) fn probe_xcode(environment: &RuntimeEnvironment) -> ProbeOutput {
    let mut output = ProbeOutput::default();
    if environment.platform != PlatformKind::Macos {
        return output;
    }
    let Some(home) = environment.home.as_deref() else {
        return output;
    };
    let developer = home.join("Library").join("Developer");
    let xcode = developer.join("Xcode");
    let simulator = developer.join("CoreSimulator");
    let caches = environment
        .cache_dir
        .clone()
        .unwrap_or_else(|| home.join("Library").join("Caches"));

    let mut items = Vec::new();
    let mut ops = Vec::new();
    let mut specs: Vec<FolderSpec> = Vec::new();

    // 1. DerivedData — per-project granularity (preserving `xcode:derived_data` when single project)
    let derived_root = xcode.join("DerivedData");
    if derived_root.is_dir() {
        let project_dirs: Vec<PathBuf> = child_dirs(&derived_root)
            .into_iter()
            .filter(|dir| file_name(dir) != "ModuleCache.noindex")
            .collect();
        if project_dirs.len() > 1 {
            for dir in &project_dirs {
                let raw = file_name(dir);
                let project = clean_derived_project_name(&raw);
                specs.push(FolderSpec {
                    id: format!("xcode:derived_data:{raw}"),
                    kind: RuntimeItemKind::DerivedData,
                    name: format!("DerivedData · {project}"),
                    detail: Some(raw),
                    root: derived_root.clone(),
                    path: dir.clone(),
                    safety: SafetyLevel::Safe,
                    default_selected_override: None,
                });
            }
            let module_cache = derived_root.join("ModuleCache.noindex");
            if module_cache.is_dir() {
                specs.push(FolderSpec {
                    id: "xcode:derived_data:ModuleCache.noindex".to_owned(),
                    kind: RuntimeItemKind::DerivedData,
                    name: "DerivedData · ModuleCache".to_owned(),
                    detail: Some("Shared Clang/Swift module cache".to_owned()),
                    root: derived_root.clone(),
                    path: module_cache,
                    safety: SafetyLevel::Safe,
                    default_selected_override: None,
                });
            }
        } else {
            let detail = project_dirs
                .first()
                .map(|dir| clean_derived_project_name(&file_name(dir)));
            specs.push(FolderSpec {
                id: "xcode:derived_data".to_owned(),
                kind: RuntimeItemKind::DerivedData,
                name: "DerivedData".to_owned(),
                detail,
                root: xcode.clone(),
                path: derived_root.clone(),
                safety: SafetyLevel::Safe,
                default_selected_override: None,
            });
        }

        // `.xcresult` test result bundles inside DerivedData/*/Logs/Test
        for dir in &project_dirs {
            let test_logs = dir.join("Logs").join("Test");
            let Ok(entries) = std::fs::read_dir(&test_logs) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("xcresult"))
                {
                    let bundle_name = file_name(&path);
                    specs.push(FolderSpec {
                        id: format!("xcode:xcresult:{}:{}", file_name(dir), bundle_name),
                        kind: RuntimeItemKind::XcodeCache,
                        name: bundle_name,
                        detail: Some(format!(
                            "Test result bundle · {}",
                            clean_derived_project_name(&file_name(dir))
                        )),
                        root: derived_root.clone(),
                        path,
                        safety: SafetyLevel::Safe,
                        default_selected_override: Some(false),
                    });
                }
            }
        }
    }

    // 2. CoreSimulator Caches
    let sim_caches = simulator.join("Caches");
    if sim_caches.is_dir() {
        specs.push(FolderSpec {
            id: "xcode:simulator_caches".to_owned(),
            kind: RuntimeItemKind::SimulatorCaches,
            name: "CoreSimulator Caches".to_owned(),
            detail: None,
            root: simulator.clone(),
            path: sim_caches,
            safety: SafetyLevel::Safe,
            default_selected_override: None,
        });
    }

    // 3. Archives — per-app/build granularity (preserving `xcode:archives` when single archive)
    let archives_root = xcode.join("Archives");
    if archives_root.is_dir() {
        let mut archive_bundles: Vec<(String, PathBuf)> = Vec::new();
        for date_dir in child_dirs(&archives_root) {
            let date_name = file_name(&date_dir);
            for bundle in child_dirs(&date_dir) {
                if bundle
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("xcarchive"))
                {
                    archive_bundles.push((date_name.clone(), bundle));
                }
            }
        }
        if archive_bundles.len() > 1 {
            for (date_name, bundle) in archive_bundles {
                let app_name = bundle
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Archive")
                    .to_owned();
                let detail = archive_detail(&bundle, &date_name);
                specs.push(FolderSpec {
                    id: format!("xcode:archive:{date_name}/{}", file_name(&bundle)),
                    kind: RuntimeItemKind::Archives,
                    name: format!("Archive · {app_name}"),
                    detail: Some(detail),
                    root: archives_root.clone(),
                    path: bundle,
                    safety: SafetyLevel::Risky,
                    default_selected_override: Some(false),
                });
            }
        } else {
            let detail = archive_bundles
                .first()
                .map(|(date_name, bundle)| archive_detail(bundle, date_name));
            specs.push(FolderSpec {
                id: "xcode:archives".to_owned(),
                kind: RuntimeItemKind::Archives,
                name: "Archives".to_owned(),
                detail,
                root: xcode.clone(),
                path: archives_root,
                safety: SafetyLevel::Risky,
                default_selected_override: Some(false),
            });
        }
    }

    // 4. DeviceSupport — per-OS-version granularity with "Keep latest" helper
    for platform in [
        "iOS DeviceSupport",
        "watchOS DeviceSupport",
        "tvOS DeviceSupport",
        "visionOS DeviceSupport",
    ] {
        let ds_root = xcode.join(platform);
        if !ds_root.is_dir() {
            continue;
        }
        let mut versions = child_dirs(&ds_root);
        if versions.len() > 1 {
            versions.sort_by(|a, b| {
                version_sort_key(&file_name(b)).cmp(&version_sort_key(&file_name(a)))
            });
            let slug = platform.replace(' ', "_").to_ascii_lowercase();
            for (idx, ver_dir) in versions.into_iter().enumerate() {
                let ver_label = file_name(&ver_dir);
                let is_latest = idx == 0;
                specs.push(FolderSpec {
                    id: format!("xcode:{slug}:{ver_label}"),
                    kind: RuntimeItemKind::DeviceSupport,
                    name: format!("{platform} · {ver_label}"),
                    detail: Some(if is_latest {
                        "Latest OS symbols (kept by default)".to_owned()
                    } else {
                        "Older OS symbols (Keep latest)".to_owned()
                    }),
                    root: ds_root.clone(),
                    path: ver_dir,
                    safety: SafetyLevel::Review,
                    default_selected_override: Some(!is_latest),
                });
            }
        } else {
            let id = if platform == "iOS DeviceSupport" {
                "xcode:device_support".to_owned()
            } else {
                format!("xcode:{}", platform.replace(' ', "_").to_ascii_lowercase())
            };
            specs.push(FolderSpec {
                id,
                kind: RuntimeItemKind::DeviceSupport,
                name: platform.to_owned(),
                detail: versions.first().map(|v| file_name(v)),
                root: xcode.clone(),
                path: ds_root,
                safety: SafetyLevel::Review,
                default_selected_override: Some(false),
            });
        }
    }

    // 5. Additional Xcode / Apple dev caches
    let extra_folders: &[(
        &str,
        RuntimeItemKind,
        &str,
        &str,
        PathBuf,
        PathBuf,
        SafetyLevel,
    )] = &[
        (
            "xcode:previews",
            RuntimeItemKind::XcodePreviews,
            "Xcode Previews Simulators",
            "SwiftUI Canvas preview simulator devices",
            xcode.join("UserData").join("Previews"),
            xcode
                .join("UserData")
                .join("Previews")
                .join("Simulator Devices"),
            SafetyLevel::Safe,
        ),
        (
            "xcode:documentation_cache",
            RuntimeItemKind::XcodeCache,
            "Xcode DocumentationCache",
            "Cached Apple developer documentation indexes",
            xcode.clone(),
            xcode.join("DocumentationCache"),
            SafetyLevel::Safe,
        ),
        (
            "xcode:ios_device_logs",
            RuntimeItemKind::XcodeCache,
            "iOS Device Logs",
            "Symbolicated crash logs from connected devices",
            xcode.clone(),
            xcode.join("iOS Device Logs"),
            SafetyLevel::Safe,
        ),
        (
            "xcode:products",
            RuntimeItemKind::XcodeCache,
            "Xcode Products",
            "Intermediate build products",
            xcode.clone(),
            xcode.join("Products"),
            SafetyLevel::Review,
        ),
        (
            "xcode:swiftpm_cache",
            RuntimeItemKind::XcodeCache,
            "Swift Package Manager Cache",
            "Downloaded SwiftPM repositories and artifacts",
            caches.clone(),
            caches.join("org.swift.swiftpm"),
            SafetyLevel::Safe,
        ),
        (
            "xcode:cocoapods_cache",
            RuntimeItemKind::XcodeCache,
            "CocoaPods Cache",
            "Cached CocoaPods pods and specs",
            caches.clone(),
            caches.join("CocoaPods"),
            SafetyLevel::Safe,
        ),
        (
            "xcode:carthage_cache",
            RuntimeItemKind::XcodeCache,
            "Carthage Cache",
            "Cached Carthage frameworks and builds",
            caches.clone(),
            caches.join("org.carthage.CarthageKit"),
            SafetyLevel::Safe,
        ),
    ];
    for (id, kind, name, detail, root, path, safety) in extra_folders {
        if path.is_dir() {
            specs.push(FolderSpec {
                id: (*id).to_owned(),
                kind: *kind,
                name: (*name).to_owned(),
                detail: Some((*detail).to_owned()),
                root: root.clone(),
                path: path.clone(),
                safety: *safety,
                default_selected_override: None,
            });
        }
    }

    let paths: Vec<PathBuf> = specs.iter().map(|spec| spec.path.clone()).collect();
    let sizes = environment.measure_many(&paths);
    for (spec, size) in specs.into_iter().zip(sizes) {
        if size == Some(0) {
            continue;
        }
        let mut item = folder_item(
            &spec.id,
            spec.kind,
            &spec.name,
            spec.detail,
            &spec.path,
            size.unwrap_or(0),
            size.is_none(),
            spec.safety,
        );
        if let Some(default_sel) = spec.default_selected_override {
            item.default_selected = default_sel;
        }
        if (spec.kind == RuntimeItemKind::DerivedData && environment.xcode_running)
            || ((spec.kind == RuntimeItemKind::SimulatorCaches
                || spec.kind == RuntimeItemKind::XcodePreviews)
                && (environment.xcode_running || environment.simulator_running))
        {
            item.in_use = true;
            item.default_selected = false;
        }

        if spec.kind == RuntimeItemKind::XcodePreviews
            && environment.tools.get(Tool::Xcrun).is_some()
        {
            let op = CommandOp::SimctlDeletePreviews;
            item.command = Some(op.preview());
            ops.push((
                spec.id,
                RuntimeOp::Command {
                    op,
                    measure: Some(spec.path),
                    expected_bytes: size.unwrap_or(0),
                },
            ));
        } else {
            ops.push((
                spec.id,
                RuntimeOp::TrashPaths {
                    root: spec.root,
                    paths: vec![spec.path],
                },
            ));
        }
        items.push(item);
    }

    let mut status = RuntimeStatus::Ready;
    if simulator.exists() && environment.tools.get(Tool::Xcrun).is_some() {
        let devices = match environment.run(
            Tool::Xcrun,
            &["simctl", "list", "devices", "-j"],
            XCRUN_PROBE_TIMEOUT,
        ) {
            Some(Ok(result)) if result.success => parse_devices(&result.stdout),
            Some(Err(crate::Error::Busy(_))) => {
                status = RuntimeStatus::TimedOut;
                None
            }
            _ => None,
        };
        if let Some(devices) = &devices {
            if devices.unavailable > 0 {
                let op = CommandOp::SimctlDeleteUnavailable;
                items.push(RuntimeItem {
                    id: "xcode:unavailable_simulators".to_owned(),
                    runtime: RuntimeKind::Xcode,
                    kind: RuntimeItemKind::UnavailableSimulators,
                    name: "unavailable_simulators".to_owned(),
                    detail: None,
                    bytes: devices.unavailable_bytes,
                    measuring: false,
                    shared_bytes: 0,
                    count: Some(devices.unavailable),
                    mtime: None,
                    safety: SafetyLevel::Safe,
                    default_selected: true,
                    command: Some(op.preview()),
                    path: Some(display(simulator.join("Devices"))),
                    requires_daemon: false,
                    in_use: false,
                });
                ops.push((
                    "xcode:unavailable_simulators".to_owned(),
                    RuntimeOp::Command {
                        op,
                        measure: Some(simulator.join("Devices")),
                        expected_bytes: devices.unavailable_bytes,
                    },
                ));
            }
            // Per-simulator erase (wipe app data, keep device) for large available simulators (> 250 MB).
            for sim in &devices.available_devices {
                if sim.bytes < 250 * 1024 * 1024 {
                    continue;
                }
                let erase_op = CommandOp::SimctlEraseDevice {
                    udid: sim.udid.clone(),
                };
                let erase_id = format!("xcode:sim_erase:{}", sim.udid);
                items.push(RuntimeItem {
                    id: erase_id.clone(),
                    runtime: RuntimeKind::Xcode,
                    kind: RuntimeItemKind::SimulatorDevice,
                    name: format!("Erase Simulator · {}", sim.name),
                    detail: Some(format!("{} · wipes apps & data", sim.runtime)),
                    bytes: sim.bytes,
                    measuring: false,
                    shared_bytes: 0,
                    count: None,
                    mtime: None,
                    safety: SafetyLevel::Review,
                    default_selected: false,
                    command: Some(erase_op.preview()),
                    path: sim.data_path.clone(),
                    requires_daemon: false,
                    in_use: sim.booted,
                });
                ops.push((
                    erase_id,
                    RuntimeOp::Command {
                        op: erase_op,
                        measure: sim.data_path.as_ref().map(PathBuf::from),
                        expected_bytes: sim.bytes,
                    },
                ));
                let delete_op = CommandOp::SimctlDeleteDevice {
                    udid: sim.udid.clone(),
                };
                let delete_id = format!("xcode:sim_delete:{}", sim.udid);
                items.push(RuntimeItem {
                    id: delete_id.clone(),
                    runtime: RuntimeKind::Xcode,
                    kind: RuntimeItemKind::SimulatorDevice,
                    name: format!("Delete Simulator · {}", sim.name),
                    detail: Some(format!("{} · removes device completely", sim.runtime)),
                    bytes: sim.bytes,
                    measuring: false,
                    shared_bytes: 0,
                    count: None,
                    mtime: None,
                    safety: SafetyLevel::Risky,
                    default_selected: false,
                    command: Some(delete_op.preview()),
                    path: sim.data_path.clone(),
                    requires_daemon: false,
                    in_use: sim.booted,
                });
                ops.push((
                    delete_id,
                    RuntimeOp::Command {
                        op: delete_op,
                        measure: sim.data_path.as_ref().map(PathBuf::from),
                        expected_bytes: sim.bytes,
                    },
                ));
            }
        }
        if status == RuntimeStatus::Ready
            && let Some(Ok(result)) = environment.run(
                Tool::Xcrun,
                &["simctl", "runtime", "list", "-j"],
                XCRUN_PROBE_TIMEOUT,
            )
            && result.success
            && let Some(runtimes) = parse_runtimes(&result.stdout)
        {
            for runtime in runtimes.into_iter().filter(|runtime| runtime.deletable) {
                let in_use = devices.as_ref().is_some_and(|devices| {
                    devices
                        .runtimes_in_use
                        .contains(&runtime.runtime_identifier)
                });
                let op = CommandOp::SimctlRuntimeDelete {
                    identifier: runtime.identifier.clone(),
                };
                let id = format!("xcode:runtime:{}", runtime.identifier);
                let safety = if in_use {
                    SafetyLevel::Risky
                } else {
                    SafetyLevel::Review
                };
                items.push(RuntimeItem {
                    id: id.clone(),
                    runtime: RuntimeKind::Xcode,
                    kind: RuntimeItemKind::SimulatorRuntime,
                    name: format!(
                        "{} {}",
                        platform_name(&runtime.platform_identifier),
                        runtime.version
                    ),
                    detail: (!runtime.build.is_empty()).then(|| runtime.build.clone()),
                    bytes: runtime.size_bytes,
                    measuring: false,
                    shared_bytes: 0,
                    count: None,
                    mtime: None,
                    safety,
                    default_selected: false,
                    command: Some(op.preview()),
                    path: None,
                    requires_daemon: false,
                    in_use,
                });
                ops.push((
                    id,
                    RuntimeOp::Command {
                        op,
                        measure: None,
                        expected_bytes: runtime.size_bytes,
                    },
                ));
            }
        }
    }
    if items.is_empty() && status == RuntimeStatus::Ready {
        return output;
    }
    output.push_group(
        RuntimeGroup {
            runtime: RuntimeKind::Xcode,
            status,
            location: Some(display(&developer)),
            total_bytes: 0,
            items,
        },
        ops,
    );
    output
}

#[cfg(test)]
mod tests {
    use super::super::runner::ScriptedRunner;
    use super::super::test_support::*;
    use super::super::{RuntimeEnvironment, ToolPaths, probe};
    use super::*;

    const DEVICES: &str = r#"{"devices":{
      "com.apple.CoreSimulator.SimRuntime.iOS-17-5":[
        {"udid":"A","isAvailable":true,"name":"iPhone 15","dataPathSize":1000},
        {"udid":"B","isAvailable":false,"availabilityError":"runtime profile not found","name":"iPhone 14","dataPathSize":5000}
      ],
      "com.apple.CoreSimulator.SimRuntime.iOS-16-4":[
        {"udid":"C","isAvailable":false,"name":"iPhone 13","dataPathSize":7000}
      ]}}"#;

    const RUNTIMES: &str = r#"{
      "0B5A4C4E-1C3B-4E9B-9C1A-2D3E4F5A6B7C":{"identifier":"0B5A4C4E-1C3B-4E9B-9C1A-2D3E4F5A6B7C","runtimeIdentifier":"com.apple.CoreSimulator.SimRuntime.iOS-17-5","version":"17.5","build":"21F79","platformIdentifier":"com.apple.platform.iphonesimulator","sizeBytes":7500000000,"deletable":true,"state":"Ready"},
      "1C6B5D5F-2D4C-4FAC-8D2B-3E4F5A6B7C8D":{"identifier":"1C6B5D5F-2D4C-4FAC-8D2B-3E4F5A6B7C8D","runtimeIdentifier":"com.apple.CoreSimulator.SimRuntime.watchOS-10-2","version":"10.2","build":"21S364","platformIdentifier":"com.apple.platform.watchsimulator","sizeBytes":4000000000,"deletable":true},
      "not-a-uuid":{"identifier":"; rm -rf /","sizeBytes":1,"deletable":true}
    }"#;

    #[test]
    fn simctl_golden_output() {
        let devices = parse_devices(DEVICES).expect("devices");
        assert_eq!(devices.unavailable, 2);
        assert_eq!(devices.unavailable_bytes, 12_000);
        assert!(
            devices
                .runtimes_in_use
                .contains("com.apple.CoreSimulator.SimRuntime.iOS-17-5")
        );
        let runtimes = parse_runtimes(RUNTIMES).expect("runtimes");
        assert_eq!(runtimes.len(), 2);
    }

    #[test]
    fn xcode_probe_lists_folders_simulators_and_runtimes() {
        let dir = TempDir::new("xcode");
        let developer = dir.path().join("Library/Developer");
        write_file(&developer.join("Xcode/DerivedData/App-abc/Build/x.o"), 4096);
        write_file(
            &developer.join("Xcode/Archives/2026-01-01/App.xcarchive/Info.plist"),
            4096,
        );
        std::fs::create_dir_all(developer.join("CoreSimulator/Devices")).unwrap();
        let runner = ScriptedRunner::new(vec![
            ("xcrun|simctl list devices -j", ScriptedRunner::ok(DEVICES)),
            ("xcrun|simctl runtime list -j", ScriptedRunner::ok(RUNTIMES)),
        ]);
        let mut env = RuntimeEnvironment::for_test(PlatformKind::Macos, dir.path(), runner);
        env.tools = ToolPaths::default().with(Tool::Xcrun, "/usr/bin/xcrun");
        let result = probe(&env);
        let derived = result.item("xcode:derived_data").expect("derived data");
        assert_eq!(derived.safety, SafetyLevel::Safe);
        let archives = result.item("xcode:archives").expect("archives");
        assert_eq!(archives.safety, SafetyLevel::Risky);
        assert!(!archives.default_selected);
        let unavailable = result
            .item("xcode:unavailable_simulators")
            .expect("unavailable");
        assert_eq!(unavailable.count, Some(2));
        let ios = result
            .item("xcode:runtime:0B5A4C4E-1C3B-4E9B-9C1A-2D3E4F5A6B7C")
            .expect("ios runtime");
        assert_eq!(ios.name, "iOS 17.5");
        assert!(ios.in_use);
        assert_eq!(ios.safety, SafetyLevel::Risky);
        let watch = result
            .item("xcode:runtime:1C6B5D5F-2D4C-4FAC-8D2B-3E4F5A6B7C8D")
            .expect("watch runtime");
        assert_eq!(watch.safety, SafetyLevel::Review);
    }

    #[test]
    fn xcode_granularity_expands_derived_data_device_support_previews_and_caches() {
        let dir = TempDir::new("xcode-granular");
        let dev = dir.path().join("Library/Developer/Xcode");
        write_file(&dev.join("DerivedData/Alpha-abcdefghijkl/Build/a.o"), 8192);
        write_file(&dev.join("DerivedData/Beta-mnopqrstuvwx/Build/b.o"), 8192);
        write_file(&dev.join("iOS DeviceSupport/17.5 (21F79)/Symbols"), 4096);
        write_file(&dev.join("iOS DeviceSupport/18.2 (22C150)/Symbols"), 4096);
        write_file(
            &dev.join("UserData/Previews/Simulator Devices/preview.bin"),
            4096,
        );
        write_file(
            &dir.path().join("Library/Caches/org.swift.swiftpm/repo"),
            4096,
        );
        write_file(&dir.path().join("Library/Caches/CocoaPods/pod"), 4096);

        let mut env = RuntimeEnvironment::for_test(
            PlatformKind::Macos,
            dir.path(),
            ScriptedRunner::new(Vec::new()),
        );
        env.tools = ToolPaths::default().with(Tool::Xcrun, "/usr/bin/xcrun");
        let result = probe(&env);

        assert!(
            result
                .item("xcode:derived_data:Alpha-abcdefghijkl")
                .is_some()
        );
        assert!(
            result
                .item("xcode:derived_data:Beta-mnopqrstuvwx")
                .is_some()
        );

        let latest_ds = result
            .item("xcode:ios_devicesupport:18.2 (22C150)")
            .expect("latest device support");
        let older_ds = result
            .item("xcode:ios_devicesupport:17.5 (21F79)")
            .expect("older device support");
        assert!(!latest_ds.default_selected);
        assert!(older_ds.default_selected);

        let previews = result.item("xcode:previews").expect("previews");
        assert_eq!(
            previews.command.as_deref(),
            Some(&["xcrun", "simctl", "--set", "previews", "delete", "all"].map(str::to_owned)[..])
        );
        assert!(result.item("xcode:swiftpm_cache").is_some());
        assert!(result.item("xcode:cocoapods_cache").is_some());
    }

    #[test]
    fn xcode_is_skipped_off_macos() {
        let dir = TempDir::new("xcode-linux");
        write_file(
            &dir.path().join("Library/Developer/Xcode/DerivedData/x"),
            4096,
        );
        let env = RuntimeEnvironment::for_test(
            PlatformKind::Linux,
            dir.path(),
            ScriptedRunner::new(Vec::new()),
        );
        assert!(probe(&env).item("xcode:derived_data").is_none());
    }
}
