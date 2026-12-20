//! Linux probing and execution through systemd (`systemctl`), `gsettings`,
//! `kwriteconfig`, `flatpak`, package managers, and `pkexec`.

use super::detect::parse_os_release;
use super::plan::DebloatExecutor;
use super::runner::{CommandOutput, SharedRunner};
use super::types::{
    Availability, Capability, CapturedState, ExecutionItem, GSettingsOp, ItemStatus,
    JournaldDropInOp, KWriteConfigOp, LinuxOperation, LinuxPkgManager, Operation, OsInfo,
    PlatformProgress, ProbeResult, StepResult, SystemdScope, TargetPlatform,
};
use crate::Result;
use std::path::{Path, PathBuf};

const SYSTEMCTL: &str = "systemctl";
const JOURNALCTL: &str = "journalctl";
const PKEXEC: &str = "pkexec";
const SHELL: &str = "/bin/sh";
const STEP_MARK: &str = "DUSTBUNNY-STEP:";
const GSETTINGS: &str = "gsettings";
const FLATPAK: &str = "flatpak";
const UNAME: &str = "uname";
const ID: &str = "id";
const JOURNALD_DROPIN_DIR: &str = "/etc/systemd/journald.conf.d";

/// Write content a privileged command will read to a fresh owner-only
/// directory. A predictable path in the shared temp directory lets another
/// local user place the file first — or replace it between write and install.
fn stage_private_file(content: &str) -> std::result::Result<(PathBuf, PathBuf), String> {
    use std::io::Write as _;

    let dir = std::env::temp_dir().join(format!("dustbunny-stage-{}", uuid::Uuid::now_v7()));
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&dir).map_err(|err| err.to_string())?;
    let path = dir.join("journald.conf");
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|err| err.to_string())?;
    file.write_all(content.as_bytes())
        .map_err(|err| err.to_string())?;
    Ok((dir, path))
}

/// The root command one item needs.
struct AdminStep {
    command: Vec<String>,
    /// Runs after the command succeeds; its own failure is ignored.
    follow_up: Option<Vec<String>>,
    done: String,
    staged: Option<PathBuf>,
}

impl AdminStep {
    fn new(command: &[&str], done: impl Into<String>) -> Self {
        Self {
            command: command.iter().map(|arg| (*arg).to_owned()).collect(),
            follow_up: None,
            done: done.into(),
            staged: None,
        }
    }
}

fn shell_line(args: &[String]) -> String {
    args.iter()
        .map(|arg| format!("'{}'", arg.replace('\'', "'\\''")))
        .collect::<Vec<_>>()
        .join(" ")
}

/// One script for every item, so polkit asks for the password once. Each item
/// reports its own exit status and a failure does not stop the ones after it.
fn admin_script(steps: &[(usize, AdminStep)]) -> String {
    let mut script = String::new();
    for (index, step) in steps {
        let mut body = shell_line(&step.command);
        if let Some(command) = &step.follow_up {
            body.push_str(&format!(" && {{ {} || true; }}", shell_line(command)));
        }
        script.push_str(&format!(
            "out=$( {{ {body}; }} 2>&1 ); rc=$?; printf '{STEP_MARK}%s:%s:%s\\n' {index} \"$rc\" \"$(printf '%s' \"$out\" | tr '\\n' ' ')\"\n"
        ));
    }
    script
}

/// The outcome the script printed for one item, or why it never ran.
fn admin_outcome(output: &CommandOutput, index: usize) -> std::result::Result<(), String> {
    let prefix = format!("{STEP_MARK}{index}:");
    if let Some((code, detail)) = output
        .stdout
        .lines()
        .find_map(|line| line.strip_prefix(&prefix))
        .and_then(|rest| rest.split_once(':'))
    {
        return match (code, detail.trim()) {
            ("0", _) => Ok(()),
            (code, "") => Err(format!("The command exited with status {code}.")),
            (_, detail) => Err(detail.to_owned()),
        };
    }
    let combined = output.combined();
    let lower = combined.to_ascii_lowercase();
    if lower.contains("dismissed") || lower.contains("cancel") {
        Err("Administrator authorization was cancelled.".to_owned())
    } else if output.success {
        Err("The change was not executed.".to_owned())
    } else {
        Err(format!("Administrator commands could not run: {combined}"))
    }
}

/// The `systemctl` command for a unit, and the one that follows it. A static
/// unit starts on demand, so only a mask keeps it off.
fn unit_commands(unit: &str, item: &ExecutionItem) -> (Vec<String>, Option<Vec<String>>) {
    let command = |args: &[&str]| -> Vec<String> {
        std::iter::once(SYSTEMCTL)
            .chain(args.iter().copied())
            .chain(std::iter::once(unit))
            .map(str::to_owned)
            .collect()
    };
    let is_static = |state: &CapturedState| {
        matches!(
            state,
            CapturedState::LinuxSystemd {
                static_unit: true,
                ..
            }
        )
    };
    if !item.desired_enabled {
        let action = if is_static(&item.before_state) {
            "mask"
        } else {
            "disable"
        };
        return (command(&[action, "--now"]), None);
    }
    if !matches!(
        item.before_state,
        CapturedState::LinuxSystemd { masked: true, .. }
    ) {
        return (command(&["enable", "--now"]), None);
    }
    let follow_up = match &item.restore_state {
        CapturedState::LinuxSystemd {
            static_unit: true,
            active,
            ..
        } => active.then(|| command(&["start"])),
        _ => Some(command(&["enable", "--now"])),
    };
    (command(&["unmask"]), follow_up)
}

fn journald_content(item: &ExecutionItem, op: &JournaldDropInOp) -> Option<String> {
    if !item.restore {
        return Some(format!("[Journal]\nSystemMaxUse={}\n", op.max_use));
    }
    match &item.restore_state {
        CapturedState::LinuxJournaldDropIn {
            exists: true,
            content: Some(previous),
        } => Some(previous.clone()),
        _ => None,
    }
}

pub struct LinuxExecutor {
    runner: SharedRunner,
    os_release_override: Option<String>,
    journald_dir_override: Option<PathBuf>,
    thumbnails_dir_override: Option<PathBuf>,
}

