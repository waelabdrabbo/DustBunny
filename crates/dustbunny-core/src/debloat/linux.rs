//! Linux probing and execution through systemd (`systemctl`) and `pkexec`.

use super::detect::parse_os_release;
use super::plan::DebloatExecutor;
use super::runner::SharedRunner;
use super::types::{
    Availability, Capability, CapturedState, ExecutionItem, ItemStatus, LinuxOperation, Operation,
    OsInfo, PlatformProgress, ProbeResult, StepResult, SystemdScope, TargetPlatform,
};
use crate::Result;

const SYSTEMCTL: &str = "systemctl";
const PKEXEC: &str = "pkexec";
const UNAME: &str = "uname";
const ID: &str = "id";

pub struct LinuxExecutor {
    runner: SharedRunner,
    os_release_override: Option<String>,
}

impl LinuxExecutor {
    pub fn new(runner: SharedRunner) -> Self {
        Self {
            runner,
            os_release_override: None,
        }
    }

    pub fn with_os_release(runner: SharedRunner, os_release: impl Into<String>) -> Self {
        Self {
            runner,
            os_release_override: Some(os_release.into()),
        }
    }

    fn is_root(&self) -> bool {
        self.runner
            .run(ID, &["-u".to_owned()])
            .ok()
            .filter(|out| out.success)
            .is_some_and(|out| out.stdout.trim() == "0")
    }

    fn has_systemd(&self) -> bool {
        self.runner
            .run(SYSTEMCTL, &["--version".to_owned()])
            .ok()
            .is_some_and(|out| out.success)
    }

    fn detect_os(&self) -> OsInfo {
        let os_release = self
            .os_release_override
            .clone()
            .or_else(|| std::fs::read_to_string("/etc/os-release").ok())
            .unwrap_or_default();
        let (name, version) = parse_os_release(&os_release);
        let arch = self
            .runner
            .run(UNAME, &["-m".to_owned()])
            .ok()
            .filter(|out| out.success)
            .map(|out| out.stdout.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| std::env::consts::ARCH.to_owned());
        let systemd = self.has_systemd();
        let root = self.is_root();
        let note = (!systemd).then(|| {
            "systemd was not detected on this Linux system, so unit controls are unavailable."
                .to_owned()
        });
        OsInfo {
            platform: TargetPlatform::Linux.as_str().to_owned(),
            supported: systemd,
            name,
            version,
            build: String::new(),
            arch,
            note,
            capabilities: vec![
                Capability {
                    id: "systemd".to_owned(),
                    label: "systemd service manager".to_owned(),
                    available: systemd,
                    detail: if systemd {
                        "systemctl is available to inspect and toggle optional services.".to_owned()
                    } else {
                        "systemctl is not available on this host.".to_owned()
                    },
                    protected: false,
                },
                Capability {
                    id: "admin".to_owned(),
                    label: "Administrator access".to_owned(),
                    available: root,
                    detail: "System-wide units prompt via polkit (pkexec) when needed.".to_owned(),
                    protected: false,
                },
            ],
        }
    }

    fn probe_unit(&self, unit: &str, scope: SystemdScope) -> Option<CapturedState> {
        let mut load_args = Vec::new();
        if scope == SystemdScope::User {
            load_args.push("--user".to_owned());
        }
        load_args.push("show".to_owned());
        load_args.push("-p".to_owned());
        load_args.push("LoadState".to_owned());
        load_args.push("-p".to_owned());
        load_args.push("UnitFileState".to_owned());
        load_args.push("-p".to_owned());
        load_args.push("ActiveState".to_owned());
        load_args.push(unit.to_owned());

        let out = self.runner.run(SYSTEMCTL, &load_args).ok()?;
        if !out.success && out.stdout.trim().is_empty() {
            return None;
        }
        let mut load_state = String::new();
        let mut unit_file_state = String::new();
        let mut active_state = String::new();
        for line in out.stdout.lines() {
            if let Some(val) = line.strip_prefix("LoadState=") {
                load_state = val.trim().to_ascii_lowercase();
            } else if let Some(val) = line.strip_prefix("UnitFileState=") {
                unit_file_state = val.trim().to_ascii_lowercase();
            } else if let Some(val) = line.strip_prefix("ActiveState=") {
                active_state = val.trim().to_ascii_lowercase();
            }
        }
        if load_state.is_empty() || load_state == "not-found" {
            return Some(CapturedState::LinuxSystemd {
                exists: false,
                enabled: false,
                active: false,
            });
        }
        let enabled = matches!(
            unit_file_state.as_str(),
            "enabled" | "enabled-runtime" | "static" | "indirect" | "alias"
        );
        let active = matches!(active_state.as_str(), "active" | "activating" | "reloading");
        Some(CapturedState::LinuxSystemd {
            exists: true,
            enabled,
            active,
        })
    }

