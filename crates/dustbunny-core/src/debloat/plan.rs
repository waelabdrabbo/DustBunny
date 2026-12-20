//! Shared planning, execution, history, and restoration orchestration.
//!
//! Platform modules only read and write system state. Selection validation,
//! baseline capture, consent, idempotency, history, and progress reporting live
//! here so macOS and Windows cannot drift apart.

use super::catalog::catalog_for;
use super::store::DebloatStore;
use super::types::{
    Availability, BaselineEntry, BaselineMap, BaselineView, CapturedState, CategoryView,
    ChangeRequest, DebloatCounts, DebloatOverview, DebloatPlan, DesiredEntry, DesiredMap,
    ExecutionItem, HistoryItem, HistoryKind, HistoryRecord, ItemStatus, Operation, OsInfo,
    PlanItem, PlatformProgress, PresetTier, PresetView, ProbeResult, ProgressUpdate, RecordStatus,
    Restart, Risk, StepResult, TargetPlatform, Tweak, TweakView, WindowsOperation,
};
use crate::{Error, Result};
use std::collections::{HashMap, HashSet};

pub trait DebloatExecutor: Send + Sync {
    fn platform(&self) -> TargetPlatform;
    fn probe(&self, catalog: &mut super::types::Catalog) -> Result<ProbeResult>;
    fn execute(
        &self,
        items: &[ExecutionItem],
        dry_run: bool,
        progress: &mut dyn FnMut(PlatformProgress),
    ) -> Result<Vec<StepResult>>;
    fn create_restore_point(&self, _description: &str) -> Result<bool> {
        Ok(false)
    }
}

fn can_enable_without_baseline(tweak: &Tweak) -> bool {
    matches!(
        &tweak.operation,
        Operation::MacOs(
            super::types::MacOperation::Launchd(_) | super::types::MacOperation::SpotlightIndex
        ) | Operation::Windows(WindowsOperation::ScheduledTask(_))
            | Operation::Linux(super::types::LinuxOperation::SystemdUnit(_))
    )
}

fn effective_catalog(
    base: &super::types::Catalog,
    baseline: &BaselineMap,
) -> super::types::Catalog {
    let mut catalog = base.clone();
    for entry in baseline.values() {
        if super::safety::validate_tweak(&entry.tweak).is_err() {
            continue;
        }
        if catalog.tweak(&entry.tweak_id).is_none() {
            catalog.tweaks.push(entry.tweak.clone());
        }
        if catalog.category(&entry.tweak.category).is_none() {
            catalog.categories.push(super::types::CategoryDef {
                id: entry.tweak.category.clone(),
                label: "Previously changed".to_owned(),
                description: "Changes DustBunny saved earlier and can still restore.".to_owned(),
            });
        }
    }
    catalog
}

fn synthetic_state(tweak: &Tweak) -> Option<CapturedState> {
    match &tweak.operation {
        Operation::Windows(WindowsOperation::Startup(_)) => Some(CapturedState::WinStartup {
            exists: false,
            value: None,
            kind: None,
        }),
        _ => None,
    }
}

fn current_state<'a>(probe: &'a ProbeResult, tweak: &Tweak) -> Option<&'a CapturedState> {
    probe.states.get(&tweak.id)
}

fn state_for_view<'a>(
    probe: &'a ProbeResult,
    tweak: &Tweak,
    baseline: &BaselineMap,
    synthesized: &'a mut HashMap<String, CapturedState>,
) -> Option<&'a CapturedState> {
    if let Some(state) = current_state(probe, tweak) {
        return Some(state);
    }
    if baseline.contains_key(&tweak.id)
        && let Some(state) = synthetic_state(tweak)
    {
        synthesized.insert(tweak.id.clone(), state);
        return synthesized.get(&tweak.id);
    }
    None
}

fn can_restore_managed(tweak: &Tweak, enabled: Option<bool>, managed: bool) -> bool {
    managed
        && enabled == Some(false)
        && matches!(
            &tweak.operation,
            Operation::Windows(WindowsOperation::Appx(_) | WindowsOperation::Startup(_))
        )
}

fn view_for(
    probe: &ProbeResult,
    tweak: &Tweak,
    baseline: &BaselineMap,
    desired: &DesiredMap,
    synthesized: &mut HashMap<String, CapturedState>,
) -> TweakView {
    let availability = probe.availability_for(&tweak.id);
    let state = state_for_view(probe, tweak, baseline, synthesized);
    let enabled = state.and_then(|state| state.enabled(tweak));
    let partial = state.is_some_and(|state| state.partial(tweak));
    let managed = baseline.contains_key(&tweak.id);
    let desired_entry = desired.get(&tweak.id);
    let drifted = desired_entry.is_some_and(|entry| {
        availability.available && enabled.is_some_and(|live| live != entry.desired_enabled)
    });
    let desired_enabled = desired_entry.map(|entry| entry.desired_enabled);
    let restorable = can_restore_managed(tweak, enabled, managed);
    let available = availability.available || restorable;
    let unavailable_reason = if available {
        None
    } else {
        availability.reason.clone()
    };
    let (can_enable, can_disable, restore_blocked) = if tweak.apply_enables {
        let can_enable = available && enabled == Some(false);
        let can_disable = if enabled == Some(true) {
            managed || can_enable_without_baseline(tweak)
        } else {
            false
        };
        (
            can_enable,
            can_disable,
            enabled == Some(true) && !can_disable,
        )
    } else {
        let can_enable = if enabled == Some(false) {
            managed || can_enable_without_baseline(tweak)
        } else {
            false
        };
        let can_disable = available && enabled == Some(true);
        (
            can_enable,
            can_disable,
            enabled == Some(false) && !can_enable,
        )
    };
    let enable_blocked_reason = if restore_blocked {
        Some(if tweak.platform == TargetPlatform::Windows {
            "No original Windows state was captured for this change. Turn it back on in Windows Settings instead."
                .to_owned()
        } else {
            "No original state was captured for this change, so DustBunny will not guess it."
                .to_owned()
        })
    } else {
        None
    };
    let state_label = state
        .map(|state| state.state_label(tweak))
        .unwrap_or_else(|| "Unverified".to_owned());
    TweakView {
        id: tweak.id.clone(),
        category: tweak.category.clone(),
        name: tweak.name.clone(),
        summary: tweak.summary.clone(),
        description: tweak.description.clone(),
        benefit: tweak.benefit.clone(),
        side_effect: tweak.side_effect.clone(),
        risk: tweak.risk,
        preset: tweak.preset,
        consent_required: tweak.consent_required,
        requires_admin: tweak.requires_admin,
        restart: tweak.restart,
        available,
        unavailable_reason,
        enabled,
        partial,
        state_label,
        can_enable,
        can_disable,
        enable_blocked_reason,
        managed,
        apply_enables: tweak.apply_enables,
        drifted,
        desired_enabled,
        targets: tweak.technical_targets(),
    }
}

fn build_views(
    catalog: &super::types::Catalog,
    probe: &ProbeResult,
    baseline: &BaselineMap,
    desired: &DesiredMap,
) -> Vec<TweakView> {
    let mut synthesized = HashMap::new();
    catalog
        .tweaks
        .iter()
        .map(|tweak| view_for(probe, tweak, baseline, desired, &mut synthesized))
        .collect()
}

fn after_label(tweak: &Tweak, enabled: bool) -> String {
    match &tweak.operation {
        Operation::MacOs(super::types::MacOperation::Launchd(_)) => {
            if enabled { "Enabled" } else { "Disabled" }.to_owned()
        }
        Operation::MacOs(super::types::MacOperation::Defaults(_)) => {
            if enabled { "On" } else { "Off" }.to_owned()
        }
        Operation::MacOs(super::types::MacOperation::SpotlightIndex) => if enabled {
            "Indexing on"
        } else {
            "Indexing off"
        }
        .to_owned(),
        Operation::Windows(WindowsOperation::Registry { .. }) => {
            if enabled { "Enabled" } else { "Disabled" }.to_owned()
        }
        Operation::Windows(WindowsOperation::Appx(_)) => {
            if enabled { "Installed" } else { "Removed" }.to_owned()
        }
        Operation::Windows(WindowsOperation::Service(_)) => if enabled {
            "Original start mode"
        } else {
            "Manual"
        }
        .to_owned(),
        Operation::Windows(WindowsOperation::ScheduledTask(_)) => {
            if enabled { "Enabled" } else { "Disabled" }.to_owned()
        }
        Operation::Windows(WindowsOperation::Startup(_)) => if enabled {
            "Starts with Windows"
        } else {
            "Off"
        }
        .to_owned(),
        Operation::Windows(WindowsOperation::PowerPlan(_)) => {
            if enabled { "Enabled" } else { "Default" }.to_owned()
        }
        Operation::Linux(super::types::LinuxOperation::SystemdUnit(_)) => {
            if enabled { "Enabled" } else { "Disabled" }.to_owned()
        }
        Operation::Linux(
            super::types::LinuxOperation::GSettings(_)
            | super::types::LinuxOperation::KWriteConfig(_),
        ) => if enabled { "Default" } else { "Applied" }.to_owned(),
        Operation::Linux(super::types::LinuxOperation::JournaldDropIn(_)) => {
            if enabled { "Default" } else { "Capped" }.to_owned()
        }
        Operation::Linux(
            super::types::LinuxOperation::FlatpakRemoveUnused
            | super::types::LinuxOperation::PackageCacheClean(_)
            | super::types::LinuxOperation::JournalVacuum(_)
            | super::types::LinuxOperation::ThumbnailCacheClean,
        ) => "Cleaned".to_owned(),
    }
}

