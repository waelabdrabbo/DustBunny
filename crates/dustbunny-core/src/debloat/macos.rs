//! macOS probing and execution through launchctl, defaults, and mdutil.

use super::detect::{macos_support, parse_version};
use super::plan::DebloatExecutor;
use super::runner::{CommandOutput, SharedRunner};
use super::types::{
    Availability, Capability, CapturedState, DefaultsOp, DefaultsValue, ExecutionItem,
    LaunchdDomain, LaunchdDomainState, LaunchdOp, MacOperation, Operation, OsInfo,
    PlatformProgress, ProbeResult, Restart, Risk, StepResult, TargetPlatform, Tweak,
    version_supported,
};
use crate::Result;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;

const LAUNCHCTL: &str = "/bin/launchctl";
const DEFAULTS: &str = "/usr/bin/defaults";
const MDUTIL: &str = "/usr/bin/mdutil";
const OSASCRIPT: &str = "/usr/bin/osascript";
const SHELL: &str = "/bin/sh";
const SW_VERS: &str = "/usr/bin/sw_vers";
const UNAME: &str = "/usr/bin/uname";
const CSRUTIL: &str = "/usr/bin/csrutil";
const ID: &str = "/usr/bin/id";
const KILLALL: &str = "/usr/bin/killall";

type LaunchdIndex = Vec<(bool, HashSet<String>)>;

pub struct MacExecutor {
    runner: SharedRunner,
    launchd_dirs: Vec<PathBuf>,
    identity: Mutex<Option<(u32, bool)>>,
    launchd_index: Mutex<Option<LaunchdIndex>>,
}

impl MacExecutor {
    pub fn new(runner: SharedRunner) -> Self {
        Self {
            runner,
            launchd_dirs: default_launchd_dirs(),
            identity: Mutex::new(None),
            launchd_index: Mutex::new(None),
        }
    }

    pub fn with_runner(runner: SharedRunner, launchd_dirs: Vec<PathBuf>) -> Self {
        Self {
            runner,
            launchd_dirs,
            identity: Mutex::new(None),
            launchd_index: Mutex::new(None),
        }
    }

    fn identity(&self) -> (u32, bool) {
        if let Ok(mut slot) = self.identity.lock() {
            if let Some(identity) = *slot {
                return identity;
            }
            let identity = self
                .runner
                .run(ID, &["-u".to_owned()])
                .ok()
                .filter(|output| output.success)
                .and_then(|output| output.stdout.trim().parse::<u32>().ok())
                .map(|uid| (uid, uid == 0))
                .unwrap_or((501, false));
            *slot = Some(identity);
            return identity;
        }
        (501, false)
    }

    fn detect_os(&self, uid: u32) -> Result<OsInfo> {
        let (version, build, arch, sip_enabled) = std::thread::scope(|scope| {
            let version = scope.spawn(|| self.run_text(SW_VERS, &["-productVersion"]));
            let build = scope.spawn(|| self.run_text(SW_VERS, &["-buildVersion"]));
            let arch = scope.spawn(|| self.run_text(UNAME, &["-m"]));
            let sip = scope.spawn(|| {
                self.runner
                    .run(CSRUTIL, &["status".to_owned()])
                    .ok()
                    .map(|output| !output.stdout.to_ascii_lowercase().contains("disabled"))
            });
            (
                version.join().unwrap(),
                build.join().unwrap(),
                arch.join().unwrap(),
                sip.join().unwrap(),
            )
        });
        let version = version?;
        let build = build.unwrap_or_default();
        let arch = arch.unwrap_or_else(|_| std::env::consts::ARCH.to_owned());
        let (supported, note) = macos_support(&version);
        Ok(OsInfo {
            platform: TargetPlatform::MacOs.as_str().to_owned(),
            supported,
            name: format!("macOS {}", version.trim()),
            version: version.trim().to_owned(),
            build: build.trim().to_owned(),
            arch: arch.trim().to_owned(),
            note,
            capabilities: vec![
                Capability {
                    id: "launchd".to_owned(),
                    label: "Background service control".to_owned(),
                    available: true,
                    detail: "launchd is the system service manager on this Mac.".to_owned(),
                    protected: false,
                },
                Capability {
                    id: "spotlight".to_owned(),
                    label: "Spotlight index".to_owned(),
                    available: true,
                    detail: "Indexing can be stopped and rebuilt.".to_owned(),
                    protected: false,
                },
                Capability {
                    id: "sip".to_owned(),
                    label: "System Integrity Protection".to_owned(),
                    available: sip_enabled.unwrap_or(true),
                    detail: match sip_enabled {
                        Some(true) => "Enabled. DustBunny never changes SIP.".to_owned(),
                        Some(false) => "Disabled. DustBunny never changes SIP.".to_owned(),
                        None => "Status could not be read. DustBunny never changes SIP.".to_owned(),
                    },
                    protected: true,
                },
                Capability {
                    id: "admin".to_owned(),
                    label: "Administrator access".to_owned(),
                    available: uid == 0,
                    detail:
                        "macOS asks for an administrator password once per change set when needed."
                            .to_owned(),
                    protected: false,
                },
            ],
        })
    }

    fn run_text(&self, program: &str, args: &[&str]) -> Result<String> {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        let output = self.runner.run(program, &args)?;
        if !output.success {
            return Err(crate::Error::Io(std::io::Error::other(format!(
                "{} failed: {}",
                program,
                output.combined()
            ))));
        }
        Ok(output.stdout)
    }

    fn read_disabled(&self, domain: &str) -> Option<HashSet<String>> {
        let output = self
            .runner
            .run(LAUNCHCTL, &["print-disabled".to_owned(), domain.to_owned()])
            .ok()?;
        if !output.success {
            return None;
        }
        Some(parse_disabled(&output.stdout))
    }

    fn read_launchd_domains(&self, uid: u32) -> Option<(HashSet<String>, HashSet<String>)> {
        let gui_domain = format!("gui/{uid}");
        let (system, gui) = std::thread::scope(|scope| {
            let system = scope.spawn(|| self.read_disabled("system"));
            let gui = scope.spawn(|| self.read_disabled(&gui_domain));
            (system.join().unwrap(), gui.join().unwrap())
        });
        Some((system?, gui?))
    }

