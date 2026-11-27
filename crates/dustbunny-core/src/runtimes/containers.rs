//! Container engines and host VM runtimes: Docker, Podman, OrbStack, Colima,
//! Lima, Rancher Desktop, and WSL2/VHDX. Supports aggregate prunes (including
//! dangling-only vs all-unused images), per-item deletion of unused images,
//! stopped containers, and dangling volumes, plus host VM disk bloat detection
//! and compaction commands (`fstrim` / `Optimize-VHD`).

use super::{
    CommandOp, PROBE_TIMEOUT, ProbeOutput, PruneTarget, RuntimeEnvironment, RuntimeGroup,
    RuntimeItem, RuntimeItemKind, RuntimeKind, RuntimeOp, RuntimeStatus, Tool, child_dirs, display,
    file_name, mtime_secs,
};
use crate::cleanup::SafetyLevel;
use crate::cleanup_env::PlatformKind;
use crate::error::Error;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DfRow {
    pub target: PruneTarget,
    pub total: u64,
    pub active: u64,
    pub reclaimable: u64,
    pub total_size: u64,
}

/// Parse a human size as Docker and Podman print it (`1.2GB`, `512 kB`,
/// `3.4GiB`, optionally followed by a percentage).
pub(crate) fn parse_size(text: &str) -> Option<u64> {
    let text = text.split('(').next()?.trim();
    let split = text
        .find(|ch: char| !(ch.is_ascii_digit() || ch == '.'))
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let value: f64 = number.trim().parse().ok()?;
    let multiplier: f64 = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1.0,
        "kb" | "k" => 1e3,
        "mb" | "m" => 1e6,
        "gb" | "g" => 1e9,
        "tb" | "t" => 1e12,
        "pb" => 1e15,
        "kib" => 1024.0,
        "mib" => 1024.0 * 1024.0,
        "gib" => 1024.0 * 1024.0 * 1024.0,
        "tib" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    let bytes = value * multiplier;
    (bytes.is_finite() && bytes >= 0.0).then(|| bytes.round() as u64)
}

