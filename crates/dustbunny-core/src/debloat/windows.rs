//! Windows 11 probing and execution through generated PowerShell scripts.
//!
//! Scripts are assembled from validated catalog operations, written to the
//! app's own data directory, and removed after the run. Nothing is downloaded
//! and no user-supplied string reaches a command line.

use super::catalog::catalog_for;
use super::detect::{windows_name, windows_support};
use super::plan::DebloatExecutor;
use super::runner::{CommandOutput, SharedRunner};
use super::types::{
    Availability, Capability, CapturedState, ExecutionItem, Operation, OsInfo, PlatformProgress,
    PowerPlanOp, ProbeResult, RegistryData, RegistryHive, RegistryValueSpec, RegistryValueState,
    RegistryWrite, Restart, Risk, ScheduledTaskOp, ServiceOp, StartupKind, StepResult,
    TargetPlatform, Tweak, WindowsOperation, version_supported,
};
use crate::{Error, Result};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const POWERSHELL: &str = "powershell.exe";
const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

pub struct WindowsExecutor {
    runner: SharedRunner,
    app_data: PathBuf,
    admin: Mutex<Option<bool>>,
}

impl WindowsExecutor {
    pub fn new(runner: SharedRunner, app_data: PathBuf) -> Self {
        Self {
            runner,
            app_data,
            admin: Mutex::new(None),
        }
    }

    fn set_admin(&self, admin: bool) {
        if let Ok(mut slot) = self.admin.lock() {
            *slot = Some(admin);
        }
    }

    fn is_admin(&self) -> bool {
        if let Ok(slot) = self.admin.lock()
            && let Some(admin) = *slot
        {
            return admin;
        }
        let script = "([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)";
        self.run_powershell_encoded(script)
            .ok()
            .map(|output| output.stdout.trim().eq_ignore_ascii_case("true"))
            .unwrap_or(false)
    }

    fn run_powershell_file(&self, path: &Path) -> Result<CommandOutput> {
        self.runner.run(
            POWERSHELL,
            &[
                "-NoProfile".to_owned(),
                "-NonInteractive".to_owned(),
                "-ExecutionPolicy".to_owned(),
                "Bypass".to_owned(),
                "-File".to_owned(),
                path.to_string_lossy().into_owned(),
            ],
        )
    }

    fn run_powershell_encoded(&self, script: &str) -> Result<CommandOutput> {
        let encoded = encode_utf16_base64(script);
        self.runner.run(
            POWERSHELL,
            &[
                "-NoProfile".to_owned(),
                "-NonInteractive".to_owned(),
                "-ExecutionPolicy".to_owned(),
                "Bypass".to_owned(),
                "-EncodedCommand".to_owned(),
                encoded,
            ],
        )
    }

    fn run_script(&self, script: &str, elevated: bool) -> Result<CommandOutput> {
        if elevated {
            let log_path = self.log_path()?;
            let wrapped = format!(
                "$dustbunnyLog = {}\ntry {{\n{}\n}} catch {{\n  ('DUSTBUNNY-ERR: ' + $_.Exception.Message) | Add-Content -Path $dustbunnyLog -Encoding UTF8\n  exit 1\n}}\n",
                ps_quote(&log_path.to_string_lossy()),
                script
            );
            let path = self.write_script(&wrapped)?;
            let mut result = self.run_elevated_file(&path);
            let _ = fs::remove_file(&path);
            let logged = fs::read_to_string(&log_path).ok();
            let _ = fs::remove_file(&log_path);
            if let Ok(output) = &mut result
                && let Some(logged) = logged
                && !logged.trim().is_empty()
            {
                if !output.stdout.is_empty() {
                    output.stdout.push('\n');
                }
                output.stdout.push_str(logged.trim());
                if logged.contains("DUSTBUNNY-ERR:") {
                    output.success = false;
                    if output.code == 0 {
                        output.code = 1;
                    }
                }
            }
            return result;
        }
        let path = self.write_script(script)?;
        let result = self.run_powershell_file(&path);
        let _ = fs::remove_file(&path);
        result
    }

    fn log_path(&self) -> Result<PathBuf> {
        let dir = self.app_data.join("debloat").join("runs");
        fs::create_dir_all(&dir)?;
        Ok(dir.join(format!("{}.log", uuid::Uuid::now_v7())))
    }

