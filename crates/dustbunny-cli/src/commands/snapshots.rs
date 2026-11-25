use clap::{Args, Subcommand};
use dustbunny_core::format_bytes;
use dustbunny_core::storage_hidden;
use dustbunny_core::volumes::whole_disk_root;
use serde_json::json;

#[derive(Debug, Args)]
pub struct SnapshotsArgs {
    #[command(subcommand)]
    pub command: SnapshotsCommand,
}

#[derive(Debug, Subcommand)]
pub enum SnapshotsCommand {
    /// List local filesystem snapshots for a mount.
    List {
        /// Mount point to inspect (defaults to the system volume).
        mount: Option<String>,
        /// Emit JSON.
        #[arg(long)]
        json: bool,
    },
}

pub fn run(args: SnapshotsArgs) -> dustbunny_core::Result<i32> {
    match args.command {
        SnapshotsCommand::List { mount, json } => list(mount, json),
    }
}

fn list(mount: Option<String>, json: bool) -> dustbunny_core::Result<i32> {
    let mount = mount
        .or_else(default_mount)
        .unwrap_or_else(|| "/".to_owned());
    let space = storage_hidden::volume_space_details(&mount);
    if json {
        let value = json!({
            "mount": mount,
            "space": space,
        });
        crate::commands::print_json(&crate::commands::json_envelope("snapshots", value));
        return Ok(0);
    }
    println!("Local snapshots for {mount} ({})", space.snapshots.len());
    if space.snapshots.is_empty() {
        println!("  None found.");
    } else {
        for snapshot in &space.snapshots {
            println!(
                "  {}  {}",
                snapshot.name,
                if snapshot.deletable {
                    "deletable"
                } else {
                    "not deletable"
                }
            );
            let mut details = vec![format!("id {}", snapshot.id)];
            if let Some(created_at) = &snapshot.created_at {
                details.push(format!("created {created_at}"));
            }
            details.push(match snapshot.bytes {
                Some(bytes) => format!("size {}", format_bytes(bytes)),
                None => "size unknown".to_owned(),
            });
            println!("    {}", details.join(" · "));
        }
    }
    if let Some(bytes) = space.snapshots_bytes {
        println!("  Snapshot bytes    {}", format_bytes(bytes));
    }
    if let Some(bytes) = space.purgeable_bytes {
        println!("  Purgeable         {}", format_bytes(bytes));
    }
    println!();
    Ok(0)
}

fn default_mount() -> Option<String> {
    whole_disk_root().map(|root| root.display().to_string())
}