fn number(value: &serde_json::Value) -> Option<u64> {
    match value {
        serde_json::Value::Number(number) => number.as_u64(),
        serde_json::Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

fn target_for(kind: &str) -> Option<PruneTarget> {
    match kind.trim().to_ascii_lowercase().as_str() {
        "images" => Some(PruneTarget::Images),
        "containers" => Some(PruneTarget::Containers),
        "local volumes" | "volumes" => Some(PruneTarget::Volumes),
        "build cache" => Some(PruneTarget::BuildCache),
        _ => None,
    }
}

/// Parse `system df` JSON: Docker prints one object per line, Podman prints
/// an array.
pub(crate) fn parse_df(text: &str) -> Option<Vec<DfRow>> {
    let trimmed = text.trim();
    let values: Vec<serde_json::Value> = if trimmed.starts_with('[') {
        serde_json::from_str(trimmed).ok()?
    } else {
        trimmed
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(serde_json::from_str)
            .collect::<std::result::Result<_, _>>()
            .ok()?
    };
    let rows = values
        .iter()
        .filter_map(|value| {
            let target = target_for(value.get("Type")?.as_str()?)?;
            let reclaimable = value
                .get("RawReclaimable")
                .and_then(number)
                .or_else(|| value.get("Reclaimable")?.as_str().and_then(parse_size))?;
            let total_size = value
                .get("RawSize")
                .and_then(number)
                .or_else(|| {
                    value
                        .get("Size")
                        .and_then(|v| v.as_str())
                        .and_then(parse_size)
                })
                .unwrap_or(reclaimable);
            let total = value
                .get("TotalCount")
                .or_else(|| value.get("Total"))
                .and_then(number)
                .unwrap_or(0);
            let active = value.get("Active").and_then(number).unwrap_or(0);
            Some(DfRow {
                target,
                total,
                active,
                reclaimable,
                total_size,
            })
        })
        .collect();
    Some(rows)
}

/// `Total reclaimed space: 1.2GB` from a prune command's output.
pub(crate) fn parse_reclaimed(text: &str) -> Option<u64> {
    text.lines().find_map(|line| {
        let lower = line.to_ascii_lowercase();
        let idx = lower.find("reclaimed space:")?;
        parse_size(&line[idx + "reclaimed space:".len()..])
    })
}

fn parse_major_version(text: &str) -> Option<u32> {
    let trimmed = text.trim().trim_start_matches('v');
    let major = trimmed.split('.').next()?;
    major.parse::<u32>().ok()
}

fn docker_supports_volume_prune_all(environment: &RuntimeEnvironment) -> bool {
    let Some(Ok(output)) = environment.run(
        Tool::Docker,
        &["version", "--format", "{{.Server.Version}}"],
        PROBE_TIMEOUT,
    ) else {
        return true;
    };
    if !output.success {
        return true;
    }
    parse_major_version(&output.stdout).is_none_or(|major| major >= 23)
}

fn looks_like_daemon_stopped(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "cannot connect",
        "is the docker daemon running",
        "connection refused",
        "not running",
        "no such file or directory",
        "cannot find the file",
        "dial unix",
        "pipe",
        "podman machine",
        "unable to connect",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn is_valid_container_ref(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && !value.starts_with('-')
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:/-".contains(&b))
}

fn item_kind(target: PruneTarget) -> RuntimeItemKind {
    match target {
        PruneTarget::BuildCache => RuntimeItemKind::BuildCache,
        PruneTarget::Images => RuntimeItemKind::Images,
        PruneTarget::DanglingImages => RuntimeItemKind::DanglingImages,
        PruneTarget::Containers => RuntimeItemKind::Containers,
        PruneTarget::Volumes => RuntimeItemKind::Volumes,
    }
}

fn safety(target: PruneTarget) -> SafetyLevel {
    match target {
        PruneTarget::BuildCache | PruneTarget::DanglingImages => SafetyLevel::Safe,
        PruneTarget::Images | PruneTarget::Containers => SafetyLevel::Review,
        PruneTarget::Volumes => SafetyLevel::Risky,
    }
}

fn target_slug(target: PruneTarget) -> &'static str {
    match target {
        PruneTarget::BuildCache => "build_cache",
        PruneTarget::Images => "images",
        PruneTarget::DanglingImages => "dangling_images",
        PruneTarget::Containers => "containers",
        PruneTarget::Volumes => "volumes",
    }
}

fn parse_ndjson_objects(text: &str) -> Vec<serde_json::Value> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if trimmed.starts_with('[') {
        return serde_json::from_str(trimmed).unwrap_or_default();
    }
    trimmed
        .lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .collect()
}

fn probe_granular_container_items(
    environment: &RuntimeEnvironment,
    tool: Tool,
    runtime: RuntimeKind,
    prefix: &str,
    items: &mut Vec<RuntimeItem>,
    ops: &mut Vec<(String, RuntimeOp)>,
) {
    // Active image references currently used by containers.
    let active_images: HashSet<String> = environment
        .run(tool, &["ps", "-a", "--format", "{{.Image}}"], PROBE_TIMEOUT)
        .and_then(|res| res.ok())
        .filter(|res| res.success)
        .map(|res| {
            res.stdout
                .lines()
                .map(|l| l.trim().to_owned())
                .filter(|l| !l.is_empty())
                .collect()
        })
        .unwrap_or_default();

    // Individual unused / dangling images.
    let mut dangling_count = 0u64;
    let mut dangling_bytes = 0u64;
    if let Some(Ok(out)) =
        environment.run(tool, &["images", "--format", "{{json .}}"], PROBE_TIMEOUT)
        && out.success
    {
        let mut seen_ids = HashSet::new();
        for obj in parse_ndjson_objects(&out.stdout) {
            let id_raw = obj
                .get("ID")
                .or_else(|| obj.get("Id"))
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .trim();
            if !is_valid_container_ref(id_raw) || !seen_ids.insert(id_raw.to_owned()) {
                continue;
            }
            let repo = obj
                .get("Repository")
                .and_then(|v| v.as_str())
                .unwrap_or("<none>");
            let tag = obj.get("Tag").and_then(|v| v.as_str()).unwrap_or("<none>");
            let full_ref = format!("{repo}:{tag}");
            let is_dangling = repo == "<none>" || tag == "<none>";
            let in_use = active_images.contains(&full_ref) || active_images.contains(id_raw);
            let bytes = obj
                .get("Size")
                .and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(parse_size)))
                .unwrap_or(0);
            if is_dangling && !in_use {
                dangling_count += 1;
                dangling_bytes = dangling_bytes.saturating_add(bytes);
            }
            if in_use || bytes == 0 {
                continue;
            }
            let op = CommandOp::EngineRemoveImage {
                tool,
                id: id_raw.to_owned(),
            };
            let item_id = format!("{prefix}:image:{id_raw}");
            let display_name = if is_dangling {
                format!("Dangling image ({id_raw})")
            } else {
                full_ref
            };
            items.push(RuntimeItem {
                id: item_id.clone(),
                runtime,
                kind: RuntimeItemKind::ImageItem,
                name: display_name,
                detail: Some(if is_dangling {
                    format!("Dangling image · {id_raw}")
                } else {
                    format!("Unused image · {id_raw}")
                }),
                bytes,
                measuring: false,
                shared_bytes: 0,
                count: None,
                mtime: None,
                safety: if is_dangling {
                    SafetyLevel::Safe
                } else {
                    SafetyLevel::Review
                },
                default_selected: false,
                command: Some(op.preview()),
                path: None,
                requires_daemon: true,
                in_use: false,
            });
            ops.push((
                item_id,
                RuntimeOp::Command {
                    op,
                    measure: None,
                    expected_bytes: bytes,
                },
            ));
        }
    }

    if dangling_count > 0 && dangling_bytes > 0 {
        let op = CommandOp::EnginePrune {
            tool,
            target: PruneTarget::DanglingImages,
            all_volumes: false,
        };
        let item_id = format!("{prefix}:dangling_images");
        items.push(RuntimeItem {
            id: item_id.clone(),
            runtime,
            kind: RuntimeItemKind::DanglingImages,
            name: "dangling_images".to_owned(),
            detail: Some("Untagged layers only (keeps tagged unused images)".to_owned()),
            bytes: dangling_bytes,
            measuring: false,
            shared_bytes: 0,
            count: Some(dangling_count),
            mtime: None,
            safety: SafetyLevel::Safe,
            default_selected: false,
            command: Some(op.preview()),
            path: None,
            requires_daemon: true,
            in_use: false,
        });
        ops.push((
            item_id,
            RuntimeOp::Command {
                op,
                measure: None,
                expected_bytes: dangling_bytes,
            },
        ));
    }

    // Individual stopped containers.
    if let Some(Ok(out)) = environment.run(
        tool,
        &[
            "ps",
            "-a",
            "--filter",
            "status=exited",
            "--format",
            "{{json .}}",
        ],
        PROBE_TIMEOUT,
    ) && out.success
    {
        for obj in parse_ndjson_objects(&out.stdout) {
            let id_raw = obj
                .get("ID")
                .or_else(|| obj.get("Id"))
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .trim();
            if !is_valid_container_ref(id_raw) {
                continue;
            }
            let names = obj.get("Names").and_then(|v| v.as_str()).unwrap_or(id_raw);
            let image = obj.get("Image").and_then(|v| v.as_str()).unwrap_or("");
            let size_str = obj.get("Size").and_then(|v| v.as_str()).unwrap_or("0B");
            let bytes = parse_size(size_str).unwrap_or(0);
            let op = CommandOp::EngineRemoveContainer {
                tool,
                id: id_raw.to_owned(),
            };
            let item_id = format!("{prefix}:container:{id_raw}");
            items.push(RuntimeItem {
                id: item_id.clone(),
                runtime,
                kind: RuntimeItemKind::ContainerItem,
                name: names.to_owned(),
                detail: Some(format!("Stopped container ({image})")),
                bytes,
                measuring: false,
                shared_bytes: 0,
                count: None,
                mtime: None,
                safety: SafetyLevel::Review,
                default_selected: false,
                command: Some(op.preview()),
                path: None,
                requires_daemon: true,
                in_use: false,
            });
            ops.push((
                item_id,
                RuntimeOp::Command {
                    op,
                    measure: None,
                    expected_bytes: bytes,
                },
            ));
        }
    }

    // Individual dangling volumes.
    if let Some(Ok(out)) = environment.run(
        tool,
        &[
            "volume",
            "ls",
            "--filter",
            "dangling=true",
            "--format",
            "{{json .}}",
        ],
        PROBE_TIMEOUT,
    ) && out.success
    {
        for obj in parse_ndjson_objects(&out.stdout) {
            let name = obj
                .get("Name")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .trim();
            if !is_valid_container_ref(name) {
                continue;
            }
            let driver = obj
                .get("Driver")
                .and_then(|v| v.as_str())
                .unwrap_or("local");
            let op = CommandOp::EngineRemoveVolume {
                tool,
                name: name.to_owned(),
            };
            let item_id = format!("{prefix}:volume:{name}");
            items.push(RuntimeItem {
                id: item_id.clone(),
                runtime,
                kind: RuntimeItemKind::VolumeItem,
                name: name.to_owned(),
                detail: Some(format!("Unused volume ({driver})")),
                bytes: 0,
                measuring: false,
                shared_bytes: 0,
                count: None,
                mtime: None,
                safety: SafetyLevel::Risky,
                default_selected: false,
                command: Some(op.preview()),
                path: None,
                requires_daemon: true,
                in_use: false,
            });
            ops.push((
                item_id,
                RuntimeOp::Command {
                    op,
                    measure: None,
                    expected_bytes: 0,
                },
            ));
        }
    }
}

