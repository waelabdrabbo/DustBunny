use crate::commands::{json_envelope, print_json};
use clap::{Args, Subcommand, ValueEnum};
use dustbunny_core::debloat::{
    self, ChangeRequest, DEBLOAT_PROFILE_VERSION, DebloatProfile, DebloatStore, PresetTier,
    catalog_for,
};
use dustbunny_core::store::SnapshotStore;
use dustbunny_core::{Error, Result};
use std::path::PathBuf;

#[derive(Debug, Args)]
pub struct DebloatArgs {
    #[command(subcommand)]
    pub command: DebloatSubcommand,
}

#[derive(Copy, Clone, Debug, ValueEnum)]
pub enum CliPreset {
    Essential,
    Balanced,
    Aggressive,
}

impl From<CliPreset> for PresetTier {
    fn from(value: CliPreset) -> Self {
        match value {
            CliPreset::Essential => PresetTier::Essential,
            CliPreset::Balanced => PresetTier::Balanced,
            CliPreset::Aggressive => PresetTier::Aggressive,
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum DebloatSubcommand {
    /// Probe the current OS and list available tweaks and their state.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Apply a preset, JSON profile, or specific tweak IDs.
    Apply {
        #[arg(long, value_enum)]
        preset: Option<CliPreset>,
        #[arg(long, value_name = "FILE")]
        profile: Option<PathBuf>,
        #[arg(long = "tweak", value_name = "ID")]
        tweaks: Vec<String>,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        consent: bool,
        #[arg(long)]
        json: bool,
    },
    /// Restore previously applied tweaks from the captured baseline.
    Restore {
        #[arg(long)]
        all: bool,
        #[arg(long, value_name = "HISTORY_ID")]
        history: Option<String>,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        consent: bool,
        #[arg(long)]
        json: bool,
    },
    /// Export the current applied tweaks or a preset to a JSON profile.
    Export {
        #[arg(value_name = "FILE")]
        dest: PathBuf,
        #[arg(long, value_enum)]
        preset: Option<CliPreset>,
    },
}

pub fn run(store: &SnapshotStore, args: DebloatArgs) -> Result<i32> {
    let root = &store.paths.root;
    let Some(executor) = debloat::current_executor(root) else {
        return Err(Error::UnsupportedFormat(
            "OS Debloater is not supported on this platform".into(),
        ));
    };
    let debloat_store = DebloatStore::open(root)?;

    match args.command {
        DebloatSubcommand::List { json } => {
            let mut catalog = catalog_for(executor.platform());
            debloat::validate(&catalog)?;
            let probe = executor.probe(&mut catalog)?;
            let baseline = debloat_store.load_baseline()?;
            let history = debloat_store.read_history(20)?;
            let overview = debloat::overview(&catalog, &probe, &baseline, history);
            if json {
                print_json(&json_envelope("debloat.list", serde_json::json!(overview)));
            } else {
                println!(
                    "{} {} ({} tweaks, {} available)",
                    overview.os.name,
                    overview.os.version,
                    overview.counts.total,
                    overview.counts.available
                );
                for tweak in &overview.tweaks {
                    let mark = if !tweak.available {
                        "-"
                    } else if tweak.managed {
                        "*"
                    } else {
                        " "
                    };
                    println!(
                        "[{mark}] {:<40} {:<16} {}",
                        tweak.id, tweak.state_label, tweak.name
                    );
                }
            }
            Ok(0)
        }
        DebloatSubcommand::Apply {
            preset,
            profile,
            tweaks,
            dry_run,
            consent,
            json,
        } => {
            let catalog = catalog_for(executor.platform());
            debloat::validate(&catalog)?;
            let mut selection: Vec<ChangeRequest> = Vec::new();
            if let Some(path) = profile {
                let bytes = std::fs::read(&path)?;
                let loaded: DebloatProfile = serde_json::from_slice(&bytes).map_err(|err| {
                    Error::InvalidPath(format!("invalid profile {}: {err}", path.display()))
                })?;
                if loaded.platform != executor.platform() {
                    return Err(Error::InvalidPath(format!(
                        "profile platform {:?} does not match host {:?}",
                        loaded.platform,
                        executor.platform()
                    )));
                }
                selection.extend(loaded.selection);
            }
            if let Some(cli_preset) = preset {
                let tier: PresetTier = cli_preset.into();
                for tweak in &catalog.tweaks {
                    if tweak.preset.is_some_and(|p| p.rank() <= tier.rank())
                        && !tweak.consent_required
                        && tweak.risk != debloat::Risk::High
                    {
                        selection.push(ChangeRequest {
                            id: tweak.id.clone(),
                            enabled: tweak.applied_enabled(),
                        });
                    }
                }
            }
            for id in tweaks {
                let tweak = catalog
                    .tweak(&id)
                    .ok_or_else(|| Error::NotFound(format!("debloat tweak {id}")))?;
                selection.push(ChangeRequest {
                    id: tweak.id.clone(),
                    enabled: tweak.applied_enabled(),
                });
            }
            if selection.is_empty() {
                return Err(Error::InvalidPath(
                    "specify --preset, --profile, or at least one --tweak".into(),
                ));
            }
            let run_id = uuid::Uuid::now_v7().to_string();
            let mut noop = |_update: debloat::ProgressUpdate| {};
            let result = debloat::apply_selection(
                executor.as_ref(),
                &debloat_store,
                &selection,
                consent,
                dry_run,
                &run_id,
                &mut noop,
            )?;
            if json {
                print_json(&json_envelope(
                    "debloat.apply",
                    serde_json::json!(result.record),
                ));
            } else {
                let changed = result
                    .record
                    .items
                    .iter()
                    .filter(|item| item.status == debloat::ItemStatus::Changed)
                    .count();
                let failed = result
                    .record
                    .items
                    .iter()
                    .filter(|item| item.status == debloat::ItemStatus::Failed)
                    .count();
                println!(
                    "{}: {} changed, {} failed",
                    if dry_run { "dry-run" } else { "applied" },
                    changed,
                    failed
                );
            }
            Ok(0)
        }
        DebloatSubcommand::Restore {
            all,
            history,
            dry_run,
            consent,
            json,
        } => {
            let run_id = uuid::Uuid::now_v7().to_string();
            let mut noop = |_update: debloat::ProgressUpdate| {};
            let result = if all {
                debloat::restore_all(
                    executor.as_ref(),
                    &debloat_store,
                    consent,
                    dry_run,
                    &run_id,
                    &mut noop,
                )?
            } else if let Some(history_id) = history {
                debloat::restore_from_history(
                    executor.as_ref(),
                    &debloat_store,
                    &history_id,
                    &[],
                    consent,
                    dry_run,
                    &run_id,
                    &mut noop,
                )?
            } else {
                return Err(Error::InvalidPath("specify --all or --history <ID>".into()));
            };
            if json {
                print_json(&json_envelope(
                    "debloat.restore",
                    serde_json::json!(result.record),
                ));
            } else {
                println!(
                    "{}: {} items",
                    if dry_run {
                        "dry-run restore"
                    } else {
                        "restored"
                    },
                    result.record.items.len()
                );
            }
            Ok(0)
        }
        DebloatSubcommand::Export { dest, preset } => {
            let mut catalog = catalog_for(executor.platform());
            debloat::validate(&catalog)?;
            let selection: Vec<ChangeRequest> = if let Some(cli_preset) = preset {
                let tier: PresetTier = cli_preset.into();
                catalog
                    .tweaks
                    .iter()
                    .filter(|tweak| {
                        tweak.preset.is_some_and(|p| p.rank() <= tier.rank())
                            && !tweak.consent_required
                            && tweak.risk != debloat::Risk::High
                    })
                    .map(|tweak| ChangeRequest {
                        id: tweak.id.clone(),
                        enabled: tweak.applied_enabled(),
                    })
                    .collect()
            } else {
                let probe = executor.probe(&mut catalog)?;
                let baseline = debloat_store.load_baseline()?;
                let overview = debloat::overview(&catalog, &probe, &baseline, Vec::new());
                overview
                    .tweaks
                    .iter()
                    .filter(|tweak| tweak.available && tweak.enabled == Some(tweak.apply_enables))
                    .map(|tweak| ChangeRequest {
                        id: tweak.id.clone(),
                        enabled: tweak.apply_enables,
                    })
                    .collect()
            };
            let profile = DebloatProfile {
                version: DEBLOAT_PROFILE_VERSION,
                platform: executor.platform(),
                exported_at: dustbunny_core::now_rfc3339(),
                selection,
            };
            let encoded = serde_json::to_vec_pretty(&profile)?;
            std::fs::write(&dest, encoded)?;
            println!(
                "Exported {} tweaks to {}",
                profile.selection.len(),
                dest.display()
            );
            Ok(0)
        }
    }
}
