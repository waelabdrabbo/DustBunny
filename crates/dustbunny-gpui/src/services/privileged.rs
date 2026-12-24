//! A scan that reads refused folders with administrator rights.

use dustbunny_core::Error;
use dustbunny_core::scan::{ScanOptions, ScanProgress, ScanStatus, run_scan};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

#[allow(dead_code)]
fn posix_shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn build_privileged_scan_args(
    data_dir: &Path,
    paths_file: &Path,
    options: &ScanOptions,
) -> Vec<String> {
    let mut args = vec![
        "scan".to_owned(),
        "--data-dir".to_owned(),
        data_dir.display().to_string(),
        "--no-progress".to_owned(),
        "--hidden".to_owned(),
        options.include_hidden.to_string(),
    ];
    if options.cross_filesystems {
        args.push("--cross-filesystems".to_owned());
    }
    for pattern in &options.exclude_patterns {
        args.push("--exclude".to_owned());
        args.push(pattern.clone());
    }
    args.push("--paths-from".to_owned());
    args.push(paths_file.display().to_string());
    args
}

#[cfg(not(unix))]
#[allow(dead_code)]
fn hand_back_staging(_staging: &Path) -> Option<String> {
    None
}

/// Give the staging tree the elevated scan fills back to this user, so the app
/// can remove it. The scan's own exit status survives the fixup.
#[cfg(unix)]
#[allow(dead_code)]
fn hand_back_staging(staging: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let owner = std::fs::metadata(staging).ok()?;
    Some(format!(
        "chown -R {}:{} {} 2>/dev/null || true",
        owner.uid(),
        owner.gid(),
        posix_shell_quote(&staging.display().to_string())
    ))
}

/// The file the app creates in the staging folder to stop an elevated scan.
/// The app cannot signal a process running as root, so the root shell that
/// started the scan watches for it and stops the scan itself.
const PRIVILEGED_CANCEL_MARKER: &str = "cancel";

/// How long a cancelled elevated scan gets to stop on its own before the app
/// stops waiting for it.
const PRIVILEGED_CANCEL_GRACE: Duration = Duration::from_secs(5);

#[allow(dead_code)]
fn unix_privileged_command(exe: &Path, args: &[String], staging: &Path) -> String {
    let mut parts = Vec::with_capacity(args.len() + 1);
    parts.push(posix_shell_quote(&exe.display().to_string()));
    for arg in args {
        parts.push(posix_shell_quote(arg));
    }
    let command = parts.join(" ");
    let marker = posix_shell_quote(&staging.join(PRIVILEGED_CANCEL_MARKER).display().to_string());
    let fixup = hand_back_staging(staging)
        .map(|fixup| format!("{fixup}; "))
        .unwrap_or_default();
    format!(
        "[ -e {marker} ] && exit 130; \
         {command} & __dustbunny_pid=$!; \
         while kill -0 $__dustbunny_pid 2>/dev/null; do \
         if [ -e {marker} ]; then kill $__dustbunny_pid 2>/dev/null; fi; \
         sleep 0.2; done; \
         wait $__dustbunny_pid; __dustbunny_status=$?; \
         {fixup}exit $__dustbunny_status"
    )
}

#[allow(dead_code)]
fn macos_privileged_script(exe: &Path, args: &[String], staging: &Path) -> String {
    let escaped = unix_privileged_command(exe, args, staging)
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    format!("do shell script \"{escaped}\" with administrator privileges")
}

/// `Start-Process` joins its argument list with spaces and the child splits it
/// again, so an argument keeps its own boundaries only inside double quotes.
/// The single quotes are PowerShell's, so they are doubled first.
#[allow(dead_code)]
fn windows_argument(arg: &str) -> String {
    format!("'{}'", windows_quoted_argument(arg).replace('\'', "''"))
}

#[allow(dead_code)]
/// Quote one argument so `CommandLineToArgvW` splits it back unchanged.
/// Backslashes are literal except before a double quote, so a run of them
/// before a quote — or before the closing quote, as in `C:\` — is doubled.
fn windows_quoted_argument(arg: &str) -> String {
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        match ch {
            '\\' => backslashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            other => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(other);
                backslashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
    out
}

#[allow(dead_code)]
fn windows_privileged_script(exe: &Path, args: &[String]) -> String {
    let quote_ps = |s: &str| format!("'{}'", s.replace('\'', "''"));
    let arg_list = args
        .iter()
        .map(|a| windows_argument(a))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "$p = Start-Process -FilePath {} -ArgumentList @({arg_list}) -Verb RunAs -PassThru -Wait; exit $p.ExitCode",
        quote_ps(&exe.display().to_string())
    )
}

