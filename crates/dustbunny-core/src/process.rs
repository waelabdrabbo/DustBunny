//! Child processes started by the desktop app.

use std::ffi::OsStr;
use std::process::Command;

/// A [`Command`] that never opens a console window on Windows. The desktop app
/// has no console of its own, so Windows would otherwise flash one for every
/// command-line tool it runs.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_named_program() {
        let command = command("tool");
        assert_eq!(command.get_program(), "tool");
    }

    #[cfg(windows)]
    #[test]
    fn a_console_tool_runs_without_a_window() {
        let output = command("cmd.exe")
            .args(["/C", "echo", "ok"])
            .output()
            .unwrap();
        assert!(output.status.success());
    }
}