fn plan_changes(
    catalog: &super::types::Catalog,
    probe: &ProbeResult,
    baseline: &BaselineMap,
    selection: &[ChangeRequest],
) -> Result<(Vec<PlanItem>, Vec<PlanItem>)> {
    let empty_desired = DesiredMap::new();
    let views = build_views(catalog, probe, baseline, &empty_desired);
    let by_id: HashMap<&str, &TweakView> =
        views.iter().map(|view| (view.id.as_str(), view)).collect();
    let mut seen = HashSet::new();
    let mut changes = Vec::new();
    let mut skipped = Vec::new();
    for request in selection {
        if !seen.insert(request.id.as_str()) {
            return Err(Error::internal(format!(
                "the same change was requested twice: {}",
                request.id
            )));
        }
        let tweak = catalog
            .tweak(&request.id)
            .ok_or_else(|| Error::NotFound(format!("unknown debloat tweak: {}", request.id)))?;
        let view = by_id
            .get(request.id.as_str())
            .ok_or_else(|| Error::internal("debloat view is missing"))?;
        let skipped_item = |reason: String| PlanItem {
            tweak: tweak.clone(),
            from_enabled: view.enabled.unwrap_or(false),
            to_enabled: request.enabled,
            before_label: view.state_label.clone(),
            after_label: after_label(tweak, request.enabled),
            skipped: true,
            blocked_reason: Some(reason),
        };
        if !view.available {
            skipped.push(skipped_item(
                view.unavailable_reason
                    .clone()
                    .unwrap_or_else(|| "This change is unavailable on this system.".to_owned()),
            ));
            continue;
        }
        let Some(from_enabled) = view.enabled else {
            skipped.push(skipped_item(
                "The current state could not be verified on this system.".to_owned(),
            ));
            continue;
        };
        if from_enabled == request.enabled {
            skipped.push(skipped_item("Already in the requested state.".to_owned()));
            continue;
        }
        if request.enabled && !view.can_enable {
            skipped.push(skipped_item(
                view.enable_blocked_reason.clone().unwrap_or_else(|| {
                    "DustBunny cannot enable this change without a captured original state."
                        .to_owned()
                }),
            ));
            continue;
        }
        if !request.enabled && !view.can_disable {
            skipped.push(skipped_item(
                view.enable_blocked_reason.clone().unwrap_or_else(|| {
                    "DustBunny cannot restore this change without a captured original state."
                        .to_owned()
                }),
            ));
            continue;
        }
        changes.push(PlanItem {
            tweak: tweak.clone(),
            from_enabled,
            to_enabled: request.enabled,
            before_label: view.state_label.clone(),
            after_label: after_label(tweak, request.enabled),
            skipped: false,
            blocked_reason: None,
        });
    }
    Ok((changes, skipped))
}

fn plan_warnings(changes: &[PlanItem], os: &OsInfo, platform: TargetPlatform) -> Vec<String> {
    let mut warnings = Vec::new();
    if changes.iter().any(|change| change.tweak.requires_admin) {
        warnings.push(match platform {
            TargetPlatform::MacOs => {
                "macOS will ask for an administrator password once to change launchd services."
                    .to_owned()
            }
            TargetPlatform::Windows => {
                "Windows will ask for administrator approval for the machine-wide changes. User-scope changes do not need it."
                    .to_owned()
            }
            TargetPlatform::Linux => {
                "Linux will prompt via polkit (pkexec) to update system-wide systemd units. User units do not need elevation."
                    .to_owned()
            }
            TargetPlatform::Unsupported => String::new(),
        });
    }
    if changes
        .iter()
        .any(|change| change.tweak.id == "mac.system.spotlight-index")
    {
        warnings.push(
            "Turning Spotlight off stops Cmd-Space and Finder search. Turning it back on rebuilds the index for 10–30 minutes."
                .to_owned(),
        );
    }
    if changes.iter().any(|change| {
        matches!(
            change.tweak.operation,
            Operation::Windows(WindowsOperation::Appx(_))
        )
    }) {
        warnings.push(
            "Removed apps can be restored from the saved package location when possible. Otherwise, install them again from Microsoft Store."
                .to_owned(),
        );
    }
    if !os.supported {
        warnings.push("This system is not supported, so no change can run.".to_owned());
    }
    warnings.retain(|warning| !warning.is_empty());
    warnings
}

fn combined_restart(changes: &[PlanItem]) -> Restart {
    changes.iter().fold(Restart::None, |restart, change| {
        restart.max(change.tweak.restart)
    })
}

pub fn build_plan(
    catalog: &super::types::Catalog,
    probe: &ProbeResult,
    baseline: &BaselineMap,
    selection: &[ChangeRequest],
    token: &str,
) -> Result<DebloatPlan> {
    super::safety::validate_catalog(catalog)?;
    let confirmed = effective_catalog(catalog, baseline);
    super::safety::validate_catalog(&confirmed)?;
    let (changes, skipped) = plan_changes(&confirmed, probe, baseline, selection)?;
    let requires_admin = changes.iter().any(|change| change.tweak.requires_admin);
    let requires_consent = changes
        .iter()
        .any(|change| change.tweak.consent_required || change.tweak.risk == Risk::High);
    let warnings = plan_warnings(&changes, &probe.os, catalog.platform);
    let restart = combined_restart(&changes);
    Ok(DebloatPlan {
        token: token.to_owned(),
        platform: catalog.platform,
        os_name: probe.os.name.clone(),
        changes,
        skipped,
        requires_admin,
        requires_consent,
        restart,
        warnings,
        dry_run: true,
        generated_at: super::types::now_rfc3339(),
        selection: selection.to_vec(),
    })
}

fn history_item(
    change: &PlanItem,
    before_state: CapturedState,
    step: &StepResult,
    tweak: &Tweak,
) -> HistoryItem {
    HistoryItem {
        tweak_id: tweak.id.clone(),
        name: tweak.name.clone(),
        category: tweak.category.clone(),
        risk: tweak.risk,
        before_label: before_state.state_label(tweak),
        after_label: step
            .after_state
            .as_ref()
            .map(|state| state.state_label(tweak))
            .unwrap_or_else(|| change.after_label.clone()),
        status: step.status,
        message: step.message.clone(),
        tweak: tweak.clone(),
        before_state,
        after_state: step.after_state.clone(),
    }
}

fn record_status(items: &[HistoryItem], dry_run: bool) -> RecordStatus {
    if dry_run {
        return RecordStatus::Preview;
    }
    let failed = items
        .iter()
        .filter(|item| item.status == ItemStatus::Failed)
        .count();
    let changed = items
        .iter()
        .filter(|item| item.status == ItemStatus::Changed)
        .count();
    if failed > 0 && changed > 0 {
        RecordStatus::Partial
    } else if failed > 0 && changed == 0 {
        RecordStatus::Failed
    } else {
        RecordStatus::Completed
    }
}

fn baseline_matches_after(
    entry: &BaselineEntry,
    after: Option<&CapturedState>,
    tweak: &Tweak,
) -> bool {
    let Some(after) = after else {
        return false;
    };
    if after.partial(tweak) {
        return false;
    }
    match (entry.state.enabled(tweak), after.enabled(tweak)) {
        (Some(before), Some(now)) => before == now,
        _ => false,
    }
}

fn emit(progress: &mut dyn FnMut(ProgressUpdate), update: ProgressUpdate) {
    progress(update);
}