fn privileged_scan_command(
    exe: &Path,
    args: &[String],
    staging: &Path,
) -> std::io::Result<std::process::Command> {
    #[cfg(target_os = "macos")]
    {
        let mut command = dustbunny_core::process::command("/usr/bin/osascript");
        command.args(["-e", &macos_privileged_script(exe, args, staging)]);
        Ok(command)
    }
    #[cfg(target_os = "linux")]
    {
        let mut command = dustbunny_core::process::command("pkexec");
        command
            .arg("/bin/sh")
            .arg("-c")
            .arg(unix_privileged_command(exe, args, staging));
        Ok(command)
    }
    #[cfg(windows)]
    {
        let _ = staging;
        let mut command = dustbunny_core::process::command("powershell.exe");
        command.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &windows_privileged_script(exe, args),
        ]);
        Ok(command)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        let _ = (exe, args, staging);
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "privileged scan is not supported on this platform",
        ))
    }
}

#[derive(Debug)]
enum PrivilegedWait {
    Finished(std::process::ExitStatus),
    /// The scan was cancelled. `stopped` says whether the elevated process has
    /// exited; when it has not, a background thread waits for it and removes
    /// the staging folder afterwards.
    Canceled {
        stopped: bool,
    },
}

/// Wait for a privileged scan. On cancel, ask the root shell to stop the scan
/// through the marker file, give it `grace` to do so, and never block past
/// that: a process running as root cannot be killed from here, and waiting
/// on it would hold the cancel until the whole scan finished.
fn wait_for_privileged_child(
    mut child: std::process::Child,
    staging: &Path,
    canceled: impl Fn() -> bool,
    grace: Duration,
) -> std::io::Result<PrivilegedWait> {
    const POLL: Duration = Duration::from_millis(100);
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(PrivilegedWait::Finished(status));
        }
        if canceled() {
            break;
        }
        std::thread::sleep(POLL);
    }
    let _ = std::fs::File::create(staging.join(PRIVILEGED_CANCEL_MARKER));
    let deadline = Instant::now() + grace;
    while Instant::now() < deadline {
        if child.try_wait()?.is_some() {
            return Ok(PrivilegedWait::Canceled { stopped: true });
        }
        std::thread::sleep(POLL);
    }
    // Still running: the password prompt may be open, which this process
    // owns and can close. A root process refuses the signal.
    let _ = child.kill();
    std::thread::sleep(POLL);
    if child.try_wait()?.is_some() {
        return Ok(PrivilegedWait::Canceled { stopped: true });
    }
    let staging = staging.to_path_buf();
    std::thread::spawn(move || {
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&staging);
    });
    Ok(PrivilegedWait::Canceled { stopped: false })
}

/// Folders that administrator rights may open. macOS answers `EPERM` for a
/// folder its privacy controls protect, and those refuse root as well.
fn elevation_targets(prepared: &dustbunny_core::scan::PreparedScan) -> Vec<PathBuf> {
    let refused = prepared
        .tree
        .read()
        .map(|tree| dustbunny_core::elevated::refused_dirs(&tree))
        .unwrap_or_default();
    refused
        .into_iter()
        .filter(|path| match std::fs::read_dir(path) {
            Ok(_) => true,
            Err(err) => {
                err.kind() == std::io::ErrorKind::PermissionDenied
                    && !(cfg!(target_os = "macos") && err.raw_os_error() == Some(1))
            }
        })
        .collect()
}