    fn apply_unit(
        &self,
        index: usize,
        total: usize,
        item: &ExecutionItem,
        is_root: bool,
        progress: &mut dyn FnMut(PlatformProgress),
    ) -> StepResult {
        let Operation::Linux(LinuxOperation::SystemdUnit(op)) = &item.tweak.operation else {
            return StepResult::failed(&item.tweak, "Not a Linux systemd operation.");
        };
        progress(PlatformProgress {
            index,
            total,
            tweak: item.tweak.clone(),
            status: "starting".to_owned(),
            message: if item.desired_enabled {
                format!("Enabling {}.", op.unit)
            } else {
                format!("Disabling {}.", op.unit)
            },
        });
        let action = if item.desired_enabled {
            "enable"
        } else {
            "disable"
        };
        let mut args = Vec::new();
        let program = match op.scope {
            SystemdScope::User => {
                args.push("--user".to_owned());
                args.push(action.to_owned());
                args.push("--now".to_owned());
                args.push(op.unit.clone());
                SYSTEMCTL
            }
            SystemdScope::System if is_root => {
                args.push(action.to_owned());
                args.push("--now".to_owned());
                args.push(op.unit.clone());
                SYSTEMCTL
            }
            SystemdScope::System => {
                args.push(SYSTEMCTL.to_owned());
                args.push(action.to_owned());
                args.push("--now".to_owned());
                args.push(op.unit.clone());
                PKEXEC
            }
        };
        let output = match self.runner.run(program, &args) {
            Ok(out) => out,
            Err(err) => return StepResult::failed(&item.tweak, err.to_string()),
        };
        if !output.success {
            let combined = output.combined();
            let lower = combined.to_ascii_lowercase();
            let msg = if lower.contains("dismissed") || lower.contains("cancel") {
                "Administrator authorization was cancelled.".to_owned()
            } else {
                format!("systemctl failed: {combined}")
            };
            return StepResult::failed(&item.tweak, msg);
        }
        let after = self.probe_unit(&op.unit, op.scope);
        let achieved =
            after.as_ref().and_then(|s| s.enabled(&item.tweak)) == Some(item.desired_enabled);
        if achieved {
            progress(PlatformProgress {
                index,
                total,
                tweak: item.tweak.clone(),
                status: "changed".to_owned(),
                message: "Service state updated.".to_owned(),
            });
            StepResult {
                tweak_id: item.tweak.id.clone(),
                status: ItemStatus::Changed,
                message: "Service state updated.".to_owned(),
                after_state: after,
            }
        } else {
            StepResult::failed(
                &item.tweak,
                "The systemd unit did not reach the requested state.",
            )
        }
    }
}

impl DebloatExecutor for LinuxExecutor {
    fn platform(&self) -> TargetPlatform {
        TargetPlatform::Linux
    }

    fn probe(&self, catalog: &mut super::types::Catalog) -> Result<ProbeResult> {
        let os = self.detect_os();
        let mut probe = ProbeResult {
            os: os.clone(),
            ..ProbeResult::default()
        };
        if !os.supported {
            for tweak in &catalog.tweaks {
                probe.availability.insert(
                    tweak.id.clone(),
                    Availability::no(
                        os.note
                            .clone()
                            .unwrap_or_else(|| "systemd is not available.".to_owned()),
                    ),
                );
            }
            return Ok(probe);
        }
        for tweak in &catalog.tweaks {
            let Operation::Linux(LinuxOperation::SystemdUnit(op)) = &tweak.operation else {
                continue;
            };
            match self.probe_unit(&op.unit, op.scope) {
                Some(state @ CapturedState::LinuxSystemd { exists: true, .. }) => {
                    probe.states.insert(tweak.id.clone(), state);
                    probe
                        .availability
                        .insert(tweak.id.clone(), Availability::yes());
                }
                Some(CapturedState::LinuxSystemd { exists: false, .. }) => {
                    probe.availability.insert(
                        tweak.id.clone(),
                        Availability::no("This unit is not installed on this Linux distribution."),
                    );
                }
                _ => {
                    probe.availability.insert(
                        tweak.id.clone(),
                        Availability::no("Could not inspect this systemd unit."),
                    );
                }
            }
        }
        Ok(probe)
    }