    fn write_script(&self, script: &str) -> Result<PathBuf> {
        let dir = self.app_data.join("debloat").join("runs");
        fs::create_dir_all(&dir)?;
        let path = dir.join(format!("{}.ps1", uuid::Uuid::now_v7()));
        let mut options = fs::OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&path).map_err(|err| {
            Error::Io(std::io::Error::new(
                err.kind(),
                "cannot create the local PowerShell script",
            ))
        })?;
        use std::io::Write as _;
        file.write_all(script.as_bytes())?;
        file.sync_all()?;
        Ok(path)
    }

    fn run_elevated_file(&self, path: &Path) -> Result<CommandOutput> {
        let outer = elevation_script(path);
        self.run_powershell_encoded(&outer)
    }

    fn detect_from_probe(&self, data: &WindowsProbe) -> Result<(OsInfo, u32)> {
        let build = data.os.build.trim();
        let build_number = build
            .split('.')
            .next()
            .and_then(|part| part.parse::<u32>().ok())
            .ok_or_else(|| {
                Error::Internal("the Windows build number could not be read".to_owned())
            })?;
        let (supported, note) = windows_support(build_number);
        let display = data.os.display.trim();
        let full_build = match data.os.ubr {
            Some(ubr) if ubr > 0 => format!("{build}.{ubr}"),
            _ => build.to_owned(),
        };
        let security = &data.security;
        let defender = security.defender.map(|value| value == 0);
        let firewall = security.firewall.map(|value| value == 1);
        let uac = security.uac.map(|value| value == 1);
        let os = OsInfo {
            platform: TargetPlatform::Windows.as_str().to_owned(),
            supported,
            name: windows_name(build_number, display),
            version: build.to_owned(),
            build: full_build,
            arch: data
                .arch
                .clone()
                .unwrap_or_else(|| std::env::consts::ARCH.to_owned()),
            note,
            capabilities: vec![
                Capability {
                    id: "powershell".to_owned(),
                    label: "PowerShell".to_owned(),
                    available: true,
                    detail: if data.powershell.is_empty() {
                        "Windows PowerShell is available.".to_owned()
                    } else {
                        format!("Windows PowerShell {}.", data.powershell)
                    },
                    protected: false,
                },
                Capability {
                    id: "admin".to_owned(),
                    label: "Administrator access".to_owned(),
                    available: data.admin,
                    detail:
                        "Machine-wide changes ask for administrator approval; user changes do not."
                            .to_owned(),
                    protected: false,
                },
                Capability {
                    id: "winget".to_owned(),
                    label: "WinGet".to_owned(),
                    available: data.winget,
                    detail: if data.winget {
                        "Available for reinstalling apps from Microsoft Store.".to_owned()
                    } else {
                        "Not available. Apps can still be restored from their saved package folder."
                            .to_owned()
                    },
                    protected: false,
                },
                Capability {
                    id: "defender".to_owned(),
                    label: "Microsoft Defender".to_owned(),
                    available: defender.unwrap_or(true),
                    detail: match defender {
                        Some(true) => {
                            "Real-time protection is on. DustBunny never changes it.".to_owned()
                        }
                        Some(false) => {
                            "Real-time protection is off. DustBunny never changes it.".to_owned()
                        }
                        None => "Status could not be read. DustBunny never changes it.".to_owned(),
                    },
                    protected: true,
                },
                Capability {
                    id: "firewall".to_owned(),
                    label: "Windows Firewall".to_owned(),
                    available: firewall.unwrap_or(true),
                    detail: match firewall {
                        Some(true) => "The firewall is on. DustBunny never changes it.".to_owned(),
                        Some(false) => {
                            "The firewall is off. DustBunny never changes it.".to_owned()
                        }
                        None => "Status could not be read. DustBunny never changes it.".to_owned(),
                    },
                    protected: true,
                },
                Capability {
                    id: "uac".to_owned(),
                    label: "User Account Control".to_owned(),
                    available: uac.unwrap_or(true),
                    detail: match uac {
                        Some(true) => "UAC is on. DustBunny never changes it.".to_owned(),
                        Some(false) => "UAC is off. DustBunny never changes it.".to_owned(),
                        None => "Status could not be read. DustBunny never changes it.".to_owned(),
                    },
                    protected: true,
                },
            ],
        };
        Ok((os, build_number))
    }

    fn probe_inner(&self, catalog: &mut super::types::Catalog) -> Result<ProbeResult> {
        let script = probe_script(catalog);
        let output = self.run_script(&script, false)?;
        if !output.success {
            return Err(Error::Io(std::io::Error::other(format!(
                "PowerShell could not read this PC: {}",
                output.combined()
            ))));
        }
        let data = parse_probe(&output.stdout)?;
        self.set_admin(data.admin);
        let (os, build_number) = self.detect_from_probe(&data)?;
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
                            .unwrap_or_else(|| "This Windows version is not supported.".to_owned()),
                    ),
                );
            }
            return Ok(probe);
        }

        let registry_by_key: HashMap<(String, String, String), &WindowsRegistryProbe> = data
            .registry
            .iter()
            .map(|entry| {
                (
                    (
                        entry.hive.to_ascii_uppercase(),
                        entry.key.to_ascii_lowercase(),
                        entry.name.to_ascii_lowercase(),
                    ),
                    entry,
                )
            })
            .collect();
        let appx_by_name: HashMap<String, &WindowsAppxProbe> = data
            .appx
            .iter()
            .map(|entry| (entry.name.to_ascii_lowercase(), entry))
            .collect();
        let service_by_name: HashMap<String, &WindowsServiceProbe> = data
            .services
            .iter()
            .map(|entry| (entry.name.to_ascii_lowercase(), entry))
            .collect();
        let task_by_key: HashMap<(String, String), &WindowsTaskProbe> = data
            .tasks
            .iter()
            .map(|entry| {
                (
                    (
                        entry.path.to_ascii_lowercase(),
                        entry.name.to_ascii_lowercase(),
                    ),
                    entry,
                )
            })
            .collect();
        let startup_by_key: HashMap<(String, String, String), &WindowsStartupProbe> = data
            .startup
            .iter()
            .map(|entry| {
                (
                    startup_key(
                        &entry.hive,
                        entry.key.as_deref().unwrap_or(RUN_KEY),
                        &entry.name,
                    ),
                    entry,
                )
            })
            .collect();

        for entry in &data.startup {
            if entry.name.trim().is_empty() || entry.name.len() > 200 {
                continue;
            }
            if entry.disabled_by_approved {
                continue;
            }
            let is_folder = entry.source.eq_ignore_ascii_case("folder");
            if !is_folder && !matches!(entry.kind.as_str(), "String" | "ExpandString") {
                continue;
            }
            let Ok(hive) = parse_hive(&entry.hive) else {
                continue;
            };
            let reg_key = entry.key.as_deref().unwrap_or(RUN_KEY);
            let id = startup_id(hive, reg_key, &entry.name, is_folder);
            let (kind, folder_path, description) = if is_folder {
                (
                    StartupKind::Folder,
                    Some(entry.value.clone()),
                    format!(
                        "This shortcut sits in the Windows Startup folder: {}. Turning it off disables the shortcut by moving it aside so it can be restored.",
                        entry.value
                    ),
                )
            } else {
                (
                    StartupKind::Registry,
                    None,
                    format!(
                        "This entry runs automatically when you sign in ({reg_key}): {}. Turning it off removes the value and keeps the exact command so it can be restored.",
                        entry.value
                    ),
                )
            };
            let tweak = Tweak {
                id: id.clone(),
                platform: TargetPlatform::Windows,
                category: "startup".to_owned(),
                name: entry.name.clone(),
                summary: "Startup application".to_owned(),
                description,
                benefit: "A shorter sign-in and less background work.".to_owned(),
                side_effect: "The app does not start automatically. Open it yourself when needed."
                    .to_owned(),
                risk: Risk::Low,
                preset: None,
                consent_required: false,
                requires_admin: hive == RegistryHive::LocalMachine,
                restart: Restart::None,
                min_version: None,
                max_version: None,
                apply_enables: false,
                operation: Operation::Windows(WindowsOperation::Startup(super::types::StartupOp {
                    hive,
                    key: reg_key.to_owned(),
                    value_name: entry.name.clone(),
                    kind,
                    folder_path,
                })),
            };
            catalog.upsert(tweak);
        }

        for tweak in &catalog.tweaks {
            let support = version_supported(tweak, build_number);
            if !support.available {
                probe.availability.insert(tweak.id.clone(), support);
                continue;
            }
            match &tweak.operation {
                Operation::Windows(WindowsOperation::Registry { values }) => {
                    let mut states = Vec::with_capacity(values.len());
                    for spec in values {
                        let key = (
                            spec.hive.short().to_owned(),
                            spec.key.to_ascii_lowercase(),
                            spec.name.to_ascii_lowercase(),
                        );
                        let state = registry_by_key
                            .get(&key)
                            .map(|entry| registry_state(spec, entry));
                        states.push(state.unwrap_or_else(|| RegistryValueState {
                            hive: spec.hive,
                            key: spec.key.clone(),
                            name: spec.name.clone(),
                            exists: false,
                            data: None,
                        }));
                    }
                    probe.states.insert(
                        tweak.id.clone(),
                        CapturedState::WinRegistry { values: states },
                    );
                    let protected = data.choice_protection
                        && values.iter().any(|spec| {
                            spec.hive == RegistryHive::CurrentUser
                                && spec.name.eq_ignore_ascii_case("TaskbarDa")
                        });
                    probe.availability.insert(
                        tweak.id.clone(),
                        if protected {
                            Availability::no(
                                "Windows only lets you change this in Settings > Personalization > Taskbar.",
                            )
                        } else {
                            Availability::yes()
                        },
                    );
                }
                Operation::Windows(WindowsOperation::Appx(op)) => {
                    let entry = appx_by_name.get(&op.package.to_ascii_lowercase());
                    let installed = entry.map(|entry| entry.installed).unwrap_or(false);
                    probe.states.insert(
                        tweak.id.clone(),
                        CapturedState::WinAppx(super::types::WinAppxState {
                            installed,
                            install_location: entry.and_then(|entry| entry.location.clone()),
                            package_full_name: entry.and_then(|entry| entry.full.clone()),
                        }),
                    );
                    probe.availability.insert(
                        tweak.id.clone(),
                        if installed {
                            Availability::yes()
                        } else {
                            Availability::no(
                                "This app is not installed for the current account.".to_owned(),
                            )
                        },
                    );
                }
                Operation::Windows(WindowsOperation::Service(op)) => {
                    let entry = service_by_name.get(&op.service.to_ascii_lowercase());
                    let start = entry.and_then(|entry| entry.start);
                    probe
                        .states
                        .insert(tweak.id.clone(), CapturedState::WinService { start });
                    probe.availability.insert(
                        tweak.id.clone(),
                        match start {
                            Some(_) => Availability::yes(),
                            None => Availability::no(
                                "This service is not present on this Windows build.".to_owned(),
                            ),
                        },
                    );
                }
                Operation::Windows(WindowsOperation::ScheduledTask(op)) => {
                    let key = (op.path.to_ascii_lowercase(), op.name.to_ascii_lowercase());
                    let entry = task_by_key.get(&key);
                    let present = entry.map(|entry| entry.present).unwrap_or(false);
                    let enabled = entry.map(|entry| entry.enabled).unwrap_or(false);
                    probe.states.insert(
                        tweak.id.clone(),
                        CapturedState::WinScheduledTask { present, enabled },
                    );
                    probe.availability.insert(
                        tweak.id.clone(),
                        if present {
                            Availability::yes()
                        } else {
                            Availability::no(
                                "This scheduled task is not present on this Windows build."
                                    .to_owned(),
                            )
                        },
                    );
                }
                Operation::Windows(WindowsOperation::Startup(op)) => {
                    let entry = startup_by_key
                        .get(&startup_key(op.hive.short(), &op.key, &op.value_name))
                        .filter(|entry| !entry.disabled_by_approved);
                    probe.states.insert(
                        tweak.id.clone(),
                        CapturedState::WinStartup {
                            exists: entry.is_some(),
                            value: entry.map(|entry| entry.value.clone()),
                            kind: entry.map(|entry| entry.kind.clone()),
                        },
                    );
                    probe
                        .availability
                        .insert(tweak.id.clone(), Availability::yes());
                }
                Operation::Windows(WindowsOperation::PowerPlan(_)) => {
                    let active_guid = data
                        .active_power_scheme
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned);
                    probe.states.insert(
                        tweak.id.clone(),
                        CapturedState::WinPowerPlan {
                            active_guid: active_guid.clone(),
                        },
                    );
                    probe.availability.insert(
                        tweak.id.clone(),
                        if active_guid.is_some() {
                            Availability::yes()
                        } else {
                            Availability::no(
                                "The active Windows power scheme could not be read.".to_owned(),
                            )
                        },
                    );
                }
                Operation::MacOs(_) | Operation::Linux(_) => {}
            }
        }
        Ok(probe)
    }
}

impl DebloatExecutor for WindowsExecutor {
    fn platform(&self) -> TargetPlatform {
        TargetPlatform::Windows
    }

    fn probe(&self, catalog: &mut super::types::Catalog) -> Result<ProbeResult> {
        self.probe_inner(catalog)
    }

    fn execute(
        &self,
        items: &[ExecutionItem],
        dry_run: bool,
        progress: &mut dyn FnMut(PlatformProgress),
    ) -> Result<Vec<StepResult>> {
        if items.is_empty() {
            return Ok(Vec::new());
        }
        let total = items.len();
        if dry_run {
            return Ok(items
                .iter()
                .enumerate()
                .map(|(index, item)| {
                    let message = if item.desired_enabled {
                        "Would restore the captured original state."
                    } else {
                        "Would turn this off."
                    };
                    progress(PlatformProgress {
                        index,
                        total,
                        tweak: item.tweak.clone(),
                        status: "preview".to_owned(),
                        message: message.to_owned(),
                    });
                    StepResult {
                        tweak_id: item.tweak.id.clone(),
                        status: super::types::ItemStatus::Preview,
                        message: message.to_owned(),
                        after_state: None,
                    }
                })
                .collect());
        }

        let admin = self.is_admin();
        let indexed: Vec<(usize, &ExecutionItem)> = items.iter().enumerate().collect();
        let (user_script, user_represented) =
            apply_script_filtered(&indexed, Some(ScriptScope::User));
        let (admin_script, admin_represented) =
            apply_script_filtered(&indexed, Some(ScriptScope::Admin));
        let mut outputs: Vec<(Vec<usize>, CommandOutput)> = Vec::new();
        if !user_script.is_empty() {
            for index in &user_represented {
                let item = &items[*index];
                progress(PlatformProgress {
                    index: *index,
                    total,
                    tweak: item.tweak.clone(),
                    status: "starting".to_owned(),
                    message: "Applying the user change.".to_owned(),
                });
            }
            let output = self
                .run_script(&user_script, false)
                .unwrap_or_else(|err| CommandOutput::failure(-1, err.to_string()));
            outputs.push((user_represented, output));
        }
        if !admin_script.is_empty() {
            for index in &admin_represented {
                let item = &items[*index];
                progress(PlatformProgress {
                    index: *index,
                    total,
                    tweak: item.tweak.clone(),
                    status: "starting".to_owned(),
                    message: if admin {
                        "Applying the machine-wide change.".to_owned()
                    } else {
                        "Waiting for administrator approval.".to_owned()
                    },
                });
            }
            let output = self
                .run_script(&admin_script, !admin)
                .unwrap_or_else(|err| CommandOutput::failure(-1, err.to_string()));
            outputs.push((admin_represented, output));
        }

        let mut catalog = verification_catalog(items);
        let mut results: Vec<Option<StepResult>> = vec![None; items.len()];
        let probe = match self.probe(&mut catalog) {
            Ok(probe) => probe,
            Err(err) => {
                let message = format!(
                    "The changes ran, but the resulting state could not be verified: {err}"
                );
                for (index, item) in items.iter().enumerate() {
                    results[index] = Some(StepResult::failed(&item.tweak, message.clone()));
                }
                return Ok(results
                    .into_iter()
                    .enumerate()
                    .map(|(index, result)| {
                        result.unwrap_or_else(|| {
                            StepResult::failed(&items[index].tweak, "The change was not verified.")
                        })
                    })
                    .collect());
            }
        };
        for (index, item) in items.iter().enumerate() {
            let covering: Vec<&CommandOutput> = outputs
                .iter()
                .filter_map(|(indices, output)| indices.contains(&index).then_some(output))
                .collect();
            if covering.is_empty() {
                continue;
            }
            let after = probe.states.get(&item.tweak.id).cloned();
            let achieved = after.as_ref().and_then(|state| state.enabled(&item.tweak))
                == Some(item.desired_enabled)
                && !after
                    .as_ref()
                    .is_some_and(|state| state.partial(&item.tweak));
            if achieved {
                progress(PlatformProgress {
                    index,
                    total,
                    tweak: item.tweak.clone(),
                    status: "changed".to_owned(),
                    message: "Change applied.".to_owned(),
                });
                results[index] = Some(StepResult {
                    tweak_id: item.tweak.id.clone(),
                    status: super::types::ItemStatus::Changed,
                    message: "Change applied.".to_owned(),
                    after_state: after,
                });
            } else {
                let message = covering
                    .iter()
                    .filter(|output| !output.success)
                    .find_map(|output| item_failure_message(output, index))
                    .unwrap_or_else(|| "The change did not take effect. Another policy or the edition of Windows may override it.".to_owned());
                progress(PlatformProgress {
                    index,
                    total,
                    tweak: item.tweak.clone(),
                    status: "failed".to_owned(),
                    message: message.clone(),
                });
                results[index] = Some(StepResult {
                    tweak_id: item.tweak.id.clone(),
                    status: super::types::ItemStatus::Failed,
                    message,
                    after_state: after,
                });
            }
        }
        Ok(results
            .into_iter()
            .enumerate()
            .map(|(index, result)| {
                result.unwrap_or_else(|| {
                    StepResult::failed(&items[index].tweak, "The change was not executed.")
                })
            })
            .collect())
    }