impl LinuxExecutor {
    pub fn new(runner: SharedRunner) -> Self {
        Self {
            runner,
            os_release_override: None,
            journald_dir_override: None,
            thumbnails_dir_override: None,
        }
    }

    pub fn with_os_release(runner: SharedRunner, os_release: impl Into<String>) -> Self {
        Self {
            runner,
            os_release_override: Some(os_release.into()),
            journald_dir_override: None,
            thumbnails_dir_override: None,
        }
    }

    pub fn with_test_paths(
        mut self,
        journald_dir: impl Into<PathBuf>,
        thumbnails_dir: impl Into<PathBuf>,
    ) -> Self {
        self.journald_dir_override = Some(journald_dir.into());
        self.thumbnails_dir_override = Some(thumbnails_dir.into());
        self
    }

    fn journald_dir(&self) -> PathBuf {
        self.journald_dir_override
            .clone()
            .unwrap_or_else(|| PathBuf::from(JOURNALD_DROPIN_DIR))
    }

    fn thumbnails_dir(&self) -> Option<PathBuf> {
        if let Some(dir) = &self.thumbnails_dir_override {
            return Some(dir.clone());
        }
        directories::BaseDirs::new().map(|base| base.cache_dir().join("thumbnails"))
    }

    fn is_root(&self) -> bool {
        self.runner
            .run(ID, &["-u".to_owned()])
            .ok()
            .filter(|out| out.success)
            .is_some_and(|out| out.stdout.trim() == "0")
    }

    fn command_available(&self, program: &str, arg: &str) -> bool {
        self.runner
            .run(program, &[arg.to_owned()])
            .ok()
            .is_some_and(|out| out.success)
    }

    fn has_systemd(&self) -> bool {
        self.command_available(SYSTEMCTL, "--version")
    }

    fn has_gsettings(&self) -> bool {
        self.command_available(GSETTINGS, "--version")
    }

    fn detect_kwriteconfig(&self) -> Option<(&'static str, &'static str)> {
        if self.command_available("kwriteconfig6", "--version") {
            Some(("kreadconfig6", "kwriteconfig6"))
        } else if self.command_available("kwriteconfig5", "--version") {
            Some(("kreadconfig5", "kwriteconfig5"))
        } else {
            None
        }
    }

    fn has_flatpak(&self) -> bool {
        self.command_available(FLATPAK, "--version")
    }

    fn detect_pkg_manager(&self) -> Option<LinuxPkgManager> {
        if self.command_available("apt-get", "--version") {
            Some(LinuxPkgManager::Apt)
        } else if self.command_available("dnf", "--version") {
            Some(LinuxPkgManager::Dnf)
        } else if self.command_available("paccache", "-h") {
            Some(LinuxPkgManager::Pacman)
        } else {
            None
        }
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
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let gsettings = self.has_gsettings();
        let kde = self.detect_kwriteconfig().is_some();
        let flatpak = self.has_flatpak();
        let pkg = self.detect_pkg_manager();

        let supported = systemd || gsettings || kde || flatpak || pkg.is_some();
        let note = (!supported).then(|| {
            "No supported Linux service manager or desktop configuration tool was detected."
                .to_owned()
        });

        let mut capabilities = vec![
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
                detail: "System-wide units and maintenance prompt via polkit (pkexec) when needed."
                    .to_owned(),
                protected: false,
            },
        ];

        if gsettings || kde || !desktop.is_empty() {
            let detail = match (gsettings, kde) {
                (true, true) => "GNOME (gsettings) and KDE (kwriteconfig) detected.".to_owned(),
                (true, false) => "GNOME gsettings detected for user-level tweaks.".to_owned(),
                (false, true) => "KDE kwriteconfig detected for user-level tweaks.".to_owned(),
                (false, false) => format!("Desktop environment: {desktop}"),
            };
            capabilities.push(Capability {
                id: "desktop".to_owned(),
                label: "Desktop settings".to_owned(),
                available: gsettings || kde,
                detail,
                protected: false,
            });
        }

        if let Some(manager) = pkg {
            capabilities.push(Capability {
                id: "package_manager".to_owned(),
                label: format!("Package manager ({})", manager.as_str()),
                available: true,
                detail: format!(
                    "Detected {} for package cache maintenance.",
                    manager.as_str()
                ),
                protected: false,
            });
        }

        if flatpak {
            capabilities.push(Capability {
                id: "flatpak".to_owned(),
                label: "Flatpak".to_owned(),
                available: true,
                detail: "flatpak is available to prune unused runtimes.".to_owned(),
                protected: false,
            });
        }