    fn read_spotlight(&self) -> Option<bool> {
        let output = self
            .runner
            .run(MDUTIL, &["-s".to_owned(), "/".to_owned()])
            .ok()?;
        if !output.success {
            return None;
        }
        parse_spotlight(&output.stdout)
    }

    fn read_defaults_all(
        &self,
        requests: &[(String, String, Option<DefaultsValue>)],
    ) -> HashMap<(String, String), Result<CapturedState>> {
        if requests.len() <= 1 {
            return requests
                .iter()
                .map(|(domain, key, expected)| {
                    (
                        (domain.clone(), key.clone()),
                        self.read_defaults_typed(domain, key, expected.as_ref()),
                    )
                })
                .collect();
        }
        std::thread::scope(|scope| {
            let handles: Vec<_> = requests
                .iter()
                .map(|(domain, key, expected)| {
                    scope.spawn(|| {
                        (
                            (domain.clone(), key.clone()),
                            self.read_defaults_typed(domain, key, expected.as_ref()),
                        )
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().unwrap())
                .collect()
        })
    }

    fn read_defaults_typed(
        &self,
        domain: &str,
        key: &str,
        expected: Option<&DefaultsValue>,
    ) -> Result<CapturedState> {
        let output = self.runner.run(
            DEFAULTS,
            &["read".to_owned(), domain.to_owned(), key.to_owned()],
        )?;
        if !output.success {
            let combined = output.combined();
            if combined.to_ascii_lowercase().contains("does not exist") {
                return Ok(CapturedState::MacDefaults {
                    exists: false,
                    enabled: None,
                    value: None,
                });
            }
            return Err(crate::Error::Io(std::io::Error::other(format!(
                "defaults read {domain} {key} failed: {combined}"
            ))));
        }
        let enabled = parse_bool(&output.stdout);
        let value = parse_defaults_value(&output.stdout, expected);
        Ok(CapturedState::MacDefaults {
            exists: true,
            enabled,
            value,
        })
    }

    fn resolve_domains(&self, label: &str, requested: LaunchdDomain) -> Vec<String> {
        let mut domains = Vec::new();
        let uid = self.identity().0;
        let gui_domain = format!("gui/{uid}");
        if let Ok(mut slot) = self.launchd_index.lock() {
            let index = slot.get_or_insert_with(|| {
                self.launchd_dirs
                    .iter()
                    .map(|dir| {
                        let is_agent = dir
                            .file_name()
                            .is_some_and(|name| name.to_string_lossy().contains("LaunchAgents"));
                        let mut names = HashSet::new();
                        if let Ok(entries) = std::fs::read_dir(dir) {
                            for entry in entries.flatten() {
                                if let Some(name) = entry.file_name().to_str()
                                    && let Some(stem) = name.strip_suffix(".plist")
                                {
                                    names.insert(stem.to_owned());
                                }
                            }
                        }
                        (is_agent, names)
                    })
                    .collect()
            });
            for (is_agent, names) in index.iter() {
                if !names.contains(label) {
                    continue;
                }
                let domain = if *is_agent {
                    gui_domain.clone()
                } else {
                    "system".to_owned()
                };
                if !domains.contains(&domain) {
                    domains.push(domain);
                }
            }
        }
        match requested {
            LaunchdDomain::System => domains.retain(|domain| domain == "system"),
            LaunchdDomain::Gui => {
                domains.retain(|domain| domain == &gui_domain);
            }
            LaunchdDomain::Auto => {}
        }
        domains
    }

    fn state_for(
        &self,
        tweak: &Tweak,
        system: &HashSet<String>,
        gui: &HashSet<String>,
        spotlight: Option<bool>,
    ) -> Option<CapturedState> {
        match &tweak.operation {
            Operation::MacOs(MacOperation::Launchd(op)) => {
                let domains = self.resolve_domains(&op.label, op.domain);
                if domains.is_empty() {
                    return None;
                }
                Some(CapturedState::MacLaunchd {
                    domains: domains
                        .into_iter()
                        .map(|domain| {
                            let disabled = if domain == "system" {
                                system.contains(&op.label)
                            } else {
                                gui.contains(&op.label)
                            };
                            LaunchdDomainState {
                                domain,
                                present: true,
                                disabled,
                            }
                        })
                        .collect(),
                })
            }
            Operation::MacOs(MacOperation::Defaults(op)) => self
                .read_defaults_typed(&op.domain, &op.key, op.applied_value.as_ref())
                .ok(),
            Operation::MacOs(MacOperation::SpotlightIndex) => {
                spotlight.map(|index_enabled| CapturedState::MacSpotlight { index_enabled })
            }
            Operation::Windows(_) | Operation::Linux(_) => None,
        }
    }

    fn read_state(
        &self,
        tweak: &Tweak,
        cache: &(HashSet<String>, HashSet<String>, Option<bool>),
    ) -> Option<CapturedState> {
        self.state_for(tweak, &cache.0, &cache.1, cache.2)
    }

    fn refresh_cache(&self, uid: u32) -> Option<(HashSet<String>, HashSet<String>, Option<bool>)> {
        let (system, gui) = self.read_launchd_domains(uid)?;
        Some((system, gui, self.read_spotlight()))
    }

    fn defaults_write_args(domain: &str, key: &str, value: &DefaultsValue) -> Vec<String> {
        let mut args = vec!["write".to_owned(), domain.to_owned(), key.to_owned()];
        match value {
            DefaultsValue::Bool(b) => {
                args.push("-bool".to_owned());
                args.push(b.to_string());
            }
            DefaultsValue::Int(i) => {
                args.push("-int".to_owned());
                args.push(i.to_string());
            }
            DefaultsValue::Float(f) => {
                args.push("-float".to_owned());
                args.push(format!("{f}"));
            }
            DefaultsValue::String(s) => {
                args.push("-string".to_owned());
                args.push(s.clone());
            }
            DefaultsValue::Array(items) => {
                args.push("-array".to_owned());
                args.extend(items.iter().cloned());
            }
        }
        args
    }

    fn defaults_command(
        op: &DefaultsOp,
        desired_enabled: bool,
        apply_enables: bool,
        before: &CapturedState,
    ) -> Option<Vec<String>> {
        let applying = desired_enabled == apply_enables;
        if applying {
            if let Some(target) = &op.applied_value {
                return Some(Self::defaults_write_args(&op.domain, &op.key, target));
            }
            return Some(vec![
                "write".to_owned(),
                op.domain.clone(),
                op.key.clone(),
                "-bool".to_owned(),
                "false".to_owned(),
            ]);
        }
        let CapturedState::MacDefaults {
            exists,
            enabled,
            value,
        } = before
        else {
            return None;
        };
        if !*exists {
            return Some(vec!["delete".to_owned(), op.domain.clone(), op.key.clone()]);
        }
        if let Some(captured) = value {
            return Some(Self::defaults_write_args(&op.domain, &op.key, captured));
        }
        let bool_value = enabled.unwrap_or(true);
        Some(vec![
            "write".to_owned(),
            op.domain.clone(),
            op.key.clone(),
            "-bool".to_owned(),
            bool_value.to_string(),
        ])
    }

    fn apply_defaults(
        &self,
        item_index: usize,
        total: usize,
        item: &ExecutionItem,
        progress: &mut dyn FnMut(PlatformProgress),
    ) -> StepResult {
        let Operation::MacOs(MacOperation::Defaults(op)) = &item.tweak.operation else {
            return StepResult::failed(&item.tweak, "Internal defaults operation mismatch.");
        };
        progress(PlatformProgress {
            index: item_index,
            total,
            tweak: item.tweak.clone(),
            status: "starting".to_owned(),
            message: if item.restore {
                "Restoring the user preference.".to_owned()
            } else {
                "Updating the user preference.".to_owned()
            },
        });
        let Some(args) = Self::defaults_command(
            op,
            item.desired_enabled,
            item.tweak.apply_enables,
            &item.restore_state,
        ) else {
            return StepResult::failed(
                &item.tweak,
                "The saved user preference could not be read, so it was left untouched.",
            );
        };
        let output = match self.runner.run(DEFAULTS, &args) {
            Ok(output) => output,
            Err(err) => return StepResult::failed(&item.tweak, err.to_string()),
        };
        if !output.success {
            return StepResult::failed(
                &item.tweak,
                format!("defaults failed: {}", output.combined()),
            );
        }
        if let Some(proc_name) = op.restart_process.as_deref() {
            let _ = self.runner.run(KILLALL, &[proc_name.to_owned()]);
        }
        let after = self
            .read_defaults_typed(&op.domain, &op.key, op.applied_value.as_ref())
            .ok();
        let achieved = after.as_ref().and_then(|state| state.enabled(&item.tweak))
            == Some(item.desired_enabled);
        if achieved {
            progress(PlatformProgress {
                index: item_index,
                total,
                tweak: item.tweak.clone(),
                status: "changed".to_owned(),
                message: "Preference updated.".to_owned(),
            });
            StepResult {
                tweak_id: item.tweak.id.clone(),
                status: super::types::ItemStatus::Changed,
                message: "Preference updated.".to_owned(),
                after_state: after,
            }
        } else {
            StepResult::failed(
                &item.tweak,
                "The preference did not change. macOS may be caching the old value.",
            )
        }
    }

    fn launchd_script(
        &self,
        items: &[(usize, &ExecutionItem)],
        privileged_only: bool,
    ) -> (String, Vec<usize>) {
        let mut lines = Vec::new();
        let mut represented = Vec::new();
        for (index, item) in items {
            match &item.tweak.operation {
                Operation::MacOs(MacOperation::Launchd(op)) => {
                    let domains: Vec<String> = self
                        .resolve_domains(&op.label, op.domain)
                        .into_iter()
                        .filter(|domain| {
                            if privileged_only {
                                domain == "system"
                            } else {
                                domain != "system"
                            }
                        })
                        .collect();
                    if domains.is_empty() {
                        continue;
                    }
                    for domain in domains {
                        if item.desired_enabled {
                            lines
                                .push(format!("{LAUNCHCTL} enable {domain}/{} || rc=$?", op.label));
                        } else {
                            lines.push(format!(
                                "{LAUNCHCTL} disable {domain}/{} || rc=$?",
                                op.label
                            ));
                            lines.push(format!(
                                "{LAUNCHCTL} bootout {domain}/{} >/dev/null 2>&1 || true",
                                op.label
                            ));
                        }
                    }
                    represented.push(*index);
                }
                Operation::MacOs(MacOperation::SpotlightIndex) if privileged_only => {
                    if item.desired_enabled {
                        lines.push(format!("{MDUTIL} -a -i on || rc=$?"));
                        lines.push(format!("{MDUTIL} -a -E || rc=$?"));
                    } else {
                        lines.push(format!("{MDUTIL} -a -d || rc=$?"));
                    }
                    represented.push(*index);
                }
                _ => {}
            }
        }
        if lines.is_empty() {
            return (String::new(), Vec::new());
        }
        let mut script = String::from("rc=0; ");
        script.push_str(&lines.join("; "));
        script.push_str("; exit $rc");
        (script, represented)
    }

    fn run_user_shell(&self, script: &str) -> CommandOutput {
        self.runner
            .run(SHELL, &["-c".to_owned(), script.to_owned()])
            .unwrap_or_else(|err| CommandOutput::failure(-1, err.to_string()))
    }

    fn run_privileged(&self, uid: u32, script: &str) -> CommandOutput {
        if uid == 0 {
            return self
                .runner
                .run(SHELL, &["-c".to_owned(), script.to_owned()])
                .unwrap_or_else(|err| CommandOutput::failure(-1, err.to_string()));
        }
        let escaped = script.replace('\\', "\\\\").replace('"', "\\\"");
        let applescript = format!(
            "do shell script \"{escaped}\" with administrator privileges with prompt \"DustBunny needs administrator access to change background services.\""
        );
        self.runner
            .run(OSASCRIPT, &["-e".to_owned(), applescript])
            .unwrap_or_else(|err| CommandOutput::failure(-1, err.to_string()))
    }

    fn failure_message(output: &CommandOutput) -> String {
        let combined = output.combined();
        if combined.to_ascii_lowercase().contains("cancel") {
            "Administrator authorization was cancelled. Changes that did not need administrator access may already be applied; review the results.".to_owned()
        } else {
            combined
        }
    }
}

impl DebloatExecutor for MacExecutor {
    fn platform(&self) -> TargetPlatform {
        TargetPlatform::MacOs
    }

    fn probe(&self, catalog: &mut super::types::Catalog) -> Result<ProbeResult> {
        self.probe_catalog(catalog)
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
            let mut results = Vec::with_capacity(total);
            for (index, item) in items.iter().enumerate() {
                let message = if item.desired_enabled {
                    "Would restore the original state."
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
                results.push(StepResult {
                    tweak_id: item.tweak.id.clone(),
                    status: super::types::ItemStatus::Preview,
                    message: message.to_owned(),
                    after_state: None,
                });
            }
            return Ok(results);
        }

        let (uid, _admin) = self.identity();
        let mut results: Vec<Option<StepResult>> = vec![None; items.len()];
        let mut privileged: Vec<(usize, &ExecutionItem)> = Vec::new();
        for (index, item) in items.iter().enumerate() {
            match &item.tweak.operation {
                Operation::MacOs(MacOperation::Defaults(_)) => {
                    results[index] = Some(self.apply_defaults(index, total, item, progress));
                }
                Operation::MacOs(MacOperation::Launchd(_) | MacOperation::SpotlightIndex) => {
                    privileged.push((index, item));
                }
                Operation::Windows(_) | Operation::Linux(_) => {
                    results[index] = Some(StepResult::failed(
                        &item.tweak,
                        "This is not a macOS operation.",
                    ));
                }
            }
        }
        if !privileged.is_empty() {
            for (index, item) in &privileged {
                progress(PlatformProgress {
                    index: *index,
                    total,
                    tweak: item.tweak.clone(),
                    status: "starting".to_owned(),
                    message: if item.desired_enabled {
                        "Restoring the service.".to_owned()
                    } else {
                        "Stopping the service.".to_owned()
                    },
                });
            }
            let (user_script, user_represented) = self.launchd_script(&privileged, false);
            let (priv_script, priv_represented) = self.launchd_script(&privileged, true);
            let mut outputs: Vec<(Vec<usize>, CommandOutput)> = Vec::new();
            if !user_script.is_empty() {
                outputs.push((user_represented, self.run_user_shell(&user_script)));
            }
            if !priv_script.is_empty() {
                if uid != 0 {
                    let (index, item) = privileged[0];
                    progress(PlatformProgress {
                        index,
                        total,
                        tweak: item.tweak.clone(),
                        status: "authorizing".to_owned(),
                        message: String::new(),
                    });
                }
                outputs.push((priv_represented, self.run_privileged(uid, &priv_script)));
            }
            let cache = self.refresh_cache(uid);
            for (index, item) in &privileged {
                let covering: Vec<&CommandOutput> = outputs
                    .iter()
                    .filter_map(|(indices, output)| indices.contains(index).then_some(output))
                    .collect();
                if covering.is_empty() {
                    results[*index] = Some(StepResult::failed(
                        &item.tweak,
                        "This service is not present on this macOS build.",
                    ));
                    continue;
                }
                let after = cache
                    .as_ref()
                    .and_then(|cache| self.read_state(&item.tweak, cache));
                let achieved = after.as_ref().and_then(|state| state.enabled(&item.tweak))
                    == Some(item.desired_enabled);
                if achieved {
                    progress(PlatformProgress {
                        index: *index,
                        total,
                        tweak: item.tweak.clone(),
                        status: "changed".to_owned(),
                        message: "Service state updated.".to_owned(),
                    });
                    results[*index] = Some(StepResult {
                        tweak_id: item.tweak.id.clone(),
                        status: super::types::ItemStatus::Changed,
                        message: "Service state updated.".to_owned(),
                        after_state: after,
                    });
                } else {
                    let failed_output = covering.iter().copied().find(|output| !output.success);
                    let message = match failed_output {
                        Some(output) => Self::failure_message(output),
                        None => "The service did not reach the requested state.".to_owned(),
                    };
                    progress(PlatformProgress {
                        index: *index,
                        total,
                        tweak: item.tweak.clone(),
                        status: "failed".to_owned(),
                        message: message.clone(),
                    });
                    results[*index] = Some(StepResult {
                        tweak_id: item.tweak.id.clone(),
                        status: super::types::ItemStatus::Failed,
                        message,
                        after_state: after,
                    });
                }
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
}

impl MacExecutor {
    fn discover_third_party_agents(&self, catalog: &mut super::types::Catalog) {
        let mut seen: HashSet<String> = catalog
            .tweaks
            .iter()
            .filter_map(|t| t.launchd_label().map(str::to_owned))
            .collect();
        let mut discovered = Vec::new();
        for dir in &self.launchd_dirs {
            let path_str = dir.to_string_lossy();
            let is_user_agent_dir =
                path_str.contains("/Users/") && path_str.ends_with("LaunchAgents");
            let is_local_agent_dir = path_str == "/Library/LaunchAgents";
            if !is_user_agent_dir && !is_local_agent_dir {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let Some(file_name) = entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                let Some(label) = file_name.strip_suffix(".plist") else {
                    continue;
                };
                if label.starts_with("com.apple.")
                    || label.to_ascii_lowercase().contains("dustbunny")
                    || super::safety::protected_mac_label(label).is_some()
                    || !seen.insert(label.to_owned())
                {
                    continue;
                }
                let domain = if is_user_agent_dir {
                    LaunchdDomain::Gui
                } else {
                    LaunchdDomain::System
                };
                let tweak = Tweak {
                    id: format!("mac.thirdparty.{label}"),
                    platform: TargetPlatform::MacOs,
                    category: "third_party_startup".to_owned(),
                    name: label.to_owned(),
                    summary: format!("Third-party login agent ({label})."),
                    description: format!(
                        "Stops the third-party launch agent {label} from starting automatically at login."
                    ),
                    benefit: "Fewer third-party background helpers running at login.".to_owned(),
                    side_effect: "The owning app's background updater or helper will stay off until re-enabled."
                        .to_owned(),
                    risk: Risk::Medium,
                    preset: None,
                    consent_required: false,
                    requires_admin: domain != LaunchdDomain::Gui,
                    restart: Restart::LogOut,
                    min_version: None,
                    max_version: None,
                    apply_enables: false,
                    operation: Operation::MacOs(MacOperation::Launchd(LaunchdOp {
                        label: label.to_owned(),
                        domain,
                    })),
                };
                if super::safety::validate_tweak(&tweak).is_ok() {
                    discovered.push(tweak);
                }
            }
        }
        discovered.sort_by(|a, b| a.name.cmp(&b.name));
        for tweak in discovered {
            catalog.upsert(tweak);
        }
    }

    fn probe_catalog(&self, catalog: &mut super::types::Catalog) -> Result<ProbeResult> {
        self.discover_third_party_agents(catalog);
        let (uid, _admin) = self.identity();
        let requests = defaults_requests(catalog);
        let (os, launchd, spotlight, defaults) = std::thread::scope(|scope| {
            let os = scope.spawn(|| self.detect_os(uid));
            let launchd = scope.spawn(|| self.read_launchd_domains(uid));
            let spotlight = scope.spawn(|| self.read_spotlight());
            let defaults = scope.spawn(|| self.read_defaults_all(&requests));
            (
                os.join().unwrap(),
                launchd.join().unwrap(),
                spotlight.join().unwrap(),
                defaults.join().unwrap(),
            )
        });
        let os = os?;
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
                            .unwrap_or_else(|| "This macOS version is not supported.".to_owned()),
                    ),
                );
            }
            return Ok(probe);
        }
        let major = parse_version(&os.version)
            .map(|version| version.0)
            .unwrap_or(0);
        for tweak in &mut catalog.tweaks {
            let support = version_supported(tweak, major);
            if !support.available {
                probe.availability.insert(tweak.id.clone(), support);
                continue;
            }
            let tweak_id = tweak.id.clone();
            match &mut tweak.operation {
                Operation::MacOs(MacOperation::Launchd(op)) => {
                    let domains = self.resolve_domains(&op.label, op.domain);
                    if domains.is_empty() {
                        probe.availability.insert(
                            tweak_id,
                            Availability::no(
                                "This service is not present on this macOS build.".to_owned(),
                            ),
                        );
                        continue;
                    }
                    if op.domain == LaunchdDomain::Auto
                        && domains.iter().all(|domain| domain != "system")
                    {
                        op.domain = LaunchdDomain::Gui;
                        tweak.requires_admin = false;
                    }
                    let Some((system, gui)) = launchd.as_ref() else {
                        probe.availability.insert(
                            tweak_id,
                            Availability::no(
                                "launchd state could not be read, so this change cannot be verified."
                                    .to_owned(),
                            ),
                        );
                        continue;
                    };
                    let state = CapturedState::MacLaunchd {
                        domains: domains
                            .into_iter()
                            .map(|domain| {
                                let disabled = if domain == "system" {
                                    system.contains(&op.label)
                                } else {
                                    gui.contains(&op.label)
                                };
                                LaunchdDomainState {
                                    domain,
                                    present: true,
                                    disabled,
                                }
                            })
                            .collect(),
                    };
                    probe.states.insert(tweak_id.clone(), state);
                    probe.availability.insert(tweak_id, Availability::yes());
                }
                Operation::MacOs(MacOperation::Defaults(op)) => {
                    match defaults.get(&(op.domain.clone(), op.key.clone())) {
                        Some(Ok(state)) => {
                            probe.states.insert(tweak.id.clone(), state.clone());
                            probe
                                .availability
                                .insert(tweak.id.clone(), Availability::yes());
                        }
                        Some(Err(err)) => {
                            probe.availability.insert(
                                tweak.id.clone(),
                                Availability::no(format!(
                                    "The user preference could not be read: {err}"
                                )),
                            );
                        }
                        None => {}
                    }
                }
                Operation::MacOs(MacOperation::SpotlightIndex) => match spotlight {
                    Some(index_enabled) => {
                        probe.states.insert(
                            tweak.id.clone(),
                            CapturedState::MacSpotlight { index_enabled },
                        );
                        probe
                            .availability
                            .insert(tweak.id.clone(), Availability::yes());
                    }
                    None => {
                        probe.availability.insert(
                            tweak.id.clone(),
                            Availability::no(
                                "Spotlight state could not be read, so this change cannot be verified."
                                    .to_owned(),
                            ),
                        );
                    }
                },
                Operation::Windows(_) | Operation::Linux(_) => {}
            }
        }
        Ok(probe)
    }
}

fn defaults_requests(
    catalog: &super::types::Catalog,
) -> Vec<(String, String, Option<DefaultsValue>)> {
    let mut requests: Vec<(String, String, Option<DefaultsValue>)> = Vec::new();
    for tweak in &catalog.tweaks {
        let Operation::MacOs(MacOperation::Defaults(op)) = &tweak.operation else {
            continue;
        };
        if !requests
            .iter()
            .any(|(d, k, _)| d == &op.domain && k == &op.key)
        {
            requests.push((op.domain.clone(), op.key.clone(), op.applied_value.clone()));
        }
    }
    requests
}

fn default_launchd_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = [
        "/System/Library/LaunchDaemons",
        "/System/Library/LaunchAgents",
        "/System/Cryptexes/App/System/Library/LaunchDaemons",
        "/System/Cryptexes/App/System/Library/LaunchAgents",
        "/Library/Apple/System/Library/LaunchDaemons",
        "/Library/Apple/System/Library/LaunchAgents",
        "/Library/LaunchAgents",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    if let Some(home) = crate::volumes::home_dir() {
        dirs.push(home.join("Library").join("LaunchAgents"));
    }
    dirs
}

pub(crate) fn parse_disabled(output: &str) -> HashSet<String> {
    let mut disabled = HashSet::new();
    for line in output.lines() {
        let line = line.trim();
        let Some((label, status)) = line.split_once("=>") else {
            continue;
        };
        let label = label.trim().trim_matches('"');
        let status = status.trim().trim_matches('"');
        if label.is_empty() {
            continue;
        }
        if status.eq_ignore_ascii_case("disabled") || status.eq_ignore_ascii_case("true") {
            disabled.insert(label.to_owned());
        }
    }
    disabled
}

pub(crate) fn parse_spotlight(output: &str) -> Option<bool> {
    let lower = output.to_ascii_lowercase();
    if lower.contains("indexing and searching disabled") || lower.contains("indexing disabled") {
        Some(false)
    } else if lower.contains("indexing enabled") {
        Some(true)
    } else {
        None
    }
}

pub(crate) fn parse_bool(output: &str) -> Option<bool> {
    match output.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" => Some(true),
        "0" | "false" | "no" => Some(false),
        _ => None,
    }
}

pub(crate) fn parse_defaults_value(
    output: &str,
    expected: Option<&DefaultsValue>,
) -> Option<DefaultsValue> {
    let trimmed = output.trim();
    if trimmed.is_empty() {
        return None;
    }
    match expected {
        Some(DefaultsValue::Bool(_)) => parse_bool(trimmed).map(DefaultsValue::Bool),
        Some(DefaultsValue::Int(_)) => trimmed.parse::<i64>().ok().map(DefaultsValue::Int),
        Some(DefaultsValue::Float(_)) => trimmed.parse::<f64>().ok().map(DefaultsValue::Float),
        Some(DefaultsValue::String(_)) => {
            Some(DefaultsValue::String(trimmed.trim_matches('"').to_owned()))
        }
        Some(DefaultsValue::Array(_)) => Some(DefaultsValue::Array(parse_defaults_array(trimmed))),
        None => {
            if let Some(b) = parse_bool(trimmed) {
                Some(DefaultsValue::Bool(b))
            } else if let Ok(i) = trimmed.parse::<i64>() {
                Some(DefaultsValue::Int(i))
            } else if let Ok(f) = trimmed.parse::<f64>() {
                Some(DefaultsValue::Float(f))
            } else {
                Some(DefaultsValue::String(trimmed.to_owned()))
            }
        }
    }
}

fn parse_defaults_array(output: &str) -> Vec<String> {
    let trimmed = output.trim();
    let inner = trimmed
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .unwrap_or(trimmed);
    inner
        .lines()
        .map(|line| line.trim().trim_end_matches(',').trim().trim_matches('"'))
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debloat::catalog::catalog_for;
    use crate::debloat::runner::{CommandOutput, TestRunner};
    use crate::debloat::types::{ItemStatus, PresetTier};
    use std::fs;
    use std::sync::Arc;

    fn ok(stdout: &str) -> CommandOutput {
        CommandOutput {
            success: true,
            code: 0,
            stdout: stdout.to_owned(),
            stderr: String::new(),
        }
    }

    fn temp_dirs() -> (PathBuf, Vec<PathBuf>) {
        let root =
            std::env::temp_dir().join(format!("dustbunny-mac-debloat-{}", uuid::Uuid::now_v7()));
        let daemons = root.join("LaunchDaemons");
        let agents = root.join("LaunchAgents");
        fs::create_dir_all(&daemons).unwrap();
        fs::create_dir_all(&agents).unwrap();
        (root, vec![daemons, agents])
    }

    #[test]
    fn parses_launchctl_and_mdutil_output() {
        let disabled = parse_disabled(
            "\n\tdisabled services = {\n\t\t\"com.apple.Siri.agent\" => disabled\n\t\t\"com.apple.foo\" => enabled\n\t}\n",
        );
        assert!(disabled.contains("com.apple.Siri.agent"));
        assert!(!disabled.contains("com.apple.foo"));
        assert_eq!(parse_spotlight("/:\n\tIndexing enabled.\n"), Some(true));
        assert_eq!(
            parse_spotlight("/:\n\tIndexing and searching disabled.\n"),
            Some(false)
        );
        assert_eq!(parse_spotlight("unknown"), None);
        assert_eq!(parse_bool("1"), Some(true));
        assert_eq!(parse_bool("NO"), Some(false));
    }

    #[test]
    fn probe_reads_launchd_defaults_and_spotlight() {
        let (root, dirs) = temp_dirs();
        let catalog = catalog_for(TargetPlatform::MacOs);
        // Create a plist for one daemon and one agent so these labels resolve.
        fs::write(dirs[0].join("com.apple.diagnosticd.plist"), "").unwrap();
        fs::write(dirs[1].join("com.apple.Siri.agent.plist"), "").unwrap();
        let mapped = vec![
            (format!("{SW_VERS}|-productVersion"), ok("27.2\n")),
            (format!("{SW_VERS}|-buildVersion"), ok("26B123\n")),
            (format!("{UNAME}|-m"), ok("arm64\n")),
            (
                format!("{CSRUTIL}|status"),
                ok("System Integrity Protection status: enabled.\n"),
            ),
            (format!("{ID}|-u"), ok("502\n")),
            (
                format!("{LAUNCHCTL}|print-disabled system"),
                ok("disabled services = {\n\"com.apple.diagnosticd\" => disabled\n}\n"),
            ),
            (
                format!("{LAUNCHCTL}|print-disabled gui/502"),
                ok("disabled services = {\n\"com.apple.Siri.agent\" => disabled\n}\n"),
            ),
            (format!("{MDUTIL}|-s /"), ok("/:\n\tIndexing enabled.\n")),
            (
                format!("{DEFAULTS}|read com.apple.AdLib allowApplePersonalizedAdvertising"),
                ok("1\n"),
            ),
            (
                format!("{DEFAULTS}|read com.apple.AdLib allowIdentifierForAdvertising"),
                ok("0\n"),
            ),
        ];
        let runner = TestRunner::mapped(mapped);
        let executor = MacExecutor::with_runner(runner, dirs);
        let mut catalog = catalog;
        let probe = executor.probe_catalog(&mut catalog).unwrap();
        assert!(probe.os.supported);
        assert_eq!(probe.os.version, "27.2");
        let diagnostic = probe.states.get("mac.telemetry.diagnosticd").unwrap();
        assert_eq!(
            diagnostic.enabled(catalog.tweak("mac.telemetry.diagnosticd").unwrap()),
            Some(false)
        );
        let siri = probe.states.get("mac.ai.siri-agent").unwrap();
        assert_eq!(
            siri.enabled(catalog.tweak("mac.ai.siri-agent").unwrap()),
            Some(false)
        );
        let absent = probe.availability.get("mac.ai.siri-app-intents").unwrap();
        assert!(!absent.available);
        let spotlight = probe.states.get("mac.system.spotlight-index").unwrap();
        assert_eq!(
            spotlight.enabled(catalog.tweak("mac.system.spotlight-index").unwrap()),
            Some(true)
        );
        let ad = probe.states.get("mac.ads.personalized-ads").unwrap();
        assert_eq!(
            ad.enabled(catalog.tweak("mac.ads.personalized-ads").unwrap()),
            Some(true)
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn execute_disables_launchd_through_osascript_and_verifies() {
        let (root, dirs) = temp_dirs();
        fs::write(dirs[0].join("com.apple.diagnosticd.plist"), "").unwrap();
        let tweak = catalog_for(TargetPlatform::MacOs)
            .tweaks
            .into_iter()
            .find(|tweak| tweak.id == "mac.telemetry.diagnosticd")
            .unwrap();
        let before = CapturedState::MacLaunchd {
            domains: vec![LaunchdDomainState {
                domain: "system".to_owned(),
                present: true,
                disabled: false,
            }],
        };
        let runner = TestRunner::mapped(vec![
            (format!("{ID}|-u"), ok("502\n")),
            (format!("{OSASCRIPT}|-e"), ok("")),
            (
                format!("{LAUNCHCTL}|print-disabled system"),
                ok("disabled services = {\n\"com.apple.diagnosticd\" => disabled\n}\n"),
            ),
            (
                format!("{LAUNCHCTL}|print-disabled gui/502"),
                ok("disabled services = {\n}\n"),
            ),
            (format!("{MDUTIL}|-s /"), ok("/:\n\tIndexing enabled.\n")),
        ]);
        let executor = MacExecutor::with_runner(Arc::clone(&runner) as SharedRunner, dirs);
        let items = vec![ExecutionItem {
            tweak,
            before_state: before.clone(),
            restore_state: before,
            desired_enabled: false,
            restore: false,
        }];
        let mut statuses: Vec<(String, bool)> = Vec::new();
        let mut progress = |update: PlatformProgress| {
            let prompted = runner
                .calls()
                .iter()
                .any(|(program, _)| program == OSASCRIPT);
            statuses.push((update.status, prompted));
        };
        let results = executor.execute(&items, false, &mut progress).unwrap();
        assert_eq!(results[0].status, ItemStatus::Changed);
        assert!(
            statuses.contains(&("authorizing".to_owned(), false)),
            "the prompt is announced before osascript runs: {statuses:?}"
        );
        let calls = runner.calls();
        assert!(calls.iter().any(|(program, args)| {
            program == OSASCRIPT
                && args
                    .iter()
                    .any(|arg| arg.contains("launchctl disable system/com.apple.diagnosticd"))
                && args
                    .iter()
                    .any(|arg| arg.contains("administrator privileges"))
        }));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn defaults_enable_uses_the_captured_original_value() {
        let (root, dirs) = temp_dirs();
        let tweak = catalog_for(TargetPlatform::MacOs)
            .tweaks
            .into_iter()
            .find(|tweak| tweak.id == "mac.ads.personalized-ads")
            .unwrap();
        let runner = TestRunner::mapped(vec![
            (format!("{ID}|-u"), ok("502\n")),
            (
                format!(
                    "{DEFAULTS}|write com.apple.AdLib allowApplePersonalizedAdvertising -bool true"
                ),
                ok(""),
            ),
            (
                format!("{DEFAULTS}|read com.apple.AdLib allowApplePersonalizedAdvertising"),
                ok("1\n"),
            ),
        ]);
        let executor = MacExecutor::with_runner(Arc::clone(&runner) as SharedRunner, dirs);
        let items = vec![ExecutionItem {
            tweak,
            before_state: CapturedState::MacDefaults {
                exists: true,
                enabled: Some(false),
                value: Some(DefaultsValue::Bool(false)),
            },
            restore_state: CapturedState::MacDefaults {
                exists: true,
                enabled: Some(true),
                value: Some(DefaultsValue::Bool(true)),
            },
            desired_enabled: true,
            restore: true,
        }];
        let mut progress = |_update: PlatformProgress| {};
        let results = executor.execute(&items, false, &mut progress).unwrap();
        assert_eq!(results[0].status, ItemStatus::Changed);
        assert!(runner.calls().iter().any(|(program, args)| {
            program == DEFAULTS
                && args.iter().any(|arg| arg == "true")
                && args.iter().any(|arg| arg == "write")
        }));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn dry_run_never_invokes_a_command() {
        let (root, dirs) = temp_dirs();
        let tweak = catalog_for(TargetPlatform::MacOs)
            .tweaks
            .into_iter()
            .find(|tweak| tweak.id == "mac.system.spotlight-index")
            .unwrap();
        let runner = TestRunner::new(Vec::new());
        let executor = MacExecutor::with_runner(Arc::clone(&runner) as SharedRunner, dirs);
        let items = vec![ExecutionItem {
            tweak,
            before_state: CapturedState::MacSpotlight {
                index_enabled: true,
            },
            restore_state: CapturedState::MacSpotlight {
                index_enabled: true,
            },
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
    fn presets_are_safe_and_os_specific() {
        let catalog = catalog_for(TargetPlatform::MacOs);
        for tweak in &catalog.tweaks {
            if tweak.preset.is_some() {
                assert_ne!(tweak.risk, crate::debloat::types::Risk::High);
                assert!(!tweak.consent_required);
            }
        }
        assert!(!catalog.preset(PresetTier::Essential).is_empty());
    }

    #[test]
    #[ignore = "reads the live macOS system"]
    fn live_probe_reads_real_launchd_state() {
        let executor = MacExecutor::new(super::super::runner::system_runner());
        let mut catalog = catalog_for(TargetPlatform::MacOs);
        let probe = executor.probe(&mut catalog).unwrap();
        assert!(
            probe.os.supported,
            "{}",
            probe.os.note.clone().unwrap_or_default()
        );
        let available = probe
            .availability
            .values()
            .filter(|availability| availability.available)
            .count();
        eprintln!(
            "{} {} build {}: {} of {} catalog entries verified",
            probe.os.name,
            probe.os.version,
            probe.os.build,
            available,
            catalog.tweaks.len()
        );
        assert!(available > 0);
        assert!(probe.states.contains_key("mac.telemetry.diagnosticd"));
        assert!(probe.states.contains_key("mac.ads.personalized-ads"));
        for tweak in &catalog.tweaks {
            if !probe.availability_for(&tweak.id).available {
                assert!(
                    probe.availability_for(&tweak.id).reason.is_some(),
                    "{} needs a reason",
                    tweak.id
                );
            }
        }
    }

    #[test]
    fn cancelled_authorization_is_reported() {
        let output = CommandOutput::failure(1, "execution error: User canceled. (-128)");
        assert!(MacExecutor::failure_message(&output).contains("cancelled"));
    }

    #[test]
    fn pure_gui_launch_agent_skips_admin_prompt_and_propagates_disable_exit_code() {
        let (root, dirs) = temp_dirs();
        fs::write(dirs[1].join("com.apple.Siri.agent.plist"), "").unwrap();
        let mut catalog = catalog_for(TargetPlatform::MacOs);
        let mapped = vec![
            (format!("{SW_VERS}|-productVersion"), ok("27.2\n")),
            (format!("{SW_VERS}|-buildVersion"), ok("26B123\n")),
            (format!("{UNAME}|-m"), ok("arm64\n")),
            (
                format!("{CSRUTIL}|status"),
                ok("System Integrity Protection status: enabled.\n"),
            ),
            (format!("{ID}|-u"), ok("502\n")),
            (
                format!("{LAUNCHCTL}|print-disabled system"),
                ok("disabled services = {\n}\n"),
            ),
            (
                format!("{LAUNCHCTL}|print-disabled gui/502"),
                ok("disabled services = {\n}\n"),
            ),
            (format!("{MDUTIL}|-s /"), ok("/:\n\tIndexing enabled.\n")),
            (
                format!("{DEFAULTS}|read com.apple.AdLib allowApplePersonalizedAdvertising"),
                ok("1\n"),
            ),
            (
                format!("{DEFAULTS}|read com.apple.AdLib allowIdentifierForAdvertising"),
                ok("0\n"),
            ),
            (format!("{SHELL}|-c"), ok("")),
        ];
        let runner = TestRunner::mapped(mapped);
        let executor = MacExecutor::with_runner(Arc::clone(&runner) as SharedRunner, dirs);
        let _ = executor.probe_catalog(&mut catalog).unwrap();
        let siri = catalog.tweak("mac.ai.siri-agent").unwrap().clone();
        assert!(!siri.requires_admin);
        assert!(crate::debloat::safety::validate_tweak(&siri).is_ok());

        let before = CapturedState::MacLaunchd {
            domains: vec![LaunchdDomainState {
                domain: "gui/502".to_owned(),
                present: true,
                disabled: false,
            }],
        };
        let items = vec![ExecutionItem {
            tweak: siri,
            before_state: before.clone(),
            restore_state: before,
            desired_enabled: false,
            restore: false,
        }];
        let (user_script, user_rep) = executor.launchd_script(&[(0, &items[0])], false);
        let (priv_script, priv_rep) = executor.launchd_script(&[(0, &items[0])], true);
        assert_eq!(user_rep, vec![0]);
        assert!(priv_rep.is_empty());
        assert!(priv_script.is_empty());
        assert!(user_script.starts_with("rc=0; "));
        assert!(user_script.contains("launchctl disable gui/502/com.apple.Siri.agent || rc=$?"));
        assert!(user_script.ends_with("; exit $rc"));

        let mut progress = |_update: PlatformProgress| {};
        let _ = executor.execute(&items, false, &mut progress).unwrap();
        let calls = runner.calls();
        assert!(!calls.iter().any(|(program, _)| program == OSASCRIPT));
        assert!(calls.iter().any(|(program, args)| {
            program == SHELL
                && args
                    .iter()
                    .any(|arg| arg.contains("launchctl disable gui/502/com.apple.Siri.agent"))
        }));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn typed_defaults_write_and_restore_int_float_string_array() {
        let int_op = DefaultsOp {
            domain: "NSGlobalDomain".to_owned(),
            key: "KeyRepeat".to_owned(),
            applied_value: Some(DefaultsValue::Int(2)),
            restart_process: None,
        };
        let write_int = MacExecutor::defaults_command(
            &int_op,
            true,
            true,
            &CapturedState::MacDefaults {
                exists: true,
                enabled: None,
                value: Some(DefaultsValue::Int(6)),
            },
        )
        .unwrap();
        assert_eq!(
            write_int,
            vec!["write", "NSGlobalDomain", "KeyRepeat", "-int", "2"]
        );

        let restore_int = MacExecutor::defaults_command(
            &int_op,
            false,
            true,
            &CapturedState::MacDefaults {
                exists: true,
                enabled: None,
                value: Some(DefaultsValue::Int(6)),
            },
        )
        .unwrap();
        assert_eq!(
            restore_int,
            vec!["write", "NSGlobalDomain", "KeyRepeat", "-int", "6"]
        );

        let restore_absent = MacExecutor::defaults_command(
            &int_op,
            false,
            true,
            &CapturedState::MacDefaults {
                exists: false,
                enabled: None,
                value: None,
            },
        )
        .unwrap();
        assert_eq!(
            restore_absent,
            vec!["delete", "NSGlobalDomain", "KeyRepeat"]
        );

        let float_args = MacExecutor::defaults_write_args(
            "com.apple.dock",
            "autohide-time-modifier",
            &DefaultsValue::Float(0.15),
        );
        assert_eq!(
            float_args,
            vec![
                "write",
                "com.apple.dock",
                "autohide-time-modifier",
                "-float",
                "0.15"
            ]
        );

        let array_args = MacExecutor::defaults_write_args(
            "com.example.app",
            "Items",
            &DefaultsValue::Array(vec!["a".to_owned(), "b".to_owned()]),
        );
        assert_eq!(
            array_args,
            vec!["write", "com.example.app", "Items", "-array", "a", "b"]
        );
        assert_eq!(
            parse_defaults_value(
                "(\n    \"one\",\n    \"two\"\n)\n",
                Some(&DefaultsValue::Array(vec![]))
            ),
            Some(DefaultsValue::Array(vec![
                "one".to_owned(),
                "two".to_owned()
            ]))
        );
    }
}
