use dustbunny_core::{Error, Result};
use std::path::Path;

pub fn open_path(path: &Path) -> Result<()> {
    if !path.exists() {
        return Err(Error::NotFound(path.display().to_string()));
    }
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = dustbunny_core::process::command("open");
        command.arg(path);
        command
    };
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = dustbunny_core::process::command("explorer");
        command.arg(path);
        command
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        let mut command = dustbunny_core::process::command("xdg-open");
        command.arg(path);
        command
    };
    command
        .spawn()
        .map(|_| ())
        .map_err(|err| Error::internal(format!("cannot open {}: {err}", path.display())))
}

pub fn reveal_path(path: &Path) -> Result<()> {
    if !path.exists() {
        return Err(Error::NotFound(path.display().to_string()));
    }
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = dustbunny_core::process::command("open");
        command.arg("-R").arg(path);
        command
    };
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = dustbunny_core::process::command("explorer");
        command.arg(format!("/select,{}", path.display()));
        command
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        let mut command = dustbunny_core::process::command("xdg-open");
        command.arg(path.parent().unwrap_or(path));
        command
    };
    command
        .spawn()
        .map(|_| ())
        .map_err(|err| Error::internal(format!("cannot reveal {}: {err}", path.display())))
}

/// Show a path in Quick Look through the `qlmanage` tool, which is only reached
/// when the app cannot host the shared panel. The panel is owned by the
/// `qlmanage` process, so the child is reaped on its own thread instead of
/// leaving a zombie per peek.
#[cfg(target_os = "macos")]
pub fn quick_look(path: &Path) -> Result<()> {
    if !path.exists() {
        return Err(Error::NotFound(path.display().to_string()));
    }
    let mut child = dustbunny_core::process::command("qlmanage")
        .arg("-p")
        .arg(path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|err| Error::internal(format!("cannot preview {}: {err}", path.display())))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Open the folder the platform moves trashed items into.
#[cfg(target_os = "macos")]
pub fn open_trash() -> Result<()> {
    // LaunchServices refuses to open the Trash folder (`-54`), and revealing it
    // selects a hidden item inside its parent, which shows the parent instead.
    // Finder is the app allowed to open it, and the channel cleanup already
    // trashes through; it has to be activated too, or its window opens behind
    // the caller.
    let opened = dustbunny_core::process::command("osascript")
        .arg("-e")
        .arg("tell application \"Finder\"\nactivate\nopen trash\nend tell")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false);
    if opened {
        return Ok(());
    }
    open_path(&trash_dir()?)
}

#[cfg(target_os = "windows")]
pub fn open_trash() -> Result<()> {
    dustbunny_core::process::command("explorer")
        .arg("shell:RecycleBinFolder")
        .spawn()
        .map(|_| ())
        .map_err(|err| Error::internal(format!("cannot open the Recycle Bin: {err}")))
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn open_trash() -> Result<()> {
    open_path(&trash_dir()?)
}

#[cfg(not(target_os = "windows"))]
fn trash_dir() -> Result<std::path::PathBuf> {
    let home = dustbunny_core::volumes::home_dir()
        .ok_or_else(|| Error::internal("cannot locate the home folder".to_owned()))?;
    #[cfg(target_os = "macos")]
    {
        Ok(home.join(".Trash"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let data = std::env::var_os("XDG_DATA_HOME")
            .map(std::path::PathBuf::from)
            .filter(|path| path.is_absolute())
            .unwrap_or_else(|| home.join(".local").join("share"));
        let trash = data.join("Trash");
        let files = trash.join("files");
        Ok(if files.is_dir() { files } else { trash })
    }
}

pub fn open_url(url: &str) -> Result<()> {
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = dustbunny_core::process::command("open");
        command.arg(url);
        command
    };
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = dustbunny_core::process::command("explorer");
        command.arg(url);
        command
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        let mut command = dustbunny_core::process::command("xdg-open");
        command.arg(url);
        command
    };
    command
        .spawn()
        .map(|_| ())
        .map_err(|err| Error::internal(format!("cannot open {url}: {err}")))
}