fn probe_engine(environment: &RuntimeEnvironment, tool: Tool, runtime: RuntimeKind) -> ProbeOutput {
    let mut output = ProbeOutput::default();
    let Some(program) = environment.tools.get(tool) else {
        return output;
    };
    let location = Some(display(program));
    let format = match tool {
        Tool::Podman => "json",
        _ => "{{json .}}",
    };
    let status_group = |status| RuntimeGroup {
        runtime,
        status,
        location: location.clone(),
        total_bytes: 0,
        items: Vec::new(),
    };
    let outcome = environment.run(tool, &["system", "df", "--format", format], PROBE_TIMEOUT);
    let rows = match outcome {
        None => return output,
        Some(Err(Error::Busy(_))) => {
            output.push_group(status_group(RuntimeStatus::TimedOut), Vec::new());
            return output;
        }
        Some(Err(_)) => {
            output.push_group(status_group(RuntimeStatus::Failed), Vec::new());
            return output;
        }
        Some(Ok(result)) if !result.success => {
            let status = if looks_like_daemon_stopped(&result.combined()) {
                RuntimeStatus::DaemonStopped
            } else {
                RuntimeStatus::Failed
            };
            output.push_group(status_group(status), Vec::new());
            return output;
        }
        Some(Ok(result)) => match parse_df(&result.stdout) {
            Some(rows) => rows,
            None => {
                output.push_group(status_group(RuntimeStatus::Failed), Vec::new());
                return output;
            }
        },
    };
    let all_volumes = if tool == Tool::Docker
        && rows
            .iter()
            .any(|row| row.target == PruneTarget::Volumes && row.reclaimable > 0)
    {
        docker_supports_volume_prune_all(environment)
    } else {
        false
    };
    let prefix = match runtime {
        RuntimeKind::Podman => "podman",
        _ => "docker",
    };
    let mut items = Vec::new();
    let mut ops = Vec::new();
    let mut aggregate_total = 0u64;
    let mut in_vm_used = 0u64;

    for row in &rows {
        in_vm_used = in_vm_used.saturating_add(row.total_size);
        if row.reclaimable == 0 {
            continue;
        }
        if tool == Tool::Podman && row.target == PruneTarget::BuildCache {
            continue;
        }
        aggregate_total = aggregate_total.saturating_add(row.reclaimable);
        let op = CommandOp::EnginePrune {
            tool,
            target: row.target,
            all_volumes: tool == Tool::Docker && row.target == PruneTarget::Volumes && all_volumes,
        };
        let id = format!("{prefix}:{}", target_slug(row.target));
        let count = match row.target {
            PruneTarget::BuildCache => row.total,
            _ => row.total.saturating_sub(row.active),
        };
        let safety = safety(row.target);
        items.push(RuntimeItem {
            id: id.clone(),
            runtime,
            kind: item_kind(row.target),
            name: target_slug(row.target).to_owned(),
            detail: None,
            bytes: row.reclaimable,
            measuring: false,
            shared_bytes: 0,
            count: (count > 0).then_some(count),
            mtime: None,
            safety,
            default_selected: safety == SafetyLevel::Safe,
            command: Some(op.preview()),
            path: None,
            requires_daemon: true,
            in_use: false,
        });
        ops.push((
            id,
            RuntimeOp::Command {
                op,
                measure: None,
                expected_bytes: row.reclaimable,
            },
        ));
    }

    // Surface Docker Desktop host VM disk bloat (`Docker.raw` / `docker_data.vhdx`) vs in-VM usage.
    if tool == Tool::Docker
        && let Some(home) = environment.home.as_deref()
    {
        let vm_disk = match environment.platform {
            PlatformKind::Macos => {
                home.join("Library/Containers/com.docker.docker/Data/vms/0/data/Docker.raw")
            }
            PlatformKind::Windows => environment
                .data_local_dir
                .as_deref()
                .map(|l| l.join("Docker/wsl/disk/docker_data.vhdx"))
                .unwrap_or_else(|| home.join("AppData/Local/Docker/wsl/disk/docker_data.vhdx")),
            PlatformKind::Linux => PathBuf::new(),
        };
        if vm_disk.is_file() {
            let host_bytes = file_allocated(&vm_disk);
            let bloat = host_bytes.saturating_sub(in_vm_used);
            if host_bytes > 0 {
                let op = if environment.platform == PlatformKind::Windows {
                    Some(CommandOp::WslOptimizeVhd {
                        vhdx_path: display(&vm_disk),
                    })
                } else {
                    None
                };
                let id = "docker:vm_disk".to_owned();
                items.push(RuntimeItem {
                    id: id.clone(),
                    runtime: RuntimeKind::Docker,
                    kind: RuntimeItemKind::VmDisk,
                    name: format!("Docker VM Disk ({})", file_name(&vm_disk)),
                    detail: Some(format!(
                        "Host disk {} · in-VM {} · est. bloat {}",
                        crate::format_bytes(host_bytes),
                        crate::format_bytes(in_vm_used),
                        crate::format_bytes(bloat),
                    )),
                    bytes: bloat,
                    measuring: false,
                    shared_bytes: 0,
                    count: None,
                    mtime: mtime_secs(&vm_disk),
                    safety: SafetyLevel::Review,
                    default_selected: false,
                    command: op.as_ref().map(CommandOp::preview),
                    path: Some(display(&vm_disk)),
                    requires_daemon: false,
                    in_use: false,
                });
                if let Some(op) = op {
                    ops.push((
                        id,
                        RuntimeOp::Command {
                            op,
                            measure: Some(vm_disk),
                            expected_bytes: bloat,
                        },
                    ));
                }
            }
        }
    }

    probe_granular_container_items(environment, tool, runtime, prefix, &mut items, &mut ops);

    output.push_group(
        RuntimeGroup {
            runtime,
            status: RuntimeStatus::Ready,
            location,
            total_bytes: aggregate_total,
            items,
        },
        ops,
    );
    output
}

