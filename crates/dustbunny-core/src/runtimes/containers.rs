//! Container engines: Docker (including OrbStack and Colima, which ship the
//! same CLI) and Podman. Sizes come from the engine's own `system df`; the
//! disk image it lives in is never touched directly.

use super::{
    CommandOp, PROBE_TIMEOUT, ProbeOutput, PruneTarget, RuntimeEnvironment, RuntimeGroup,
    RuntimeItem, RuntimeItemKind, RuntimeKind, RuntimeOp, RuntimeStatus, Tool, display,
};
use crate::cleanup::SafetyLevel;
use crate::error::Error;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DfRow {
    pub target: PruneTarget,
    pub total: u64,
    pub active: u64,
    pub reclaimable: u64,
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

fn item_kind(target: PruneTarget) -> RuntimeItemKind {
    match target {
        PruneTarget::BuildCache => RuntimeItemKind::BuildCache,
        PruneTarget::Images => RuntimeItemKind::Images,
        PruneTarget::Containers => RuntimeItemKind::Containers,
        PruneTarget::Volumes => RuntimeItemKind::Volumes,
    }
}

fn safety(target: PruneTarget) -> SafetyLevel {
    match target {
        PruneTarget::BuildCache => SafetyLevel::Safe,
        PruneTarget::Images | PruneTarget::Containers => SafetyLevel::Review,
        PruneTarget::Volumes => SafetyLevel::Risky,
    }
}

fn target_slug(target: PruneTarget) -> &'static str {
    match target {
        PruneTarget::BuildCache => "build_cache",
        PruneTarget::Images => "images",
        PruneTarget::Containers => "containers",
        PruneTarget::Volumes => "volumes",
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
    for row in rows {
        if row.reclaimable == 0 {
            continue;
        }
        if tool == Tool::Podman && row.target == PruneTarget::BuildCache {
            continue;
        }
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
    output.push_group(
        RuntimeGroup {
            runtime,
            status: RuntimeStatus::Ready,
            location,
            total_bytes: 0,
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

#[cfg(test)]
mod tests {
    use super::super::runner::ScriptedRunner;
    use super::super::test_support::TempDir;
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
                reclaimable: 3_200_000_000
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