#[allow(clippy::too_many_arguments)]
fn run_items(
    executor: &dyn DebloatExecutor,
    store: &DebloatStore,
    plan: &DebloatPlan,
    items: Vec<(PlanItem, CapturedState, CapturedState)>,
    baseline: &BaselineMap,
    kind: HistoryKind,
    run_id: &str,
    consent: bool,
    dry_run: bool,
    progress: &mut dyn FnMut(ProgressUpdate),
) -> Result<HistoryRecord> {
    let started_at = super::types::now_rfc3339();
    if items.is_empty() {
        return Ok(HistoryRecord {
            id: if dry_run {
                format!("preview-{run_id}")
            } else {
                run_id.to_owned()
            },
            kind,
            started_at: started_at.clone(),
            finished_at: started_at,
            platform: plan.platform,
            os_name: plan.os_name.clone(),
            dry_run,
            status: if dry_run {
                RecordStatus::Preview
            } else {
                RecordStatus::Completed
            },
            items: Vec::new(),
            warnings: plan.warnings.clone(),
            requires_restart: plan.restart,
            requested: plan.selection.len(),
        });
    }
    for (change, _, _) in &items {
        super::safety::validate_tweak(&change.tweak)?;
        if change.tweak.platform != plan.platform {
            return Err(Error::safety(format!(
                "{} is not a {} change",
                change.tweak.id,
                plan.platform.display_name()
            )));
        }
    }
    if !dry_run && plan.requires_consent && !consent {
        return Err(Error::safety(
            "This selection includes a high-risk change. Review it and confirm explicitly before applying.",
        ));
    }

    let mut entries = Vec::new();
    let mut newly_inserted = HashSet::new();
    if kind == HistoryKind::Apply {
        for (change, before_state, _restore_state) in &items {
            if !baseline.contains_key(&change.tweak.id) {
                newly_inserted.insert(change.tweak.id.clone());
                entries.push(BaselineEntry {
                    tweak_id: change.tweak.id.clone(),
                    name: change.tweak.name.clone(),
                    captured_at: started_at.clone(),
                    state: before_state.clone(),
                    tweak: change.tweak.clone(),
                });
            }
        }
    }
    if !dry_run {
        // The baseline must be safely on disk before the first system change.
        store.insert_baselines(entries)?;
    }

    let execution: Vec<ExecutionItem> = items
        .iter()
        .map(|(change, before_state, restore_state)| ExecutionItem {
            tweak: change.tweak.clone(),
            before_state: before_state.clone(),
            restore_state: restore_state.clone(),
            desired_enabled: change.to_enabled,
            restore: change.to_enabled != change.tweak.apply_enables,
        })
        .collect();
    let total = execution.len();
    let mut progress_callback = |update: PlatformProgress| {
        emit(
            progress,
            ProgressUpdate {
                run_id: run_id.to_owned(),
                kind,
                index: update.index,
                total: update.total,
                tweak_id: update.tweak.id.clone(),
                name: update.tweak.name.clone(),
                status: update.status,
                message: update.message,
            },
        );
    };
    let _ = total;
    let steps = match executor.execute(&execution, dry_run, &mut progress_callback) {
        Ok(steps) => steps,
        Err(err) => {
            if !dry_run && !newly_inserted.is_empty() {
                let rollback: Vec<String> = newly_inserted.into_iter().collect();
                if let Err(rollback_err) = store.remove_baselines(&rollback) {
                    tracing::warn!(
                        ?rollback_err,
                        "could not roll back debloat baselines after execution error"
                    );
                }
            }
            return Err(err);
        }
    };
    let mut by_id: HashMap<String, StepResult> = steps
        .into_iter()
        .map(|step| (step.tweak_id.clone(), step))
        .collect();
    let mut history_items = Vec::with_capacity(items.len());
    let mut restored_baselines = Vec::new();
    let mut desired_updates: Vec<DesiredEntry> = Vec::new();
    let mut desired_removals: Vec<String> = Vec::new();
    for (change, before_state, _restore_state) in items {
        let step = by_id
            .remove(&change.tweak.id)
            .unwrap_or_else(|| StepResult {
                tweak_id: change.tweak.id.clone(),
                status: if dry_run {
                    ItemStatus::Preview
                } else {
                    ItemStatus::Failed
                },
                message: if dry_run {
                    "Preview only. Nothing was changed.".to_owned()
                } else {
                    "The platform did not report a result for this change.".to_owned()
                },
                after_state: None,
            });
        let succeeded = matches!(step.status, ItemStatus::Changed | ItemStatus::Already);
        let matched_baseline = succeeded
            && baseline.get(&change.tweak.id).is_some_and(|entry| {
                baseline_matches_after(entry, step.after_state.as_ref(), &change.tweak)
            });
        if matched_baseline {
            restored_baselines.push(change.tweak.id.clone());
            desired_removals.push(change.tweak.id.clone());
        } else if succeeded {
            if kind == HistoryKind::Apply {
                desired_updates.push(DesiredEntry {
                    tweak_id: change.tweak.id.clone(),
                    desired_enabled: change.to_enabled,
                    applied_at: started_at.clone(),
                });
            } else {
                desired_removals.push(change.tweak.id.clone());
            }
        } else if step.status == ItemStatus::Failed && newly_inserted.contains(&change.tweak.id) {
            let untouched = match step.after_state.as_ref() {
                // Without a reading of the state after the failed step there is
                // no proof the tweak is still as it was, so its baseline stays.
                None => false,
                Some(after) => {
                    after == &before_state
                        || (!after.partial(&change.tweak)
                            && after.enabled(&change.tweak) == before_state.enabled(&change.tweak))
                }
            };
            if untouched {
                restored_baselines.push(change.tweak.id.clone());
            }
        }
        history_items.push(history_item(&change, before_state, &step, &change.tweak));
    }
    let finished_at = super::types::now_rfc3339();
    let status = record_status(&history_items, dry_run);
    let record = HistoryRecord {
        id: if dry_run {
            format!("preview-{run_id}")
        } else {
            run_id.to_owned()
        },
        kind,
        started_at,
        finished_at,
        platform: plan.platform,
        os_name: plan.os_name.clone(),
        dry_run,
        status,
        items: history_items,
        warnings: plan.warnings.clone(),
        requires_restart: plan.restart,
        requested: plan.selection.len(),
    };
    if !dry_run {
        if !restored_baselines.is_empty()
            && let Err(err) = store.remove_baselines(&restored_baselines)
        {
            tracing::warn!(?err, "could not clear restored debloat baselines");
        }
        if !desired_removals.is_empty()
            && let Err(err) = store.remove_desired(&desired_removals)
        {
            tracing::warn!(?err, "could not clear desired debloat entries");
        }
        if !desired_updates.is_empty()
            && let Err(err) = store.set_desired(desired_updates)
        {
            tracing::warn!(?err, "could not save desired debloat state");
        }
        if let Err(err) = store.append_history(&record) {
            tracing::error!(?err, "could not append debloat history");
            let mut record = record;
            record.warnings.push(
                "The change finished, but its history entry could not be saved locally.".to_owned(),
            );
            return Ok(record);
        }
    }
    Ok(record)
}

#[derive(Debug)]
pub struct ApplyResult {
    pub record: HistoryRecord,
    pub baseline_written: usize,
}

#[allow(clippy::too_many_arguments)]
pub fn apply_selection(
    executor: &dyn DebloatExecutor,
    store: &DebloatStore,
    selection: &[ChangeRequest],
    consent: bool,
    dry_run: bool,
    run_id: &str,
    progress: &mut dyn FnMut(ProgressUpdate),
) -> Result<ApplyResult> {
    let mut catalog = catalog_for(executor.platform());
    super::safety::validate_catalog(&catalog)?;
    catalog.retain_requested(selection);
    let probe = executor.probe(&mut catalog)?;
    if !probe.os.supported {
        return Err(Error::safety(
            probe
                .os
                .note
                .clone()
                .unwrap_or_else(|| "This system is not supported.".to_owned()),
        ));
    }
    let baseline = store.load_baseline()?;
    let confirmed = effective_catalog(&catalog, &baseline);
    super::safety::validate_catalog(&confirmed)?;
    let (changes, skipped) = plan_changes(&confirmed, &probe, &baseline, selection)?;
    let plan = DebloatPlan {
        token: run_id.to_owned(),
        platform: executor.platform(),
        os_name: probe.os.name.clone(),
        requires_admin: changes.iter().any(|change| change.tweak.requires_admin),
        requires_consent: changes
            .iter()
            .any(|change| change.tweak.consent_required || change.tweak.risk == Risk::High),
        restart: combined_restart(&changes),
        warnings: plan_warnings(&changes, &probe.os, executor.platform()),
        changes: changes.clone(),
        skipped,
        dry_run,
        generated_at: super::types::now_rfc3339(),
        selection: selection.to_vec(),
    };
    if !probe.os.supported {
        return Err(Error::safety("This system is not supported."));
    }
    let mut items = Vec::new();
    for change in changes {
        let current = probe
            .states
            .get(&change.tweak.id)
            .cloned()
            .or_else(|| synthetic_state(&change.tweak));
        let Some(current) = current else {
            continue;
        };
        let is_restore = change.to_enabled != change.tweak.apply_enables;
        let restore_state = if is_restore {
            baseline
                .get(&change.tweak.id)
                .map(|entry| entry.state.clone())
                .unwrap_or_else(|| current.clone())
        } else {
            current.clone()
        };
        items.push((change, current, restore_state));
    }
    let baseline_written = items
        .iter()
        .filter(|(change, _, _)| !baseline.contains_key(&change.tweak.id))
        .count();
    let record = run_items(
        executor,
        store,
        &plan,
        items,
        &baseline,
        HistoryKind::Apply,
        run_id,
        consent,
        dry_run,
        progress,
    )?;
    Ok(ApplyResult {
        record,
        baseline_written,
    })
}

/// The last full read of the system, kept so that a change can re-read only
/// the tweaks it touched and still answer for the whole catalog.
#[derive(Clone, Debug)]
pub struct ProbeSnapshot {
    pub catalog: super::types::Catalog,
    pub probe: ProbeResult,
}

impl ProbeSnapshot {
    pub fn read(executor: &dyn DebloatExecutor) -> Result<Self> {
        let mut catalog = catalog_for(executor.platform());
        super::safety::validate_catalog(&catalog)?;
        let probe = executor.probe(&mut catalog)?;
        Ok(Self { catalog, probe })
    }

