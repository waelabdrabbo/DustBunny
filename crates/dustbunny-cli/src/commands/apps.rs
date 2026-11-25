use clap::{Args, Subcommand, ValueEnum};
use dustbunny_core::apps::{InstalledAppRecord, list_apps};
use dustbunny_core::{Error, format_bytes};
use serde_json::json;

#[derive(Debug, Args)]
pub struct AppsArgs {
    #[command(subcommand)]
    pub command: AppsCommand,
}

#[derive(Debug, Subcommand)]
pub enum AppsCommand {
    /// List installed applications and their footprints.
    List {
        /// Sort order.
        #[arg(long, value_enum, default_value_t = AppsSort::Size)]
        sort: AppsSort,
        /// Emit JSON.
        #[arg(long)]
        json: bool,
    },
    /// Show one application and every associated path.
    Inspect {
        /// Application name or bundle/package id.
        #[arg(value_name = "NAME_OR_ID")]
        target: String,
        /// Emit JSON.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum AppsSort {
    Size,
    Unused,
    Name,
}

pub fn run(args: AppsArgs) -> dustbunny_core::Result<i32> {
    match args.command {
        AppsCommand::List { sort, json } => list(sort, json),
        AppsCommand::Inspect { target, json } => inspect(&target, json),
    }
}

fn list(sort: AppsSort, json: bool) -> dustbunny_core::Result<i32> {
    let mut apps = list_apps();
    match sort {
        AppsSort::Size => apps.sort_by(|left, right| {
            right
                .total_bytes
                .cmp(&left.total_bytes)
                .then_with(|| compare_names(left, right))
        }),
        AppsSort::Unused => apps.sort_by(|left, right| {
            left.last_used
                .cmp(&right.last_used)
                .then_with(|| compare_names(left, right))
        }),
        AppsSort::Name => apps.sort_by(compare_names),
    }
    if json {
        crate::commands::print_json(&crate::commands::json_envelope(
            "apps.list",
            json!({ "apps": &apps, "count": apps.len() }),
        ));
        return Ok(0);
    }
    if apps.is_empty() {
        println!("No applications found.");
        return Ok(0);
    }
    println!(
        "{:<32} {:>10} {:>10} {:>10}  {:<10}  STATUS",
        "NAME", "APP", "DATA", "TOTAL", "LAST USED"
    );
    println!("{}", "-".repeat(96));
    for app in &apps {
        let mut status = Vec::new();
        if app.running {
            status.push("running");
        }
        if app.protected {
            status.push("protected");
        }
        println!(
            "{:<32} {:>10} {:>10} {:>10}  {:<10}  {}",
            truncate(&app.name, 32),
            format_bytes(app.bundle_bytes),
            format_bytes(app.data_bytes),
            format_bytes(app.total_bytes),
            format_last_used(app.last_used),
            status.join(", ")
        );
    }
    println!();
    let total = apps
        .iter()
        .fold(0u64, |total, app| total.saturating_add(app.total_bytes));
    println!(
        "{} applications · {} tracked",
        apps.len(),
        format_bytes(total)
    );
    Ok(0)
}

fn inspect(target: &str, json: bool) -> dustbunny_core::Result<i32> {
    let apps = list_apps();
    let app = find(&apps, target)?;
    if json {
        crate::commands::print_json(&crate::commands::json_envelope(
            "apps.inspect",
            json!({ "app": app }),
        ));
        return Ok(0);
    }
    println!("{}", app.name);
    println!("  ID          {}", app.id);
    if let Some(version) = app.version.as_deref() {
        println!("  Version     {version}");
    }
    if let Some(publisher) = app.publisher.as_deref() {
        println!("  Publisher   {publisher}");
    }
    println!("  Installed   {}", app.install_path);
    println!("  Source      {}", app.source);
    println!("  Last used   {}", format_last_used(app.last_used));
    println!(
        "  Footprint   {} app · {} data · {} total",
        format_bytes(app.bundle_bytes),
        format_bytes(app.data_bytes),
        format_bytes(app.total_bytes)
    );
    if app.running {
        println!("  Running     yes — quit it before uninstalling");
    }
    if app.protected {
        println!("  Protected   yes — uninstall and reset are refused");
    }
    println!();
    println!("Paths ({}):", app.artifacts.len());
    for artifact in &app.artifacts {
        let marker = if artifact.default_selected {
            "selected"
        } else {
            "unchecked"
        };
        let shared = if artifact.shared_with.is_empty() {
            String::new()
        } else {
            format!(" · shared with {}", artifact.shared_with.join(", "))
        };
        println!(
            "  {:<12} {:>10}  {:<9}  {}{}",
            artifact.kind.as_str(),
            format_bytes(artifact.allocated),
            marker,
            artifact.path,
            shared
        );
    }
    Ok(0)
}

fn find<'a>(
    apps: &'a [InstalledAppRecord],
    target: &str,
) -> dustbunny_core::Result<&'a InstalledAppRecord> {
    let needle = target.trim();
    if needle.is_empty() {
        return Err(Error::InvalidPath(
            "an application name or id is required".to_owned(),
        ));
    }
    if let Some(app) = apps.iter().find(|app| app.id.eq_ignore_ascii_case(needle)) {
        return Ok(app);
    }
    if let Some(app) = apps
        .iter()
        .find(|app| app.name.eq_ignore_ascii_case(needle))
    {
        return Ok(app);
    }
    let needle = needle.to_lowercase();
    let matches: Vec<&InstalledAppRecord> = apps
        .iter()
        .filter(|app| {
            app.name.to_lowercase().contains(&needle) || app.id.to_lowercase().contains(&needle)
        })
        .collect();
    match matches.len() {
        1 => Ok(matches[0]),
        0 => Err(Error::NotFound(format!("application {target}"))),
        _ => Err(Error::InvalidPath(format!(
            "application name {target} is ambiguous"
        ))),
    }
}

fn compare_names(left: &InstalledAppRecord, right: &InstalledAppRecord) -> std::cmp::Ordering {
    left.name
        .to_lowercase()
        .cmp(&right.name.to_lowercase())
        .then_with(|| left.id.cmp(&right.id))
}

fn format_last_used(value: Option<i64>) -> String {
    let Some(value) = value else {
        return "never".to_owned();
    };
    let Ok(stamp) = time::OffsetDateTime::from_unix_timestamp(value) else {
        return "unknown".to_owned();
    };
    stamp.date().to_string()
}

fn truncate(value: &str, limit: usize) -> String {
    if value.chars().count() <= limit {
        return value.to_owned();
    }
    let mut truncated: String = value.chars().take(limit.saturating_sub(1)).collect();
    truncated.push('…');
    truncated
}