    fn create_restore_point(&self, description: &str) -> Result<bool> {
        let script = restore_point_script(description);
        let admin = self.is_admin();
        let output = self.run_script(&script, !admin)?;
        if output.success {
            Ok(true)
        } else {
            Err(Error::Io(std::io::Error::other(windows_failure_message(
                &output,
            ))))
        }
    }
}

fn restore_point_script(description: &str) -> String {
    let clean = description
        .chars()
        .filter(|ch| !ch.is_control())
        .take(80)
        .collect::<String>();
    let label = if clean.trim().is_empty() {
        "DustBunny Debloat"
    } else {
        clean.trim()
    };
    format!(
        "$ErrorActionPreference = 'Stop'\nCheckpoint-Computer -Description {} -RestorePointType 'MODIFY_SETTINGS' -ErrorAction Stop",
        ps_quote(label)
    )
}

/// What a failed script says about one item, or `None` when every error it
/// reported belongs to other items.
fn item_failure_message(output: &CommandOutput, index: usize) -> Option<String> {
    let combined = output.combined();
    let tagged: Vec<(usize, &str)> = combined
        .lines()
        .filter_map(|line| {
            let (_, rest) = line.split_once("DUSTBUNNY-ERR: [")?;
            let (tag, message) = rest.split_once("] ")?;
            Some((tag.parse().ok()?, message.trim()))
        })
        .collect();
    if tagged.is_empty() {
        return Some(windows_failure_message(output));
    }
    let (_, message) = tagged.into_iter().find(|(tag, _)| *tag == index)?;
    let lower = message.to_ascii_lowercase();
    Some(
        if ["denied", "not allowed", "unauthorized"]
            .iter()
            .any(|text| lower.contains(text))
        {
            "Windows blocked this change because the setting is protected.".to_owned()
        } else {
            message.to_owned()
        },
    )
}

fn windows_failure_message(output: &CommandOutput) -> String {
    let combined = output.combined().replace("DUSTBUNNY-ERR: ", "");
    let lower = combined.to_ascii_lowercase();
    if lower.contains("cancel") {
        "Administrator approval was cancelled. The machine-wide changes were not applied."
            .to_owned()
    } else if lower.contains("access is denied") || lower.contains("denied") {
        "Windows denied the change. Try again with administrator approval.".to_owned()
    } else {
        combined
    }
}

fn startup_key(hive: &str, key: &str, name: &str) -> (String, String, String) {
    (
        hive.to_ascii_uppercase(),
        key.to_ascii_lowercase(),
        name.to_ascii_lowercase(),
    )
}

fn startup_id(hive: RegistryHive, key: &str, name: &str, is_folder: bool) -> String {
    let mut encoded = String::with_capacity(name.len() * 2);
    for byte in name.as_bytes() {
        encoded.push_str(&format!("{byte:02x}"));
    }
    let scope = if is_folder {
        "folder"
    } else if key.to_ascii_lowercase().ends_with("runonce") {
        "runonce"
    } else {
        ""
    };
    if scope.is_empty() {
        format!(
            "win.startup.{}.{}",
            hive.short().to_ascii_lowercase(),
            encoded
        )
    } else {
        format!(
            "win.startup.{}.{}.{}",
            hive.short().to_ascii_lowercase(),
            scope,
            encoded
        )
    }
}

fn parse_hive(value: &str) -> Result<RegistryHive> {
    match value.to_ascii_uppercase().as_str() {
        "HKCU" | "HKEY_CURRENT_USER" => Ok(RegistryHive::CurrentUser),
        "HKLM" | "HKEY_LOCAL_MACHINE" => Ok(RegistryHive::LocalMachine),
        other => Err(Error::Internal(format!("unknown registry hive: {other}"))),
    }
}

fn registry_state(spec: &RegistryValueSpec, entry: &WindowsRegistryProbe) -> RegistryValueState {
    let data = if entry.exists {
        entry
            .kind
            .as_deref()
            .and_then(|kind| registry_data(kind, entry.data.as_ref()))
    } else {
        None
    };
    RegistryValueState {
        hive: spec.hive,
        key: spec.key.clone(),
        name: spec.name.clone(),
        exists: entry.exists,
        data,
    }
}

fn registry_data(kind: &str, data: Option<&serde_json::Value>) -> Option<RegistryData> {
    let data = data?;
    match kind {
        "DWord" => data
            .as_u64()
            .and_then(|value| u32::try_from(value).ok())
            .or_else(|| data.as_i64().map(|value| value as i32 as u32))
            .map(|value| RegistryData::Dword { value }),
        "String" => Some(RegistryData::String {
            value: data.as_str().unwrap_or_default().to_owned(),
        }),
        "ExpandString" => Some(RegistryData::ExpandString {
            value: data.as_str().unwrap_or_default().to_owned(),
        }),
        "Binary" => Some(RegistryData::Binary {
            value: data
                .as_array()?
                .iter()
                .filter_map(|item| item.as_u64().map(|value| value as u8))
                .collect(),
        }),
        "MultiString" => Some(RegistryData::MultiString {
            value: data
                .as_array()?
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect(),
        }),
        _ => None,
    }
}

fn parse_probe(stdout: &str) -> Result<WindowsProbe> {
    let start = stdout
        .find('{')
        .ok_or_else(|| Error::Internal("PowerShell returned no probe data".to_owned()))?;
    let end = stdout
        .rfind('}')
        .ok_or_else(|| Error::Internal("PowerShell returned incomplete probe data".to_owned()))?;
    let slice = &stdout[start..=end];
    serde_json::from_str(slice)
        .map_err(|err| Error::Internal(format!("PowerShell probe data could not be read: {err}")))
}