    /// Re-reads `ids` and replaces their entries. Discovered entries the read
    /// finds (startup items, third-party agents) are refreshed as well, and a
    /// requested discovered entry that is gone is dropped, as a full read would.
    pub fn refresh(&mut self, executor: &dyn DebloatExecutor, ids: &[String]) -> Result<()> {
        let mut fresh = catalog_for(executor.platform());
        let built_in: HashSet<String> = fresh.tweaks.iter().map(|t| t.id.clone()).collect();
        fresh.retain_ids(ids.iter().map(String::as_str));
        let probe = executor.probe(&mut fresh)?;
        let found: HashSet<&str> = fresh.tweaks.iter().map(|t| t.id.as_str()).collect();
        let gone: Vec<&String> = ids
            .iter()
            .filter(|id| !found.contains(id.as_str()) && !built_in.contains(id.as_str()))
            .collect();
        for id in gone {
            self.catalog.tweaks.retain(|tweak| &tweak.id != id);
            self.probe.states.remove(id);
            self.probe.availability.remove(id);
        }
        for tweak in fresh.tweaks {
            match probe.states.get(&tweak.id) {
                Some(state) => {
                    self.probe.states.insert(tweak.id.clone(), state.clone());
                }
                None => {
                    self.probe.states.remove(&tweak.id);
                }
            }
            match probe.availability.get(&tweak.id) {
                Some(availability) => {
                    self.probe
                        .availability
                        .insert(tweak.id.clone(), availability.clone());
                }
                None => {
                    self.probe.availability.remove(&tweak.id);
                }
            }
            self.catalog.upsert(tweak);
        }
        self.probe.os = probe.os;
        Ok(())
    }
}

fn probe_for_restore<'a>(
    executor: &dyn DebloatExecutor,
    ids: impl IntoIterator<Item = &'a str>,
) -> Result<ProbeResult> {
    let mut catalog = catalog_for(executor.platform());
    catalog.retain_ids(ids);
    executor.probe(&mut catalog)
}