        OsInfo {
            platform: TargetPlatform::Linux.as_str().to_owned(),
            supported,
            name,
            version,
            build: String::new(),
            arch,
            note,
            capabilities,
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
                static_unit: false,
                masked: false,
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
            static_unit: unit_file_state == "static",
            masked: unit_file_state.starts_with("masked"),
        })
    }

    fn probe_gsettings(&self, op: &GSettingsOp) -> Option<CapturedState> {
        let out = self
            .runner
            .run(
                GSETTINGS,
                &["get".to_owned(), op.schema.clone(), op.key.clone()],
            )
            .ok()?;
        if !out.success {
            return None;
        }
        let val = out.stdout.trim().to_owned();
        Some(CapturedState::LinuxGSettings {
            value: (!val.is_empty()).then_some(val),
        })
    }

    fn probe_kwriteconfig(&self, read_bin: &str, op: &KWriteConfigOp) -> Option<CapturedState> {
        let out = self
            .runner
            .run(
                read_bin,
                &[
                    "--file".to_owned(),
                    op.file.clone(),
                    "--group".to_owned(),
                    op.group.clone(),
                    "--key".to_owned(),
                    op.key.clone(),
                ],
            )
            .ok()?;
        if !out.success {
            return None;
        }
        let trimmed = out.stdout.trim().to_owned();
        Some(CapturedState::LinuxKWriteConfig {
            exists: !trimmed.is_empty(),
            value: (!trimmed.is_empty()).then_some(trimmed),
        })
    }

    fn probe_journald_dropin(&self, op: &JournaldDropInOp) -> CapturedState {
        let path = self.journald_dir().join(&op.name);
        match std::fs::read_to_string(&path) {
            Ok(content) => CapturedState::LinuxJournaldDropIn {
                exists: true,
                content: Some(content),
            },
            Err(_) => CapturedState::LinuxJournaldDropIn {
                exists: false,
                content: None,
            },
        }
    }

    /// What an item has to run as root, or `None` when it needs no approval.
    fn admin_step(&self, item: &ExecutionItem) -> Option<std::result::Result<AdminStep, String>> {
        let Operation::Linux(operation) = &item.tweak.operation else {
            return None;
        };
        let step = match operation {
            LinuxOperation::SystemdUnit(op) if op.scope == SystemdScope::System => {
                let (command, follow_up) = unit_commands(&op.unit, item);
                AdminStep {
                    command,
                    follow_up,
                    done: "Service state updated.".to_owned(),
                    staged: None,
                }
            }
            LinuxOperation::JournaldDropIn(op) if self.journald_dir_override.is_none() => {
                let target = self.journald_dir().join(&op.name);
                let target = target.to_string_lossy();
                let done = "Journald configuration updated.";
                let mut step = match journald_content(item, op) {
                    Some(content) => {
                        let (dir, file) = match stage_private_file(&content) {
                            Ok(staged) => staged,
                            Err(err) => return Some(Err(err)),
                        };
                        let source = file.to_string_lossy();
                        let mut step =
                            AdminStep::new(&["install", "-D", "-m", "644", &source, &target], done);
                        step.staged = Some(dir);
                        step
                    }
                    None => AdminStep::new(&["rm", "-f", &target], done),
                };
                step.follow_up = Some(vec![
                    SYSTEMCTL.to_owned(),
                    "restart".to_owned(),
                    "systemd-journald.service".to_owned(),
                ]);
                step
            }
            LinuxOperation::PackageCacheClean(op) if !item.restore => {
                let command: &[&str] = match op.manager {
                    LinuxPkgManager::Apt => &["apt-get", "clean"],
                    LinuxPkgManager::Dnf => &["dnf", "clean", "all"],
                    LinuxPkgManager::Pacman => &["paccache", "-r"],
                };
                AdminStep::new(
                    command,
                    format!("Cleaned {} package cache.", op.manager.as_str()),
                )
            }
            LinuxOperation::JournalVacuum(op) if !item.restore => AdminStep::new(
                &[JOURNALCTL, &format!("--vacuum-size={}", op.max_size)],
                format!("Vacuumed systemd journal to {}.", op.max_size),
            ),
            _ => return None,
        };
        Some(Ok(step))
    }

    fn run_admin(&self, is_root: bool, script: String) -> CommandOutput {
        let result = if is_root {
            self.runner.run(SHELL, &["-c".to_owned(), script])
        } else {
            self.runner
                .run(PKEXEC, &[SHELL.to_owned(), "-c".to_owned(), script])
        };
        result.unwrap_or_else(|err| CommandOutput::failure(-1, err.to_string()))
    }

    fn verify_admin(&self, item: &ExecutionItem, done: &str) -> StepResult {
        let after = match &item.tweak.operation {
            Operation::Linux(LinuxOperation::SystemdUnit(op)) => {
                let after = self.probe_unit(&op.unit, op.scope);
                if after.as_ref().and_then(|state| state.enabled(&item.tweak))
                    != Some(item.desired_enabled)
                {
                    return StepResult::failed(
                        &item.tweak,
                        "The systemd unit did not reach the requested state.",
                    );
                }
                after
            }
            Operation::Linux(LinuxOperation::JournaldDropIn(op)) => {
                Some(self.probe_journald_dropin(op))
            }
            _ => Some(CapturedState::LinuxMaintenance {
                available: true,
                detail: Some("Completed".to_owned()),
            }),
        };
        StepResult {
            tweak_id: item.tweak.id.clone(),
            status: ItemStatus::Changed,
            message: done.to_owned(),
            after_state: after,
        }
    }

    fn apply_admin(
        &self,
        items: &[ExecutionItem],
        steps: &[(usize, AdminStep)],
        progress: &mut dyn FnMut(PlatformProgress),
    ) -> Vec<(usize, StepResult)> {
        let Some((first, _)) = steps.first() else {
            return Vec::new();
        };
        let mut report = |index: usize, status: &str, message: &str| {
            progress(PlatformProgress {
                index,
                total: items.len(),
                tweak: items[index].tweak.clone(),
                status: status.to_owned(),
                message: message.to_owned(),
            });
        };
        let is_root = self.is_root();
        let status = if is_root { "starting" } else { "authorizing" };
        report(*first, status, "");
        let output = self.run_admin(is_root, admin_script(steps));
        steps
            .iter()
            .map(|(index, step)| {
                if let Some(dir) = &step.staged {
                    let _ = std::fs::remove_dir_all(dir);
                }
                let item = &items[*index];
                let result = match admin_outcome(&output, *index) {
                    Ok(()) => self.verify_admin(item, &step.done),
                    Err(message) => StepResult::failed(&item.tweak, message),
                };
                let status = if result.status == ItemStatus::Changed {
                    "changed"
                } else {
                    "failed"
                };
                report(*index, status, &result.message);
                (*index, result)
            })
            .collect()
    }

    fn apply_unit(
        &self,
        index: usize,
        total: usize,
        item: &ExecutionItem,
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
        let run_user = |command: &[String]| {
            let mut args = vec!["--user".to_owned()];
            args.extend_from_slice(&command[1..]);
            self.runner.run(SYSTEMCTL, &args)
        };
        let (command, follow_up) = unit_commands(&op.unit, item);
        let result = run_user(&command)
            .map_err(|err| err.to_string())
            .and_then(|out| {
                if out.success {
                    Ok(out)
                } else {
                    Err(format!("systemctl failed: {}", out.combined()))
                }
            });
        if let Err(msg) = result {
            return StepResult::failed(&item.tweak, msg);
        }
        if let Some(command) = follow_up {
            let _ = run_user(&command);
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

    fn apply_gsettings(
        &self,
        index: usize,
        total: usize,
        item: &ExecutionItem,
        op: &GSettingsOp,
        progress: &mut dyn FnMut(PlatformProgress),
    ) -> StepResult {
        progress(PlatformProgress {
            index,
            total,
            tweak: item.tweak.clone(),
            status: "starting".to_owned(),
            message: format!("Updating {} {}.", op.schema, op.key),
        });
        let args = if item.restore {
            match &item.restore_state {
                CapturedState::LinuxGSettings { value: Some(prev) } => vec![
                    "set".to_owned(),
                    op.schema.clone(),
                    op.key.clone(),
                    prev.clone(),
                ],
                _ => vec!["reset".to_owned(), op.schema.clone(), op.key.clone()],
            }
        } else {
            vec![
                "set".to_owned(),
                op.schema.clone(),
                op.key.clone(),
                op.applied_value.clone(),
            ]
        };
        let out = match self.runner.run(GSETTINGS, &args) {
            Ok(out) => out,
            Err(err) => return StepResult::failed(&item.tweak, err.to_string()),
        };
        if !out.success {
            return StepResult::failed(
                &item.tweak,
                format!("gsettings failed: {}", out.combined()),
            );
        }
        let after = self.probe_gsettings(op);
        progress(PlatformProgress {
            index,
            total,
            tweak: item.tweak.clone(),
            status: "changed".to_owned(),
            message: "Desktop setting updated.".to_owned(),
        });
        StepResult {
            tweak_id: item.tweak.id.clone(),
            status: ItemStatus::Changed,
            message: "Desktop setting updated.".to_owned(),
            after_state: after,
        }
    }

    fn apply_kwriteconfig(
        &self,
        index: usize,
        total: usize,
        item: &ExecutionItem,
        op: &KWriteConfigOp,
        progress: &mut dyn FnMut(PlatformProgress),
    ) -> StepResult {
        let Some((read_bin, write_bin)) = self.detect_kwriteconfig() else {
            return StepResult::failed(&item.tweak, "kwriteconfig is not available on this host.");
        };
        progress(PlatformProgress {
            index,
            total,
            tweak: item.tweak.clone(),
            status: "starting".to_owned(),
            message: format!("Updating KDE {} [{}] {}.", op.file, op.group, op.key),
        });
        let args = if item.restore {
            match &item.restore_state {
                CapturedState::LinuxKWriteConfig {
                    exists: true,
                    value: Some(prev),
                } => vec![
                    "--file".to_owned(),
                    op.file.clone(),
                    "--group".to_owned(),
                    op.group.clone(),
                    "--key".to_owned(),
                    op.key.clone(),
                    prev.clone(),
                ],
                _ => vec![
                    "--file".to_owned(),
                    op.file.clone(),
                    "--group".to_owned(),
                    op.group.clone(),
                    "--key".to_owned(),
                    op.key.clone(),
                    "--delete".to_owned(),
                ],
            }
        } else {
            vec![
                "--file".to_owned(),
                op.file.clone(),
                "--group".to_owned(),
                op.group.clone(),
                "--key".to_owned(),
                op.key.clone(),
                op.applied_value.clone(),
            ]
        };
        let out = match self.runner.run(write_bin, &args) {
            Ok(out) => out,
            Err(err) => return StepResult::failed(&item.tweak, err.to_string()),
        };
        if !out.success {
            return StepResult::failed(
                &item.tweak,
                format!("{write_bin} failed: {}", out.combined()),
            );
        }
        let after = self.probe_kwriteconfig(read_bin, op);
        progress(PlatformProgress {
            index,
            total,
            tweak: item.tweak.clone(),
            status: "changed".to_owned(),
            message: "KDE setting updated.".to_owned(),
        });
        StepResult {
            tweak_id: item.tweak.id.clone(),
            status: ItemStatus::Changed,
            message: "KDE setting updated.".to_owned(),
            after_state: after,
        }
    }

    fn apply_journald_dropin(
        &self,
        index: usize,
        total: usize,
        item: &ExecutionItem,
        op: &JournaldDropInOp,
        progress: &mut dyn FnMut(PlatformProgress),
    ) -> StepResult {
        progress(PlatformProgress {
            index,
            total,
            tweak: item.tweak.clone(),
            status: "starting".to_owned(),
            message: format!("Updating journald drop-in {}.", op.name),
        });
        let dir = self.journald_dir();
        let target = dir.join(&op.name);
        let write_result = match journald_content(item, op) {
            Some(content) => {
                std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&target, content))
            }
            None if target.exists() => std::fs::remove_file(&target),
            None => Ok(()),
        };
        if let Err(err) = write_result {
            return StepResult::failed(&item.tweak, err.to_string());
        }
        let after = Some(self.probe_journald_dropin(op));
        progress(PlatformProgress {
            index,
            total,
            tweak: item.tweak.clone(),
            status: "changed".to_owned(),
            message: "Journald configuration updated.".to_owned(),
        });
        StepResult {
            tweak_id: item.tweak.id.clone(),
            status: ItemStatus::Changed,
            message: "Journald configuration updated.".to_owned(),
            after_state: after,
        }
    }

    fn apply_maintenance(
        &self,
        index: usize,
        total: usize,
        item: &ExecutionItem,
        progress: &mut dyn FnMut(PlatformProgress),
    ) -> StepResult {
        if item.restore {
            return StepResult {
                tweak_id: item.tweak.id.clone(),
                status: ItemStatus::Skipped,
                message: "One-shot maintenance action cannot be undone.".to_owned(),
                after_state: Some(item.before_state.clone()),
            };
        }
        progress(PlatformProgress {
            index,
            total,
            tweak: item.tweak.clone(),
            status: "starting".to_owned(),
            message: format!("Running {}.", item.tweak.name),
        });
        let result: std::result::Result<String, String> = match &item.tweak.operation {
            Operation::Linux(LinuxOperation::FlatpakRemoveUnused) => self
                .runner
                .run(
                    FLATPAK,
                    &[
                        "uninstall".to_owned(),
                        "--unused".to_owned(),
                        "-y".to_owned(),
                    ],
                )
                .map_err(|err| err.to_string())
                .and_then(|out| {
                    if out.success {
                        Ok("Removed unused Flatpak runtimes.".to_owned())
                    } else {
                        Err(format!("flatpak failed: {}", out.combined()))
                    }
                }),
            Operation::Linux(LinuxOperation::ThumbnailCacheClean) => {
                let Some(dir) = self.thumbnails_dir() else {
                    return StepResult::failed(&item.tweak, "Could not locate thumbnail cache.");
                };
                clear_directory_contents(&dir)
                    .map(|removed| format!("Cleared {removed} cached thumbnail entries."))
            }
            _ => Err("Unsupported Linux maintenance operation.".to_owned()),
        };

        match result {
            Ok(message) => {
                progress(PlatformProgress {
                    index,
                    total,
                    tweak: item.tweak.clone(),
                    status: "changed".to_owned(),
                    message: message.clone(),
                });
                StepResult {
                    tweak_id: item.tweak.id.clone(),
                    status: ItemStatus::Changed,
                    message,
                    after_state: Some(CapturedState::LinuxMaintenance {
                        available: true,
                        detail: Some("Completed".to_owned()),
                    }),
                }
            }
            Err(err) => StepResult::failed(&item.tweak, err),
        }
    }
}

