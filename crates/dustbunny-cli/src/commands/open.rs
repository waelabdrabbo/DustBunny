use dustbunny_core::Error;
use std::process::Command;

pub fn run(target: Option<String>) -> dustbunny_core::Result<i32> {
    let exe = std::env::current_exe()?;
    let mut command = Command::new(exe);
    if let Some(target) = target {
        if target.chars().all(|ch| ch.is_ascii_hexdigit() || ch == '-') {
            command.args(["--scan", target.as_str()]);
        } else {
            command.args(["--path", target.as_str()]);
        }
    }
    command
        .spawn()
        .map_err(|err| Error::internal(format!("cannot open the desktop app: {err}")))?;
    Ok(0)
}
