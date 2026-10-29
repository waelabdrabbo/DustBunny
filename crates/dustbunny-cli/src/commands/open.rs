use dustbunny_core::Error;
use dustbunny_core::store::SnapshotStore;
use std::process::Command;

pub fn run(store: &SnapshotStore, target: Option<String>) -> dustbunny_core::Result<i32> {
    let exe = std::env::current_exe()?;
    let mut command = Command::new(exe);
    if let Some(target) = target {
        if target.chars().all(|ch| ch.is_ascii_hexdigit() || ch == '-') {
            match store.resolve_snapshot_id(&target).ok() {
                Some(id) if store.has_tree(&id) => {
                    command.args(["--scan", id.as_str()]);
                }
                Some(id) => {
                    // History records have no tree; reopen the recorded path as
                    // a fresh scan. A multi-root record opens History instead,
                    // where each location can be scanned again.
                    let roots = store.load_meta(&id)?.roots;
                    match roots.as_slice() {
                        [root] => {
                            command.args(["--path", root.display_path.as_str()]);
                        }
                        _ => {
                            command.args(["--route", "/history"]);
                        }
                    }
                }
                None => {
                    command.args(["--scan", target.as_str()]);
                }
            }
        } else {
            command.args(["--path", target.as_str()]);
        }
    }
    command
        .spawn()
        .map_err(|err| Error::internal(format!("cannot open the desktop app: {err}")))?;
    Ok(0)
}