pub(crate) fn probe_docker(environment: &RuntimeEnvironment) -> ProbeOutput {
    probe_engine(environment, Tool::Docker, RuntimeKind::Docker)
}

pub(crate) fn probe_podman(environment: &RuntimeEnvironment) -> ProbeOutput {
    probe_engine(environment, Tool::Podman, RuntimeKind::Podman)
}

/// Detect first-class container VM engines (OrbStack, Colima, Lima, Rancher
/// Desktop, and WSL2/VHDX) and surface host VM disk sizes & compaction actions.
pub(crate) fn probe_container_vms(environment: &RuntimeEnvironment) -> ProbeOutput {
    let mut output = ProbeOutput::default();
    let Some(home) = environment.home.as_deref() else {
        return output;
    };

    // OrbStack (macOS)
    if environment.platform == PlatformKind::Macos {
        let orb_data = home.join("Library/Group Containers/HUAQ24HBR6.dev.orbstack/data/data.img");
        if orb_data.is_file() {
            let bytes = file_allocated(&orb_data);
            if bytes > 0 {
                let id = "orbstack:vm_disk".to_owned();
                let item = RuntimeItem {
                    id: id.clone(),
                    runtime: RuntimeKind::OrbStack,
                    kind: RuntimeItemKind::VmDisk,
                    name: "OrbStack VM Disk (data.img)".to_owned(),
                    detail: Some(
                        "OrbStack manages sparse disk compaction automatically; inspect or prune images to shrink."
                            .to_owned(),
                    ),
                    bytes,
                    measuring: false,
                    shared_bytes: 0,
                    count: None,
                    mtime: mtime_secs(&orb_data),
                    safety: SafetyLevel::Review,
                    default_selected: false,
                    command: None,
                    path: Some(display(&orb_data)),
                    requires_daemon: false,
                    in_use: false,
                };
                output.push_group(
                    RuntimeGroup {
                        runtime: RuntimeKind::OrbStack,
                        status: RuntimeStatus::Ready,
                        location: orb_data.parent().map(display),
                        total_bytes: bytes,
                        items: vec![item],
                    },
                    Vec::new(),
                );
            }
        }
    }

    // Colima (`~/.colima/_lima/*/diffdisk`)
    let colima_root = home.join(".colima");
    if colima_root.is_dir() {
        let mut items = Vec::new();
        let mut ops = Vec::new();
        for inst in child_dirs(&colima_root.join("_lima")) {
            let disk = inst.join("diffdisk");
            if !disk.is_file() {
                continue;
            }
            let bytes = file_allocated(&disk);
            if bytes == 0 {
                continue;
            }
            let inst_name = file_name(&inst);
            let id = format!("colima:vm:{inst_name}");
            let has_cli = environment.tools.get(Tool::Colima).is_some();
            let op = has_cli.then_some(CommandOp::ColimaCompact);
            items.push(RuntimeItem {
                id: id.clone(),
                runtime: RuntimeKind::Colima,
                kind: RuntimeItemKind::VmDisk,
                name: format!("Colima VM ({inst_name})"),
                detail: Some("Run fstrim inside Colima VM to compact sparse host disk".to_owned()),
                bytes,
                measuring: false,
                shared_bytes: 0,
                count: None,
                mtime: mtime_secs(&disk),
                safety: SafetyLevel::Safe,
                default_selected: false,
                command: op.as_ref().map(CommandOp::preview),
                path: Some(display(&disk)),
                requires_daemon: true,
                in_use: false,
            });
            if let Some(op) = op {
                ops.push((
                    id,
                    RuntimeOp::Command {
                        op,
                        measure: Some(disk),
                        expected_bytes: 0,
                    },
                ));
            }
        }
        if !items.is_empty() {
            output.push_group(
                RuntimeGroup {
                    runtime: RuntimeKind::Colima,
                    status: RuntimeStatus::Ready,
                    location: Some(display(&colima_root)),
                    total_bytes: 0,
                    items,
                },
                ops,
            );
        }
    }

    // Lima (`~/.lima/*/diffdisk`)
    let lima_root = home.join(".lima");
    if lima_root.is_dir() {
        let mut items = Vec::new();
        let mut ops = Vec::new();
        for inst in child_dirs(&lima_root) {
            let disk = inst.join("diffdisk");
            if !disk.is_file() {
                continue;
            }
            let bytes = file_allocated(&disk);
            if bytes == 0 {
                continue;
            }
            let inst_name = file_name(&inst);
            if !is_valid_container_ref(&inst_name) {
                continue;
            }
            let id = format!("lima:vm:{inst_name}");
            let has_cli = environment.tools.get(Tool::Limactl).is_some();
            let op = has_cli.then(|| CommandOp::LimaCompact {
                instance: inst_name.clone(),
            });
            items.push(RuntimeItem {
                id: id.clone(),
                runtime: RuntimeKind::Lima,
                kind: RuntimeItemKind::VmDisk,
                name: format!("Lima VM ({inst_name})"),
                detail: Some("Compact sparse Lima VM disk via fstrim".to_owned()),
                bytes,
                measuring: false,
                shared_bytes: 0,
                count: None,
                mtime: mtime_secs(&disk),
                safety: SafetyLevel::Safe,
                default_selected: false,
                command: op.as_ref().map(CommandOp::preview),
                path: Some(display(&disk)),
                requires_daemon: true,
                in_use: false,
            });
            if let Some(op) = op {
                ops.push((
                    id,
                    RuntimeOp::Command {
                        op,
                        measure: Some(disk),
                        expected_bytes: 0,
                    },
                ));
            }
        }
        if !items.is_empty() {
            output.push_group(
                RuntimeGroup {
                    runtime: RuntimeKind::Lima,
                    status: RuntimeStatus::Ready,
                    location: Some(display(&lima_root)),
                    total_bytes: 0,
                    items,
                },
                ops,
            );
        }
    }

    // Rancher Desktop (`~/Library/Application Support/rancher-desktop/lima/*/diffdisk`)
    let rancher_root = match environment.platform {
        PlatformKind::Macos => home.join("Library/Application Support/rancher-desktop/lima"),
        PlatformKind::Linux => home.join(".local/share/rancher-desktop/lima"),
        PlatformKind::Windows => environment
            .data_local_dir
            .as_deref()
            .map(|l| l.join("rancher-desktop/lima"))
            .unwrap_or_else(|| home.join("AppData/Local/rancher-desktop/lima")),
    };
    if rancher_root.is_dir() {
        let mut items = Vec::new();
        for inst in child_dirs(&rancher_root) {
            let disk = inst.join("diffdisk");
            if !disk.is_file() {
                continue;
            }
            let bytes = file_allocated(&disk);
            if bytes == 0 {
                continue;
            }
            let inst_name = file_name(&inst);
            items.push(RuntimeItem {
                id: format!("rancher:vm:{inst_name}"),
                runtime: RuntimeKind::RancherDesktop,
                kind: RuntimeItemKind::VmDisk,
                name: format!("Rancher Desktop VM ({inst_name})"),
                detail: Some("Host VM sparse disk image".to_owned()),
                bytes,
                measuring: false,
                shared_bytes: 0,
                count: None,
                mtime: mtime_secs(&disk),
                safety: SafetyLevel::Review,
                default_selected: false,
                command: None,
                path: Some(display(&disk)),
                requires_daemon: false,
                in_use: false,
            });
        }
        if !items.is_empty() {
            output.push_group(
                RuntimeGroup {
                    runtime: RuntimeKind::RancherDesktop,
                    status: RuntimeStatus::Ready,
                    location: Some(display(&rancher_root)),
                    total_bytes: 0,
                    items,
                },
                Vec::new(),
            );
        }
    }

    // WSL2 / VHDX virtual disks (Windows)
    if environment.platform == PlatformKind::Windows
        && let Some(local) = environment.data_local_dir.as_deref()
    {
        let mut items = Vec::new();
        let mut ops = Vec::new();
        let packages = local.join("Packages");
        for pkg in child_dirs(&packages) {
            let vhdx = pkg.join("LocalState").join("ext4.vhdx");
            if !vhdx.is_file() {
                continue;
            }
            let bytes = file_allocated(&vhdx);
            if bytes == 0 {
                continue;
            }
            let distro = file_name(&pkg);
            let id = format!("wsl2:vhdx:{distro}");
            let op = CommandOp::WslOptimizeVhd {
                vhdx_path: display(&vhdx),
            };
            items.push(RuntimeItem {
                id: id.clone(),
                runtime: RuntimeKind::Wsl2,
                kind: RuntimeItemKind::VmDisk,
                name: format!("WSL2 Disk ({distro})"),
                detail: Some(
                    "Compact WSL2 ext4.vhdx with Optimize-VHD (shut down WSL first)".to_owned(),
                ),
                bytes,
                measuring: false,
                shared_bytes: 0,
                count: None,
                mtime: mtime_secs(&vhdx),
                safety: SafetyLevel::Review,
                default_selected: false,
                command: Some(op.preview()),
                path: Some(display(&vhdx)),
                requires_daemon: false,
                in_use: false,
            });
            ops.push((
                id,
                RuntimeOp::Command {
                    op,
                    measure: Some(vhdx),
                    expected_bytes: 0,
                },
            ));
        }
        if !items.is_empty() {
            output.push_group(
                RuntimeGroup {
                    runtime: RuntimeKind::Wsl2,
                    status: RuntimeStatus::Ready,
                    location: Some(display(&packages)),
                    total_bytes: 0,
                    items,
                },
                ops,
            );
        }
    }

    output
}