#[allow(clippy::too_many_arguments)]
pub fn restore_from_history(
    executor: &dyn DebloatExecutor,
    store: &DebloatStore,
    history_id: &str,
    tweak_ids: &[String],
    consent: bool,
    dry_run: bool,
    run_id: &str,
    progress: &mut dyn FnMut(ProgressUpdate),
) -> Result<ApplyResult> {
    let record = store
        .find_history(history_id)?
        .ok_or_else(|| Error::NotFound(format!("debloat history entry {history_id}")))?;
    let wanted: HashSet<&str> = tweak_ids.iter().map(String::as_str).collect();
    let selected: Vec<&HistoryItem> = record
        .items
        .iter()
        .filter(|item| wanted.is_empty() || wanted.contains(item.tweak_id.as_str()))
        .collect();
    if selected.is_empty() {
        return Err(Error::NotFound(
            "that history entry has no restoreable changes".to_owned(),
        ));
    }
    let probe = probe_for_restore(executor, selected.iter().map(|item| item.tweak_id.as_str()))?;
    let baseline = store.load_baseline()?;
    let mut items = Vec::new();
    let mut skipped = Vec::new();
    for item in selected {
        if super::safety::validate_tweak(&item.tweak).is_err() {
            skipped.push(PlanItem {
                tweak: item.tweak.clone(),
                from_enabled: false,
                to_enabled: true,
                before_label: item.before_label.clone(),
                after_label: "Original state".to_owned(),
                skipped: true,
                blocked_reason: Some("This saved change is no longer safe to restore.".to_owned()),
            });
            continue;
        }
        let Some(desired) = item.before_state.enabled(&item.tweak) else {
            skipped.push(PlanItem {
                tweak: item.tweak.clone(),
                from_enabled: false,
                to_enabled: true,
                before_label: item.before_label.clone(),
                after_label: "Original state".to_owned(),
                skipped: true,
                blocked_reason: Some(
                    "The saved original state is not restorable on this system.".to_owned(),
                ),
            });
            continue;
        };
        let before_state = probe
            .states
            .get(&item.tweak_id)
            .cloned()
            .or_else(|| synthetic_state(&item.tweak))
            .unwrap_or_else(|| item.before_state.clone());
        items.push((
            PlanItem {
                tweak: item.tweak.clone(),
                from_enabled: before_state.enabled(&item.tweak).unwrap_or(!desired),
                to_enabled: desired,
                before_label: before_state.state_label(&item.tweak),
                after_label: item.before_label.clone(),
                skipped: false,
                blocked_reason: None,
            },
            before_state,
            item.before_state.clone(),
        ));
    }
    let plan = DebloatPlan {
        token: run_id.to_owned(),
        platform: executor.platform(),
        os_name: probe.os.name.clone(),
        changes: items.iter().map(|(item, _, _)| item.clone()).collect(),
        skipped,
        requires_admin: items.iter().any(|(item, _, _)| item.tweak.requires_admin),
        requires_consent: items
            .iter()
            .any(|(item, _, _)| item.tweak.consent_required || item.tweak.risk == Risk::High),
        restart: combined_restart(
            &items
                .iter()
                .map(|(item, _, _)| item.clone())
                .collect::<Vec<_>>(),
        ),
        warnings: vec![
            "Restoring writes the exact state DustBunny captured before its change.".to_owned(),
        ],
        dry_run,
        generated_at: super::types::now_rfc3339(),
        selection: items
            .iter()
            .map(|(item, _, _)| ChangeRequest {
                id: item.tweak.id.clone(),
                enabled: item.to_enabled,
            })
            .collect(),
    };
    let record = run_items(
        executor,
        store,
        &plan,
        items,
        &baseline,
        HistoryKind::Restore,
        run_id,
        consent,
        dry_run,
        progress,
    )?;
    Ok(ApplyResult {
        record,
        baseline_written: 0,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn restore_all(
    executor: &dyn DebloatExecutor,
    store: &DebloatStore,
    consent: bool,
    dry_run: bool,
    run_id: &str,
    progress: &mut dyn FnMut(ProgressUpdate),
) -> Result<ApplyResult> {
    let baseline = store.load_baseline()?;
    if baseline.is_empty() {
        return Err(Error::NotFound(
            "there are no saved original states to restore".to_owned(),
        ));
    }
    let probe = probe_for_restore(executor, baseline.keys().map(String::as_str))?;
    let mut items = Vec::new();
    let mut skipped = Vec::new();
    for entry in baseline.values() {
        if super::safety::validate_tweak(&entry.tweak).is_err() {
            skipped.push(PlanItem {
                tweak: entry.tweak.clone(),
                from_enabled: false,
                to_enabled: true,
                before_label: "Unknown".to_owned(),
                after_label: "Original state".to_owned(),
                skipped: true,
                blocked_reason: Some("This saved change is no longer safe to restore.".to_owned()),
            });
            continue;
        }
        let Some(desired) = entry.state.enabled(&entry.tweak) else {
            skipped.push(PlanItem {
                tweak: entry.tweak.clone(),
                from_enabled: false,
                to_enabled: true,
                before_label: "Unknown".to_owned(),
                after_label: "Original state".to_owned(),
                skipped: true,
                blocked_reason: Some(
                    "The saved original state is not restorable on this system.".to_owned(),
                ),
            });
            continue;
        };
        let before_state = probe
            .states
            .get(&entry.tweak_id)
            .cloned()
            .or_else(|| synthetic_state(&entry.tweak))
            .unwrap_or_else(|| entry.state.clone());
        items.push((
            PlanItem {
                tweak: entry.tweak.clone(),
                from_enabled: before_state.enabled(&entry.tweak).unwrap_or(!desired),
                to_enabled: desired,
                before_label: before_state.state_label(&entry.tweak),
                after_label: entry.state.state_label(&entry.tweak),
                skipped: false,
                blocked_reason: None,
            },
            before_state,
            entry.state.clone(),
        ));
    }
    let changes: Vec<PlanItem> = items.iter().map(|(item, _, _)| item.clone()).collect();
    let plan = DebloatPlan {
        token: run_id.to_owned(),
        platform: executor.platform(),
        os_name: probe.os.name.clone(),
        changes: changes.clone(),
        skipped,
        requires_admin: changes.iter().any(|item| item.tweak.requires_admin),
        requires_consent: changes
            .iter()
            .any(|item| item.tweak.consent_required || item.tweak.risk == Risk::High),
        restart: combined_restart(&changes),
        warnings: vec![
            "Restore All writes every saved original state. Failed items keep their saved state so you can retry."
                .to_owned(),
        ],
        dry_run,
        generated_at: super::types::now_rfc3339(),
        selection: changes
            .iter()
            .map(|item| ChangeRequest {
                id: item.tweak.id.clone(),
                enabled: item.to_enabled,
            })
            .collect(),
    };
    let record = run_items(
        executor,
        store,
        &plan,
        items,
        &baseline,
        HistoryKind::RestoreAll,
        run_id,
        consent,
        dry_run,
        progress,
    )?;
    Ok(ApplyResult {
        record,
        baseline_written: 0,
    })
}

pub fn overview(
    catalog: &super::types::Catalog,
    probe: &ProbeResult,
    baseline: &BaselineMap,
    history: Vec<HistoryRecord>,
) -> DebloatOverview {
    let empty = DesiredMap::new();
    overview_with_desired(catalog, probe, baseline, &empty, history)
}

pub fn overview_with_desired(
    catalog: &super::types::Catalog,
    probe: &ProbeResult,
    baseline: &BaselineMap,
    desired: &DesiredMap,
    history: Vec<HistoryRecord>,
) -> DebloatOverview {
    let confirmed = effective_catalog(catalog, baseline);
    let views = build_views(&confirmed, probe, baseline, desired);
    let by_id: HashMap<&str, &TweakView> =
        views.iter().map(|view| (view.id.as_str(), view)).collect();
    let mut counts = DebloatCounts::default();
    for view in &views {
        counts.total += 1;
        if view.available {
            counts.available += 1;
        }
        let is_applied = view.enabled == Some(view.apply_enables);
        let is_default = view.enabled == Some(!view.apply_enables);
        if is_default {
            counts.enabled += 1;
        } else if is_applied {
            counts.disabled += 1;
            if view.managed {
                counts.disabled_managed += 1;
            } else {
                counts.disabled_preexisting += 1;
            }
        }
        if view.available && is_default && view.preset == Some(PresetTier::Essential) {
            counts.recommended += 1;
        }
        if view.risk == Risk::High {
            counts.high_risk += 1;
        }
        if view.requires_admin {
            counts.requires_admin += 1;
        }
        if view.restart != Restart::None {
            counts.restart_required += 1;
        }
        if view.managed {
            counts.managed += 1;
        }
        if view.drifted {
            counts.drifted += 1;
        }
    }
    let categories = confirmed
        .categories
        .iter()
        .map(|category| {
            let category_views: Vec<&TweakView> = views
                .iter()
                .filter(|view| view.category == category.id)
                .collect();
            CategoryView {
                id: category.id.clone(),
                label: category.label.clone(),
                description: category.description.clone(),
                total: category_views.len(),
                available: category_views.iter().filter(|view| view.available).count(),
                disabled: category_views
                    .iter()
                    .filter(|view| view.enabled == Some(view.apply_enables))
                    .count(),
            }
        })
        .collect();
    let presets = PresetTier::ALL
        .iter()
        .map(|tier| {
            let tweak_ids: Vec<String> = confirmed
                .preset(*tier)
                .iter()
                .map(|tweak| tweak.id.clone())
                .collect();
            let available_count = tweak_ids
                .iter()
                .filter(|id| by_id.get(id.as_str()).is_some_and(|view| view.available))
                .count();
            PresetView {
                id: tier.id().to_owned(),
                label: tier.label().to_owned(),
                description: tier.description().to_owned(),
                tweak_ids,
                available_count,
            }
        })
        .collect();
    let mut baseline_views: Vec<BaselineView> = baseline
        .values()
        .filter(|entry| super::safety::validate_tweak(&entry.tweak).is_ok())
        .map(|entry| BaselineView {
            tweak_id: entry.tweak_id.clone(),
            name: entry.name.clone(),
            captured_at: entry.captured_at.clone(),
        })
        .collect();
    baseline_views.sort_by(|left, right| left.name.cmp(&right.name));
    DebloatOverview {
        os: probe.os.clone(),
        categories,
        tweaks: views,
        presets,
        counts,
        baseline: baseline_views,
        history,
        generated_at: super::types::now_rfc3339(),
    }
}

pub fn empty_overview(os: OsInfo) -> DebloatOverview {
    DebloatOverview {
        os,
        categories: Vec::new(),
        tweaks: Vec::new(),
        presets: Vec::new(),
        counts: DebloatCounts::default(),
        baseline: Vec::new(),
        history: Vec::new(),
        generated_at: super::types::now_rfc3339(),
    }
}

pub fn availability_for_probe(probe: &ProbeResult, id: &str) -> Availability {
    probe.availability_for(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debloat::catalog::catalog_for;
    use crate::debloat::store::DebloatStore;
    use crate::debloat::types::{
        CapturedState, ChangeRequest, LaunchdDomainState, MacOperation, Operation, OsInfo,
        PlatformProgress, PresetTier, RegistryData, RegistryHive, RegistryValueState, Risk,
        StepResult, TargetPlatform, Tweak, WinAppxState, WindowsOperation,
    };
    use std::collections::HashMap;
    use std::sync::Mutex;

    struct FakeExecutor {
        platform: TargetPlatform,
        states: Mutex<HashMap<String, CapturedState>>,
    }

    impl FakeExecutor {
        fn new(platform: TargetPlatform) -> Self {
            Self {
                platform,
                states: Mutex::new(HashMap::new()),
            }
        }

        fn state_for(&self, tweak: &Tweak) -> CapturedState {
            match &tweak.operation {
                Operation::MacOs(MacOperation::Launchd(_)) => CapturedState::MacLaunchd {
                    domains: vec![LaunchdDomainState {
                        domain: "system".to_owned(),
                        present: true,
                        disabled: false,
                    }],
                },
                Operation::MacOs(MacOperation::Defaults(_)) => CapturedState::MacDefaults {
                    exists: false,
                    enabled: None,
                    value: None,
                },
                Operation::MacOs(MacOperation::SpotlightIndex) => CapturedState::MacSpotlight {
                    index_enabled: true,
                },
                Operation::Windows(WindowsOperation::Registry { values }) => {
                    CapturedState::WinRegistry {
                        values: values
                            .iter()
                            .map(|spec| RegistryValueState {
                                hive: spec.hive,
                                key: spec.key.clone(),
                                name: spec.name.clone(),
                                exists: false,
                                data: None,
                            })
                            .collect(),
                    }
                }
                Operation::Windows(WindowsOperation::Appx(_)) => {
                    CapturedState::WinAppx(WinAppxState {
                        installed: true,
                        install_location: Some("C:\\Program Files\\WindowsApps\\App".to_owned()),
                        package_full_name: Some("App_1.0".to_owned()),
                    })
                }
                Operation::Windows(WindowsOperation::Service(_)) => {
                    CapturedState::WinService { start: Some(2) }
                }
                Operation::Windows(WindowsOperation::ScheduledTask(_)) => {
                    CapturedState::WinScheduledTask {
                        present: true,
                        enabled: true,
                    }
                }
                Operation::Windows(WindowsOperation::Startup(_)) => CapturedState::WinStartup {
                    exists: true,
                    value: Some("C:\\App.exe".to_owned()),
                    kind: Some("String".to_owned()),
                },
                Operation::Windows(WindowsOperation::PowerPlan(_)) => CapturedState::WinPowerPlan {
                    active_guid: Some("381b4222-f694-41f0-9685-ff5bb260df2e".to_owned()),
                },
                Operation::Linux(super::super::types::LinuxOperation::SystemdUnit(_)) => {
                    CapturedState::LinuxSystemd {
                        exists: true,
                        enabled: true,
                        active: true,
                        static_unit: false,
                        masked: false,
                    }
                }
                Operation::Linux(super::super::types::LinuxOperation::GSettings(_)) => {
                    CapturedState::LinuxGSettings {
                        value: Some("true".to_owned()),
                    }
                }
                Operation::Linux(super::super::types::LinuxOperation::KWriteConfig(_)) => {
                    CapturedState::LinuxKWriteConfig {
                        exists: false,
                        value: None,
                    }
                }
                Operation::Linux(super::super::types::LinuxOperation::JournaldDropIn(_)) => {
                    CapturedState::LinuxJournaldDropIn {
                        exists: false,
                        content: None,
                    }
                }
                Operation::Linux(
                    super::super::types::LinuxOperation::FlatpakRemoveUnused
                    | super::super::types::LinuxOperation::PackageCacheClean(_)
                    | super::super::types::LinuxOperation::JournalVacuum(_)
                    | super::super::types::LinuxOperation::ThumbnailCacheClean,
                ) => CapturedState::LinuxMaintenance {
                    available: true,
                    detail: Some("Ready".to_owned()),
                },
            }
        }

        fn set(&self, tweak: &Tweak, state: CapturedState) {
            self.states.lock().unwrap().insert(tweak.id.clone(), state);
        }
    }

    impl DebloatExecutor for FakeExecutor {
        fn platform(&self) -> TargetPlatform {
            self.platform
        }

        fn probe(&self, catalog: &mut super::super::types::Catalog) -> Result<ProbeResult> {
            let mut result = ProbeResult {
                os: OsInfo {
                    platform: self.platform.as_str().to_owned(),
                    supported: true,
                    name: self.platform.display_name().to_owned(),
                    version: if self.platform == TargetPlatform::MacOs {
                        "27.2".to_owned()
                    } else {
                        "26100".to_owned()
                    },
                    build: String::new(),
                    arch: "arm64".to_owned(),
                    note: None,
                    capabilities: Vec::new(),
                },
                ..ProbeResult::default()
            };
            let states = self.states.lock().unwrap();
            for tweak in &catalog.tweaks {
                result
                    .availability
                    .insert(tweak.id.clone(), Availability::yes());
                result.states.insert(
                    tweak.id.clone(),
                    states
                        .get(&tweak.id)
                        .cloned()
                        .unwrap_or_else(|| self.state_for(tweak)),
                );
            }
            Ok(result)
        }

        fn execute(
            &self,
            items: &[ExecutionItem],
            dry_run: bool,
            progress: &mut dyn FnMut(PlatformProgress),
        ) -> Result<Vec<StepResult>> {
            let mut results = Vec::new();
            for (index, item) in items.iter().enumerate() {
                if dry_run {
                    progress(PlatformProgress {
                        index,
                        total: items.len(),
                        tweak: item.tweak.clone(),
                        status: "preview".to_owned(),
                        message: String::new(),
                    });
                    results.push(StepResult {
                        tweak_id: item.tweak.id.clone(),
                        status: ItemStatus::Preview,
                        message: String::new(),
                        after_state: None,
                    });
                    continue;
                }
                let after = match &item.tweak.operation {
                    Operation::MacOs(MacOperation::Launchd(_)) => CapturedState::MacLaunchd {
                        domains: vec![LaunchdDomainState {
                            domain: "system".to_owned(),
                            present: true,
                            disabled: !item.desired_enabled,
                        }],
                    },
                    Operation::MacOs(MacOperation::Defaults(op)) => {
                        if item.restore {
                            item.restore_state.clone()
                        } else if let Some(val) = &op.applied_value {
                            CapturedState::MacDefaults {
                                exists: true,
                                enabled: None,
                                value: Some(val.clone()),
                            }
                        } else {
                            CapturedState::MacDefaults {
                                exists: true,
                                enabled: Some(false),
                                value: None,
                            }
                        }
                    }
                    Operation::MacOs(MacOperation::SpotlightIndex) => CapturedState::MacSpotlight {
                        index_enabled: item.desired_enabled,
                    },
                    Operation::Windows(WindowsOperation::Registry { values }) => {
                        if item.restore {
                            item.restore_state.clone()
                        } else {
                            CapturedState::WinRegistry {
                                values: values
                                    .iter()
                                    .map(|spec| RegistryValueState {
                                        hive: spec.hive,
                                        key: spec.key.clone(),
                                        name: spec.name.clone(),
                                        exists: true,
                                        data: match &spec.write {
                                            crate::debloat::types::RegistryWrite::Set { data } => {
                                                Some(data.clone())
                                            }
                                            crate::debloat::types::RegistryWrite::Delete => None,
                                        },
                                    })
                                    .collect(),
                            }
                        }
                    }
                    Operation::Windows(WindowsOperation::Appx(_)) => {
                        if item.desired_enabled {
                            item.restore_state.clone()
                        } else {
                            CapturedState::WinAppx(WinAppxState {
                                installed: false,
                                install_location: None,
                                package_full_name: None,
                            })
                        }
                    }
                    Operation::Windows(WindowsOperation::Service(_)) => {
                        if item.desired_enabled {
                            item.restore_state.clone()
                        } else {
                            CapturedState::WinService { start: Some(3) }
                        }
                    }
                    Operation::Windows(WindowsOperation::ScheduledTask(_)) => {
                        CapturedState::WinScheduledTask {
                            present: true,
                            enabled: item.desired_enabled,
                        }
                    }
                    Operation::Windows(WindowsOperation::Startup(_)) => {
                        if item.desired_enabled {
                            item.restore_state.clone()
                        } else {
                            CapturedState::WinStartup {
                                exists: false,
                                value: None,
                                kind: None,
                            }
                        }
                    }
                    Operation::Windows(WindowsOperation::PowerPlan(op)) => {
                        if item.restore {
                            item.restore_state.clone()
                        } else {
                            CapturedState::WinPowerPlan {
                                active_guid: Some(op.scheme_guid.clone()),
                            }
                        }
                    }
                    Operation::Linux(super::super::types::LinuxOperation::SystemdUnit(_)) => {
                        CapturedState::LinuxSystemd {
                            exists: true,
                            enabled: item.desired_enabled,
                            active: item.desired_enabled,
                            static_unit: false,
                            masked: false,
                        }
                    }
                    Operation::Linux(super::super::types::LinuxOperation::GSettings(op)) => {
                        if item.restore {
                            item.restore_state.clone()
                        } else {
                            CapturedState::LinuxGSettings {
                                value: Some(op.applied_value.clone()),
                            }
                        }
                    }
                    Operation::Linux(super::super::types::LinuxOperation::KWriteConfig(op)) => {
                        if item.restore {
                            item.restore_state.clone()
                        } else {
                            CapturedState::LinuxKWriteConfig {
                                exists: true,
                                value: Some(op.applied_value.clone()),
                            }
                        }
                    }
                    Operation::Linux(super::super::types::LinuxOperation::JournaldDropIn(op)) => {
                        if item.restore {
                            item.restore_state.clone()
                        } else {
                            CapturedState::LinuxJournaldDropIn {
                                exists: true,
                                content: Some(format!("[Journal]\nSystemMaxUse={}\n", op.max_use)),
                            }
                        }
                    }
                    Operation::Linux(
                        super::super::types::LinuxOperation::FlatpakRemoveUnused
                        | super::super::types::LinuxOperation::PackageCacheClean(_)
                        | super::super::types::LinuxOperation::JournalVacuum(_)
                        | super::super::types::LinuxOperation::ThumbnailCacheClean,
                    ) => CapturedState::LinuxMaintenance {
                        available: true,
                        detail: Some("Completed".to_owned()),
                    },
                };
                self.set(&item.tweak, after.clone());
                progress(PlatformProgress {
                    index,
                    total: items.len(),
                    tweak: item.tweak.clone(),
                    status: "changed".to_owned(),
                    message: String::new(),
                });
                results.push(StepResult {
                    tweak_id: item.tweak.id.clone(),
                    status: ItemStatus::Changed,
                    message: String::new(),
                    after_state: Some(after),
                });
            }
            Ok(results)
        }
    }

    fn temp_root(name: &str) -> std::path::PathBuf {
        let root =
            std::env::temp_dir().join(format!("dustbunny-plan-{name}-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn mac_telemetry_id() -> String {
        "mac.telemetry.diagnosticd".to_owned()
    }

    fn mac_defaults_id() -> String {
        "mac.ads.personalized-ads".to_owned()
    }

    #[test]
    fn apply_captures_baseline_history_and_is_idempotent() {
        let root = temp_root("apply");
        let store = DebloatStore::open(&root).unwrap();
        let executor = FakeExecutor::new(TargetPlatform::MacOs);
        let selection = vec![
            ChangeRequest {
                id: mac_telemetry_id(),
                enabled: false,
            },
            ChangeRequest {
                id: mac_defaults_id(),
                enabled: false,
            },
        ];
        let mut progress = |_update: ProgressUpdate| {};
        let result = apply_selection(
            &executor,
            &store,
            &selection,
            false,
            false,
            "run-one",
            &mut progress,
        )
        .unwrap();
        assert_eq!(result.record.status, RecordStatus::Completed);
        assert_eq!(result.record.changed(), 2);
        assert_eq!(store.load_baseline().unwrap().len(), 2);
        assert_eq!(store.read_history(10).unwrap().len(), 1);

        let second = apply_selection(
            &executor,
            &store,
            &selection,
            false,
            false,
            "run-two",
            &mut progress,
        )
        .unwrap();
        assert_eq!(second.record.items.len(), 0);
        assert_eq!(store.load_baseline().unwrap().len(), 2);

        let restored =
            restore_all(&executor, &store, false, false, "run-three", &mut progress).unwrap();
        assert_eq!(restored.record.kind, HistoryKind::RestoreAll);
        assert_eq!(restored.record.changed(), 2);
        assert!(store.load_baseline().unwrap().is_empty());
        assert_eq!(store.read_history(10).unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(root);
    }

    struct RecordingExecutor {
        inner: FakeExecutor,
        probed: Mutex<Vec<Vec<String>>>,
    }

    impl DebloatExecutor for RecordingExecutor {
        fn platform(&self) -> TargetPlatform {
            self.inner.platform()
        }

        fn probe(&self, catalog: &mut super::super::types::Catalog) -> Result<ProbeResult> {
            let mut ids: Vec<String> = catalog.tweaks.iter().map(|t| t.id.clone()).collect();
            ids.sort();
            self.probed.lock().unwrap().push(ids);
            self.inner.probe(catalog)
        }

        fn execute(
            &self,
            items: &[ExecutionItem],
            dry_run: bool,
            progress: &mut dyn FnMut(PlatformProgress),
        ) -> Result<Vec<StepResult>> {
            self.inner.execute(items, dry_run, progress)
        }
    }

    #[test]
    fn a_snapshot_refresh_rereads_only_the_requested_tweaks() {
        let executor = RecordingExecutor {
            inner: FakeExecutor::new(TargetPlatform::Windows),
            probed: Mutex::new(Vec::new()),
        };
        let mut snapshot = ProbeSnapshot::read(&executor).unwrap();
        let full_len = snapshot.catalog.tweaks.len();
        let pick = |id: &str| {
            snapshot
                .catalog
                .tweaks
                .iter()
                .find(|tweak| tweak.id == id)
                .unwrap()
                .clone()
        };
        let taskview = pick("win.start.hide-taskview");
        let taskbar = pick("win.start.taskbar-left");
        let hidden = |name: &str| CapturedState::WinRegistry {
            values: vec![RegistryValueState {
                hive: RegistryHive::CurrentUser,
                key: "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced".to_owned(),
                name: name.to_owned(),
                exists: true,
                data: Some(RegistryData::Dword { value: 0 }),
            }],
        };
        executor.inner.set(&taskview, hidden("ShowTaskViewButton"));
        executor.inner.set(&taskbar, hidden("TaskbarAl"));

        let mut discovered = taskview.clone();
        discovered.id = "win.startup.gone".to_owned();
        snapshot.catalog.tweaks.push(discovered);
        snapshot
            .probe
            .availability
            .insert("win.startup.gone".to_owned(), Availability::yes());

        executor.probed.lock().unwrap().clear();
        snapshot
            .refresh(
                &executor,
                &[taskview.id.clone(), "win.startup.gone".to_owned()],
            )
            .unwrap();

        assert_eq!(
            executor.probed.lock().unwrap().as_slice(),
            &[vec![taskview.id.clone()]]
        );
        assert_eq!(snapshot.catalog.tweaks.len(), full_len);
        assert!(snapshot.catalog.tweak("win.startup.gone").is_none());
        assert!(!snapshot.probe.availability.contains_key("win.startup.gone"));
        assert_eq!(
            snapshot.probe.states[&taskview.id].enabled(&taskview),
            Some(false)
        );
        assert_ne!(
            snapshot.probe.states[&taskbar.id],
            hidden("TaskbarAl"),
            "an untouched tweak keeps its cached state"
        );
    }

    #[test]
    fn restores_read_only_the_tweaks_they_restore() {
        let root = temp_root("narrowed-restore");
        let store = DebloatStore::open(&root).unwrap();
        let executor = RecordingExecutor {
            inner: FakeExecutor::new(TargetPlatform::MacOs),
            probed: Mutex::new(Vec::new()),
        };
        let selection = vec![
            ChangeRequest {
                id: mac_telemetry_id(),
                enabled: false,
            },
            ChangeRequest {
                id: mac_defaults_id(),
                enabled: false,
            },
        ];
        let mut progress = |_update: ProgressUpdate| {};
        let applied = apply_selection(
            &executor,
            &store,
            &selection,
            false,
            false,
            "run-one",
            &mut progress,
        )
        .unwrap();
        assert_eq!(applied.record.changed(), 2);

        executor.probed.lock().unwrap().clear();
        let restored = restore_from_history(
            &executor,
            &store,
            &applied.record.id,
            &[mac_defaults_id()],
            false,
            false,
            "run-two",
            &mut progress,
        )
        .unwrap();
        assert_eq!(restored.record.changed(), 1);
        assert_eq!(
            executor.probed.lock().unwrap().first().unwrap(),
            &vec![mac_defaults_id()]
        );

        executor.probed.lock().unwrap().clear();
        let all = restore_all(&executor, &store, false, false, "run-three", &mut progress).unwrap();
        assert_eq!(all.record.changed(), 1);
        assert_eq!(
            executor.probed.lock().unwrap().first().unwrap(),
            &vec![mac_telemetry_id()]
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn high_risk_requires_explicit_consent() {
        let root = temp_root("consent");
        let store = DebloatStore::open(&root).unwrap();
        let executor = FakeExecutor::new(TargetPlatform::MacOs);
        let selection = vec![ChangeRequest {
            id: "mac.system.spotlight-index".to_owned(),
            enabled: false,
        }];
        let mut progress = |_update: ProgressUpdate| {};
        let error = apply_selection(
            &executor,
            &store,
            &selection,
            false,
            false,
            "run-consent",
            &mut progress,
        )
        .unwrap_err();
        assert_eq!(error.kind(), crate::ErrorKind::Safety);
        assert!(store.load_baseline().unwrap().is_empty());
        let applied = apply_selection(
            &executor,
            &store,
            &selection,
            true,
            false,
            "run-consent-ok",
            &mut progress,
        )
        .unwrap();
        assert_eq!(applied.record.changed(), 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn windows_enable_without_a_baseline_is_blocked() {
        let root = temp_root("enable-blocked");
        let store = DebloatStore::open(&root).unwrap();
        let executor = FakeExecutor::new(TargetPlatform::Windows);
        let mut catalog = catalog_for(TargetPlatform::Windows);
        let tweak = catalog
            .tweaks
            .iter()
            .find(|tweak| tweak.id == "win.start.hide-taskview")
            .unwrap()
            .clone();
        executor.set(
            &tweak,
            CapturedState::WinRegistry {
                values: vec![RegistryValueState {
                    hive: RegistryHive::CurrentUser,
                    key: "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced"
                        .to_owned(),
                    name: "ShowTaskViewButton".to_owned(),
                    exists: true,
                    data: Some(RegistryData::Dword { value: 0 }),
                }],
            },
        );
        let probe = executor.probe(&mut catalog).unwrap();
        let baseline = store.load_baseline().unwrap();
        let plan = build_plan(
            &catalog,
            &probe,
            &baseline,
            &[ChangeRequest {
                id: tweak.id.clone(),
                enabled: true,
            }],
            "token",
        )
        .unwrap();
        assert!(plan.changes.is_empty());
        assert_eq!(plan.skipped.len(), 1);
        assert!(
            plan.skipped[0]
                .blocked_reason
                .as_deref()
                .unwrap_or_default()
                .contains("No original Windows state")
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_plan_probes_only_the_requested_tweaks() {
        let root = temp_root("narrowed-plan");
        let store = DebloatStore::open(&root).unwrap();
        let executor = FakeExecutor::new(TargetPlatform::Windows);
        let full = catalog_for(TargetPlatform::Windows);
        let tweak = full
            .tweaks
            .iter()
            .find(|tweak| tweak.id == "win.start.hide-taskview")
            .unwrap()
            .clone();
        executor.set(
            &tweak,
            CapturedState::WinRegistry {
                values: vec![RegistryValueState {
                    hive: RegistryHive::CurrentUser,
                    key: "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced"
                        .to_owned(),
                    name: "ShowTaskViewButton".to_owned(),
                    exists: true,
                    data: Some(RegistryData::Dword { value: 1 }),
                }],
            },
        );
        let selection = [ChangeRequest {
            id: tweak.id.clone(),
            enabled: false,
        }];
        let baseline = store.load_baseline().unwrap();

        let mut whole = full.clone();
        let whole_probe = executor.probe(&mut whole).unwrap();
        let expected = build_plan(&whole, &whole_probe, &baseline, &selection, "t").unwrap();

        let mut narrowed = full;
        narrowed.retain_requested(&selection);
        assert_eq!(narrowed.tweaks.len(), 1);
        let probe = executor.probe(&mut narrowed).unwrap();
        let plan = build_plan(&narrowed, &probe, &baseline, &selection, "t").unwrap();

        assert_eq!(plan.changes.len(), 1);
        assert_eq!(
            serde_json::to_value(&plan.changes).unwrap(),
            serde_json::to_value(&expected.changes).unwrap()
        );
        assert_eq!(plan.requires_admin, expected.requires_admin);
        assert_eq!(plan.warnings, expected.warnings);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn presets_are_cumulative_tiers() {
        for platform in [TargetPlatform::MacOs, TargetPlatform::Windows] {
            let catalog = catalog_for(platform);
            let essential: HashSet<String> = catalog
                .preset(PresetTier::Essential)
                .iter()
                .map(|tweak| tweak.id.clone())
                .collect();
            let balanced: HashSet<String> = catalog
                .preset(PresetTier::Balanced)
                .iter()
                .map(|tweak| tweak.id.clone())
                .collect();
            let aggressive: HashSet<String> = catalog
                .preset(PresetTier::Aggressive)
                .iter()
                .map(|tweak| tweak.id.clone())
                .collect();
            assert!(balanced.is_superset(&essential), "{platform:?} balanced");
            assert!(aggressive.is_superset(&balanced), "{platform:?} aggressive");
            assert!(!essential.is_empty());
        }
    }

    #[test]
    fn presets_only_include_safe_available_items() {
        let catalog = catalog_for(TargetPlatform::MacOs);
        for tier in PresetTier::ALL {
            for tweak in catalog.preset(tier) {
                assert_ne!(tweak.risk, Risk::High);
                assert!(!tweak.consent_required);
            }
        }
        let windows = catalog_for(TargetPlatform::Windows);
        for tier in PresetTier::ALL {
            for tweak in windows.preset(tier) {
                assert_ne!(tweak.risk, Risk::High);
                assert!(!tweak.consent_required);
            }
        }
    }

    #[test]
    fn apply_enable_writes_the_saved_original_state() {
        let root = temp_root("enable-original");
        let store = DebloatStore::open(&root).unwrap();
        let executor = FakeExecutor::new(TargetPlatform::Windows);
        let catalog = catalog_for(TargetPlatform::Windows);
        let tweak = catalog
            .tweaks
            .iter()
            .find(|tweak| tweak.id == "win.start.hide-taskview")
            .unwrap()
            .clone();
        let current = CapturedState::WinRegistry {
            values: vec![RegistryValueState {
                hive: RegistryHive::CurrentUser,
                key: "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced".to_owned(),
                name: "ShowTaskViewButton".to_owned(),
                exists: true,
                data: Some(RegistryData::Dword { value: 0 }),
            }],
        };
        let original = CapturedState::WinRegistry {
            values: vec![RegistryValueState {
                hive: RegistryHive::CurrentUser,
                key: "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced".to_owned(),
                name: "ShowTaskViewButton".to_owned(),
                exists: true,
                data: Some(RegistryData::Dword { value: 1 }),
            }],
        };
        executor.set(&tweak, current.clone());
        store
            .insert_baselines(vec![BaselineEntry {
                tweak_id: tweak.id.clone(),
                name: tweak.name.clone(),
                captured_at: "2026-01-01T00:00:00Z".to_owned(),
                state: original.clone(),
                tweak: tweak.clone(),
            }])
            .unwrap();
        let mut progress = |_update: ProgressUpdate| {};
        let applied = apply_selection(
            &executor,
            &store,
            &[ChangeRequest {
                id: tweak.id.clone(),
                enabled: true,
            }],
            false,
            false,
            "run-enable",
            &mut progress,
        )
        .unwrap();
        assert_eq!(applied.record.changed(), 1);
        assert_eq!(
            executor.states.lock().unwrap().get(&tweak.id),
            Some(&original)
        );
        assert!(store.load_baseline().unwrap().is_empty());
        assert_eq!(
            applied.record.items[0].before_state.enabled(&tweak),
            Some(false)
        );
        assert_eq!(
            applied.record.items[0]
                .after_state
                .as_ref()
                .unwrap()
                .enabled(&tweak),
            Some(true)
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn restore_uses_the_captured_state_value() {
        let root = temp_root("restore-value");
        let store = DebloatStore::open(&root).unwrap();
        let executor = FakeExecutor::new(TargetPlatform::Windows);
        let catalog = catalog_for(TargetPlatform::Windows);
        let tweak = catalog
            .tweaks
            .iter()
            .find(|tweak| tweak.id == "win.start.taskbar-left")
            .unwrap()
            .clone();
        executor.set(
            &tweak,
            CapturedState::WinRegistry {
                values: vec![RegistryValueState {
                    hive: RegistryHive::CurrentUser,
                    key: "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced"
                        .to_owned(),
                    name: "TaskbarAl".to_owned(),
                    exists: true,
                    data: Some(RegistryData::Dword { value: 1 }),
                }],
            },
        );
        let mut progress = |_update: ProgressUpdate| {};
        let applied = apply_selection(
            &executor,
            &store,
            &[ChangeRequest {
                id: tweak.id.clone(),
                enabled: true,
            }],
            false,
            false,
            "run-enable-positive",
            &mut progress,
        )
        .unwrap();
        assert_eq!(applied.record.changed(), 1);
        let baseline = store.load_baseline().unwrap();
        assert_eq!(
            baseline.get(&tweak.id).unwrap().state.enabled(&tweak),
            Some(false)
        );
        let restored = restore_from_history(
            &executor,
            &store,
            "run-enable-positive",
            &[],
            false,
            false,
            "run-restore",
            &mut progress,
        )
        .unwrap();
        assert_eq!(restored.record.changed(), 1);
        assert!(store.load_baseline().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    struct FailingExecutor(FakeExecutor);

    impl DebloatExecutor for FailingExecutor {
        fn platform(&self) -> TargetPlatform {
            self.0.platform()
        }

        fn probe(&self, catalog: &mut super::super::types::Catalog) -> Result<ProbeResult> {
            self.0.probe(catalog)
        }

        fn execute(
            &self,
            items: &[ExecutionItem],
            _dry_run: bool,
            _progress: &mut dyn FnMut(PlatformProgress),
        ) -> Result<Vec<StepResult>> {
            Ok(items
                .iter()
                .map(|item| StepResult {
                    tweak_id: item.tweak.id.clone(),
                    status: ItemStatus::Failed,
                    message: "Administrator authorization was cancelled.".to_owned(),
                    after_state: Some(item.before_state.clone()),
                })
                .collect())
        }
    }

    #[test]
    fn failed_first_time_apply_rolls_back_newly_inserted_baseline() {
        let root = temp_root("rollback-baseline");
        let store = DebloatStore::open(&root).unwrap();
        let executor = FailingExecutor(FakeExecutor::new(TargetPlatform::MacOs));
        let mut progress = |_update: ProgressUpdate| {};
        let result = apply_selection(
            &executor,
            &store,
            &[ChangeRequest {
                id: mac_telemetry_id(),
                enabled: false,
            }],
            false,
            false,
            "run-cancelled",
            &mut progress,
        )
        .unwrap();
        assert_eq!(result.record.status, RecordStatus::Failed);
        assert!(
            store.load_baseline().unwrap().is_empty(),
            "untouched tweak must not remain permanently managed after cancelled apply"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    struct BlindFailingExecutor(FakeExecutor);

    impl DebloatExecutor for BlindFailingExecutor {
        fn platform(&self) -> TargetPlatform {
            self.0.platform()
        }

        fn probe(&self, catalog: &mut super::super::types::Catalog) -> Result<ProbeResult> {
            self.0.probe(catalog)
        }

        fn execute(
            &self,
            items: &[ExecutionItem],
            _dry_run: bool,
            _progress: &mut dyn FnMut(PlatformProgress),
        ) -> Result<Vec<StepResult>> {
            Ok(items
                .iter()
                .map(|item| StepResult {
                    tweak_id: item.tweak.id.clone(),
                    status: ItemStatus::Failed,
                    message: "The platform could not report the tweak's state.".to_owned(),
                    after_state: None,
                })
                .collect())
        }
    }

    #[test]
    fn failed_apply_without_an_after_state_keeps_its_baseline() {
        let root = temp_root("blind-failure-baseline");
        let store = DebloatStore::open(&root).unwrap();
        let executor = BlindFailingExecutor(FakeExecutor::new(TargetPlatform::MacOs));
        let mut progress = |_update: ProgressUpdate| {};
        let result = apply_selection(
            &executor,
            &store,
            &[ChangeRequest {
                id: mac_telemetry_id(),
                enabled: false,
            }],
            false,
            false,
            "run-blind-failure",
            &mut progress,
        )
        .unwrap();
        assert_eq!(result.record.status, RecordStatus::Failed);
        assert!(
            store
                .load_baseline()
                .unwrap()
                .contains_key(&mac_telemetry_id()),
            "a failed step with no after-state may have changed the tweak, so its baseline is kept"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn overview_separates_off_by_dustbunny_from_off_already() {
        let root = temp_root("overview-counts");
        let store = DebloatStore::open(&root).unwrap();
        let executor = FakeExecutor::new(TargetPlatform::MacOs);
        let mut catalog = catalog_for(TargetPlatform::MacOs);
        let already_off = catalog
            .tweaks
            .iter()
            .find(|tweak| tweak.id == "mac.telemetry.diagnosticd")
            .unwrap()
            .clone();
        executor.set(
            &already_off,
            CapturedState::MacLaunchd {
                domains: vec![LaunchdDomainState {
                    domain: "system".to_owned(),
                    present: true,
                    disabled: true,
                }],
            },
        );
        let mut progress = |_update: ProgressUpdate| {};
        apply_selection(
            &executor,
            &store,
            &[ChangeRequest {
                id: "mac.telemetry.diagnostic-services".to_owned(),
                enabled: false,
            }],
            false,
            false,
            "run-counts",
            &mut progress,
        )
        .unwrap();

        let baseline = store.load_baseline().unwrap();
        let probe = executor.probe(&mut catalog).unwrap();
        let overview = overview(&catalog, &probe, &baseline, Vec::new());

        assert_eq!(overview.counts.disabled, 2);
        assert_eq!(overview.counts.disabled_managed, 1);
        assert_eq!(overview.counts.disabled_preexisting, 1);
        assert_eq!(overview.counts.managed, 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn detects_os_update_drift_from_desired_state() {
        let root = temp_root("drift-detect");
        let store = DebloatStore::open(&root).unwrap();
        let executor = FakeExecutor::new(TargetPlatform::MacOs);
        let mut catalog = catalog_for(TargetPlatform::MacOs);
        let tweak = catalog
            .tweaks
            .iter()
            .find(|t| t.id == "mac.telemetry.diagnostic-services")
            .unwrap()
            .clone();

        apply_selection(
            &executor,
            &store,
            &[ChangeRequest {
                id: tweak.id.clone(),
                enabled: false,
            }],
            false,
            false,
            "run-drift-1",
            &mut |_| {},
        )
        .unwrap();

        let desired = store.load_desired().unwrap();
        assert_eq!(
            desired.get(&tweak.id).map(|d| d.desired_enabled),
            Some(false)
        );

        // Simulate an OS update turning the service back on externally.
        executor.set(
            &tweak,
            CapturedState::MacLaunchd {
                domains: vec![LaunchdDomainState {
                    domain: "system".to_owned(),
                    present: true,
                    disabled: false,
                }],
            },
        );
        let baseline = store.load_baseline().unwrap();
        let probe = executor.probe(&mut catalog).unwrap();
        let ov = overview_with_desired(&catalog, &probe, &baseline, &desired, Vec::new());
        assert_eq!(ov.counts.drifted, 1);
        let row = ov.tweaks.iter().find(|v| v.id == tweak.id).unwrap();
        assert!(row.drifted);
        assert_eq!(row.desired_enabled, Some(false));

        let _ = std::fs::remove_dir_all(root);
    }
}