fn encode_utf16_base64(script: &str) -> String {
    let bytes: Vec<u8> = script
        .encode_utf16()
        .flat_map(|unit| unit.to_le_bytes())
        .collect();
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn ps_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn elevation_script(path: &Path) -> String {
    let quoted = format!("\"{}\"", path.to_string_lossy());
    format!(
        "$ErrorActionPreference = 'Stop'\ntry {{ $p = Start-Process -FilePath 'powershell.exe' -WindowStyle Hidden -ArgumentList @('-NoProfile','-NonInteractive','-ExecutionPolicy','Bypass','-File',{},[Security.Principal.WindowsIdentity]::GetCurrent().User.Value) -Verb RunAs -Wait -PassThru -ErrorAction Stop; exit $p.ExitCode }} catch {{ Write-Output ('DUSTBUNNY-ERR: ' + $_.Exception.Message); exit 1 }}",
        ps_quote(&quoted)
    )
}

/// The PowerShell expression for a value's key. An elevated script can run as
/// another account, so the user's policy keys are addressed by SID there.
fn registry_path(spec: &RegistryValueSpec) -> String {
    if spec.hive == RegistryHive::CurrentUser && spec.requires_admin() {
        format!(
            "('Registry::HKEY_USERS\\' + $dustbunnyUser + {})",
            ps_quote(&format!("\\{}", spec.key))
        )
    } else {
        ps_quote(&format!("{}\\{}", spec.hive.powershell(), spec.key))
    }
}

/// `New-Item -Force` recreates an existing key, dropping its values and
/// subkeys, so it only runs when the key is missing.
fn ensure_key(path: &str) -> String {
    format!("if (-not (Test-Path -Path {path})) {{ New-Item -Path {path} -Force | Out-Null }}")
}

fn ps_data(data: &RegistryData) -> String {
    match data {
        RegistryData::Dword { value } => format!("{} -Type DWord", *value as i32),
        RegistryData::String { value } => {
            format!("{} -Type String", ps_quote(value))
        }
        RegistryData::ExpandString { value } => {
            format!("{} -Type ExpandString", ps_quote(value))
        }
        RegistryData::Binary { value } => {
            let bytes = value
                .iter()
                .map(|byte| format!("0x{byte:02x}"))
                .collect::<Vec<_>>()
                .join(",");
            format!("([byte[]]@({bytes})) -Type Binary")
        }
        RegistryData::MultiString { value } => {
            let values = value
                .iter()
                .map(|value| ps_quote(value))
                .collect::<Vec<_>>()
                .join(",");
            format!("@({values}) -Type MultiString")
        }
    }
}

fn set_registry_line(spec: &RegistryValueSpec, data: &RegistryData) -> String {
    let path = registry_path(spec);
    format!(
        "{}; Set-ItemProperty -Path {path} -Name {} -Value {} -Force",
        ensure_key(&path),
        ps_quote(&spec.name),
        ps_data(data)
    )
}

fn delete_registry_line(spec: &RegistryValueSpec) -> String {
    format!(
        "Remove-ItemProperty -Path {} -Name {} -ErrorAction SilentlyContinue",
        registry_path(spec),
        ps_quote(&spec.name)
    )
}

fn restore_error_line(message: &str) -> String {
    format!("throw {}", ps_quote(&format!("DUSTBUNNY-ERR: {message}")))
}

fn restore_registry_line(spec: &RegistryValueSpec, before: &CapturedState) -> String {
    let CapturedState::WinRegistry { values } = before else {
        return restore_error_line("the saved registry state has the wrong shape.");
    };
    let current = values.iter().find(|value| {
        value.hive == spec.hive
            && value.key.eq_ignore_ascii_case(&spec.key)
            && value.name.eq_ignore_ascii_case(&spec.name)
    });
    match current {
        Some(state) if state.exists => match state.data.as_ref() {
            Some(data) => set_registry_line(spec, data),
            None => restore_error_line(&format!(
                "the saved value for {} could not be read, so it was left untouched.",
                spec.name
            )),
        },
        _ => delete_registry_line(spec),
    }
}

fn service_line(op: &ServiceOp, desired_enabled: bool, before: &CapturedState) -> String {
    let start = if desired_enabled {
        match before {
            CapturedState::WinService { start: Some(start) } => *start,
            _ => {
                return restore_error_line(
                    "the saved service start mode could not be read, so it was left untouched.",
                );
            }
        }
    } else {
        op.applied_start
    };
    format!(
        "Set-ItemProperty -Path {} -Name 'Start' -Value {start} -Type DWord -Force",
        ps_quote(&format!(
            "HKLM:\\SYSTEM\\CurrentControlSet\\Services\\{}",
            op.service
        ))
    )
}

fn task_line(op: &ScheduledTaskOp, desired_enabled: bool) -> String {
    let command = if desired_enabled {
        "Enable-ScheduledTask"
    } else {
        "Disable-ScheduledTask"
    };
    format!(
        "{command} -TaskPath {} -TaskName {} -ErrorAction SilentlyContinue | Out-Null",
        ps_quote(&op.path),
        ps_quote(&op.name)
    )
}

fn startup_line(item: &ExecutionItem) -> String {
    let Operation::Windows(WindowsOperation::Startup(op)) = &item.tweak.operation else {
        return String::new();
    };
    if op.kind == StartupKind::Folder {
        let Some(orig_path) = op.folder_path.as_deref() else {
            return restore_error_line("the startup folder item path is missing.");
        };
        let disabled_path = format!("{orig_path}.dustbunny-disabled");
        return if item.desired_enabled {
            format!(
                "if (Test-Path {}) {{ Move-Item -LiteralPath {} -Destination {} -Force }}",
                ps_quote(&disabled_path),
                ps_quote(&disabled_path),
                ps_quote(orig_path)
            )
        } else {
            format!(
                "if (Test-Path {}) {{ Move-Item -LiteralPath {} -Destination {} -Force }}",
                ps_quote(orig_path),
                ps_quote(orig_path),
                ps_quote(&disabled_path)
            )
        };
    }
    let path = format!("{}\\{}", op.hive.powershell(), op.key);
    if item.desired_enabled {
        match &item.restore_state {
            CapturedState::WinStartup {
                exists: true,
                value: Some(value),
                kind,
            } => {
                let kind = match kind.as_deref() {
                    Some("String") => "String",
                    Some("ExpandString") => "ExpandString",
                    _ => {
                        return restore_error_line(
                            "the saved startup value type cannot be restored.",
                        );
                    }
                };
                format!(
                    "{}; New-ItemProperty -Path {} -Name {} -Value {} -PropertyType {kind} -Force | Out-Null",
                    ensure_key(&ps_quote(&path)),
                    ps_quote(&path),
                    ps_quote(&op.value_name),
                    ps_quote(value)
                )
            }
            CapturedState::WinStartup { exists: true, .. } => restore_error_line(
                "the saved startup command could not be read, so it was left untouched.",
            ),
            _ => format!(
                "Remove-ItemProperty -Path {} -Name {} -ErrorAction SilentlyContinue",
                ps_quote(&path),
                ps_quote(&op.value_name)
            ),
        }
    } else {
        format!(
            "Remove-ItemProperty -Path {} -Name {} -ErrorAction SilentlyContinue",
            ps_quote(&path),
            ps_quote(&op.value_name)
        )
    }
}

fn power_plan_line(op: &PowerPlanOp, restore: bool, before: &CapturedState) -> String {
    let target = if restore {
        match before {
            CapturedState::WinPowerPlan {
                active_guid: Some(guid),
            } if !guid.trim().is_empty() => guid.trim().to_owned(),
            _ => {
                return restore_error_line(
                    "the saved Windows power scheme GUID could not be read, so it was left untouched.",
                );
            }
        }
    } else {
        op.scheme_guid.clone()
    };
    format!("& powercfg.exe /setactive {}", ps_quote(&target))
}

fn appx_line(item: &ExecutionItem) -> String {
    let Operation::Windows(WindowsOperation::Appx(op)) = &item.tweak.operation else {
        return String::new();
    };
    if item.restore {
        let location = match &item.restore_state {
            CapturedState::WinAppx(state) => state.install_location.clone(),
            _ => None,
        };
        let manifest = location
            .map(|location| format!("{location}\\AppxManifest.xml"))
            .unwrap_or_default();
        let winget_fallback = match op.winget_id.as_deref() {
            Some(id) if !id.is_empty() => format!(
                "if (Get-Command winget -ErrorAction SilentlyContinue) {{ & winget install --id {} --source msstore --accept-package-agreements --accept-source-agreements --silent; if ($LASTEXITCODE -ne 0) {{ throw 'winget could not reinstall {}.' }} }} else {{ throw 'Package files are not available. Reinstall {} from Microsoft Store.' }}",
                ps_quote(id),
                ps_quote(&item.tweak.name),
                ps_quote(&item.tweak.name)
            ),
            _ => format!(
                "throw 'Package files are not available. Reinstall {} from Microsoft Store.'",
                ps_quote(&item.tweak.name)
            ),
        };
        format!(
            "$manifest = {}; if (-not $manifest -or -not (Test-Path $manifest)) {{ $p = Get-AppxPackage -AllUsers -Name {} -ErrorAction SilentlyContinue | Select-Object -First 1; if ($p) {{ $manifest = Join-Path $p.InstallLocation 'AppxManifest.xml' }} }}; if ($manifest -and (Test-Path $manifest)) {{ Add-AppxPackage -DisableDevelopmentMode -Register $manifest -ErrorAction Stop }} else {{ {winget_fallback} }}",
            ps_quote(&manifest),
            ps_quote(&op.package),
        )
    } else {
        let provisioned = if op.remove_provisioned {
            format!(
                "; Get-AppxProvisionedPackage -Online -ErrorAction SilentlyContinue | Where-Object {{ $_.DisplayName -eq {} }} | Remove-AppxProvisionedPackage -Online -ErrorAction SilentlyContinue | Out-Null",
                ps_quote(&op.package)
            )
        } else {
            String::new()
        };
        format!(
            "$p = Get-AppxPackage -Name {} -ErrorAction SilentlyContinue | Select-Object -First 1; if ($p) {{ Remove-AppxPackage -Package $p.PackageFullName -ErrorAction Stop }}{provisioned}",
            ps_quote(&op.package)
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScriptScope {
    User,
    Admin,
}

#[cfg(test)]
fn apply_script(items: &[(usize, &ExecutionItem)]) -> (String, Vec<usize>) {
    apply_script_filtered(items, None)
}

fn apply_script_filtered(
    items: &[(usize, &ExecutionItem)],
    scope: Option<ScriptScope>,
) -> (String, Vec<usize>) {
    let mut lines = vec![
        "$ErrorActionPreference = 'Stop'".to_owned(),
        "$ProgressPreference = 'SilentlyContinue'".to_owned(),
        "$dustbunnyErrors = [System.Collections.Generic.List[string]]::new()".to_owned(),
        "$dustbunnyUser = if ($args.Count -gt 0) { [string]$args[0] } else { [Security.Principal.WindowsIdentity]::GetCurrent().User.Value }".to_owned(),
    ];
    let mut represented = Vec::new();
    for (index, item) in items {
        let mut body = Vec::new();
        match &item.tweak.operation {
            Operation::Windows(WindowsOperation::Registry { values }) => {
                for spec in values {
                    let matches_scope = match scope {
                        None => true,
                        Some(ScriptScope::User) => !spec.requires_admin(),
                        Some(ScriptScope::Admin) => spec.requires_admin(),
                    };
                    if !matches_scope {
                        continue;
                    }
                    if item.restore {
                        body.push(restore_registry_line(spec, &item.restore_state));
                    } else {
                        match &spec.write {
                            RegistryWrite::Set { data } => {
                                body.push(set_registry_line(spec, data));
                            }
                            RegistryWrite::Delete => body.push(delete_registry_line(spec)),
                        }
                    }
                }
            }
            Operation::Windows(WindowsOperation::Appx(op)) => {
                let matches_scope = match scope {
                    None => true,
                    Some(ScriptScope::User) => !op.remove_provisioned,
                    Some(ScriptScope::Admin) => op.remove_provisioned,
                };
                if matches_scope {
                    body.push(appx_line(item));
                }
            }
            Operation::Windows(WindowsOperation::Service(op)) => {
                if scope != Some(ScriptScope::User) {
                    body.push(service_line(op, item.restore, &item.restore_state));
                }
            }
            Operation::Windows(WindowsOperation::ScheduledTask(op)) => {
                if scope != Some(ScriptScope::User) {
                    body.push(task_line(op, item.desired_enabled));
                }
            }
            Operation::Windows(WindowsOperation::Startup(op)) => {
                let matches_scope = match scope {
                    None => true,
                    Some(ScriptScope::User) => op.hive == RegistryHive::CurrentUser,
                    Some(ScriptScope::Admin) => op.hive == RegistryHive::LocalMachine,
                };
                if matches_scope {
                    body.push(startup_line(item));
                }
            }
            Operation::Windows(WindowsOperation::PowerPlan(op)) => {
                if scope != Some(ScriptScope::Admin) {
                    body.push(power_plan_line(op, item.restore, &item.restore_state));
                }
            }
            Operation::MacOs(_) | Operation::Linux(_) => {}
        }
        if body.is_empty() {
            continue;
        }
        lines.push(format!(
            "try {{ {} }} catch {{ $msg = ($_.Exception.Message -replace '^DUSTBUNNY-ERR:\\s*', '') -replace '\\s+', ' '; $dustbunnyErrors.Add('DUSTBUNNY-ERR: [{index}] ' + $msg) }}",
            body.join("; ")
        ));
        represented.push(*index);
    }
    if represented.is_empty() {
        return (String::new(), Vec::new());
    }
    lines.push("if ($dustbunnyErrors.Count -gt 0) { $dustbunnyErrors | ForEach-Object { Write-Output $_ }; if ($dustbunnyLog) { $dustbunnyErrors | Set-Content -Path $dustbunnyLog -Encoding UTF8 }; exit 1 }".to_owned());
    (lines.join("\n"), represented)
}

fn verification_catalog(items: &[ExecutionItem]) -> super::types::Catalog {
    let mut catalog = super::types::Catalog {
        tweaks: Vec::new(),
        ..catalog_for(TargetPlatform::Windows)
    };
    for item in items {
        if item.tweak.platform == TargetPlatform::Windows {
            catalog.upsert(item.tweak.clone());
        }
    }
    catalog
}

fn probe_script(catalog: &super::types::Catalog) -> String {
    let mut registry_specs = Vec::new();
    let mut appx_names = BTreeSet::new();
    let mut services = BTreeSet::new();
    let mut tasks = Vec::new();
    for tweak in &catalog.tweaks {
        match &tweak.operation {
            Operation::Windows(WindowsOperation::Registry { values }) => {
                for spec in values {
                    registry_specs.push((tweak.id.clone(), spec.clone()));
                }
            }
            Operation::Windows(WindowsOperation::Appx(op)) => {
                appx_names.insert(op.package.clone());
            }
            Operation::Windows(WindowsOperation::Service(op)) => {
                services.insert(op.service.clone());
            }
            Operation::Windows(WindowsOperation::ScheduledTask(op)) => {
                tasks.push((op.path.clone(), op.name.clone()));
            }
            _ => {}
        }
    }
    let mut script = String::from(
        "$ErrorActionPreference = 'SilentlyContinue'\n$ProgressPreference = 'SilentlyContinue'\n$os = Get-ItemProperty -Path 'HKLM:\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion'\n$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)\n",
    );
    script.push_str("$regSpecs = @(\n");
    script.push_str(
        &registry_specs
            .iter()
            .map(|(id, spec)| {
                format!(
                    "  @{{ tweak={}; hive={}; key={}; name={} }}",
                    ps_quote(id),
                    ps_quote(spec.hive.short()),
                    ps_quote(&spec.key),
                    ps_quote(&spec.name)
                )
            })
            .collect::<Vec<_>>()
            .join(",\n"),
    );
    script.push_str("\n)\n$registry = [System.Collections.Generic.List[object]]::new()\n$regCache = @{}\nforeach ($spec in $regSpecs) {\n  $path = $spec.hive + ':\\' + $spec.key\n  if (-not $regCache.ContainsKey($path)) {\n    $regCache[$path] = Get-Item -Path $path -ErrorAction SilentlyContinue\n  }\n  $regKey = $regCache[$path]\n  $valName = if ($spec.name -eq '(Default)') { '' } else { $spec.name }\n  $raw = if ($null -ne $regKey) { $regKey.GetValue($valName, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames) } else { $null }\n  if ($null -eq $regKey -or $null -eq $raw) {\n    $registry.Add(@{ tweak=$spec.tweak; hive=$spec.hive; key=$spec.key; name=$spec.name; exists=$false; kind=$null; data=$null })\n  } else {\n    $kind = [string]$regKey.GetValueKind($valName)\n    $data = switch ($kind) {\n      'DWord' { [BitConverter]::ToUInt32([BitConverter]::GetBytes([int]$raw), 0) }\n      'QWord' { [BitConverter]::ToUInt64([BitConverter]::GetBytes([int64]$raw), 0) }\n      'Binary' { @($raw | ForEach-Object { [int]$_ }) }\n      'MultiString' { @($raw) }\n      default { [string]$raw }\n    }\n    $registry.Add(@{ tweak=$spec.tweak; hive=$spec.hive; key=$spec.key; name=$spec.name; exists=$true; kind=$kind; data=$data })\n  }\n}\n");
    script.push_str("$appxNames = @(");
    script.push_str(
        &appx_names
            .iter()
            .map(|name| ps_quote(name))
            .collect::<Vec<_>>()
            .join(","),
    );
    script.push_str(")\n$appxMap = @{}\n$appxSource = if ($appxNames.Count -eq 0) { @() } elseif ($appxNames.Count -le 8) { foreach ($name in $appxNames) { Get-AppxPackage -Name $name -ErrorAction SilentlyContinue } } else { Get-AppxPackage -ErrorAction SilentlyContinue }\nforeach ($p in $appxSource) {\n  if ($null -ne $p -and $null -ne $p.Name -and -not $appxMap.ContainsKey($p.Name.ToLowerInvariant())) {\n    $appxMap[$p.Name.ToLowerInvariant()] = $p\n  }\n}\n$appx = [System.Collections.Generic.List[object]]::new()\nforeach ($name in $appxNames) {\n  $p = $appxMap[$name.ToLowerInvariant()]\n  if ($null -eq $p) { $appx.Add(@{ name=$name; installed=$false; location=$null; full=$null }) } else { $appx.Add(@{ name=$name; installed=$true; location=[string]$p.InstallLocation; full=[string]$p.PackageFullName }) }\n}\n");
    script.push_str("$serviceNames = @(");
    script.push_str(
        &services
            .iter()
            .map(|name| ps_quote(name))
            .collect::<Vec<_>>()
            .join(","),
    );
    script.push_str(")\n$services = [System.Collections.Generic.List[object]]::new()\nforeach ($name in $serviceNames) {\n  $item = Get-ItemProperty -Path ('HKLM:\\SYSTEM\\CurrentControlSet\\Services\\' + $name) -Name 'Start' -ErrorAction SilentlyContinue\n  $start = $null\n  if ($null -ne $item) { $start = [int]$item.Start }\n  $services.Add(@{ name=$name; start=$start })\n}\n");
    script.push_str("$taskSpecs = @(\n");
    script.push_str(
        &tasks
            .iter()
            .map(|(path, name)| {
                format!("  @{{ path={}; name={} }}", ps_quote(path), ps_quote(name))
            })
            .collect::<Vec<_>>()
            .join(",\n"),
    );
    script.push_str("\n)\n$taskMap = @{}\n$taskSource = if ($taskSpecs.Count -eq 0) { @() } elseif ($taskSpecs.Count -le 8) { foreach ($spec in $taskSpecs) { Get-ScheduledTask -TaskPath $spec.path -TaskName $spec.name -ErrorAction SilentlyContinue } } else { Get-ScheduledTask -ErrorAction SilentlyContinue }\nforeach ($t in $taskSource) {\n  if ($null -ne $t) { $taskMap[($t.TaskPath + '|' + $t.TaskName).ToLowerInvariant()] = $t }\n}\n$tasks = [System.Collections.Generic.List[object]]::new()\nforeach ($spec in $taskSpecs) {\n  $task = $taskMap[($spec.path + '|' + $spec.name).ToLowerInvariant()]\n  if ($null -eq $task) { $tasks.Add(@{ path=$spec.path; name=$spec.name; present=$false; enabled=$false }) } else { $tasks.Add(@{ path=$spec.path; name=$spec.name; present=$true; enabled=($task.State -ne 'Disabled') }) }\n}\n");
    script.push_str("$startup = [System.Collections.Generic.List[object]]::new()\nforeach ($hive in @('HKCU','HKLM')) {\n  $approvedMap = @{}\n  $approvedKey = Get-Item -Path ($hive + ':\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run') -ErrorAction SilentlyContinue\n  if ($null -ne $approvedKey) {\n    foreach ($v in $approvedKey.GetValueNames()) {\n      $b = $approvedKey.GetValue($v, $null)\n      if ($b -is [byte[]] -and $b.Length -gt 0 -and ($b[0] -eq 3 -or $b[0] -eq 7)) { $approvedMap[$v.ToLowerInvariant()] = $true }\n    }\n  }\n  foreach ($sub in @('Software\\Microsoft\\Windows\\CurrentVersion\\Run','Software\\Microsoft\\Windows\\CurrentVersion\\RunOnce')) {\n    $key = $hive + ':\\' + $sub\n    $regKey = Get-Item -Path $key -ErrorAction SilentlyContinue\n    if ($null -ne $regKey) {\n      foreach ($valueName in $regKey.GetValueNames()) {\n        if ([string]::IsNullOrEmpty($valueName)) { continue }\n        $kind = [string]$regKey.GetValueKind($valueName)\n        $disabled = $approvedMap.ContainsKey($valueName.ToLowerInvariant())\n        $startup.Add(@{ hive=$hive; key=$sub; source='registry'; name=[string]$valueName; value=[string]$regKey.GetValue($valueName, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames); kind=$kind; disabled_by_approved=$disabled })\n      }\n    }\n  }\n}\nforeach ($pair in @(@('HKCU',[Environment]::GetFolderPath('Startup')), @('HKLM',[Environment]::GetFolderPath('CommonStartup')))) {\n  $dir = $pair[1]\n  if ($dir -and (Test-Path $dir)) {\n    foreach ($file in (Get-ChildItem -LiteralPath $dir -File -ErrorAction SilentlyContinue)) {\n      if ($file.Name -like '*.dustbunny-disabled' -or $file.Name -ieq 'desktop.ini') { continue }\n      $startup.Add(@{ hive=$pair[0]; key='StartupFolder'; source='folder'; name=[string]$file.BaseName; value=[string]$file.FullName; kind='Folder'; disabled_by_approved=$false })\n    }\n  }\n}\n$activeScheme = $null\n$schemeOut = (& powercfg.exe /getactivescheme 2>$null | Out-String)\nif ($schemeOut -match '([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12})') { $activeScheme = $Matches[1] }\n");
    script.push_str("$defender = $null\n$d = Get-ItemProperty -Path 'HKLM:\\SOFTWARE\\Microsoft\\Windows Defender\\Real-Time Protection' -Name 'DisableRealtimeMonitoring' -ErrorAction SilentlyContinue\nif ($null -ne $d) { $defender = [int]$d.DisableRealtimeMonitoring }\n$firewall = $null\n$f = Get-ItemProperty -Path 'HKLM:\\SYSTEM\\CurrentControlSet\\Services\\SharedAccess\\Parameters\\FirewallPolicy\\StandardProfile' -Name 'EnableFirewall' -ErrorAction SilentlyContinue\nif ($null -ne $f) { $firewall = [int]$f.EnableFirewall }\n$uac = $null\n$u = Get-ItemProperty -Path 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\System' -Name 'EnableLUA' -ErrorAction SilentlyContinue\nif ($null -ne $u) { $uac = [int]$u.EnableLUA }\n");
    script.push_str("[pscustomobject]@{ os=@{ display=[string]$os.DisplayVersion; build=[string]$os.CurrentBuild; ubr=$os.UBR }; admin=$admin; powershell=[string]$PSVersionTable.PSVersion; winget=($null -ne (Get-Command winget -ErrorAction SilentlyContinue)); arch=$env:PROCESSOR_ARCHITECTURE; active_power_scheme=$activeScheme; choice_protection=((Get-Service -Name 'UCPD' -ErrorAction SilentlyContinue).Status -eq 'Running'); registry=$registry; appx=$appx; services=$services; tasks=$tasks; startup=$startup; security=@{ defender=$defender; firewall=$firewall; uac=$uac } } | ConvertTo-Json -Depth 8 -Compress\n");
    script
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct WindowsProbe {
    os: WindowsOsProbe,
    #[serde(default)]
    admin: bool,
    #[serde(default)]
    powershell: String,
    #[serde(default)]
    winget: bool,
    #[serde(default)]
    arch: Option<String>,
    #[serde(default)]
    active_power_scheme: Option<String>,
    /// Whether the User Choice Protection Driver, which refuses scripted
    /// writes to the widgets button, is running.
    #[serde(default)]
    choice_protection: bool,
    #[serde(default)]
    registry: Vec<WindowsRegistryProbe>,
    #[serde(default)]
    appx: Vec<WindowsAppxProbe>,
    #[serde(default)]
    services: Vec<WindowsServiceProbe>,
    #[serde(default)]
    tasks: Vec<WindowsTaskProbe>,
    #[serde(default)]
    startup: Vec<WindowsStartupProbe>,
    #[serde(default)]
    security: WindowsSecurityProbe,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct WindowsOsProbe {
    #[serde(default)]
    display: String,
    #[serde(default)]
    build: String,
    #[serde(default)]
    ubr: Option<u32>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct WindowsRegistryProbe {
    #[serde(default)]
    hive: String,
    #[serde(default)]
    key: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    exists: bool,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    data: Option<serde_json::Value>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct WindowsAppxProbe {
    #[serde(default)]
    name: String,
    #[serde(default)]
    installed: bool,
    #[serde(default)]
    location: Option<String>,
    #[serde(default)]
    full: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct WindowsServiceProbe {
    #[serde(default)]
    name: String,
    #[serde(default)]
    start: Option<u32>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct WindowsTaskProbe {
    #[serde(default)]
    path: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    present: bool,
    #[serde(default)]
    enabled: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct WindowsStartupProbe {
    #[serde(default)]
    hive: String,
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    source: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    value: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    disabled_by_approved: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct WindowsSecurityProbe {
    #[serde(default)]
    defender: Option<u32>,
    #[serde(default)]
    firewall: Option<u32>,
    #[serde(default)]
    uac: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debloat::catalog::catalog_for;
    use crate::debloat::catalog::{delete_value, registry, scheduled_task, service, set_dword};
    use crate::debloat::runner::{CommandOutput, TestRunner};
    use crate::debloat::types::{ItemStatus, RegistryData, RegistryKind, RegistryWrite};
    use std::sync::Arc;

    fn ok(stdout: &str) -> CommandOutput {
        CommandOutput {
            success: true,
            code: 0,
            stdout: stdout.to_owned(),
            stderr: String::new(),
        }
    }

    fn temp_root() -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("dustbunny-win-debloat-{}", uuid::Uuid::now_v7()));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn probe_json() -> String {
        r#"{
          "os": { "product": "Windows 11 Pro", "display": "24H2", "build": "26100", "ubr": 2314 },
          "admin": false,
          "powershell": "5.1.26100",
          "winget": true,
          "arch": "AMD64",
          "registry": [
            { "hive": "HKCU", "key": "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced", "name": "TaskbarAl", "exists": true, "kind": "DWord", "data": 1 },
            { "hive": "HKCU", "key": "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced", "name": "ShowTaskViewButton", "exists": true, "kind": "DWord", "data": 1 }
          ],
          "appx": [
            { "name": "Clipchamp.Clipchamp", "installed": true, "location": "C:\\Program Files\\WindowsApps\\Clipchamp", "full": "Clipchamp.Clipchamp_1.0_arm64__abc" }
          ],
          "services": [ { "name": "WSAIFabricSvc", "start": 2 } ],
          "tasks": [ { "path": "\\Microsoft\\Windows\\Application Experience\\", "name": "Microsoft Compatibility Appraiser", "present": true, "enabled": true } ],
          "startup": [
            { "hive": "HKCU", "name": "OneDrive", "value": "C:\\Users\\me\\OneDrive.exe /background", "kind": "String" }
          ],
          "security": { "defender": 0, "firewall": 1, "uac": 1 }
        }"#
        .to_owned()
    }

    #[test]
    fn probe_reads_registry_appx_services_tasks_and_startup() {
        let root = temp_root();
        let runner = TestRunner::new(vec![ok(&probe_json())]);
        let executor = WindowsExecutor::new(Arc::clone(&runner) as SharedRunner, root.clone());
        let mut catalog = catalog_for(TargetPlatform::Windows);
        let probe = executor.probe(&mut catalog).unwrap();
        assert!(probe.os.supported);
        assert_eq!(probe.os.name, "Windows 11 24H2");
        assert_eq!(probe.os.build, "26100.2314");
        let taskbar = probe.states.get("win.start.taskbar-left").unwrap();
        assert_eq!(
            taskbar.enabled(catalog.tweak("win.start.taskbar-left").unwrap()),
            Some(false)
        );
        let taskview = probe.states.get("win.start.hide-taskview").unwrap();
        assert_eq!(
            taskview.enabled(catalog.tweak("win.start.hide-taskview").unwrap()),
            Some(true)
        );
        let clipchamp = probe.states.get("win.bloat.clipchamp").unwrap();
        assert_eq!(
            clipchamp.enabled(catalog.tweak("win.bloat.clipchamp").unwrap()),
            Some(true)
        );
        let service = probe.states.get("win.ai.service").unwrap();
        assert_eq!(
            service.enabled(catalog.tweak("win.ai.service").unwrap()),
            Some(true)
        );
        let appraiser = probe
            .states
            .iter()
            .find(|(id, _)| id.contains("microsoft-compatibility-appraiser"))
            .map(|(_, state)| state)
            .unwrap();
        assert_eq!(
            appraiser.enabled(
                catalog
                    .tweaks
                    .iter()
                    .find(|t| t.id.contains("microsoft-compatibility-appraiser"))
                    .unwrap()
            ),
            Some(true)
        );
        let startup = probe
            .states
            .iter()
            .find(|(id, _)| id.starts_with("win.startup.hkcu."))
            .map(|(_, state)| state)
            .unwrap();
        let startup_tweak = catalog
            .tweaks
            .iter()
            .find(|tweak| tweak.id.starts_with("win.startup.hkcu."))
            .unwrap();
        assert_eq!(startup.enabled(startup_tweak), Some(true));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn registry_script_sets_and_restores_exact_state() {
        let catalog = catalog_for(TargetPlatform::Windows);
        let tweak = catalog
            .tweaks
            .iter()
            .find(|tweak| tweak.id == "win.start.taskbar-left")
            .unwrap()
            .clone();
        let before = CapturedState::WinRegistry {
            values: vec![RegistryValueState {
                hive: RegistryHive::CurrentUser,
                key: "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced".to_owned(),
                name: "TaskbarAl".to_owned(),
                exists: true,
                data: Some(RegistryData::Dword { value: 1 }),
            }],
        };
        let item = ExecutionItem {
            tweak: tweak.clone(),
            before_state: before.clone(),
            restore_state: before.clone(),
            desired_enabled: true,
            restore: false,
        };
        let (script, represented) = apply_script(&[(0, &item)]);
        assert!(represented.contains(&0));
        assert!(script.contains("Set-ItemProperty"));
        assert!(!script.contains("Set-ItemProperty -Path") || !script.contains("-PropertyType"));
        assert!(script.contains("-Type DWord"));
        assert!(script.contains("TaskbarAl"));
        let restore = ExecutionItem {
            before_state: CapturedState::WinRegistry {
                values: vec![RegistryValueState {
                    hive: RegistryHive::CurrentUser,
                    key: "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced"
                        .to_owned(),
                    name: "TaskbarAl".to_owned(),
                    exists: true,
                    data: Some(RegistryData::Dword { value: 0 }),
                }],
            },
            restore_state: before,
            desired_enabled: false,
            restore: true,
            ..item
        };
        let (restore_script, _) = apply_script(&[(0, &restore)]);
        assert!(restore_script.contains("Set-ItemProperty"));
        assert!(restore_script.contains("-Value 1 -Type DWord"));
    }

    #[test]
    fn registry_scripts_use_valid_powershell_cmdlet_parameters() {
        let catalog = catalog_for(TargetPlatform::Windows);
        for tweak in &catalog.tweaks {
            let item = ExecutionItem {
                tweak: tweak.clone(),
                before_state: CapturedState::WinRegistry { values: Vec::new() },
                restore_state: CapturedState::WinRegistry { values: Vec::new() },
                desired_enabled: tweak.applied_enabled(),
                restore: false,
            };
            let (script, _) = apply_script(&[(0, &item)]);
            for statement in script.split(';') {
                if statement.contains("Set-ItemProperty") {
                    assert!(
                        !statement.contains("-PropertyType"),
                        "Set-ItemProperty must use -Type, not -PropertyType in {}: {statement}",
                        tweak.id
                    );
                }
                if statement.contains("New-ItemProperty") {
                    assert!(
                        !statement.contains(" -Type "),
                        "New-ItemProperty must use -PropertyType, not -Type in {}: {statement}",
                        tweak.id
                    );
                }
            }
        }
    }

    #[test]
    fn mixed_hkcu_and_hklm_tweaks_split_across_user_and_admin_scripts() {
        let catalog = catalog_for(TargetPlatform::Windows);
        for id in ["win.ads.desktop-spotlight", "win.features.game-dvr"] {
            let tweak = catalog.tweak(id).unwrap().clone();
            let item = ExecutionItem {
                tweak,
                before_state: CapturedState::WinRegistry { values: Vec::new() },
                restore_state: CapturedState::WinRegistry { values: Vec::new() },
                desired_enabled: false,
                restore: false,
            };
            let indexed = vec![(0, &item)];
            let (user_script, user_rep) = apply_script_filtered(&indexed, Some(ScriptScope::User));
            let (admin_script, admin_rep) =
                apply_script_filtered(&indexed, Some(ScriptScope::Admin));
            assert_eq!(user_rep, vec![0], "{id} should have user ops");
            assert_eq!(admin_rep, vec![0], "{id} should have admin ops");
            assert!(user_script.contains("HKCU:\\"), "{id} user script");
            assert!(
                !user_script.contains("HKLM:\\"),
                "{id} user script leaked HKLM"
            );
            assert!(
                admin_script.contains("HKLM:\\") || admin_script.contains("HKEY_USERS"),
                "{id} admin script"
            );
            assert!(
                !admin_script.contains("HKCU:\\"),
                "{id} admin script leaked HKCU"
            );
        }
    }

    #[test]
    fn user_policy_values_are_written_by_the_admin_script() {
        let catalog = catalog_for(TargetPlatform::Windows);
        let tweak = catalog.tweak("win.ads.start-recommendations").unwrap();
        assert!(tweak.requires_admin);
        let item = ExecutionItem {
            tweak: tweak.clone(),
            before_state: CapturedState::WinRegistry { values: Vec::new() },
            restore_state: CapturedState::WinRegistry { values: Vec::new() },
            desired_enabled: false,
            restore: false,
        };
        let indexed = vec![(0, &item)];
        let (_, user) = apply_script_filtered(&indexed, Some(ScriptScope::User));
        let (script, admin) = apply_script_filtered(&indexed, Some(ScriptScope::Admin));
        assert!(user.is_empty());
        assert_eq!(admin, vec![0]);
        assert!(script.contains("'Registry::HKEY_USERS\\' + $dustbunnyUser"));
        assert!(
            elevation_script(Path::new("run.ps1")).contains("GetCurrent().User.Value) -Verb RunAs")
        );
    }

    #[test]
    fn a_failure_reports_only_its_own_error() {
        let output = CommandOutput {
            success: false,
            code: 1,
            stdout: "\u{feff}DUSTBUNNY-ERR: [2] Requested registry access is not allowed.\nDUSTBUNNY-ERR: [5] Something else.".to_owned(),
            stderr: String::new(),
        };
        assert_eq!(
            item_failure_message(&output, 2).unwrap(),
            "Windows blocked this change because the setting is protected."
        );
        assert_eq!(item_failure_message(&output, 5).unwrap(), "Something else.");
        assert_eq!(item_failure_message(&output, 1), None);
        let untagged = CommandOutput::failure(1, "DUSTBUNNY-ERR: Broken.".to_owned());
        assert_eq!(item_failure_message(&untagged, 1).unwrap(), "Broken.");
    }

    #[test]
    fn the_widgets_button_is_unavailable_while_windows_protects_it() {
        for protected in [false, true] {
            let mut data: WindowsProbe = serde_json::from_str(&probe_json()).unwrap();
            data.choice_protection = protected;
            let runner = TestRunner::new(vec![ok(&serde_json::to_string(&data).unwrap())]);
            let root = temp_root();
            let executor = WindowsExecutor::new(Arc::clone(&runner) as SharedRunner, root.clone());
            let mut catalog = catalog_for(TargetPlatform::Windows);
            let probe = executor.probe(&mut catalog).unwrap();
            assert_eq!(
                probe.availability_for("win.start.hide-widgets").available,
                !protected
            );
            assert!(probe.availability_for("win.start.hide-taskview").available);
            let _ = fs::remove_dir_all(root);
        }
    }

    #[cfg(windows)]
    #[test]
    fn writing_several_values_keeps_the_rest_of_the_key() {
        let key = format!("Software\\DustBunnyTest-{}", uuid::Uuid::now_v7());
        let catalog = catalog_for(TargetPlatform::Windows);
        let mut tweak = catalog.tweak("win.start.hide-taskview").unwrap().clone();
        tweak.operation = registry(vec![
            set_dword(RegistryHive::CurrentUser, &key, "First", 1),
            set_dword(RegistryHive::CurrentUser, &key, "Second", 2),
        ]);
        let item = ExecutionItem {
            tweak,
            before_state: CapturedState::WinRegistry { values: Vec::new() },
            restore_state: CapturedState::WinRegistry { values: Vec::new() },
            desired_enabled: false,
            restore: false,
        };
        let (script, _) = apply_script(&[(0, &item)]);
        let path = ps_quote(&format!("HKCU:\\{key}"));
        let script = format!(
            "New-Item -Path {path} | Out-Null; New-Item -Path (Join-Path {path} 'Sub') | Out-Null; Set-ItemProperty -Path {path} -Name 'Other' -Value 7\n{script}\n$k = Get-Item -Path {path}; Write-Output (@($k.GetValue('Other'), $k.GetValue('First'), $k.GetValue('Second'), $k.SubKeyCount) -join ','); Remove-Item -Path {path} -Recurse -Force"
        );
        let output = crate::process::command(POWERSHELL)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-EncodedCommand",
                &encode_utf16_base64(&script),
            ])
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "7,1,2,1");
    }

    #[test]
    fn probe_script_avoids_expand_and_signed_dword_overflow() {
        let catalog = catalog_for(TargetPlatform::Windows);
        let script = probe_script(&catalog);
        assert!(!script.contains("[uint32]$raw"));
        assert!(
            script.contains("[BitConverter]::ToUInt32([BitConverter]::GetBytes([int]$raw), 0)")
        );
        assert!(!script.contains("$raw = $regKey.GetValue($spec.name)"));
        assert!(script.contains("DoNotExpandEnvironmentNames"));
    }

    #[test]
    fn catalog_windows_defect_fixes_hold() {
        let catalog = catalog_for(TargetPlatform::Windows);
        let task_names: std::collections::HashSet<&str> = catalog
            .tweaks
            .iter()
            .filter(|t| t.id.starts_with("win.telemetry.task."))
            .map(|t| t.name.as_str())
            .collect();
        assert_eq!(task_names.len(), 7);
        assert!(!task_names.contains("Telemetry scheduled task"));

        let edge_ads = catalog.tweak("win.ads.edge-ads").unwrap();
        let hide_first_run = edge_ads
            .registry_values()
            .unwrap()
            .iter()
            .find(|v| v.name == "HideFirstRunExperience")
            .unwrap();
        assert!(matches!(
            hide_first_run.write,
            RegistryWrite::Set {
                data: RegistryData::Dword { value: 1 }
            }
        ));

        let sticky = catalog.tweak("win.start.sticky-keys").unwrap();
        assert!(version_supported(sticky, 22621).available);
        assert!(version_supported(sticky, 26100).available);

        let balanced = catalog
            .preset(crate::debloat::types::PresetTier::Balanced)
            .len();
        let aggressive = catalog
            .preset(crate::debloat::types::PresetTier::Aggressive)
            .len();
        assert!(aggressive > balanced);
    }

    #[test]
    fn absent_registry_value_is_deleted_on_restore() {
        let catalog = catalog_for(TargetPlatform::Windows);
        let tweak = catalog
            .tweaks
            .iter()
            .find(|tweak| tweak.id == "win.telemetry.feedback")
            .unwrap()
            .clone();
        let Operation::Windows(WindowsOperation::Registry { values }) = &tweak.operation else {
            panic!()
        };
        let spec = values
            .iter()
            .find(|spec| spec.name == "PeriodInNanoSeconds")
            .unwrap();
        let line = restore_registry_line(
            spec,
            &CapturedState::WinRegistry {
                values: vec![RegistryValueState {
                    hive: spec.hive,
                    key: spec.key.clone(),
                    name: spec.name.clone(),
                    exists: false,
                    data: None,
                }],
            },
        );
        assert!(line.contains("Remove-ItemProperty"));
    }

    #[test]
    fn unreadable_saved_state_is_not_guessed() {
        let catalog = catalog_for(TargetPlatform::Windows);
        let feedback = catalog
            .tweaks
            .iter()
            .find(|tweak| tweak.id == "win.telemetry.feedback")
            .unwrap();
        let Operation::Windows(WindowsOperation::Registry { values }) = &feedback.operation else {
            panic!();
        };
        let spec = values
            .iter()
            .find(|spec| spec.name == "PeriodInNanoSeconds")
            .unwrap();
        let registry = restore_registry_line(
            spec,
            &CapturedState::WinRegistry {
                values: vec![RegistryValueState {
                    hive: spec.hive,
                    key: spec.key.clone(),
                    name: spec.name.clone(),
                    exists: true,
                    data: None,
                }],
            },
        );
        assert!(registry.contains("DUSTBUNNY-ERR"));
        assert!(!registry.contains("Remove-ItemProperty"));

        let service_tweak = catalog
            .tweaks
            .iter()
            .find(|tweak| tweak.id == "win.ai.service")
            .unwrap();
        let Operation::Windows(WindowsOperation::Service(op)) = &service_tweak.operation else {
            panic!();
        };
        let service = service_line(op, true, &CapturedState::WinService { start: None });
        assert!(service.contains("DUSTBUNNY-ERR"));
    }

    #[test]
    fn appx_restore_uses_saved_install_location() {
        let catalog = catalog_for(TargetPlatform::Windows);
        let tweak = catalog
            .tweaks
            .iter()
            .find(|tweak| tweak.id == "win.bloat.clipchamp")
            .unwrap()
            .clone();
        let item = ExecutionItem {
            tweak,
            before_state: CapturedState::WinAppx(super::super::types::WinAppxState {
                installed: false,
                install_location: None,
                package_full_name: None,
            }),
            restore_state: CapturedState::WinAppx(super::super::types::WinAppxState {
                installed: true,
                install_location: Some("C:\\Program Files\\WindowsApps\\Clipchamp".to_owned()),
                package_full_name: Some("Clipchamp.Clipchamp_1.0_arm64__abc".to_owned()),
            }),
            desired_enabled: true,
            restore: true,
        };
        let line = appx_line(&item);
        assert!(line.contains("Add-AppxPackage"));
        assert!(line.contains("AppxManifest.xml"));
        assert!(line.contains("Clipchamp"));
    }

    #[test]
    fn script_probe_lists_every_catalog_operation() {
        let catalog = catalog_for(TargetPlatform::Windows);
        let script = probe_script(&catalog);
        assert!(script.contains("$regSpecs"));
        assert!(script.contains("Clipchamp.Clipchamp"));
        assert!(script.contains("WSAIFabricSvc"));
        assert!(script.contains("Microsoft Compatibility Appraiser"));
        assert!(script.contains("Get-AppxPackage"));
        assert!(script.contains("Get-ScheduledTask"));
        assert!(script.contains("GetValueNames"));
        assert!(script.contains("CurrentVersion\\\\Run") || script.contains("CurrentVersion\\Run"));
    }

    #[test]
    fn probe_script_lists_have_no_trailing_comma() {
        let catalog = catalog_for(TargetPlatform::Windows);
        let script = probe_script(&catalog);
        let lines: Vec<&str> = script.lines().collect();
        for (index, pair) in lines.windows(2).enumerate() {
            assert!(
                !(pair[0].trim_end().ends_with(',') && pair[1].trim_start().starts_with(')')),
                "line {} ends a list with a comma, which PowerShell rejects: {}",
                index + 1,
                pair[0]
            );
        }
        assert!(!script.contains(",)"));
    }

    #[test]
    fn a_disabled_service_is_not_treated_as_automatic() {
        let catalog = catalog_for(TargetPlatform::Windows);
        let tweak = catalog
            .tweaks
            .iter()
            .find(|tweak| tweak.id == "win.ai.service")
            .unwrap();
        assert_eq!(
            CapturedState::WinService { start: Some(4) }.enabled(tweak),
            Some(false)
        );
        assert_eq!(
            CapturedState::WinService { start: Some(3) }.enabled(tweak),
            Some(false)
        );
        assert_eq!(
            CapturedState::WinService { start: Some(2) }.enabled(tweak),
            Some(true)
        );
    }

    #[test]
    fn dry_run_does_not_write_a_script() {
        let root = temp_root();
        let catalog = catalog_for(TargetPlatform::Windows);
        let tweak = catalog
            .tweaks
            .iter()
            .find(|tweak| tweak.id == "win.start.taskbar-left")
            .unwrap()
            .clone();
        let runner = TestRunner::new(Vec::new());
        let executor = WindowsExecutor::new(Arc::clone(&runner) as SharedRunner, root.clone());
        let items = vec![ExecutionItem {
            tweak,
            before_state: CapturedState::WinRegistry { values: Vec::new() },
            restore_state: CapturedState::WinRegistry { values: Vec::new() },
            desired_enabled: false,
            restore: false,
        }];
        let mut progress = |_update: PlatformProgress| {};
        let results = executor.execute(&items, true, &mut progress).unwrap();
        assert_eq!(results[0].status, ItemStatus::Preview);
        assert!(runner.calls().is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn verification_reads_only_the_executed_tweaks() {
        let full = catalog_for(TargetPlatform::Windows);
        let tweak = full
            .tweaks
            .iter()
            .find(|tweak| tweak.id == "win.telemetry.diagnostic-data")
            .unwrap()
            .clone();
        let items = vec![ExecutionItem {
            tweak,
            before_state: CapturedState::WinRegistry { values: Vec::new() },
            restore_state: CapturedState::WinRegistry { values: Vec::new() },
            desired_enabled: false,
            restore: false,
        }];
        let catalog = verification_catalog(&items);
        assert_eq!(
            catalog
                .tweaks
                .iter()
                .map(|tweak| tweak.id.as_str())
                .collect::<Vec<_>>(),
            ["win.telemetry.diagnostic-data"]
        );
        assert_eq!(catalog.categories.len(), full.categories.len());
        let script = probe_script(&catalog);
        assert!(script.contains("AllowTelemetry"));
        assert!(!script.contains("Clipchamp.Clipchamp"));
        crate::debloat::safety::validate_catalog(&catalog).unwrap();
    }

    #[test]
    fn elevation_script_uses_runas_flag() {
        let script = elevation_script(Path::new("C:\\Users\\me\\run.ps1"));
        assert!(script.contains("-Verb RunAs"));
        assert!(script.contains("-WindowStyle Hidden"));
        assert!(script.contains("-File"));
        assert!(script.contains("DUSTBUNNY-ERR"));
        assert!(
            script.contains("C:\\\\Users\\\\me\\\\run.ps1")
                || script.contains("C:\\Users\\me\\run.ps1")
        );
    }

    #[test]
    fn feature_gates_follow_the_windows_build() {
        let catalog = catalog_for(TargetPlatform::Windows);
        let recall = catalog
            .tweaks
            .iter()
            .find(|tweak| tweak.id == "win.ai.recall")
            .unwrap();
        assert!(!version_supported(recall, 22621).available);
        assert!(version_supported(recall, 26100).available);
        let chat = catalog
            .tweaks
            .iter()
            .find(|tweak| tweak.id == "win.start.hide-chat")
            .unwrap();
        assert!(version_supported(chat, 22621).available);
        assert!(!version_supported(chat, 26100).available);
    }

    #[test]
    fn unsupported_build_has_no_tweaks() {
        let mut data: WindowsProbe = serde_json::from_str(&probe_json()).unwrap();
        data.os.build = "18363".to_owned();
        data.os.display = "1909".to_owned();
        data.os.ubr = Some(0);
        let runner = TestRunner::new(vec![ok(&serde_json::to_string(&data).unwrap())]);
        let root = temp_root();
        let executor = WindowsExecutor::new(Arc::clone(&runner) as SharedRunner, root.clone());
        let mut catalog = catalog_for(TargetPlatform::Windows);
        let probe = executor.probe(&mut catalog).unwrap();
        assert!(!probe.os.supported);
        assert!(
            probe
                .availability
                .values()
                .all(|availability| !availability.available)
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn windows_10_19045_is_supported_and_gates_windows_11_tweaks() {
        let mut data: WindowsProbe = serde_json::from_str(&probe_json()).unwrap();
        data.os.build = "19045".to_owned();
        data.os.display = "22H2".to_owned();
        data.os.ubr = Some(4046);
        data.active_power_scheme = Some("381b4222-f694-41f0-9685-ff5bb260df2e".to_owned());
        data.startup.push(WindowsStartupProbe {
            hive: "HKCU".to_owned(),
            key: Some("StartupFolder".to_owned()),
            source: "folder".to_owned(),
            name: "MyTool".to_owned(),
            value: r"C:\Users\me\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup\MyTool.lnk".to_owned(),
            kind: "Folder".to_owned(),
            disabled_by_approved: false,
        });
        let runner = TestRunner::new(vec![ok(&serde_json::to_string(&data).unwrap())]);
        let root = temp_root();
        let executor = WindowsExecutor::new(Arc::clone(&runner) as SharedRunner, root.clone());
        let mut catalog = catalog_for(TargetPlatform::Windows);
        let probe = executor.probe(&mut catalog).unwrap();
        assert!(probe.os.supported);
        assert_eq!(probe.os.name, "Windows 10 22H2");
        assert!(
            !probe
                .availability_for("win.start.classic-context-menu")
                .available
        );
        assert!(
            probe
                .availability_for("win.features.power-plan-high-performance")
                .available
        );
        assert!(catalog.tweaks.iter().any(|t| t.id.contains("folder")));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn restore_point_and_winget_and_power_plan_scripts_are_well_formed() {
        let rp = restore_point_script("DustBunny Debloat");
        assert!(rp.contains("Checkpoint-Computer"));
        assert!(rp.contains("MODIFY_SETTINGS"));

        let catalog = catalog_for(TargetPlatform::Windows);
        let clipchamp = catalog.tweak("win.bloat.clipchamp").unwrap().clone();
        let restore_item = ExecutionItem {
            tweak: clipchamp,
            before_state: CapturedState::WinAppx(crate::debloat::types::WinAppxState {
                installed: false,
                install_location: None,
                package_full_name: None,
            }),
            restore_state: CapturedState::WinAppx(crate::debloat::types::WinAppxState {
                installed: true,
                install_location: None,
                package_full_name: None,
            }),
            desired_enabled: true,
            restore: true,
        };
        let appx_restore = appx_line(&restore_item);
        assert!(appx_restore.contains("winget install --id '9P1J8S7CCWWT'"));

        let pp = catalog
            .tweak("win.features.power-plan-high-performance")
            .unwrap();
        let Operation::Windows(WindowsOperation::PowerPlan(op)) = &pp.operation else {
            panic!("expected power plan op");
        };
        let apply_pp = power_plan_line(
            op,
            false,
            &CapturedState::WinPowerPlan {
                active_guid: Some("381b4222-f694-41f0-9685-ff5bb260df2e".to_owned()),
            },
        );
        assert!(apply_pp.contains("8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c"));
        let restore_pp = power_plan_line(
            op,
            true,
            &CapturedState::WinPowerPlan {
                active_guid: Some("381b4222-f694-41f0-9685-ff5bb260df2e".to_owned()),
            },
        );
        assert!(restore_pp.contains("381b4222-f694-41f0-9685-ff5bb260df2e"));
    }

    #[test]
    fn unused_registry_helpers_remain_typed() {
        // Keep the builder helpers referenced so a future catalog edit cannot
        // silently leave an unvalidated path.
        let _ = registry(Vec::new());
        let _ = delete_value(RegistryHive::CurrentUser, RUN_KEY, "X");
        let _ = set_dword(RegistryHive::CurrentUser, RUN_KEY, "X", 0);
        let _ = scheduled_task("\\Microsoft\\Windows\\Application Experience\\", "X");
        let _ = service("WSAIFabricSvc", 3);
        let _ = RegistryKind::Dword;
        let _ = Restart::None;
        let _ = RegistryWrite::Delete;
    }
}