fn file_allocated(path: &Path) -> u64 {
    std::fs::symlink_metadata(path)
        .map(|meta| crate::platform::sized_meta(&meta, path).allocated)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::super::runner::ScriptedRunner;
    use super::super::test_support::{TempDir, write_file};
    use super::super::{RuntimeEnvironment, ToolPaths, execute, plan, probe};
    use super::*;
    use crate::cleanup_env::PlatformKind;

    const DOCKER_DF: &str = r#"{"Active":"2","Reclaimable":"1.5GB (60%)","Size":"2.5GB","TotalCount":"5","Type":"Images"}
{"Active":"1","Reclaimable":"120MB (50%)","Size":"240MB","TotalCount":"3","Type":"Containers"}
{"Active":"0","Reclaimable":"3.2GB (100%)","Size":"3.2GB","TotalCount":"4","Type":"Local Volumes"}
{"Active":"0","Reclaimable":"812.4MB","Size":"812.4MB","TotalCount":"31","Type":"Build Cache"}"#;

    const PODMAN_DF: &str = r#"[
 {"Type":"Images","Total":3,"Active":1,"RawSize":4000000000,"RawReclaimable":2500000000,"Size":"4GB","Reclaimable":"2.5GB (62%)"},
 {"Type":"Containers","Total":1,"Active":1,"RawSize":100,"RawReclaimable":0,"Size":"100B","Reclaimable":"0B (0%)"},
 {"Type":"Local Volumes","Total":2,"Active":0,"RawSize":5000,"RawReclaimable":5000,"Size":"5kB","Reclaimable":"5kB (100%)"}
]"#;

    #[test]
    fn sizes_parse_decimal_and_binary_units() {
        assert_eq!(parse_size("1.5GB (60%)"), Some(1_500_000_000));
        assert_eq!(parse_size("0B"), Some(0));
        assert_eq!(parse_size("812.4MB"), Some(812_400_000));
        assert_eq!(parse_size("12 kB"), Some(12_000));
        assert_eq!(parse_size("1GiB"), Some(1_073_741_824));
        assert_eq!(parse_size("lots"), None);
        assert_eq!(
            parse_reclaimed(
                "Deleted build cache objects:\nabc\n\nTotal reclaimed space: 812.4MB\n"
            ),
            Some(812_400_000)
        );
    }

    #[test]
    fn docker_and_podman_df_golden_output() {
        let docker = parse_df(DOCKER_DF).expect("docker df");
        assert_eq!(docker.len(), 4);
        assert_eq!(
            docker[2],
            DfRow {
                target: PruneTarget::Volumes,
                total: 4,
                active: 0,
                reclaimable: 3_200_000_000,
                total_size: 3_200_000_000,
            }
        );
        let podman = parse_df(PODMAN_DF).expect("podman df");
        assert_eq!(podman[0].reclaimable, 2_500_000_000);
        assert_eq!(podman[0].total, 3);
    }

    fn docker_environment(
        home: &std::path::Path,
        runner: std::sync::Arc<ScriptedRunner>,
    ) -> RuntimeEnvironment {
        let mut env = RuntimeEnvironment::for_test(PlatformKind::Macos, home, runner);
        env.tools = ToolPaths::default().with(Tool::Docker, "/usr/local/bin/docker");
        env
    }

    #[test]
    fn docker_volumes_are_risky_and_unselected() {
        let dir = TempDir::new("docker");
        let runner = ScriptedRunner::new(vec![(
            "docker|system df --format {{json .}}",
            ScriptedRunner::ok(DOCKER_DF),
        )]);
        let env = docker_environment(dir.path(), runner);
        let result = probe(&env);
        let volumes = result.item("docker:volumes").expect("volumes");
        assert_eq!(volumes.safety, SafetyLevel::Risky);
        assert!(!volumes.default_selected);
        let cache = result.item("docker:build_cache").expect("build cache");
        assert!(cache.default_selected);
        assert_eq!(
            cache.command.as_deref(),
            Some(&["docker", "builder", "prune", "-a", "-f"].map(str::to_owned)[..])
        );
        assert_eq!(
            result.item("docker:containers").and_then(|item| item.count),
            Some(2)
        );
    }

    #[test]
    fn docker_granular_items_and_vm_runtimes_are_probed() {
        let dir = TempDir::new("docker-granular");
        write_file(&dir.path().join(".colima/_lima/colima/diffdisk"), 64 * 1024);
        write_file(
            &dir.path()
                .join("Library/Group Containers/HUAQ24HBR6.dev.orbstack/data/data.img"),
            32 * 1024,
        );
        let runner = ScriptedRunner::new(vec![
            (
                "docker|system df --format {{json .}}",
                ScriptedRunner::ok(DOCKER_DF),
            ),
            (
                "docker|ps -a --format {{.Image}}",
                ScriptedRunner::ok("redis:7\n"),
            ),
            (
                "docker|images --format {{json .}}",
                ScriptedRunner::ok(
                    r#"{"ID":"a1b2c3d4e5f6","Repository":"redis","Tag":"7","Size":"130MB"}
{"ID":"deadbeef1234","Repository":"<none>","Tag":"<none>","Size":"420MB"}
{"ID":"cafebabe5678","Repository":"node","Tag":"20","Size":"900MB"}"#,
                ),
            ),
            (
                "docker|ps -a --filter status=exited --format {{json .}}",
                ScriptedRunner::ok(
                    r#"{"ID":"112233445566","Names":"old-api","Image":"node:20","Size":"12MB"}"#,
                ),
            ),
            (
                "docker|volume ls --filter dangling=true --format {{json .}}",
                ScriptedRunner::ok(r#"{"Name":"unused_pgdata","Driver":"local"}"#),
            ),
        ]);
        let mut env = docker_environment(dir.path(), runner);
        env.tools = env.tools.with(Tool::Colima, "/opt/homebrew/bin/colima");
        let result = probe(&env);
        assert!(result.item("docker:image:a1b2c3d4e5f6").is_none());
        assert!(result.item("docker:image:cafebabe5678").is_some());
        assert!(result.item("docker:dangling_images").is_some());
        assert!(result.item("docker:container:112233445566").is_some());
        assert!(result.item("docker:volume:unused_pgdata").is_some());
        let colima = result.item("colima:vm:colima").expect("colima vm");
        assert_eq!(
            colima.command.as_deref(),
            Some(&["colima", "ssh", "--", "sudo", "fstrim", "-av"].map(str::to_owned)[..])
        );
        assert!(result.item("orbstack:vm_disk").is_some());
    }

    #[test]
    fn a_stopped_daemon_reports_status_without_items() {
        let dir = TempDir::new("docker-down");
        let runner = ScriptedRunner::new(vec![(
            "docker|system df --format {{json .}}",
            Ok(crate::debloat::runner::CommandOutput::failure(
                1,
                "Cannot connect to the Docker daemon",
            )),
        )]);
        let env = docker_environment(dir.path(), runner);
        let result = probe(&env);
        let group = result
            .groups
            .iter()
            .find(|group| group.runtime == RuntimeKind::Docker)
            .expect("docker group");
        assert_eq!(group.status, RuntimeStatus::DaemonStopped);
        assert!(group.items.is_empty());
    }

    #[test]
    fn a_hung_daemon_reports_a_timeout() {
        let dir = TempDir::new("docker-hung");
        let runner = ScriptedRunner::new(vec![(
            "docker|system df --format {{json .}}",
            Err(Error::Busy("timed out".to_owned())),
        )]);
        let env = docker_environment(dir.path(), runner);
        let result = probe(&env);
        assert_eq!(
            result
                .groups
                .iter()
                .find(|group| group.runtime == RuntimeKind::Docker)
                .map(|group| group.status),
            Some(RuntimeStatus::TimedOut)
        );
    }

    #[test]
    fn executing_a_prune_runs_the_typed_command() {
        let dir = TempDir::new("docker-prune");
        let runner = ScriptedRunner::new(vec![
            (
                "docker|system df --format {{json .}}",
                ScriptedRunner::ok(DOCKER_DF),
            ),
            (
                "docker|builder prune -a -f",
                ScriptedRunner::ok("Total reclaimed space: 800MB\n"),
            ),
        ]);
        let env = docker_environment(dir.path(), runner.clone());
        let probed = probe(&env);
        let plan = plan(&env, &probed, &["docker:build_cache".to_owned()]).expect("plan");
        let result = execute(&env, &plan, &dir.path().join("data"), &mut |_| {}).expect("execute");
        assert_eq!(result.bytes, 800_000_000);
        assert!(!result.steps[0].trashed);
        assert!(runner.calls().iter().any(
            |(program, args)| program == "docker" && args == &["builder", "prune", "-a", "-f"]
        ));
        let journal = std::fs::read_to_string(dir.path().join("data/cleanup/journal.jsonl"))
            .expect("journal");
        assert!(journal.contains("\"mode\":\"permanent\""));
    }

    #[test]
    fn docker_before_23_omits_all_flag_on_volume_prune() {
        let dir = TempDir::new("docker-old");
        let runner = ScriptedRunner::new(vec![
            (
                "docker|system df --format {{json .}}",
                ScriptedRunner::ok(DOCKER_DF),
            ),
            (
                "docker|version --format {{.Server.Version}}",
                ScriptedRunner::ok("20.10.24\n"),
            ),
        ]);
        let env = docker_environment(dir.path(), runner);
        let result = probe(&env);
        let volumes = result.item("docker:volumes").expect("volumes");
        assert_eq!(
            volumes.command.as_deref(),
            Some(&["docker", "volume", "prune", "-f"].map(str::to_owned)[..])
        );
    }
}
