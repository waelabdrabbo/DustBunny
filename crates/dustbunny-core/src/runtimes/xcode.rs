//! Xcode: unavailable simulators, simulator runtimes, and the per-user
//! developer folders Xcode rebuilds on demand.

use super::{
    CommandOp, ProbeOutput, RuntimeEnvironment, RuntimeGroup, RuntimeItem, RuntimeItemKind,
    RuntimeKind, RuntimeOp, RuntimeStatus, Tool, XCRUN_PROBE_TIMEOUT, display, mtime_secs,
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

pub(crate) struct Devices {
    pub unavailable: u64,
    pub unavailable_bytes: u64,
    pub runtimes_in_use: HashSet<String>,
}

pub(crate) fn parse_devices(text: &str) -> Option<Devices> {
    let list: DeviceList = serde_json::from_str(text).ok()?;
    let mut devices = Devices {
        unavailable: 0,
        unavailable_bytes: 0,
        runtimes_in_use: HashSet::new(),
    };
    for (runtime, entries) in &list.devices {
        for device in entries {
            if device.is_available {
                devices.runtimes_in_use.insert(runtime.clone());
                continue;
            }
            devices.unavailable += 1;
            let bytes = device.data_path_size.unwrap_or_else(|| {
                device
                    .data_path
                    .as_deref()
                    .map(|path| super::tree_allocated(Path::new(path)))
                    .unwrap_or(0)
            });
            devices.unavailable_bytes = devices.unavailable_bytes.saturating_add(bytes);
        }
    }
    Some(devices)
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

fn folder_item(
    id: &str,
    kind: RuntimeItemKind,
    name: &str,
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
        detail: None,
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
    let mut items = Vec::new();
    let mut ops = Vec::new();

    let mut folders: Vec<(String, RuntimeItemKind, &str, PathBuf, PathBuf, SafetyLevel)> = vec![
        (
            "xcode:derived_data".to_owned(),
            RuntimeItemKind::DerivedData,
            "DerivedData",
            xcode.clone(),
            xcode.join("DerivedData"),
            SafetyLevel::Safe,
        ),
        (
            "xcode:simulator_caches".to_owned(),
            RuntimeItemKind::SimulatorCaches,
            "CoreSimulator Caches",
            simulator.clone(),
            simulator.join("Caches"),
            SafetyLevel::Safe,
        ),
        (
            "xcode:archives".to_owned(),
            RuntimeItemKind::Archives,
            "Archives",
            xcode.clone(),
            xcode.join("Archives"),
            SafetyLevel::Risky,
        ),
    ];
    for platform in [
        "iOS DeviceSupport",
        "watchOS DeviceSupport",
        "tvOS DeviceSupport",
        "visionOS DeviceSupport",
    ] {
        let id = if platform == "iOS DeviceSupport" {
            "xcode:device_support".to_owned()
        } else {
            format!("xcode:{}", platform.replace(' ', "_").to_ascii_lowercase())
        };
        folders.push((
            id,
            RuntimeItemKind::DeviceSupport,
            platform,
            xcode.clone(),
            xcode.join(platform),
            SafetyLevel::Review,
        ));
    }
    folders.retain(|folder| folder.4.is_dir());
    let paths: Vec<PathBuf> = folders.iter().map(|folder| folder.4.clone()).collect();
    let sizes = environment.measure_many(&paths);
    for ((id, kind, name, root, path, safety), size) in folders.into_iter().zip(sizes) {
        if size == Some(0) {
            continue;
        }
        let mut item = folder_item(
            &id,
            kind,
            name,
            &path,
            size.unwrap_or(0),
            size.is_none(),
            safety,
        );
        if (kind == RuntimeItemKind::DerivedData && environment.xcode_running)
            || (kind == RuntimeItemKind::SimulatorCaches
                && (environment.xcode_running || environment.simulator_running))
        {
            item.in_use = true;
            item.default_selected = false;
        }
        items.push(item);
        ops.push((
            id,
            RuntimeOp::TrashPaths {
                root,
                paths: vec![path],
            },
        ));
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
        if let Some(devices) = &devices
            && devices.unavailable > 0
        {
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