    fn execute(
        &self,
        items: &[ExecutionItem],
        dry_run: bool,
        progress: &mut dyn FnMut(PlatformProgress),
    ) -> Result<Vec<StepResult>> {
        let total = items.len();
        if dry_run {
            return Ok(items
                .iter()
                .enumerate()
                .map(|(index, item)| {
                    let message = if item.desired_enabled {
                        "Would enable and start this unit.".to_owned()
                    } else {
                        "Would disable and stop this unit.".to_owned()
                    };
                    progress(PlatformProgress {
                        index,
                        total,
                        tweak: item.tweak.clone(),
                        status: "preview".to_owned(),
                        message: message.clone(),
                    });
                    StepResult {
                        tweak_id: item.tweak.id.clone(),
                        status: ItemStatus::Preview,
                        message,
                        after_state: None,
                    }
                })
                .collect());
        }
        let root = self.is_root();
        Ok(items
            .iter()
            .enumerate()
            .map(|(index, item)| self.apply_unit(index, total, item, root, progress))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debloat::catalog::catalog_for;
    use crate::debloat::runner::{CommandOutput, TestRunner};
    use std::sync::Arc;

    fn ok(stdout: &str) -> CommandOutput {
        CommandOutput {
            success: true,
            code: 0,
            stdout: stdout.to_owned(),
            stderr: String::new(),
        }
    }

    #[test]
    fn probes_and_disables_linux_systemd_units() {
        let runner = TestRunner::mapped(vec![
            ("systemctl|--version".to_owned(), ok("systemd 255")),
            ("uname|-m".to_owned(), ok("x86_64")),
            ("id|-u".to_owned(), ok("1000")),
            (
                "systemctl|show -p LoadState -p UnitFileState -p ActiveState apport.service"
                    .to_owned(),
                ok("LoadState=loaded\nUnitFileState=enabled\nActiveState=active\n"),
            ),
            (
                "systemctl|--user show -p LoadState -p UnitFileState -p ActiveState tracker-miner-fs-3.service"
                    .to_owned(),
                ok("LoadState=loaded\nUnitFileState=enabled\nActiveState=active\n"),
            ),
            (
                "pkexec|systemctl disable --now apport.service".to_owned(),
                ok(""),
            ),
        ]);

        let exec = LinuxExecutor::with_os_release(
            Arc::clone(&runner) as SharedRunner,
            "PRETTY_NAME=\"Ubuntu 24.04 LTS\"\nVERSION_ID=\"24.04\"\n",
        );
        let mut catalog = catalog_for(TargetPlatform::Linux);
        crate::debloat::safety::validate_catalog(&catalog).unwrap();
        let probe = exec.probe(&mut catalog).unwrap();
        assert!(probe.os.supported);
        assert_eq!(probe.os.name, "Ubuntu 24.04 LTS");
        assert!(probe.availability_for("linux.telemetry.apport").available);
        assert!(
            probe
                .availability_for("linux.indexing.tracker-miner-fs")
                .available
        );
        assert!(!probe.availability_for("linux.telemetry.abrt").available);

        let tweak = catalog.tweak("linux.telemetry.apport").unwrap().clone();
        let before = probe.state_for("linux.telemetry.apport").unwrap().clone();
        runner.mapped.lock().unwrap().insert(
            "systemctl|show -p LoadState -p UnitFileState -p ActiveState apport.service".to_owned(),
            ok("LoadState=loaded\nUnitFileState=disabled\nActiveState=inactive\n"),
        );
        let steps = exec
            .execute(
                &[ExecutionItem {
                    tweak,
                    before_state: before.clone(),
                    restore_state: before,
                    desired_enabled: false,
                    restore: false,
                }],
                false,
                &mut |_| {},
            )
            .unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].status, ItemStatus::Changed);
    }

    #[test]
    fn safety_rejects_protected_linux_units() {
        assert!(crate::debloat::safety::protected_linux_unit("NetworkManager.service").is_some());
        assert!(crate::debloat::safety::protected_linux_unit("sshd.service").is_some());
        assert!(crate::debloat::safety::protected_linux_unit("ufw.service").is_some());
        assert!(crate::debloat::safety::protected_linux_unit("apport.service").is_none());
    }
}