/// Scan as this user, then read only the refused folders with administrator
/// rights. The app holds the Full Disk Access grant and an elevated process
/// does not inherit it, so elevating the whole scan would lose folders.
pub(super) fn run_privileged_scan(
    prepared: &dustbunny_core::scan::PreparedScan,
    on_progress: impl FnMut(&ScanProgress),
    elevate: impl FnOnce(&[PathBuf]) -> dustbunny_core::Result<dustbunny_core::store::LoadedSnapshot>,
) -> dustbunny_core::Result<dustbunny_core::scan::ScanOutcome> {
    let mut outcome = run_scan(prepared, on_progress)?;
    if outcome.status != ScanStatus::Complete {
        return Ok(outcome);
    }
    let targets = elevation_targets(prepared);
    if targets.is_empty() {
        return Ok(outcome);
    }
    match elevate(&targets) {
        Ok(elevated) => dustbunny_core::elevated::graft(prepared, &mut outcome, &elevated)?,
        Err(Error::Canceled) => {}
        Err(err) => {
            tracing::warn!(?err, "administrator scan failed");
            outcome
                .coverage
                .issues
                .insert(0, elevation_issue(&targets[0], &err));
            outcome.coverage.issue_count += 1;
        }
    }
    Ok(outcome)
}

fn elevation_issue(path: &Path, err: &Error) -> dustbunny_core::coverage::CoverageIssue {
    dustbunny_core::coverage::CoverageIssue {
        path_b64: dustbunny_core::store::encode_path(path),
        display_path: path.display().to_string(),
        kind: dustbunny_core::coverage::IssueKind::Other,
        message: Some(err.to_string()),
    }
}

/// A local scan that was refused every folder it tried has nothing to show,
/// so it failed rather than completed.
pub(super) fn require_readable(
    prepared: &dustbunny_core::scan::PreparedScan,
    outcome: dustbunny_core::scan::ScanOutcome,
) -> dustbunny_core::Result<dustbunny_core::scan::ScanOutcome> {
    let refused = outcome.status == ScanStatus::Complete
        && !prepared.is_remote()
        && outcome.progress.dirs_visited == 0
        && outcome.progress.dirs_denied > 0;
    if !refused {
        return Ok(outcome);
    }
    let roots: Vec<String> = prepared
        .roots
        .iter()
        .map(|root| root.path.display().to_string())
        .collect();
    Err(Error::Permission(roots.join(", ")))
}