fn clear_directory_contents(dir: &Path) -> std::result::Result<usize, String> {
    if !dir.exists() {
        return Ok(0);
    }
    let mut removed = 0usize;
    let entries = std::fs::read_dir(dir).map_err(|err| err.to_string())?;
    for entry in entries.flatten() {
        let path = entry.path();
        let res = if path.is_dir() && !path.is_symlink() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        if let Err(err) = res {
            return Err(err.to_string());
        }
        removed += 1;
    }
    Ok(removed)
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
                            .unwrap_or_else(|| "Unsupported Linux environment.".to_owned()),
                    ),
                );
            }
            return Ok(probe);
        }

        let has_systemd = self.has_systemd();
        let has_gsettings = self.has_gsettings();
        let kde_bins = self.detect_kwriteconfig();
        let has_flatpak = self.has_flatpak();
        let pkg_manager = self.detect_pkg_manager();

        for tweak in &catalog.tweaks {
            let Operation::Linux(linux_op) = &tweak.operation else {
                continue;
            };
            match linux_op {
                LinuxOperation::SystemdUnit(op) => {
                    if !has_systemd {
                        probe.availability.insert(
                            tweak.id.clone(),
                            Availability::no("systemd is not available on this host."),
                        );
                        continue;
                    }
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
                                Availability::no(
                                    "This unit is not installed on this Linux distribution.",
                                ),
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
                LinuxOperation::GSettings(op) => {
                    if !has_gsettings {
                        probe.availability.insert(
                            tweak.id.clone(),
                            Availability::no("GNOME gsettings is not installed on this host."),
                        );
                        continue;
                    }
                    if let Some(state) = self.probe_gsettings(op) {
                        probe.states.insert(tweak.id.clone(), state);
                        probe
                            .availability
                            .insert(tweak.id.clone(), Availability::yes());
                    } else {
                        probe.availability.insert(
                            tweak.id.clone(),
                            Availability::no(
                                "This GNOME schema or key is not present on this host.",
                            ),
                        );
                    }
                }
                LinuxOperation::KWriteConfig(op) => {
                    let Some((read_bin, _)) = kde_bins else {
                        probe.availability.insert(
                            tweak.id.clone(),
                            Availability::no("KDE kwriteconfig is not installed on this host."),
                        );
                        continue;
                    };
                    if let Some(state) = self.probe_kwriteconfig(read_bin, op) {
                        probe.states.insert(tweak.id.clone(), state);
                        probe
                            .availability
                            .insert(tweak.id.clone(), Availability::yes());
                    } else {
                        probe.availability.insert(
                            tweak.id.clone(),
                            Availability::no("Could not read this KDE configuration entry."),
                        );
                    }
                }
                LinuxOperation::JournaldDropIn(op) => {
                    if !has_systemd && self.journald_dir_override.is_none() {
                        probe.availability.insert(
                            tweak.id.clone(),
                            Availability::no("systemd-journald is not available on this host."),
                        );
                        continue;
                    }
                    let state = self.probe_journald_dropin(op);
                    probe.states.insert(tweak.id.clone(), state);
                    probe
                        .availability
                        .insert(tweak.id.clone(), Availability::yes());
                }
                LinuxOperation::FlatpakRemoveUnused => {
                    if has_flatpak {
                        probe.states.insert(
                            tweak.id.clone(),
                            CapturedState::LinuxMaintenance {
                                available: true,
                                detail: Some("Ready to run".to_owned()),
                            },
                        );
                        probe
                            .availability
                            .insert(tweak.id.clone(), Availability::yes());
                    } else {
                        probe.availability.insert(
                            tweak.id.clone(),
                            Availability::no("Flatpak is not installed on this host."),
                        );
                    }
                }
                LinuxOperation::PackageCacheClean(op) => {
                    if pkg_manager == Some(op.manager) {
                        probe.states.insert(
                            tweak.id.clone(),
                            CapturedState::LinuxMaintenance {
                                available: true,
                                detail: Some(format!("{} detected", op.manager.as_str())),
                            },
                        );
                        probe
                            .availability
                            .insert(tweak.id.clone(), Availability::yes());
                    } else {
                        probe.availability.insert(
                            tweak.id.clone(),
                            Availability::no(format!(
                                "{} is not the active package manager on this host.",
                                op.manager.as_str()
                            )),
                        );
                    }
                }
                LinuxOperation::JournalVacuum(_) => {
                    if has_systemd {
                        probe.states.insert(
                            tweak.id.clone(),
                            CapturedState::LinuxMaintenance {
                                available: true,
                                detail: Some("Ready to run".to_owned()),
                            },
                        );
                        probe
                            .availability
                            .insert(tweak.id.clone(), Availability::yes());
                    } else {
                        probe.availability.insert(
                            tweak.id.clone(),
                            Availability::no("journalctl is not available on this host."),
                        );
                    }
                }
                LinuxOperation::ThumbnailCacheClean => {
                    if self.thumbnails_dir().is_some_and(|dir| dir.exists()) {
                        probe.states.insert(
                            tweak.id.clone(),
                            CapturedState::LinuxMaintenance {
                                available: true,
                                detail: Some("Ready to clear".to_owned()),
                            },
                        );
                        probe
                            .availability
                            .insert(tweak.id.clone(), Availability::yes());
                    } else {
                        probe.availability.insert(
                            tweak.id.clone(),
                            Availability::no("No user thumbnail cache directory was found."),
                        );
                    }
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
                    let targets = item.tweak.operation.technical_targets().join(", ");
                    let message = if item.restore {
                        format!("Would restore {targets}.")
                    } else {
                        format!("Would apply {targets}.")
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
        let mut results: Vec<Option<StepResult>> = vec![None; total];
        let mut steps = Vec::new();
        for (index, item) in items.iter().enumerate() {
            match self.admin_step(item) {
                Some(Ok(step)) => {
                    steps.push((index, step));
                    continue;
                }
                Some(Err(message)) => {
                    results[index] = Some(StepResult::failed(&item.tweak, message));
                    continue;
                }
                None => {}
            }
            results[index] = Some(match &item.tweak.operation {
                Operation::Linux(LinuxOperation::SystemdUnit(_)) => {
                    self.apply_unit(index, total, item, progress)
                }
                Operation::Linux(LinuxOperation::GSettings(op)) => {
                    self.apply_gsettings(index, total, item, op, progress)
                }
                Operation::Linux(LinuxOperation::KWriteConfig(op)) => {
                    self.apply_kwriteconfig(index, total, item, op, progress)
                }
                Operation::Linux(LinuxOperation::JournaldDropIn(op)) => {
                    self.apply_journald_dropin(index, total, item, op, progress)
                }
                Operation::Linux(
                    LinuxOperation::FlatpakRemoveUnused
                    | LinuxOperation::PackageCacheClean(_)
                    | LinuxOperation::JournalVacuum(_)
                    | LinuxOperation::ThumbnailCacheClean,
                ) => self.apply_maintenance(index, total, item, progress),
                _ => StepResult::failed(&item.tweak, "Not a Linux debloat operation."),
            });
        }
        for (index, result) in self.apply_admin(items, &steps, progress) {
            results[index] = Some(result);
        }
        Ok(results
            .into_iter()
            .zip(items)
            .map(|(result, item)| {
                result.unwrap_or_else(|| {
                    StepResult::failed(&item.tweak, "The change was not executed.")
                })
            })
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
    fn journald_staging_is_private_and_unpredictable() {
        let (first_dir, first) = stage_private_file("[Journal]\nSystemMaxUse=1G\n").unwrap();
        let (second_dir, _) = stage_private_file("[Journal]\nSystemMaxUse=2G\n").unwrap();
        assert_ne!(
            first_dir, second_dir,
            "each staged file needs its own directory"
        );
        assert_eq!(
            std::fs::read_to_string(&first).unwrap(),
            "[Journal]\nSystemMaxUse=1G\n"
        );
        assert_ne!(
            first,
            std::env::temp_dir().join(format!(
                "dustbunny-journald-{}-journald.conf",
                std::process::id()
            ))
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&first_dir).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700, "other users must not read the staged file");
        }
        let _ = std::fs::remove_dir_all(&first_dir);
        let _ = std::fs::remove_dir_all(&second_dir);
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
        runner.push(ok("DUSTBUNNY-STEP:0:0:\n"));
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

    fn admin_items() -> Vec<ExecutionItem> {
        let catalog = catalog_for(TargetPlatform::Linux);
        let state = CapturedState::LinuxMaintenance {
            available: true,
            detail: None,
        };
        catalog
            .tweaks
            .iter()
            .filter(|tweak| tweak.requires_admin)
            .map(|tweak| ExecutionItem {
                tweak: tweak.clone(),
                before_state: state.clone(),
                restore_state: state.clone(),
                desired_enabled: false,
                restore: false,
            })
            .collect()
    }

    #[test]
    fn admin_items_share_one_authorization() {
        let items = admin_items();
        assert!(items.len() >= 6);
        let runner = TestRunner::mapped(vec![("id|-u".to_owned(), ok("1000"))]);
        let exec = LinuxExecutor::new(Arc::clone(&runner) as SharedRunner);
        let mut prompts = 0;
        exec.execute(&items, false, &mut |update| {
            prompts += usize::from(update.status == "authorizing");
        })
        .unwrap();
        let calls = runner.calls();
        let elevated: Vec<_> = calls.iter().filter(|(name, _)| name == PKEXEC).collect();
        assert_eq!(elevated.len(), 1, "one password prompt for every item");
        assert_eq!(prompts, 1);
        for item in &items {
            if let Operation::Linux(LinuxOperation::SystemdUnit(op)) = &item.tweak.operation {
                assert!(elevated[0].1[2].contains(&op.unit));
            }
        }
    }

    #[test]
    fn a_dismissed_prompt_fails_every_admin_item() {
        let items = admin_items();
        let runner = TestRunner::mapped(vec![("id|-u".to_owned(), ok("1000"))]);
        runner.push(CommandOutput::failure(
            126,
            "Error executing command as another user: Request dismissed",
        ));
        let exec = LinuxExecutor::new(Arc::clone(&runner) as SharedRunner);
        let results = exec.execute(&items, false, &mut |_| {}).unwrap();
        assert!(results.iter().all(|result| {
            result.status == ItemStatus::Failed && result.message.contains("cancelled")
        }));
    }

    fn unit_item(before: CapturedState, restore: CapturedState, enable: bool) -> ExecutionItem {
        ExecutionItem {
            tweak: catalog_for(TargetPlatform::Linux)
                .tweak("linux.background.geoclue")
                .unwrap()
                .clone(),
            before_state: before,
            restore_state: restore,
            desired_enabled: enable,
            restore: enable,
        }
    }

    fn unit_state(enabled: bool, active: bool, static_unit: bool, masked: bool) -> CapturedState {
        CapturedState::LinuxSystemd {
            exists: true,
            enabled,
            active,
            static_unit,
            masked,
        }
    }

    #[test]
    fn static_units_are_masked_and_unmasked() {
        let lines = |item: ExecutionItem| {
            let (command, follow_up) = unit_commands("x.service", &item);
            (
                command.join(" "),
                follow_up.map(|command| command.join(" ")),
            )
        };
        let on_demand = unit_state(true, false, true, false);
        let running = unit_state(true, true, true, false);
        let normal = unit_state(true, true, false, false);
        let disabled = unit_state(false, false, false, false);
        let masked = unit_state(false, false, false, true);
        assert_eq!(
            lines(unit_item(on_demand.clone(), on_demand.clone(), false)),
            ("systemctl mask --now x.service".to_owned(), None)
        );
        assert_eq!(
            lines(unit_item(normal.clone(), normal.clone(), false)),
            ("systemctl disable --now x.service".to_owned(), None)
        );
        assert_eq!(
            lines(unit_item(masked.clone(), on_demand, true)),
            ("systemctl unmask x.service".to_owned(), None)
        );
        assert_eq!(
            lines(unit_item(masked, running, true)),
            (
                "systemctl unmask x.service".to_owned(),
                Some("systemctl start x.service".to_owned())
            )
        );
        assert_eq!(
            lines(unit_item(disabled, normal, true)),
            ("systemctl enable --now x.service".to_owned(), None)
        );
    }

    #[test]
    fn unit_states_saved_before_masking_still_load() {
        let state: CapturedState = serde_json::from_value(
            serde_json::to_value(unit_state(true, true, false, false))
                .map(|mut value| {
                    for key in ["static_unit", "masked"] {
                        value.as_object_mut().unwrap().remove(key).unwrap();
                    }
                    value
                })
                .unwrap(),
        )
        .unwrap();
        assert_eq!(state, unit_state(true, true, false, false));
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "masks a throwaway unit in the live systemd user session"]
    fn live_static_user_unit_is_turned_off_and_restored() {
        let dir = directories::BaseDirs::new()
            .unwrap()
            .data_dir()
            .join("systemd/user");
        std::fs::create_dir_all(&dir).unwrap();
        let unit = format!("dustbunny-test-{}.service", uuid::Uuid::now_v7());
        let path = dir.join(&unit);
        std::fs::write(&path, "[Service]\nExecStart=/bin/sleep 600\n").unwrap();
        let runner = crate::debloat::runner::system_runner();
        let systemctl = |action: &str| {
            runner
                .run(
                    SYSTEMCTL,
                    &["--user".to_owned(), action.to_owned(), unit.clone()],
                )
                .unwrap()
        };
        let exec = LinuxExecutor::new(Arc::clone(&runner));
        assert!(systemctl("start").success);
        let before = exec.probe_unit(&unit, SystemdScope::User).unwrap();
        let mut item = unit_item(before.clone(), before.clone(), false);
        item.tweak.operation = crate::debloat::catalog::systemd_unit(&unit, SystemdScope::User);
        let off = exec.execute(&[item.clone()], false, &mut |_| {}).unwrap();
        let start_refused = !systemctl("start").success;
        item.before_state = off[0].after_state.clone().unwrap_or(before.clone());
        item.desired_enabled = true;
        item.restore = true;
        let on = exec.execute(&[item], false, &mut |_| {}).unwrap();
        let _ = systemctl("stop");
        let _ = systemctl("unmask");
        let _ = std::fs::remove_file(&path);
        assert_eq!(before, unit_state(true, true, true, false));
        assert_eq!(off[0].status, ItemStatus::Changed, "{}", off[0].message);
        assert_eq!(
            off[0].after_state,
            Some(unit_state(false, false, false, true))
        );
        assert!(start_refused, "a masked unit must not start on demand");
        assert_eq!(on[0].status, ItemStatus::Changed, "{}", on[0].message);
        assert_eq!(on[0].after_state, Some(before));
    }

    #[cfg(unix)]
    #[test]
    fn the_admin_script_reports_each_item_on_its_own() {
        let mut follow_up = AdminStep::new(&["true"], "");
        follow_up.follow_up = Some(vec!["false".to_owned()]);
        let steps = vec![
            (0, AdminStep::new(&["echo", "it's fine"], "")),
            (
                3,
                AdminStep::new(&["sh", "-c", "echo one; echo two >&2; exit 4"], ""),
            ),
            (5, follow_up),
        ];
        let output = crate::debloat::runner::system_runner()
            .run(SHELL, &["-c".to_owned(), admin_script(&steps)])
            .unwrap();
        assert_eq!(admin_outcome(&output, 0), Ok(()));
        assert_eq!(admin_outcome(&output, 3), Err("one two".to_owned()));
        assert_eq!(admin_outcome(&output, 5), Ok(()));
        assert!(admin_outcome(&output, 7).is_err());
    }

    #[test]
    fn probes_applies_and_restores_gsettings_kwriteconfig_and_journald_dropin() {
        let dir =
            std::env::temp_dir().join(format!("dustbunny-linux-debloat-{}", uuid::Uuid::new_v4()));
        let journald_dir = dir.join("journald.conf.d");
        let thumbs_dir = dir.join("thumbnails");
        std::fs::create_dir_all(&thumbs_dir).unwrap();
        std::fs::write(thumbs_dir.join("thumb.png"), b"png").unwrap();

        let runner = TestRunner::mapped(vec![
            ("systemctl|--version".to_owned(), ok("systemd 255")),
            ("gsettings|--version".to_owned(), ok("2.80")),
            ("kwriteconfig6|--version".to_owned(), ok("6.0")),
            ("uname|-m".to_owned(), ok("x86_64")),
            ("id|-u".to_owned(), ok("1000")),
            (
                "gsettings|get org.gnome.desktop.privacy report-technical-problems".to_owned(),
                ok("true\n"),
            ),
            (
                "gsettings|set org.gnome.desktop.privacy report-technical-problems false"
                    .to_owned(),
                ok(""),
            ),
            (
                "gsettings|set org.gnome.desktop.privacy report-technical-problems true".to_owned(),
                ok(""),
            ),
            (
                "kreadconfig6|--file PlasmaUserFeedback --group Global --key FeedbackLevel"
                    .to_owned(),
                ok("32\n"),
            ),
            (
                "kwriteconfig6|--file PlasmaUserFeedback --group Global --key FeedbackLevel 0"
                    .to_owned(),
                ok(""),
            ),
            (
                "kwriteconfig6|--file PlasmaUserFeedback --group Global --key FeedbackLevel 32"
                    .to_owned(),
                ok(""),
            ),
        ]);

        let exec = LinuxExecutor::with_os_release(
            Arc::clone(&runner) as SharedRunner,
            "PRETTY_NAME=\"Fedora Linux 41\"\nVERSION_ID=\"41\"\n",
        )
        .with_test_paths(&journald_dir, &thumbs_dir);

        let mut catalog = catalog_for(TargetPlatform::Linux);
        crate::debloat::safety::validate_catalog(&catalog).unwrap();
        let probe = exec.probe(&mut catalog).unwrap();

        let gs_tweak = catalog
            .tweak("linux.privacy.gnome-problem-reporting")
            .unwrap()
            .clone();
        let gs_before = probe
            .state_for("linux.privacy.gnome-problem-reporting")
            .unwrap()
            .clone();
        assert_eq!(gs_before.enabled(&gs_tweak), Some(true));

        let kde_tweak = catalog
            .tweak("linux.privacy.kde-user-feedback")
            .unwrap()
            .clone();
        let kde_before = probe
            .state_for("linux.privacy.kde-user-feedback")
            .unwrap()
            .clone();
        assert_eq!(kde_before.enabled(&kde_tweak), Some(true));

        let jd_tweak = catalog
            .tweak("linux.performance.journald-cap")
            .unwrap()
            .clone();
        let jd_before = probe
            .state_for("linux.performance.journald-cap")
            .unwrap()
            .clone();
        assert_eq!(jd_before.enabled(&jd_tweak), Some(true));

        let steps = exec
            .execute(
                &[
                    ExecutionItem {
                        tweak: gs_tweak.clone(),
                        before_state: gs_before.clone(),
                        restore_state: gs_before.clone(),
                        desired_enabled: false,
                        restore: false,
                    },
                    ExecutionItem {
                        tweak: kde_tweak.clone(),
                        before_state: kde_before.clone(),
                        restore_state: kde_before.clone(),
                        desired_enabled: false,
                        restore: false,
                    },
                    ExecutionItem {
                        tweak: jd_tweak.clone(),
                        before_state: jd_before.clone(),
                        restore_state: jd_before.clone(),
                        desired_enabled: false,
                        restore: false,
                    },
                ],
                false,
                &mut |_| {},
            )
            .unwrap();
        assert!(steps.iter().all(|s| s.status == ItemStatus::Changed));
        let dropin_path = journald_dir.join("90-dustbunny.conf");
        assert!(
            std::fs::read_to_string(&dropin_path)
                .unwrap()
                .contains("SystemMaxUse=250M")
        );

        let restore_steps = exec
            .execute(
                &[
                    ExecutionItem {
                        tweak: gs_tweak,
                        before_state: steps[0].after_state.clone().unwrap(),
                        restore_state: gs_before,
                        desired_enabled: true,
                        restore: true,
                    },
                    ExecutionItem {
                        tweak: kde_tweak,
                        before_state: steps[1].after_state.clone().unwrap(),
                        restore_state: kde_before,
                        desired_enabled: true,
                        restore: true,
                    },
                    ExecutionItem {
                        tweak: jd_tweak,
                        before_state: steps[2].after_state.clone().unwrap(),
                        restore_state: jd_before,
                        desired_enabled: true,
                        restore: true,
                    },
                ],
                false,
                &mut |_| {},
            )
            .unwrap();
        assert!(
            restore_steps
                .iter()
                .all(|s| s.status == ItemStatus::Changed)
        );
        assert!(!dropin_path.exists());

        let thumb_tweak = catalog
            .tweak("linux.maintenance.thumbnails")
            .unwrap()
            .clone();
        let thumb_before = probe
            .state_for("linux.maintenance.thumbnails")
            .unwrap()
            .clone();
        let thumb_steps = exec
            .execute(
                &[ExecutionItem {
                    tweak: thumb_tweak,
                    before_state: thumb_before.clone(),
                    restore_state: thumb_before,
                    desired_enabled: false,
                    restore: false,
                }],
                false,
                &mut |_| {},
            )
            .unwrap();
        assert_eq!(thumb_steps[0].status, ItemStatus::Changed);
        assert!(std::fs::read_dir(&thumbs_dir).unwrap().next().is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn safety_rejects_protected_linux_units_and_unsafe_schemas() {
        assert!(crate::debloat::safety::protected_linux_unit("NetworkManager.service").is_some());
        assert!(crate::debloat::safety::protected_linux_unit("sshd.service").is_some());
        assert!(crate::debloat::safety::protected_linux_unit("ufw.service").is_some());
        assert!(crate::debloat::safety::protected_linux_unit("apport.service").is_none());

        let bad_gs = crate::debloat::types::Tweak {
            id: "test.bad.gs".to_owned(),
            platform: TargetPlatform::Linux,
            category: "privacy".to_owned(),
            name: "Bad".to_owned(),
            summary: String::new(),
            description: String::new(),
            benefit: String::new(),
            side_effect: String::new(),
            risk: super::super::types::Risk::Low,
            preset: None,
            restart: super::super::types::Restart::None,
            requires_admin: false,
            apply_enables: false,
            consent_required: false,
            min_version: None,
            max_version: None,
            operation: Operation::Linux(LinuxOperation::GSettings(GSettingsOp {
                schema: "org.gnome.system.proxy".to_owned(),
                key: "mode".to_owned(),
                applied_value: "none".to_owned(),
            })),
        };
        assert!(crate::debloat::safety::validate_tweak(&bad_gs).is_err());

        let bad_dropin = crate::debloat::types::Tweak {
            id: "test.bad.dropin".to_owned(),
            platform: TargetPlatform::Linux,
            category: "performance".to_owned(),
            name: "Bad".to_owned(),
            summary: String::new(),
            description: String::new(),
            benefit: String::new(),
            side_effect: String::new(),
            risk: super::super::types::Risk::Low,
            preset: None,
            restart: super::super::types::Restart::None,
            requires_admin: true,
            apply_enables: false,
            consent_required: false,
            min_version: None,
            max_version: None,
            operation: Operation::Linux(LinuxOperation::JournaldDropIn(JournaldDropInOp {
                name: "../escape.conf".to_owned(),
                max_use: "250M".to_owned(),
            })),
        };
        assert!(crate::debloat::safety::validate_tweak(&bad_dropin).is_err());
    }
}
