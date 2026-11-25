use clap::{Args, Subcommand};
use dustbunny_core::runtimes::{RuntimeEnvironment, RuntimeStatus, execute, plan, probe};
use dustbunny_core::store::SnapshotStore;
use dustbunny_core::{Error, format_bytes};
use serde_json::json;

#[derive(Debug, Args)]
pub struct RuntimesArgs {
    #[command(subcommand)]
    pub command: RuntimesCommand,
}

#[derive(Debug, Subcommand)]
pub enum RuntimesCommand {
    /// List local AI models, container engines, Xcode, and package caches.
    List {
        /// Emit JSON.
        #[arg(long)]
        json: bool,
    },
    /// Clean the listed runtime items by id (see `runtimes list`).
    Clean {
        /// Item ids to clean.
        #[arg(value_name = "ID", required = true)]
        ids: Vec<String>,
        /// Show what would run without changing anything.
        #[arg(long)]
        dry_run: bool,
        /// Confirm the cleanup; required unless --dry-run is given.
        #[arg(long)]
        yes: bool,
        /// Emit JSON.
        #[arg(long)]
        json: bool,
    },
}

pub fn run(store: &SnapshotStore, args: RuntimesArgs) -> dustbunny_core::Result<i32> {
    match args.command {
        RuntimesCommand::List { json } => list(json),
        RuntimesCommand::Clean {
            ids,
            dry_run,
            yes,
            json,
        } => clean(store, &ids, dry_run, yes, json),
    }
}

fn status_label(status: RuntimeStatus) -> &'static str {
    match status {
        RuntimeStatus::Ready => "ready",
        RuntimeStatus::DaemonStopped => "daemon not running",
        RuntimeStatus::TimedOut => "timed out",
        RuntimeStatus::Failed => "probe failed",
    }
}

fn list(json: bool) -> dustbunny_core::Result<i32> {
    let environment = RuntimeEnvironment::discover();
    let result = probe(&environment);
    if json {
        crate::commands::print_json(&crate::commands::json_envelope(
            "runtimes.list",
            json!({ "groups": &result.groups }),
        ));
        return Ok(0);
    }
    if result.groups.is_empty() {
        println!("No developer or AI runtimes detected.");
        return Ok(0);
    }
    for group in &result.groups {
        let runtime = serde_json::to_value(group.runtime)
            .ok()
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_default();
        println!(
            "{runtime} · {} · {}",
            format_bytes(group.total_bytes),
            status_label(group.status)
        );
        for item in &group.items {
            let safety = serde_json::to_value(item.safety)
                .ok()
                .and_then(|value| value.as_str().map(str::to_owned))
                .unwrap_or_default();
            println!(
                "  {:<48} {:>10}  {:<7} {}",
                item.id,
                format_bytes(item.bytes),
                safety,
                item.detail.as_deref().unwrap_or("")
            );
        }
    }
    Ok(0)
}

fn clean(
    store: &SnapshotStore,
    ids: &[String],
    dry_run: bool,
    yes: bool,
    json: bool,
) -> dustbunny_core::Result<i32> {
    let environment = RuntimeEnvironment::discover();
    let probed = probe(&environment);
    let plan = plan(&environment, &probed, ids)?;
    if dry_run {
        if json {
            crate::commands::print_json(&crate::commands::json_envelope(
                "runtimes.clean",
                json!({ "dry_run": true, "plan": &plan }),
            ));
            return Ok(0);
        }
        for step in &plan.steps {
            match &step.command {
                Some(command) => println!("run    {}", command.join(" ")),
                None => {
                    for path in &step.paths {
                        println!("trash  {path}");
                    }
                }
            }
        }
        for warning in &plan.warnings {
            println!("note   {warning}");
        }
        println!("{} estimated", format_bytes(plan.total_bytes));
        return Ok(0);
    }
    if !yes {
        return Err(Error::safety(
            "pass --yes to clean, or --dry-run to preview",
        ));
    }
    let result = execute(&environment, &plan, &store.paths.root, &mut |_| {})?;
    if json {
        crate::commands::print_json(&crate::commands::json_envelope(
            "runtimes.clean",
            json!({ "dry_run": false, "result": &result }),
        ));
    } else {
        for step in &result.steps {
            let state = if step.ok { "done" } else { "failed" };
            println!(
                "{state:<7}{:<48} {:>10}  {}",
                step.id,
                format_bytes(step.bytes),
                step.message.as_deref().unwrap_or("")
            );
        }
        println!("{} reclaimed", format_bytes(result.bytes));
    }
    Ok(if result.failed > 0 { 1 } else { 0 })
}
