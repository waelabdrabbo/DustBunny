use clap::Args;
use dustbunny_core::disk_health::{DiskHealth, HealthStatus, probe_disks_health_for};
use dustbunny_core::format_bytes;
use dustbunny_core::store::SnapshotStore;
use dustbunny_core::volumes::{list_volumes, list_volumes_with_disks};
use serde_json::json;
use std::collections::HashMap;

#[derive(Args, Debug, Default)]
pub struct InfoArgs {
    /// Include physical disk identities and S.M.A.R.T. health status.
    #[arg(long)]
    pub disks: bool,
}

fn health_summary(health: &DiskHealth) -> String {
    let status = match health.status {
        HealthStatus::Verified => "verified",
        HealthStatus::Warning => "warning",
        HealthStatus::Failing => "failing",
        HealthStatus::Unavailable => "unavailable",
    };
    let mut parts = vec![status.to_owned()];
    if let Some(wear) = health.wear_used_pct {
        parts.push(format!("{wear}% wear"));
    }
    if let Some(temp) = health.temperature_c {
        parts.push(format!("{temp}°C"));
    }
    if let Some(hours) = health.power_on_hours {
        parts.push(format!("{hours}h"));
    }
    parts.join(" · ")
}

pub fn run(store: &SnapshotStore, args: InfoArgs) -> dustbunny_core::Result<i32> {
    let scans = store.list()?;
    let volumes = if args.disks {
        list_volumes_with_disks()
    } else {
        list_volumes()
    };
    let health_map: HashMap<String, DiskHealth> = if args.disks {
        probe_disks_health_for(&volumes)
            .into_iter()
            .map(|entry| (entry.disk_id.clone(), entry))
            .collect()
    } else {
        HashMap::new()
    };

    println!("DustBunny {}", dustbunny_core::APP_VERSION);
    println!("Data directory: {}", store.paths.root.display());
    println!(
        "Snapshots: {} · {}",
        scans.len(),
        format_bytes(store.total_bytes())
    );
    if let Some(latest) = scans.first() {
        println!(
            "Latest scan: {} · {} · {}",
            latest.id,
            latest.display_roots(),
            format_bytes(latest.totals.allocated)
        );
    }
    println!("Volumes:");
    for volume in &volumes {
        let mut extras = Vec::new();
        if volume.network {
            extras.push("network".to_owned());
        }
        if args.disks && !volume.disk_id.is_empty() {
            extras.push(volume.disk_id.clone());
            if let Some(health) = health_map.get(&volume.disk_id) {
                extras.push(format!("SMART: {}", health_summary(health)));
            }
        }
        println!(
            "  {} ({})  {} of {} used  {}",
            volume.mount,
            volume.file_system,
            format_bytes(volume.used_bytes),
            format_bytes(volume.total_bytes),
            extras.join(" · ")
        );
    }
    let _ = json!({
        "version": dustbunny_core::APP_VERSION,
        "data_dir": store.paths.root,
        "snapshots": scans.len(),
    });
    Ok(0)
}
