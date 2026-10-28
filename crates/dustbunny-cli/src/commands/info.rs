use dustbunny_core::format_bytes;
use dustbunny_core::store::SnapshotStore;
use dustbunny_core::volumes::list_volumes;
use serde_json::json;

pub fn run(store: &SnapshotStore) -> dustbunny_core::Result<i32> {
    let scans = store.list()?;
    let volumes = list_volumes();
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
    for volume in volumes {
        println!(
            "  {} ({})  {} of {} used  {}",
            volume.mount,
            volume.file_system,
            format_bytes(volume.used_bytes),
            format_bytes(volume.total_bytes),
            if volume.network { "network" } else { "" }
        );
    }
    let _ = json!({
        "version": dustbunny_core::APP_VERSION,
        "data_dir": store.paths.root,
        "snapshots": scans.len(),
    });
    Ok(0)
}