pub(super) fn scan_elevated(
    prepared: &dustbunny_core::scan::PreparedScan,
    targets: &[PathBuf],
) -> dustbunny_core::Result<dustbunny_core::store::LoadedSnapshot> {
    let exe = std::env::current_exe().map_err(Error::Io)?;
    let staging = std::env::temp_dir().join(format!("dustbunny-privileged-{}", prepared.id));
    std::fs::create_dir_all(&staging).map_err(Error::Io)?;
    let paths_file = staging.join("paths");
    let encoded: Vec<String> = targets
        .iter()
        .map(|path| dustbunny_core::store::encode_path(path))
        .collect();
    std::fs::write(&paths_file, encoded.join("\n")).map_err(Error::Io)?;
    let args = build_privileged_scan_args(&staging, &paths_file, &prepared.options);
    let stdout_path = staging.join("privileged-scan.stdout");
    let stderr_path = staging.join("privileged-scan.stderr");

    let mut command = privileged_scan_command(&exe, &args, &staging).map_err(Error::Io)?;
    command
        .stdout(Stdio::from(
            std::fs::File::create(&stdout_path).map_err(Error::Io)?,
        ))
        .stderr(Stdio::from(
            std::fs::File::create(&stderr_path).map_err(Error::Io)?,
        ));
    let child = command.spawn().map_err(Error::Io)?;
    let status = match wait_for_privileged_child(
        child,
        &staging,
        || prepared.is_canceled(),
        PRIVILEGED_CANCEL_GRACE,
    ) {
        Ok(PrivilegedWait::Finished(status)) => status,
        Ok(PrivilegedWait::Canceled { stopped }) => {
            if stopped {
                let _ = std::fs::remove_dir_all(&staging);
            }
            return Err(Error::Canceled);
        }
        Err(err) => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(Error::Io(err));
        }
    };

    let result = (|| -> dustbunny_core::Result<dustbunny_core::store::LoadedSnapshot> {
        if !status.success() {
            let stderr = std::fs::read_to_string(&stderr_path)
                .unwrap_or_default()
                .trim()
                .to_owned();
            let lower = stderr.to_ascii_lowercase();
            if lower.contains("user canceled")
                || lower.contains("dismissed")
                || lower.contains("-128")
            {
                return Err(Error::Canceled);
            }
            return Err(Error::internal(if stderr.is_empty() {
                format!(
                    "administrator scan exited with status {}",
                    status.code().unwrap_or(-1)
                )
            } else {
                format!("administrator scan failed: {stderr}")
            }));
        }
        let temp_store = dustbunny_core::store::SnapshotStore::open(Some(staging.clone()))?;
        let snapshots = temp_store.list()?;
        let latest = snapshots
            .first()
            .ok_or_else(|| Error::internal("administrator scan produced no snapshot"))?;
        temp_store.load(&latest.id)
    })();

    let _ = std::fs::remove_dir_all(&staging);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use dustbunny_core::ErrorKind;
    use dustbunny_core::scan::{ScanRequest, prepare_scan};

    #[test]
    fn builds_privileged_scan_cli_args_and_escapes_paths() {
        let opts = ScanOptions {
            include_hidden: false,
            cross_filesystems: true,
            exclude_patterns: vec!["*.tmp".to_owned()],
            ..ScanOptions::default()
        };
        let args = build_privileged_scan_args(
            Path::new("/tmp/db data"),
            Path::new("/Users/o'neil/paths"),
            &opts,
        );
        assert_eq!(args[0], "scan");
        assert!(args.contains(&"--data-dir".to_owned()));
        assert!(args.contains(&"--no-progress".to_owned()));
        assert!(args.contains(&"--cross-filesystems".to_owned()));
        assert!(args.contains(&"*.tmp".to_owned()));

        let script = macos_privileged_script(
            Path::new("/Applications/DustBunny.app/dustbunny"),
            &args,
            Path::new("/tmp/db data"),
        );
        assert!(script.contains("with administrator privileges"));
        assert!(script.contains("o'\\\\''neil"));

        let ps = windows_privileged_script(
            Path::new(r"C:\Program Files\DustBunny\dustbunny.exe"),
            &args,
        );
        assert!(ps.contains("-Verb RunAs"));
        assert!(ps.contains("o''neil"));
    }

    #[cfg(unix)]
    #[test]
    fn the_privileged_script_hands_the_staging_tree_back() {
        use std::os::unix::fs::MetadataExt;
        let staging = std::env::temp_dir().join(format!(
            "dustbunny-privileged-script-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&staging).unwrap();
        let args = vec![
            "scan".to_owned(),
            "--data-dir".to_owned(),
            staging.display().to_string(),
        ];

        let command =
            unix_privileged_command(Path::new("/usr/local/bin/dustbunny"), &args, &staging);
        let owner = std::fs::metadata(&staging).unwrap();
        assert!(
            command.contains(&format!("chown -R {}:{} ", owner.uid(), owner.gid())),
            "{command}"
        );
        assert!(command.contains("exit $__dustbunny_status"), "{command}");
        assert!(
            command.contains(&posix_shell_quote(&staging.display().to_string())),
            "{command}"
        );

        let script =
            macos_privileged_script(Path::new("/usr/local/bin/dustbunny"), &args, &staging);
        assert!(script.contains("chown -R"), "{script}");
        assert!(script.contains("with administrator privileges"), "{script}");

        let _ = std::fs::remove_dir_all(&staging);
    }

    fn staging_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "dustbunny-privileged-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
    fn wait_with_deadline(
        child: &mut std::process::Child,
        limit: std::time::Duration,
    ) -> Option<std::process::ExitStatus> {
        let deadline = std::time::Instant::now() + limit;
        while std::time::Instant::now() < deadline {
            if let Some(status) = child.try_wait().unwrap() {
                return Some(status);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let _ = child.kill();
        let _ = child.wait();
        None
    }

    #[cfg(unix)]
    #[test]
    fn the_root_shell_stops_the_scan_when_the_marker_appears() {
        let staging = staging_dir("marker-stop");
        let command =
            unix_privileged_command(Path::new("/bin/sleep"), &["30".to_owned()], &staging);
        let mut shell = dustbunny_core::process::command("/bin/sh")
            .arg("-c")
            .arg(&command)
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let started = std::time::Instant::now();
        std::fs::File::create(staging.join(PRIVILEGED_CANCEL_MARKER)).unwrap();

        let status = wait_with_deadline(&mut shell, std::time::Duration::from_secs(5))
            .expect("the shell stops the scan and exits once the marker appears");

        assert!(
            !status.success(),
            "a stopped scan reports failure: {status}"
        );
        assert!(started.elapsed() < std::time::Duration::from_secs(3));
        let _ = std::fs::remove_dir_all(&staging);
    }

    #[cfg(unix)]
    #[test]
    fn a_marker_left_before_launch_skips_the_scan() {
        let staging = staging_dir("marker-early");
        std::fs::File::create(staging.join(PRIVILEGED_CANCEL_MARKER)).unwrap();
        let started_file = staging.join("started");
        let command = unix_privileged_command(
            Path::new("/usr/bin/touch"),
            &[started_file.display().to_string()],
            &staging,
        );

        let status = dustbunny_core::process::command("/bin/sh")
            .arg("-c")
            .arg(&command)
            .status()
            .unwrap();

        assert_eq!(status.code(), Some(130));
        assert!(!started_file.exists(), "the scan must not start");
        let _ = std::fs::remove_dir_all(&staging);
    }

    #[test]
    fn a_cancelled_admin_scan_returns_without_waiting_for_the_child() {
        #[cfg(unix)]
        let mut command = {
            let mut command = dustbunny_core::process::command("/bin/sleep");
            command.arg("30");
            command
        };
        #[cfg(windows)]
        let mut command = {
            let mut command = dustbunny_core::process::command("cmd.exe");
            command.args(["/C", "ping -n 30 127.0.0.1"]);
            command
        };
        let staging = staging_dir("cancel-wait");
        let child = command.spawn().unwrap();
        let started = std::time::Instant::now();

        let outcome = wait_for_privileged_child(
            child,
            &staging,
            || true,
            std::time::Duration::from_millis(300),
        )
        .unwrap();

        assert!(
            matches!(outcome, PrivilegedWait::Canceled { .. }),
            "{outcome:?}"
        );
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
        assert!(
            staging.join(PRIVILEGED_CANCEL_MARKER).exists(),
            "the cancel asks the root shell to stop through the marker"
        );
        let _ = std::fs::remove_dir_all(&staging);
    }

    #[test]
    fn a_finished_admin_scan_reports_its_status() {
        #[cfg(unix)]
        let mut command = dustbunny_core::process::command("true");
        #[cfg(windows)]
        let mut command = {
            let mut command = dustbunny_core::process::command("cmd.exe");
            command.args(["/C", "exit", "0"]);
            command
        };
        let staging = staging_dir("finished");
        let child = command.spawn().unwrap();

        let outcome =
            wait_for_privileged_child(child, &staging, || false, std::time::Duration::from_secs(1))
                .unwrap();

        match outcome {
            PrivilegedWait::Finished(status) => assert!(status.success()),
            other => panic!("the child finishes on its own: {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&staging);
    }

    #[cfg(unix)]
    struct LockedFixture {
        dir: PathBuf,
        locked: PathBuf,
    }

    #[cfg(unix)]
    impl LockedFixture {
        fn new(label: &str) -> Option<Self> {
            let dir = staging_dir(label);
            let locked = dir.join("locked");
            std::fs::create_dir_all(&locked).unwrap();
            std::fs::write(locked.join("inside.bin"), vec![1u8; 9000]).unwrap();
            std::fs::write(dir.join("open.bin"), vec![1u8; 5000]).unwrap();
            let fixture = Self { dir, locked };
            fixture.lock(0o000);
            std::fs::read_dir(&fixture.locked)
                .is_err()
                .then_some(fixture)
        }

        fn lock(&self, mode: u32) {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&self.locked, std::fs::Permissions::from_mode(mode)).unwrap();
        }
    }

    #[cfg(unix)]
    impl Drop for LockedFixture {
        fn drop(&mut self) {
            self.lock(0o755);
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_admin_scan_reports_progress_and_elevates_only_refused_folders() {
        let Some(fixture) = LockedFixture::new("admin-targets") else {
            return;
        };
        let prepared = prepare_scan(ScanRequest::new(vec![fixture.dir.clone()])).unwrap();
        let mut ticks = 0;
        let mut asked = Vec::new();

        let outcome = run_privileged_scan(
            &prepared,
            |_| ticks += 1,
            |targets| {
                asked = targets.to_vec();
                Err(Error::Canceled)
            },
        )
        .unwrap();

        assert!(ticks > 0);
        assert_eq!(asked.len(), 1);
        assert!(asked[0].ends_with("locked"), "{asked:?}");
        assert_eq!(outcome.status, ScanStatus::Complete);
        assert_eq!(outcome.progress.total_files, 1);
    }

    #[test]
    fn an_admin_scan_with_nothing_refused_never_asks() {
        let dir = staging_dir("admin-open");
        std::fs::write(dir.join("open.bin"), vec![1u8; 5000]).unwrap();
        let prepared = prepare_scan(ScanRequest::new(vec![dir.clone()])).unwrap();

        let outcome =
            run_privileged_scan(&prepared, |_| {}, |_| panic!("nothing needs elevation")).unwrap();

        assert_eq!(outcome.progress.total_files, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_scan_refused_at_its_root_fails_instead_of_completing_empty() {
        let Some(fixture) = LockedFixture::new("admin-refused") else {
            return;
        };
        let prepared = prepare_scan(ScanRequest::new(vec![fixture.locked.clone()])).unwrap();
        let outcome = run_scan(&prepared, |_| {}).unwrap();

        let err = require_readable(&prepared, outcome).unwrap_err();

        assert_eq!(err.kind(), ErrorKind::Permission);
    }

    #[test]
    fn windows_privileged_arguments_keep_their_boundaries() {
        let args = vec![
            "scan".to_owned(),
            r"C:\Users\Wael Abd\My Documents".to_owned(),
            "a\"b".to_owned(),
        ];
        let script = windows_privileged_script(
            Path::new(r"C:\Program Files\DustBunny\dustbunny.exe"),
            &args,
        );

        assert!(
            script.contains("'\"C:\\Users\\Wael Abd\\My Documents\"'"),
            "{script}"
        );
        assert!(script.contains("'\"a\\\"b\"'"), "{script}");
        assert!(script.contains("@('\"scan\"',"), "{script}");
    }

    /// `CommandLineToArgvW`'s rules for one quoted argument: 2n backslashes
    /// before a quote are n literal backslashes, 2n+1 are n plus a literal
    /// quote, and any other backslash is literal.
    fn split_windows_quoted(quoted: &str) -> String {
        let inner = quoted
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'))
            .expect("a double-quoted argument");
        let chars: Vec<char> = inner.chars().collect();
        let mut out = String::new();
        let mut index = 0;
        while index < chars.len() {
            let mut backslashes = 0;
            while index < chars.len() && chars[index] == '\\' {
                backslashes += 1;
                index += 1;
            }
            if index < chars.len() && chars[index] == '"' {
                assert_eq!(backslashes % 2, 1, "an unescaped quote ends the argument");
                out.extend(std::iter::repeat_n('\\', backslashes / 2));
                out.push('"');
                index += 1;
            } else if index == chars.len() {
                assert_eq!(backslashes % 2, 0, "a trailing backslash escapes the close");
                out.extend(std::iter::repeat_n('\\', backslashes / 2));
            } else {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(chars[index]);
                index += 1;
            }
        }
        out
    }

    #[test]
    fn windows_arguments_ending_in_a_backslash_keep_it() {
        assert_eq!(windows_quoted_argument(r"C:\"), r#""C:\\""#);
        assert_eq!(
            windows_quoted_argument(r"C:\Program Files\"),
            r#""C:\Program Files\\""#
        );
        assert_eq!(windows_quoted_argument(r#"a\"b"#), r#""a\\\"b""#);
        assert_eq!(windows_argument(r"C:\"), r#"'"C:\\"'"#);

        for original in [
            r"C:\",
            r"D:\",
            r"C:\Program Files\",
            r"C:\Users\Wael Abd\My Documents",
            r#"a"b"#,
            r#"a\"b"#,
            r#"a\\"b\\"#,
            r"\\server\share\",
            "o'neil",
            "",
        ] {
            assert_eq!(
                split_windows_quoted(&windows_quoted_argument(original)),
                original,
                "{original}"
            );
        }
    }
}
