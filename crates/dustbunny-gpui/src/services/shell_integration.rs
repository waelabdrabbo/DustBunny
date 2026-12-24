//! Native OS file-manager context menu integration ("Scan with DustBunny").
//!
//! All registrations are per-user so enabling or disabling never requires
//! administrator elevation.

use dustbunny_core::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ShellIntegrationStatus {
    pub supported: bool,
    pub enabled: bool,
    pub platform_label: String,
    pub detail: String,
}

pub fn status() -> ShellIntegrationStatus {
    #[cfg(target_os = "macos")]
    {
        let installed = macos_workflow_dir().is_some_and(|dir| dir.is_dir());
        ShellIntegrationStatus {
            supported: true,
            enabled: installed,
            platform_label: "Finder Quick Action".to_owned(),
            detail: "~/Library/Services/Scan with DustBunny.workflow".to_owned(),
        }
    }
    #[cfg(target_os = "windows")]
    {
        let installed = windows_registry_installed();
        ShellIntegrationStatus {
            supported: true,
            enabled: installed,
            platform_label: "Windows Explorer".to_owned(),
            detail: "HKCU\\Software\\Classes\\Directory\\shell\\DustBunnyScan".to_owned(),
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let installed = linux_service_paths().into_iter().any(|path| path.exists());
        ShellIntegrationStatus {
            supported: true,
            enabled: installed,
            platform_label: "File Manager".to_owned(),
            detail: "~/.local/share/kio/servicemenus & nautilus/scripts".to_owned(),
        }
    }
}

pub fn set_enabled(enabled: bool) -> Result<ShellIntegrationStatus> {
    let exe = std::env::current_exe()
        .map_err(|err| Error::internal(format!("cannot locate DustBunny executable: {err}")))?;
    #[cfg(target_os = "macos")]
    {
        let dir = macos_workflow_dir()
            .ok_or_else(|| Error::internal("cannot locate ~/Library/Services".to_owned()))?;
        if enabled {
            write_macos_quick_action(&dir, &exe)?;
        } else if dir.exists() {
            std::fs::remove_dir_all(&dir)?;
        }
    }
    #[cfg(target_os = "windows")]
    {
        set_windows_context_menu(enabled, &exe)?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        set_linux_context_menu(enabled, &exe)?;
    }
    Ok(status())
}

#[cfg(target_os = "macos")]
fn macos_workflow_dir() -> Option<PathBuf> {
    let home = dustbunny_core::volumes::home_dir()?;
    Some(
        home.join("Library")
            .join("Services")
            .join("Scan with DustBunny.workflow"),
    )
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn write_macos_quick_action(workflow_dir: &Path, exe: &Path) -> Result<()> {
    let contents = workflow_dir.join("Contents");
    std::fs::create_dir_all(&contents)?;

    let info_plist = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>NSServices</key>
  <array>
    <dict>
      <key>NSMenuItem</key>
      <dict>
        <key>default</key>
        <string>Scan with DustBunny</string>
      </dict>
      <key>NSMessage</key>
      <string>runWorkflowAsService</string>
      <key>NSRequiredContext</key>
      <dict>
        <key>NSApplicationIdentifier</key>
        <string>com.apple.finder</string>
      </dict>
      <key>NSSendFileTypes</key>
      <array>
        <string>public.folder</string>
      </array>
    </dict>
  </array>
</dict>
</plist>
"#;
    std::fs::write(contents.join("Info.plist"), info_plist)?;

    let escaped_exe = xml_escape(&exe.display().to_string());
    let script = format!("for f in \"$@\"; do\n  \"{escaped_exe}\" --path \"$f\" &amp;\ndone");
    let document_wflow = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>AMApplicationBuild</key>
  <string>523</string>
  <key>AMApplicationVersion</key>
  <string>2.10</string>
  <key>AMDocumentVersion</key>
  <string>2</string>
  <key>actions</key>
  <array>
    <dict>
      <key>action</key>
      <dict>
        <key>AMAccepts</key>
        <dict>
          <key>Container</key>
          <string>List</string>
          <key>Optional</key>
          <true/>
          <key>Types</key>
          <array><string>com.apple.cocoa.string</string></array>
        </dict>
        <key>AMActionVersion</key>
        <string>2.0.3</string>
        <key>AMApplication</key>
        <array><string>Automator</string></array>
        <key>AMParameterProperties</key>
        <dict>
          <key>COMMAND_STRING</key><dict/>
          <key>CheckedForUserDefaultShell</key><dict/>
          <key>inputMethod</key><dict/>
          <key>shell</key><dict/>
          <key>source</key><dict/>
        </dict>
        <key>AMProvides</key>
        <dict>
          <key>Container</key>
          <string>List</string>
          <key>Types</key>
          <array><string>com.apple.cocoa.string</string></array>
        </dict>
        <key>ActionBundlePath</key>
        <string>/System/Library/Automator/Run Shell Script.action</string>
        <key>ActionName</key>
        <string>Run Shell Script</string>
        <key>ActionParameters</key>
        <dict>
          <key>COMMAND_STRING</key>
          <string>{script}</string>
          <key>CheckedForUserDefaultShell</key>
          <true/>
          <key>inputMethod</key>
          <integer>1</integer>
          <key>shell</key>
          <string>/bin/zsh</string>
          <key>source</key>
          <string></string>
        </dict>
        <key>BundleIdentifier</key>
        <string>com.apple.RunShellScript</string>
        <key>CFBundleVersion</key>
        <string>2.0.3</string>
        <key>CanShowSelectedItemsWhenRun</key>
        <false/>
        <key>CanShowWhenRun</key>
        <true/>
        <key>Category</key>
        <array><string>AMCategoryUtilities</string></array>
        <key>Class Name</key>
        <string>RunShellScriptAction</string>
        <key>InputUUID</key>
        <string>2D6E2E3E-941D-4E53-A4F1-1234567890AB</string>
        <key>Keywords</key>
        <array><string>Shell</string><string>Script</string></array>
        <key>OutputUUID</key>
        <string>7B5D9E4A-2D3F-4E21-B112-1234567890CD</string>
        <key>UUID</key>
        <string>4A2C8F1E-6120-41B5-9C30-1234567890EF</string>
        <key>UnlocalizedApplications</key>
        <array><string>Automator</string></array>
      </dict>
    </dict>
  </array>
  <key>connectors</key>
  <dict/>
  <key>workflowMetaData</key>
  <dict>
    <key>applicationBundleID</key>
    <string>com.apple.finder</string>
    <key>applicationBundleIDsByPath</key>
    <dict>
      <key>/System/Library/CoreServices/Finder.app</key>
      <string>com.apple.finder</string>
    </dict>
    <key>applicationPath</key>
    <string>/System/Library/CoreServices/Finder.app</string>
    <key>applicationPaths</key>
    <array><string>/System/Library/CoreServices/Finder.app</string></array>
    <key>inputTypeIdentifier</key>
    <string>com.apple.Automator.fileSystemObject.folder</string>
    <key>outputTypeIdentifier</key>
    <string>com.apple.Automator.nothing</string>
    <key>presentationMode</key>
    <integer>15</integer>
    <key>processesInput</key>
    <integer>0</integer>
    <key>serviceApplicationBundleID</key>
    <string>com.apple.finder</string>
    <key>serviceApplicationPath</key>
    <string>/System/Library/CoreServices/Finder.app</string>
    <key>serviceInputTypeIdentifier</key>
    <string>com.apple.Automator.fileSystemObject.folder</string>
    <key>serviceOutputTypeIdentifier</key>
    <string>com.apple.Automator.nothing</string>
    <key>serviceProcessesInput</key>
    <integer>0</integer>
    <key>workflowTypeIdentifier</key>
    <string>com.apple.Automator.servicesMenu</string>
  </dict>
</dict>
</plist>
"#
    );
    std::fs::write(contents.join("document.wflow"), document_wflow)?;
    Ok(())
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(target_os = "windows")]
fn windows_registry_installed() -> bool {
    dustbunny_core::process::command("reg")
        .args([
            "query",
            r"HKCU\Software\Classes\Directory\shell\DustBunnyScan",
        ])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// The two Explorer entries: one for a folder, one for the empty background of
/// an open folder. `%V` at a drive root expands to `D:\`, whose trailing
/// backslash would escape the closing quote, so a `.` keeps the path intact.
#[cfg(any(target_os = "windows", test))]
fn windows_context_menu(exe: &Path) -> [(&'static str, String); 2] {
    [
        (
            r"HKCU\Software\Classes\Directory\shell\DustBunnyScan",
            format!("\"{}\" --path \"%1\"", exe.display()),
        ),
        (
            r"HKCU\Software\Classes\Directory\Background\shell\DustBunnyScan",
            format!("\"{}\" --path \"%V.\"", exe.display()),
        ),
    ]
}

#[cfg(target_os = "windows")]
fn set_windows_context_menu(enabled: bool, exe: &Path) -> Result<()> {
    let keys = windows_context_menu(exe);
    for (key, cmd) in keys {
        if enabled {
            let _ = dustbunny_core::process::command("reg")
                .args(["add", key, "/ve", "/d", "Scan with DustBunny", "/f"])
                .output();
            let _ = dustbunny_core::process::command("reg")
                .args([
                    "add",
                    key,
                    "/v",
                    "Icon",
                    "/d",
                    &exe.display().to_string(),
                    "/f",
                ])
                .output();
            let cmd_key = format!("{key}\\command");
            let status = dustbunny_core::process::command("reg")
                .args(["add", &cmd_key, "/ve", "/d", &cmd, "/f"])
                .status()
                .map_err(|err| Error::internal(format!("reg add failed: {err}")))?;
            if !status.success() {
                return Err(Error::internal(
                    "could not register Windows Explorer context menu".to_owned(),
                ));
            }
        } else {
            let _ = dustbunny_core::process::command("reg")
                .args(["delete", key, "/f"])
                .output();
        }
    }
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn linux_service_paths() -> Vec<PathBuf> {
    let Some(home) = dustbunny_core::volumes::home_dir() else {
        return Vec::new();
    };
    vec![
        home.join(".local/share/kio/servicemenus/dustbunny.desktop"),
        home.join(".local/share/nautilus/scripts/Scan with DustBunny"),
    ]
}

#[cfg(all(unix, not(target_os = "macos")))]
fn set_linux_context_menu(enabled: bool, exe: &Path) -> Result<()> {
    let paths = linux_service_paths();
    let Some(dolphin) = paths.first() else {
        return Err(Error::internal("cannot locate home directory".to_owned()));
    };
    let nautilus = &paths[1];
    if enabled {
        if let Some(parent) = dolphin.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let desktop = format!(
            "[Desktop Entry]\nType=Service\nMimeType=inode/directory;\nActions=scan;\n\n[Desktop Action scan]\nName=Scan with DustBunny\nExec=\"{}\" --path %f\n",
            exe.display()
        );
        std::fs::write(dolphin, desktop)?;

        if let Some(parent) = nautilus.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let script = format!("#!/bin/sh\nexec \"{}\" --path \"$1\"\n", exe.display());
        std::fs::write(nautilus, script)?;
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(nautilus, std::fs::Permissions::from_mode(0o755));
    } else {
        for path in paths {
            let _ = std::fs::remove_file(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_valid_macos_quick_action_bundle() {
        let dir =
            std::env::temp_dir().join(format!("dustbunny-quick-action-{}", uuid::Uuid::now_v7()));
        write_macos_quick_action(
            &dir,
            Path::new("/Applications/DustBunny.app/Contents/MacOS/dustbunny"),
        )
        .unwrap();
        let info = std::fs::read_to_string(dir.join("Contents/Info.plist")).unwrap();
        let wflow = std::fs::read_to_string(dir.join("Contents/document.wflow")).unwrap();
        assert!(info.contains("Scan with DustBunny"));
        assert!(wflow.contains("--path"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_background_entry_keeps_a_drive_root_path_intact() {
        let exe = Path::new("/Applications/DustBunny.app/Contents/MacOS/dustbunny");
        let entries = windows_context_menu(exe);
        assert!(entries[0].1.contains("--path \"%1\""));
        assert!(
            entries[1].1.contains("--path \"%V.\""),
            "a drive root expands %V to D:\\, so the quote needs the dot: {}",
            entries[1].1
        );
    }
}
